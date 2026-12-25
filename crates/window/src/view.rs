// The closed web view itself, in whichever window it is put. Everything in it happens on that window's thread, and nothing
// here waits: what takes time comes back as a message.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use anyhow::{Context, Result};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::line::{self, Line};
use crate::page::{ADDRESS, Page};
use crate::{Answer, App, From, file};

pub const ENDED: u32 = WM_APP + 3;
const CLASS: PCWSTR = w!("BombersLinkHears");

// The page is told this too, so that what the web view itself would let through is stopped before it gets that far.
const RULES: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'self' data: blob:; \
    form-action 'self'; frame-src 'self' data: blob:; webrtc 'block'";

// Refused in the page already, besides the no that it would get from the window.
const NEVER: &str = "camera=(), microphone=(), display-capture=(), geolocation=(), clipboard-read=(), midi=(), usb=(), serial=(), \
    hid=(), bluetooth=(), local-fonts=(), idle-detection=(), window-management=()";

// The play key on the keyboard is Bombers' own to hand on.
// A page can't bring up Windows' file dialogs itself: what it may save goes through `file`.
// No address is ever looked up, and all that would still go out is sent to a door on this PC with nobody behind it.
const SHUT: &str = "--host-resolver-rules=\"MAP * ~NOTFOUND\" --proxy-server=http://127.0.0.1:9 --proxy-bypass-list=<-loopback> \
    --webrtc-ip-handling-policy=disable_non_proxied_udp --disable-background-networking --no-pings \
    --disable-blink-features=FileSystemAccess,FileSystemAccessLocal \
    --disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI,HardwareMediaKeyHandling";

// Without anything shut the checks can see that every try would have got out.
#[cfg(test)]
const OPEN: &str = "--disable-features=LocalNetworkAccessChecks,msSmartScreenProtection";

pub const WHITE: u32 = 0xFF_FFFF;

enum Source {
    Page(Page),
    Line(Line),
}

// What becomes of it. All of it is told from inside the web view's own doings.
#[derive(Debug, PartialEq)]
pub enum Heard {
    // Its first page is there.
    Opened,
    // The person went into the page, with the mouse or the keyboard.
    Entered,
    // Something of it can be heard, or no longer.
    Plays(bool),
    // The program behind the page has ended by itself.
    Ended,
    Broke(String),
}

pub type Tell = Box<dyn Fn(Heard)>;
// Whether a key is the window's own, by Windows' number for it, and whether it goes down.
pub type IsYours = Box<dyn Fn(u32, bool) -> bool>;

pub struct How {
    // For a check: it goes on as if it could be seen when its window is on no screen.
    pub checking: bool,
    pub quiet: bool,
    // 0xRRGGBB, until its page has painted something. After that it is white, which is what pages count on.
    pub back: u32,
    pub may_save_files: bool,
    pub tell: Tell,
    // Without it all keys are the page's, and the web view's own shortcuts work.
    pub is_yours: Option<IsYours>,
    #[cfg(test)]
    pub check: Option<crate::tests::Check>,
}

struct State {
    // Hears for the web view. Never shown.
    own: HWND,
    host: HWND,
    how: How,
    // None until Windows has made it.
    controller: RefCell<Option<ICoreWebView2Controller>>,
    now: RefCell<Now>,
}

#[derive(Default)]
struct Now {
    wide: i32,
    high: i32,
    shown: bool,
    // It was asked for before there was anything to give the keys to.
    wants_keys: bool,
    opened: bool,
    quiet: bool,
    // As it was told last.
    plays: bool,
}

thread_local! {
    static ALL: RefCell<HashMap<isize, Weak<State>>> = RefCell::new(HashMap::new());
}

pub struct View(Rc<State>);

impl View {
    // Comes back at once. What becomes of it is told.
    pub fn open(host: HWND, app: &App, how: How) -> Result<Self> {
        let source = match &app.from {
            From::Folder(folder) => Source::Page(Page::at(folder).context("the app's page isn't there")?),
            From::Program(channel) => Source::Line(Line::at(channel)),
        };
        std::fs::create_dir_all(&app.saves)?;
        let own = hears()?;
        // All of its window until it is told otherwise. Without a size a page gets one of the web view's own making.
        let mut place = RECT::default();
        unsafe { GetClientRect(host, &mut place) }?;
        let state = Rc::new(State { own, host, how, controller: RefCell::default(), now: RefCell::default() });
        {
            let mut now = state.now.borrow_mut();
            (now.wide, now.high, now.quiet) = (place.right, place.bottom, state.how.quiet);
        }
        ALL.with_borrow_mut(|all| all.insert(own.0 as isize, Rc::downgrade(&state)));
        let view = Self(state);
        let (weak, saves) = (Rc::downgrade(&view.0), app.saves.clone());
        // SAFETY: Windows calls back on this thread, and only plain things are handed over.
        unsafe { make(weak, source, saves, &view.0.how) }.context("Windows' web view couldn't be started")?;
        Ok(view)
    }

    // In real pixels, from the top left of its window.
    pub fn fit(&self, wide: i32, high: i32) {
        {
            let mut now = self.0.now.borrow_mut();
            (now.wide, now.high) = (wide, high);
        }
        if let Some(controller) = self.0.controller() {
            // SAFETY: it is open, as below.
            let _ = unsafe { controller.SetBounds(RECT { left: 0, top: 0, right: wide, bottom: high }) };
        }
    }

    pub fn show(&self, on: bool) {
        self.0.now.borrow_mut().shown = on;
        if let Some(controller) = self.0.controller() {
            let _ = unsafe { controller.SetIsVisible(on) };
        }
    }

    pub fn focus(&self) {
        match self.0.controller() {
            Some(controller) => drop(unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) }),
            None => self.0.now.borrow_mut().wants_keys = true,
        }
    }

    pub fn quiet(&self, on: bool) {
        self.0.now.borrow_mut().quiet = on;
        if let Some(view) = self.0.controller().and_then(|controller| unsafe { controller.CoreWebView2() }.ok()) {
            let _ = hush(&self.0, &view);
        }
    }

    // Any thread may post `ENDED` here. A window that is gone by then hears nothing.
    pub fn hears_at(&self) -> isize {
        self.0.own.0 as isize
    }

    #[cfg(test)]
    pub fn title(&self) -> String {
        self.0
            .controller()
            .and_then(|controller| unsafe { controller.CoreWebView2() }.ok())
            .map(|view| title(&view))
            .unwrap_or_default()
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let own = self.0.own;
        ALL.with_borrow_mut(|all| all.remove(&(own.0 as isize)));
        line::hang_up(own);
        file::hang_up(own);
        // Closing it is what makes it write the last saves down.
        if let Some(controller) = self.0.controller.take() {
            let _ = unsafe { controller.Close() };
        }
        // SAFETY: it was made on this thread, and nobody else knows it.
        let _ = unsafe { DestroyWindow(own) };
    }
}

impl State {
    // Never held while Windows is asked for something, because Windows may ask us something meanwhile.
    fn controller(&self) -> Option<ICoreWebView2Controller> {
        self.controller.borrow().clone()
    }

    fn tell(&self, heard: Heard) {
        (self.how.tell)(heard);
    }
}

fn tell(state: &Weak<State>, heard: Heard) {
    if let Some(state) = state.upgrade() {
        state.tell(heard);
    }
}

fn hears() -> Result<HWND> {
    // SAFETY: the window belongs to this thread, and `hear` keeps nothing it is handed.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        // Refused the second time in one run, when it is there already.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(hear), hInstance: module, lpszClassName: CLASS, ..Default::default() });
        let none = Default::default();
        Ok(CreateWindowExW(none, CLASS, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module), None)?)
    }
}

unsafe extern "system" fn hear(own: HWND, message: u32, one: WPARAM, two: LPARAM) -> LRESULT {
    match message {
        line::ANSWERED => line::answered(one.0),
        ENDED => {
            let state = ALL.with_borrow(|all| all.get(&(own.0 as isize)).cloned()).unwrap_or_default();
            tell(&state, Heard::Ended);
        }
        file::PICKED => file::picked(own, one.0),
        _ => return unsafe { DefWindowProcW(own, message, one, two) },
    }
    LRESULT(0)
}

unsafe fn make(state: Weak<State>, source: Source, saves: PathBuf, how: &How) -> Result<()> {
    let options = CoreWebView2EnvironmentOptions::default();
    #[cfg(not(test))]
    let rules = SHUT;
    #[cfg(test)]
    let rules = if is_shut(how) { SHUT } else { OPEN };
    // The list of features can only be given once.
    let unseen = if how.checking { ",CalculateNativeWinOcclusion" } else { "" };
    unsafe {
        options.set_additional_browser_arguments(format!("{rules}{unseen}"));
        CreateCoreWebView2EnvironmentWithOptions(
            None,
            &HSTRING::from(saves.as_path()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
                let Some(here) = state.upgrade() else { return Ok(()) };
                let environment = match (result, environment) {
                    (Ok(()), Some(environment)) => environment,
                    (result, _) => {
                        here.tell(Heard::Broke(format!("Windows' web view couldn't be started: {}", why(result))));
                        return Ok(());
                    }
                };
                let (after, with) = (state.clone(), environment.clone());
                let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
                    let Some(state) = after.upgrade() else {
                        // Closed before it was ever there.
                        return controller.map_or(Ok(()), |controller| controller.Close());
                    };
                    let made = match (result, controller) {
                        (Ok(()), Some(controller)) => prepare(&state, &with, controller, source, &saves),
                        (result, _) => Err(anyhow::anyhow!(why(result))),
                    };
                    if let Err(error) = made {
                        state.tell(Heard::Broke(format!("Windows' web view couldn't be opened: {error:#}")));
                    }
                    Ok(())
                }));
                environment.CreateCoreWebView2Controller(here.host, &done)
            })),
        )?;
    }
    Ok(())
}

fn why(result: windows::core::Result<()>) -> String {
    result.err().map_or_else(|| "it gave no answer".into(), |error| error.message())
}

#[cfg(test)]
fn is_shut(how: &How) -> bool {
    how.check.as_ref().is_none_or(|check| check.shut)
}

#[cfg(not(test))]
fn is_shut(_: &How) -> bool {
    true
}

fn prepare(
    state: &Rc<State>,
    environment: &ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    source: Source,
    saves: &Path,
) -> Result<()> {
    let is_shut = is_shut(&state.how);
    // SAFETY: all of it was just made on this thread, and what is handed over lives as long as the web view.
    unsafe {
        let view = controller.CoreWebView2()?;
        serve(environment, &view, state.own, source, is_shut)?;
        if is_shut {
            shut(&view)?;
            file::answer(&view, state.own, state.host, saves, state.how.may_save_files)?;
        }
        paint(&controller, state.how.back)?;
        hush(state, &view)?;
        watch(state, &controller, &view)?;
        #[cfg(test)]
        if let Some(check) = &state.how.check {
            crate::tests::stay_unseen(environment, &view, state.host, check)?;
        }
        *state.controller.borrow_mut() = Some(controller.clone());
        let (wide, high, shown) = {
            let now = state.now.borrow();
            (now.wide, now.high, now.shown)
        };
        controller.SetBounds(RECT { left: 0, top: 0, right: wide, bottom: high })?;
        controller.SetIsVisible(shown)?;
        view.Navigate(&HSTRING::from(ADDRESS))?;
    }
    Ok(())
}

fn paint(controller: &ICoreWebView2Controller, back: u32) -> windows::core::Result<()> {
    let [_, r, g, b] = back.to_be_bytes();
    // SAFETY: the web view is open, here and below.
    unsafe {
        controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: r, G: g, B: b })
    }
}

// As quiet as it should be now, and says so when that changes whether it can be heard.
fn hush(state: &State, view: &ICoreWebView2) -> windows::core::Result<()> {
    let quiet = state.now.borrow().quiet;
    let mut plays = BOOL(0);
    unsafe {
        let view = view.cast::<ICoreWebView2_8>()?;
        view.SetIsMuted(quiet)?;
        view.IsDocumentPlayingAudio(&mut plays)?;
    }
    let plays = plays.as_bool() && !quiet;
    if std::mem::replace(&mut state.now.borrow_mut().plays, plays) != plays {
        state.tell(Heard::Plays(plays));
    }
    Ok(())
}

unsafe fn watch(state: &Rc<State>, controller: &ICoreWebView2Controller, view: &ICoreWebView2) -> Result<()> {
    // The web view keeps these, and the state keeps the web view: the other way round neither would ever go.
    let weak = || Rc::downgrade(state);
    let mut token = 0;
    unsafe {
        let here = weak();
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                tell(&here, Heard::Entered);
                Ok(())
            })),
            &mut token,
        )?;
        let here = weak();
        view.cast::<ICoreWebView2_8>()?.add_IsDocumentPlayingAudioChanged(
            &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |view, _| match (view, here.upgrade()) {
                (Some(view), Some(state)) => hush(&state, &view),
                _ => Ok(()),
            })),
            &mut token,
        )?;
        let here = weak();
        view.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, how| {
                let (Some(how), Some(state)) = (how, here.upgrade()) else { return Ok(()) };
                let (mut is_there, mut error) = (BOOL(0), COREWEBVIEW2_WEB_ERROR_STATUS::default());
                how.IsSuccess(&mut is_there)?;
                how.WebErrorStatus(&mut error)?;
                // Many go on to another page of their own at once, and then the first one never gets done.
                if state.now.borrow().opened || error == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                    return Ok(());
                }
                if !is_there.as_bool() {
                    state.tell(Heard::Broke("its page didn't open".into()));
                    return Ok(());
                }
                let wants_keys = {
                    let mut now = state.now.borrow_mut();
                    now.opened = true;
                    std::mem::take(&mut now.wants_keys)
                };
                if let Some(controller) = state.controller() {
                    paint(&controller, WHITE)?;
                    if wants_keys {
                        let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                }
                state.tell(Heard::Opened);
                Ok(())
            })),
            &mut token,
        )?;
        let here = weak();
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, how| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(how) = how {
                    how.ProcessFailedKind(&mut kind)?;
                }
                // The web view starts its other helpers again by itself.
                let gone = [
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
                ];
                if gone.contains(&kind) {
                    tell(&here, Heard::Broke("its page stopped".into()));
                }
                Ok(())
            })),
            &mut token,
        )?;
        if state.how.is_yours.is_some() {
            view.Settings()?.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
            let here = weak();
            // Asked before the page sees the key, so a page that hangs can't keep it.
            controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, pressed| {
                    let (Some(pressed), Some(state)) = (pressed, here.upgrade()) else { return Ok(()) };
                    let (mut key, mut kind) = (0, COREWEBVIEW2_KEY_EVENT_KIND::default());
                    pressed.VirtualKey(&mut key)?;
                    pressed.KeyEventKind(&mut kind)?;
                    let is_down =
                        [COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN].contains(&kind);
                    if state.how.is_yours.as_ref().is_some_and(|is_yours| is_yours(key, is_down)) {
                        pressed.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
    }
    Ok(())
}

// Answers every request itself: with a file of the page, with what the app says, or with nothing.
unsafe fn serve(
    environment: &ICoreWebView2Environment,
    view: &ICoreWebView2,
    own: HWND,
    source: Source,
    shut: bool,
) -> Result<()> {
    let environment = environment.clone();
    unsafe {
        view.cast::<ICoreWebView2_22>()?.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )?;
        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, asked| {
                let Some(asked) = asked else { return Ok(()) };
                let address = text(|to| asked.Request()?.Uri(to));
                if !shut && !address.starts_with(ADDRESS) {
                    return Ok(());
                }
                let found = match &source {
                    Source::Page(page) => page.answer(&address),
                    Source::Line(line) => match address.strip_prefix(ADDRESS) {
                        Some(path) => return line::hand_on(&environment, line, own, asked, path),
                        None => None,
                    },
                };
                let (code, why) = if found.is_some() { (200, "OK") } else { (404, "Not here") };
                let (body, kind) = found.unwrap_or_default();
                let heads = vec![("Content-Type".into(), kind.into())];
                respond(&environment, &asked, &Answer { code, why: why.into(), heads, body }, shut)
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

// What an app says itself about what its page may do still counts. Ours comes on top, and the strictest wins.
pub unsafe fn respond(
    environment: &ICoreWebView2Environment,
    asked: &ICoreWebView2WebResourceRequestedEventArgs,
    answer: &Answer,
    shut: bool,
) -> windows::core::Result<()> {
    let mut heads: Vec<_> = answer.heads.iter().map(|(name, value)| format!("{name}: {value}")).collect();
    heads.push("Cache-Control: no-store".into());
    if shut {
        heads.push(format!("Content-Security-Policy: {RULES}"));
        // Of these the last one counts, so the app's own can't open anything again.
        heads.push(format!("Permissions-Policy: {NEVER}"));
    }
    // SAFETY: Windows makes its own copy of the body.
    unsafe {
        let body = SHCreateMemStream(Some(&answer.body));
        let (why, heads) = (HSTRING::from(&answer.why), HSTRING::from(heads.join("\r\n")));
        asked.SetResponse(&environment.CreateWebResourceResponse(body.as_ref(), answer.code, &why, &heads)?)
    }
}

unsafe fn shut(view: &ICoreWebView2) -> Result<()> {
    unsafe {
        let settings = view.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        let settings = settings.cast::<ICoreWebView2Settings4>()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;

        // Going somewhere else, in the window itself or in a part of the page.
        let stay = |asked: Option<ICoreWebView2NavigationStartingEventArgs>| {
            let Some(asked) = asked else { return Ok(()) };
            let address = text(|to| asked.Uri(to));
            let own = [ADDRESS, "about:", "data:", "blob:"].iter().any(|own| address.starts_with(own));
            asked.SetCancel(!own)
        };
        view.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, asked| stay(asked))), &mut 0)?;
        view.add_FrameNavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, asked| stay(asked))), &mut 0)?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, asked| asked.map_or(Ok(()), |asked| asked.SetHandled(true)))),
            &mut 0,
        )?;
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, asked| {
                asked.map_or(Ok(()), |asked| asked.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
            })),
            &mut 0,
        )?;
        // Such as `mailto:`, which would start another program.
        view.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(
            &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, asked| {
                asked.map_or(Ok(()), |asked| asked.SetCancel(true))
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

pub fn text(get: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut text = PWSTR::null();
    if get(&mut text).is_ok() { take_pwstr(text) } else { String::new() }
}

#[cfg(test)]
fn title(view: &ICoreWebView2) -> String {
    // SAFETY: the web view is open, and the text it hands out is freed by `text`.
    text(|to| unsafe { view.DocumentTitle(to) })
}

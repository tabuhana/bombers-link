// A plain window that shows a finished app until Happy Mask does. The page gets its own files, or the program of its own
// that it belongs to, and its own saves, and nothing else: no internet, no other program on this PC, no camera, no other
// windows. It can save a file to the PC only where the person says in Windows' own dialog.

mod file;
mod line;
mod page;

use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;
use std::sync::mpsc;

use anyhow::{Context, Result};
pub use line::{Asked, Line};
use page::{ADDRESS, Page};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, WHITE_BRUSH};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

const CLASS: PCWSTR = w!("BombersLinkApp");

// The page is told this too, so that what the web view itself would let through is stopped before it gets that far.
const RULES: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'self' data: blob:; \
    form-action 'self'; frame-src 'self' data: blob:; webrtc 'block'";

// A page can't bring up Windows' file dialogs itself: what it may save goes through `file`.
// No address is ever looked up, and all that would still go out is sent to a door on this PC with nobody behind it.
const SHUT: &str = "--host-resolver-rules=\"MAP * ~NOTFOUND\" --proxy-server=http://127.0.0.1:9 --proxy-bypass-list=<-loopback> \
    --webrtc-ip-handling-policy=disable_non_proxied_udp --disable-background-networking --no-pings \
    --disable-blink-features=FileSystemAccess,FileSystemAccessLocal \
    --disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI";

pub struct App<'a> {
    pub title: &'a str,
    pub from: From<'a>,
    pub saves: &'a Path,
    // One at a time, and only where the person says in Windows' own dialog.
    pub may_save_files: bool,
}

pub enum From<'a> {
    // The folder of a finished page.
    Folder(&'a Path),
    // The channel of an app that is running in its box.
    Program(&'a Path),
}

enum Source {
    Page(Page),
    Line(Line),
}

// What the web view gets to hear, wherever it came from.
#[derive(Debug, Default)]
pub struct Answer {
    pub code: i32,
    pub why: String,
    pub heads: Vec<(String, String)>,
    pub body: Vec<u8>,
}

// Comes back when the window is closed.
pub fn show(app: &App) -> Result<()> {
    run(app, &Way::Shown).map(drop)
}

enum Way {
    Shown,
    // For the checks: nothing on the screen, and over as soon as the page calls itself `done`.
    #[cfg(test)]
    Unseen {
        shut: bool,
    },
}

impl Way {
    fn is_seen(&self) -> bool {
        matches!(self, Way::Shown)
    }

    fn is_shut(&self) -> bool {
        match self {
            Way::Shown => true,
            #[cfg(test)]
            Way::Unseen { shut } => *shut,
        }
    }
}

thread_local! {
    static VIEW: Cell<Option<ICoreWebView2Controller>> = const { Cell::new(None) };
}

fn run(app: &App, way: &Way) -> Result<String> {
    let source = match app.from {
        From::Folder(folder) => Source::Page(Page::at(folder).context("the app's page isn't there")?),
        From::Program(channel) => Source::Line(Line::at(channel)),
    };
    std::fs::create_dir_all(app.saves)?;
    // SAFETY: all of it runs on this one thread, and everything handed to Windows lives until the window is gone.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let window = window(app.title)?;
        let environment = environment(app.saves, way.is_shut()).context("Windows' web view couldn't be started")?;
        let controller = controller(&environment, window).context("Windows' web view couldn't be opened")?;
        let view = controller.CoreWebView2()?;
        serve(&environment, &view, window, source, way.is_shut())?;
        if way.is_shut() {
            shut(&view)?;
            file::answer(&view, window, app.saves, app.may_save_files)?;
        }
        let mut place = RECT::default();
        GetClientRect(window, &mut place)?;
        controller.SetBounds(place)?;
        VIEW.set(Some(controller.clone()));
        let mut token = 0;
        #[cfg(test)]
        if !way.is_seen() {
            // So that a page that never gets done can't keep a check waiting.
            SetTimer(Some(window), 1, 20_000, None);
            tests::stay_unseen(&environment, &view, window, way.is_shut())?;
            view.add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(|view, _| {
                    if view.is_some_and(|view| title(&view).starts_with("done")) {
                        PostQuitMessage(0);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        view.add_ProcessFailed(&ProcessFailedEventHandler::create(Box::new(|_, _| Ok(()))), &mut token)?;
        view.Navigate(&HSTRING::from(ADDRESS))?;
        if way.is_seen() {
            let _ = ShowWindow(window, SW_SHOWNORMAL);
            controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let said = title(&view);
        line::hang_up();
        // Closing it is what makes it write the last saves down.
        VIEW.take();
        #[cfg(test)]
        tests::close_other()?;
        controller.Close()?;
        if IsWindow(Some(window)).as_bool() {
            DestroyWindow(window)?;
        }
        Ok(said)
    }
}

unsafe fn window(title: &str) -> Result<HWND> {
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(hear),
            hInstance: module,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ..Default::default()
        };
        // Refused the second time in one run, when it is there already.
        RegisterClassW(&class);
        let (title, any) = (HSTRING::from(title), CW_USEDEFAULT);
        Ok(CreateWindowExW(
            Default::default(),
            CLASS,
            &title,
            WS_OVERLAPPEDWINDOW,
            any,
            any,
            1280,
            800,
            None,
            None,
            Some(module),
            None,
        )?)
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, one: WPARAM, two: LPARAM) -> LRESULT {
    let with = |act: &dyn Fn(&ICoreWebView2Controller)| {
        if let Some(view) = VIEW.take() {
            act(&view);
            VIEW.set(Some(view));
        }
    };
    unsafe {
        match message {
            WM_SIZE => with(&|view| {
                let mut place = RECT::default();
                if GetClientRect(window, &mut place).is_ok() {
                    let _ = view.SetBounds(place);
                }
            }),
            WM_SETFOCUS => with(&|view| {
                let _ = view.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }),
            file::ASK => file::ask(window),
            line::ANSWERED => line::answered(one.0),
            WM_CLOSE | WM_TIMER => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, one, two),
        }
    }
    LRESULT(0)
}

unsafe fn environment(saves: &Path, shut: bool) -> Result<ICoreWebView2Environment> {
    let options = CoreWebView2EnvironmentOptions::default();
    let (tell, hear) = mpsc::channel();
    unsafe {
        // Without them the checks can see that every try would have got out.
        let how = if shut { SHUT } else { "--disable-features=LocalNetworkAccessChecks,msSmartScreenProtection" };
        options.set_additional_browser_arguments(how.into());
        CreateCoreWebView2EnvironmentWithOptions(
            None,
            &HSTRING::from(saves),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, made| {
                let _ = tell.send(result.map(|()| made));
                Ok(())
            })),
        )?;
    }
    wait_with_pump(hear)??.context("it gave no answer")
}

unsafe fn controller(environment: &ICoreWebView2Environment, window: HWND) -> Result<ICoreWebView2Controller> {
    let (tell, hear) = mpsc::channel();
    unsafe {
        environment.CreateCoreWebView2Controller(
            window,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, made| {
                let _ = tell.send(result.map(|()| made));
                Ok(())
            })),
        )?;
    }
    wait_with_pump(hear)??.context("it gave no answer")
}

// Answers every request itself: with a file of the page, with what the app says, or with nothing.
unsafe fn serve(
    environment: &ICoreWebView2Environment,
    view: &ICoreWebView2,
    window: HWND,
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
                        Some(path) => return line::hand_on(&environment, line, window, asked, path),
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
unsafe fn respond(
    environment: &ICoreWebView2Environment,
    asked: &ICoreWebView2WebResourceRequestedEventArgs,
    answer: &Answer,
    shut: bool,
) -> windows::core::Result<()> {
    let mut heads: Vec<_> = answer.heads.iter().map(|(name, value)| format!("{name}: {value}")).collect();
    heads.push("Cache-Control: no-store".into());
    if shut {
        heads.push(format!("Content-Security-Policy: {RULES}"));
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

fn text(get: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut text = PWSTR::null();
    if get(&mut text).is_ok() { take_pwstr(text) } else { String::new() }
}

fn title(view: &ICoreWebView2) -> String {
    // SAFETY: the web view is open, and the text it hands out is freed by `text`.
    text(|to| unsafe { view.DocumentTitle(to) })
}

const _: () = assert!(size_of::<*mut c_void>() == size_of::<HWND>() && size_of::<BOOL>() == 4);

#[cfg(test)]
mod tests;

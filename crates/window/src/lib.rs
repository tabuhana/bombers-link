// Shows a finished app: in a plain window of its own, or in a pane of another program such as Happy Mask. The page gets its
// own files, or the program of its own that it belongs to, and its own saves, and nothing else: no internet, no other
// program on this PC, no camera, no other windows. It can save a file to the PC only where the person says in Windows' own
// dialog.
//
// Happy Mask builds against what is public here, straight from this folder. Its lead has to know before that changes.

mod file;
mod hold;
mod line;
mod own;
mod page;
mod pane;
mod view;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, WHITE_BRUSH};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

pub use hold::Holding;
pub use line::{Asked, Line};
pub use own::{has_window, own_to_front};
pub use pane::{How, News, Pane};
use view::{Heard, View};

const CLASS: PCWSTR = w!("BombersLinkApp");

// Everything a window needs to know to show an app that is ready for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub saves: PathBuf,
    pub from: From,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum From {
    // The folder of a finished page.
    Folder(PathBuf),
    // The channel of an app that is running in its box.
    Program(PathBuf),
}

// What the web view gets to hear, wherever it came from.
#[derive(Debug, Default)]
pub struct Answer {
    pub code: i32,
    pub why: String,
    pub heads: Vec<(String, String)>,
    pub body: Vec<u8>,
}

// Comes back when the window is closed. `opened` is called once its page is there.
pub fn show(app: &App, opened: impl Fn() + 'static) -> Result<()> {
    run(app, Way { opened: Box::new(opened), ..Default::default() }).map(drop)
}

// The window of this app, if it has one, comes to the front.
pub fn to_front(id: &str) -> bool {
    let (mark, mut last) = (mark(id), None);
    // SAFETY: Windows is only asked about its windows, and any of them may be gone by then.
    unsafe {
        while let Ok(window) = FindWindowExW(None, last, CLASS, None) {
            if !GetPropW(window, &mark).is_invalid() {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
                return true;
            }
            last = Some(window);
        }
    }
    false
}

// Its title isn't enough: two apps can be called the same, and an app may change it.
fn mark(id: &str) -> HSTRING {
    HSTRING::from(format!("BombersLink.{id}").chars().take(250).collect::<String>())
}

struct Way {
    seen: bool,
    may_save_files: bool,
    opened: Box<dyn Fn()>,
    #[cfg(test)]
    check: Option<tests::Check>,
}

impl Default for Way {
    fn default() -> Self {
        Self {
            seen: true,
            may_save_files: true,
            opened: Box::new(|| ()),
            #[cfg(test)]
            check: None,
        }
    }
}

thread_local! {
    static VIEW: RefCell<Option<Rc<View>>> = const { RefCell::new(None) };
}

// What the page called itself last, for the checks.
fn run(app: &App, way: Way) -> Result<String> {
    // SAFETY: all of it runs on this one thread, and everything handed to Windows lives until the window is gone.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let window = window(app)?;
        let trouble = Rc::new(RefCell::new(None));
        let (broke, opened) = (trouble.clone(), way.opened);
        let how = view::How {
            checking: !way.seen,
            quiet: !way.seen,
            back: view::WHITE,
            may_save_files: way.may_save_files,
            tell: Box::new(move |heard| match heard {
                Heard::Opened => opened(),
                Heard::Broke(why) => {
                    broke.borrow_mut().get_or_insert(why);
                    PostQuitMessage(0);
                }
                Heard::Entered | Heard::Plays(_) | Heard::Ended => {}
            }),
            is_yours: None,
            #[cfg(test)]
            check: way.check,
        };
        let view = Rc::new(View::open(window, app, how)?);
        VIEW.set(Some(view.clone()));
        fit(window);
        view.show(true);
        if way.seen {
            let _ = ShowWindow(window, SW_SHOWNORMAL);
            view.focus();
        } else {
            // So that a page that never gets done can't keep a check waiting.
            SetTimer(Some(window), 1, 20_000, None);
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        VIEW.take();
        #[cfg(test)]
        let said = view.title();
        #[cfg(not(test))]
        let said = String::new();
        #[cfg(test)]
        tests::close_other()?;
        drop(view);
        if IsWindow(Some(window)).as_bool() {
            let _ = RemovePropW(window, &mark(&app.id));
            DestroyWindow(window)?;
        }
        if let Some(why) = trouble.take() {
            bail!(why);
        }
        Ok(said)
    }
}

unsafe fn window(app: &App) -> Result<HWND> {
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
        let (title, any) = (HSTRING::from(&app.name), CW_USEDEFAULT);
        let window = CreateWindowExW(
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
        )?;
        SetPropW(window, &mark(&app.id), Some(HANDLE(window.0)))?;
        Ok(window)
    }
}

fn fit(window: HWND) {
    let mut place = RECT::default();
    // SAFETY: the window is ours.
    if unsafe { GetClientRect(window, &mut place) }.is_ok()
        && let Some(view) = VIEW.with_borrow(Clone::clone)
    {
        view.fit(place.right, place.bottom);
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, one: WPARAM, two: LPARAM) -> LRESULT {
    match message {
        WM_SIZE => fit(window),
        WM_SETFOCUS => {
            if let Some(view) = VIEW.with_borrow(Clone::clone) {
                view.focus();
            }
        }
        // SAFETY: it only ends the loop in `run`.
        WM_CLOSE | WM_TIMER => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(window, message, one, two) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests;

// Lets the person save one file out of an app, such as a picture they made. The app hands over what is in it and a name
// to start from. Where it goes is only ever what the person picked in Windows' own dialog.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface};

use crate::page::ADDRESS;
use crate::view::text;

pub const PICKED: u32 = WM_APP + 1;
// So that an app that asks again and again can't keep the person from closing it.
const REST: Duration = Duration::from_secs(2);

#[cfg(test)]
type Picks = fn(&str) -> Option<PathBuf>;
#[cfg(test)]
pub static PICKS: Mutex<Option<Picks>> = Mutex::new(None);

struct Asking {
    number: usize,
    asked: ICoreWebView2DownloadStartingEventArgs,
    later: ICoreWebView2Deferral,
}

thread_local! {
    // By the window that hears for the web view. Each may ask for one at a time.
    static WAITING: RefCell<HashMap<isize, Asking>> = RefCell::new(HashMap::new());
    static REFUSED: RefCell<HashMap<isize, Instant>> = RefCell::new(HashMap::new());
}
static PLACES: Mutex<BTreeMap<usize, Option<PathBuf>>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);

fn places() -> std::sync::MutexGuard<'static, BTreeMap<usize, Option<PathBuf>>> {
    PLACES.lock().unwrap_or_else(|left| left.into_inner())
}

fn refuse(own: isize) {
    REFUSED.with_borrow_mut(|all| all.insert(own, Instant::now()));
}

pub unsafe fn answer(view: &ICoreWebView2, own: HWND, host: HWND, saves: &Path, may_save: bool) -> Result<()> {
    let (own, host) = (own.0 as isize, host.0 as isize);
    unsafe {
        // What isn't placed yet stays with the app, and never lands among the person's own downloads.
        let parts = saves.join("files");
        std::fs::create_dir_all(&parts)?;
        view.cast::<ICoreWebView2_13>()?.Profile()?.SetDefaultDownloadFolderPath(&HSTRING::from(parts.as_path()))?;
        view.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, asked| {
                let Some(asked) = asked else { return Ok(()) };
                asked.SetHandled(true)?;
                asked.SetCancel(true)?;
                let is_asking = WAITING.with_borrow(|all| all.contains_key(&own));
                let rests = REFUSED.with_borrow(|all| all.get(&own).is_some_and(|at| at.elapsed() < REST));
                if !may_save || is_asking || rests {
                    return Ok(());
                }
                let from = text(|to| asked.DownloadOperation()?.Uri(to));
                if ![ADDRESS, "data:", "blob:"].iter().any(|own| from.starts_with(own)) {
                    return Ok(());
                }
                let name = name(&text(|to| asked.ResultFilePath(to)));
                if is_program(Path::new(&name)) {
                    refuse(own);
                    return Ok(());
                }
                let (number, later) = (NEXT.fetch_add(1, Ordering::Relaxed), asked.GetDeferral()?);
                WAITING.with_borrow_mut(|all| all.insert(own, Asking { number, asked, later }));
                // The person may take their time, and the window with the app in it goes on meanwhile.
                thread::spawn(move || {
                    let place = pick(host, &name);
                    places().insert(number, place);
                    // The app may be closed by now, and then nobody is waiting.
                    if PostMessageW(Some(HWND(own as *mut _)), PICKED, WPARAM(number), LPARAM(0)).is_err() {
                        places().remove(&number);
                    }
                });
                Ok(())
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

pub fn picked(own: HWND, number: usize) {
    let (own, place) = (own.0 as isize, places().remove(&number).flatten());
    let asking = WAITING.with_borrow_mut(|all| if all.get(&own)?.number == number { all.remove(&own) } else { None });
    let Some(Asking { asked, later, .. }) = asking else { return };
    // SAFETY: both came from the web view on this thread, and it waits for them.
    unsafe {
        match place.filter(|place| !is_program(place)) {
            Some(place) if asked.SetResultFilePath(&HSTRING::from(place.as_path())).is_ok() => {
                let _ = asked.SetCancel(false);
            }
            _ => refuse(own),
        }
        let _ = later.Complete();
    }
}

pub fn hang_up(own: HWND) {
    let own = own.0 as isize;
    REFUSED.with_borrow_mut(|all| all.remove(&own));
    if let Some(asking) = WAITING.with_borrow_mut(|all| all.remove(&own)) {
        // SAFETY: as in `picked`. It was cancelled when it was asked for.
        let _ = unsafe { asking.later.Complete() };
    }
}

// Only a name, whatever the page made of it, and without letters that make it look like another one.
fn name(asked: &str) -> String {
    let last = asked.rsplit(['/', '\\']).next().unwrap_or_default();
    let hides = |c: char| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let plain: String = last
        .chars()
        .filter(|c| !hides(*c))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let plain: String = plain.trim().trim_end_matches(['.', ' ']).chars().take(150).collect();
    if plain.is_empty() { "file".into() } else { plain }
}

// Whether Windows says that opening such a file could run something.
fn is_program(file: &Path) -> bool {
    let Some(kind) = file.extension() else { return false };
    let mut dotted = std::ffi::OsString::from(".");
    dotted.push(kind);
    // SAFETY: it only reads the text it is given.
    unsafe { AssocIsDangerous(&HSTRING::from(dotted.as_os_str())).as_bool() }
}

// On a thread of its own. The dialog belongs to the window that the app is in, which can't be used until it is gone.
fn pick(host: isize, name: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(picks) = *PICKS.lock().unwrap() {
        return picks(name);
    }
    // SAFETY: the dialog is made, shown and gone on this thread.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let place = ask(host, name);
        CoUninitialize();
        place
    }
}

unsafe fn ask(host: isize, name: &str) -> Option<PathBuf> {
    unsafe {
        let window = GetAncestor(HWND(host as *mut _), GA_ROOT);
        let dialog = dialog(name).ok()?;
        // Also when the person says no.
        dialog.Show(Some(window)).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let place = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0.cast()));
        place
    }
}

unsafe fn dialog(name: &str) -> Result<IFileSaveDialog> {
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let more = FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT;
        dialog.SetOptions(dialog.GetOptions()? | more)?;
        dialog.SetFileName(&HSTRING::from(name))?;
        if let Some(kind) = Path::new(name).extension() {
            dialog.SetDefaultExtension(&HSTRING::from(kind))?;
        }
        Ok(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_only_a_name() {
        assert_eq!(name(r"C:\Users\Public\art.png"), "art.png");
        assert_eq!(name("../../start/art.png"), "art.png");
        assert_eq!(name("art\u{202e}gnp.txt"), "artgnp.txt");
        assert_eq!(name("a:b?.png. ."), "a_b_.png");
        assert_eq!(name(r"C:\x\"), "file");
    }

    #[test]
    fn what_could_run_is_not_saved() {
        for no in [
            "a.exe",
            "a.txt    .EXE",
            "a.bat",
            "a.cmd",
            "a.js",
            "a.vbs",
            "a.lnk",
            "a.msi",
            "a.ps1",
            "a.scr",
            "a.hta",
            "a.reg",
            "a.url",
        ] {
            assert!(is_program(Path::new(no)), "{no}");
        }
        for yes in ["a.png", "a.css", "a.json", "a.txt", "a.zip", "a.svg", "a.mp4", "a.pdf", "a"] {
            assert!(!is_program(Path::new(yes)), "{yes}");
        }
    }

    // Made and looked at, and never shown.
    #[test]
    fn the_dialog_asks_before_it_writes_over_something() {
        // SAFETY: it all stays on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            let dialog = dialog("art.png").unwrap();
            let has = dialog.GetOptions().unwrap();
            assert!(has.contains(FOS_OVERWRITEPROMPT) && has.contains(FOS_FORCEFILESYSTEM));
            assert_eq!(dialog.GetFileName().unwrap().to_string().unwrap(), "art.png");
        }
    }
}

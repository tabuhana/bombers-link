// Lets the person save one file out of an app, such as a picture they made. The app hands over what is in it and a name
// to start from. Where it goes is only ever what the person picked in Windows' own dialog.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface};

use crate::page::ADDRESS;
use crate::text;

pub const ASK: u32 = WM_APP + 1;
// So that an app that asks again and again can't keep the person from closing it.
const REST: Duration = Duration::from_secs(2);

#[cfg(test)]
pub type Picks = fn(&str) -> Option<PathBuf>;

thread_local! {
    static WAITING: RefCell<Option<(ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral)>> = const { RefCell::new(None) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static REFUSED: Cell<Option<Instant>> = const { Cell::new(None) };
    #[cfg(test)]
    pub static PICKS: Cell<Option<Picks>> = const { Cell::new(None) };
}

pub unsafe fn answer(view: &ICoreWebView2, window: HWND, saves: &Path, may_save: bool) -> Result<()> {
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
                if !may_save || ASKING.get() || REFUSED.get().is_some_and(|at| at.elapsed() < REST) {
                    return Ok(());
                }
                let from = text(|to| asked.DownloadOperation()?.Uri(to));
                if ![ADDRESS, "data:", "blob:"].iter().any(|own| from.starts_with(own)) {
                    return Ok(());
                }
                // A dialog can't be shown in the middle of what the web view is doing.
                let later = asked.GetDeferral()?;
                ASKING.set(true);
                WAITING.set(Some((asked, later)));
                PostMessageW(Some(window), ASK, WPARAM(0), LPARAM(0))
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

pub fn ask(window: HWND) {
    let Some((asked, later)) = WAITING.take() else { return };
    // SAFETY: both came from the web view on this thread, and it waits for them.
    unsafe {
        let name = name(&text(|to| asked.ResultFilePath(to)));
        let place = if is_program(Path::new(&name)) { None } else { pick(window, &name) };
        match place.filter(|place| !is_program(place)) {
            Some(place) if asked.SetResultFilePath(&HSTRING::from(place.as_path())).is_ok() => {
                let _ = asked.SetCancel(false);
            }
            _ => REFUSED.set(Some(Instant::now())),
        }
        let _ = later.Complete();
    }
    ASKING.set(false);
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

unsafe fn pick(window: HWND, name: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(picks) = PICKS.get() {
        return picks(name);
    }
    unsafe {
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
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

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

// The window of a program that opens one itself. It is found by the program's file, because its title can be anything.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};
use windows::core::{BOOL, PWSTR};

// `folder` is where the app's files are: some programs start another one of theirs that has the window.
pub fn has_window(folder: &Path) -> bool {
    find(folder).is_some()
}

// It comes to the front, if it is there.
pub fn own_to_front(folder: &Path) -> bool {
    let Some(window) = find(folder) else { return false };
    // SAFETY: Windows is only asked, and the window may be gone by then.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
    true
}

fn find(folder: &Path) -> Option<HWND> {
    let folder = folder.canonicalize().ok()?;
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list is there until every window has been told, all on this thread.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut all) as isize)) };
    all.into_iter().find(|window| {
        program_of(*window).and_then(|file| file.canonicalize().ok()).is_some_and(|file| file.starts_with(&folder))
    })
}

unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
    // SAFETY: `all` is the list from `find`. A window that belongs to another is only a part of that one.
    unsafe {
        if IsWindowVisible(window).as_bool() && GetWindow(window, GW_OWNER).is_err() {
            (*(all.0 as *mut Vec<HWND>)).push(window);
        }
    }
    true.into()
}

fn program_of(window: HWND) -> Option<std::path::PathBuf> {
    let (mut id, mut letters) = (0, [0u16; 4 * MAX_PATH as usize]);
    let mut long = letters.len() as u32;
    // SAFETY: there is room for as many letters as is said, and what is opened is closed.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut id));
        let program = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let said = QueryFullProcessImageNameW(program, PROCESS_NAME_WIN32, PWSTR(letters.as_mut_ptr()), &mut long);
        let _ = CloseHandle(program);
        said.ok()?;
    }
    Some(String::from_utf16_lossy(&letters[..long as usize]).into())
}

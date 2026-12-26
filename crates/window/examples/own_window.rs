// Stands in for a finished program in the tests of `bottle open`. Its window is one dot, far outside every screen.
// `how.txt` beside it says what goes wrong this time.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs};

use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

fn main() {
    let own = PathBuf::from(env::var_os("APPDATA").expect("a folder of its own"));
    let program = env::current_exe().expect("where it is");
    let how = fs::read_to_string(program.with_file_name("how.txt")).unwrap_or_default();
    match how.as_str() {
        // What happens on a processor that is too old.
        // SAFETY: it is meant to end right here.
        "old processor" => unsafe { std::arch::asm!("ud2") },
        "no window" => {
            println!("there is no graphics card");
            std::process::exit(3);
        }
        "starts another" if env::args().len() == 1 => {
            // It goes on when this one has ended.
            let _other = Command::new(program).arg("other").spawn().expect("the other one");
            std::process::exit(0);
        }
        _ => {}
    }
    // SAFETY: a plain window of a kind Windows has already, made and used on this thread.
    unsafe {
        let _window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("own window"),
            WS_POPUP | WS_VISIBLE,
            -30000,
            -30000,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .expect("a window");
        let saved = own.join("saved.txt");
        let before = fs::read_to_string(&saved).unwrap_or_default();
        fs::write(&saved, before + "once ").expect("its own folder");
        let began = Instant::now();
        while !own.join("quit").exists() && began.elapsed() < Duration::from_secs(60) {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

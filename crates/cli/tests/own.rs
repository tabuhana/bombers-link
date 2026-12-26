// A finished program with a window of its own, opened the way Bombers does it.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use link::apps::{App, Ready};
use link::build::files;
use link::get::Version;
use link::home::Home;

const BOTTLE: &str = env!("CARGO_BIN_EXE_bottle");
static MADE: AtomicU32 = AtomicU32::new(0);

// Each test has a name of its own, as the box is called after the app.
fn added(place: &Path, how: &str) -> (Home, App) {
    let (home, made) = (Home::at(&place.join("home")), place.join("made"));
    fs::create_dir(&made).unwrap();
    fs::copy(Path::new(BOTTLE).with_file_name("examples").join("own_window.exe"), made.join("Fort.exe")).unwrap();
    fs::write(made.join("how.txt"), how).unwrap();
    let version = Version {
        repo: 7,
        owner: format!("Me{}", MADE.fetch_add(1, Ordering::Relaxed)),
        name: "Fort".into(),
        about: None,
        archived: false,
        commit: "1".into(),
        day: "2026-01-01".into(),
        folder: String::new(),
    };
    let ready = Ready { program: "Fort.exe".into(), release: "v1".into(), fingerprint: String::new() };
    let app = App { ready: Some(ready), ..App::of(&version, &[], &[]) };
    home.keep_program(&app, &made, &files(&made).unwrap()).unwrap();
    (home, app)
}

fn open(place: &Path) -> Child {
    let mut command = Command::new(BOTTLE);
    command.env("LINK_HOME", place.join("home")).env("BOMBERS_HOME", place.join("bombers")).args(["open", "fort", "--json"]);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
}

fn opens_and_saves(how: &str) {
    let folder = tempfile::tempdir().unwrap();
    let (home, app) = added(folder.path(), how);
    let own = home.saves(&app).join("own");
    for saved in ["once ", "once once "] {
        let mut opened = open(folder.path());
        let mut says = BufReader::new(opened.stdout.take().unwrap()).lines().map(Result::unwrap);
        assert_eq!(says.next().as_deref(), Some(r#"{"now":"starting"}"#));
        assert_eq!(says.next().as_deref(), Some(r#"{"now":"open"}"#), "{:?}", opened.wait_with_output());
        assert!(home.while_closed(&app).is_err(), "it could be changed while it is open");
        assert!(own.join("graphics").is_dir());
        fs::write(own.join("quit"), "").unwrap();
        let done = opened.wait_with_output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        assert_eq!(fs::read_to_string(own.join("saved.txt")).unwrap(), saved);
        fs::remove_file(own.join("quit")).unwrap();
    }
    assert!(home.has_saved(&app) && home.while_closed(&app).is_ok());
}

#[test]
fn it_opens_and_saves() {
    opens_and_saves("");
}

#[test]
fn one_that_starts_another() {
    opens_and_saves("starts another");
}

#[test]
fn it_ends_when_link_is_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let (home, app) = added(folder.path(), "");
    let mut opened = open(folder.path());
    let mut says = BufReader::new(opened.stdout.take().unwrap()).lines().map(Result::unwrap);
    assert!(says.any(|line| line.contains("open")));
    opened.kill().unwrap();
    opened.wait().unwrap();
    // Its file can be written again once it has really ended.
    let program = home.page(&app).join("Fort.exe");
    let is_free = || fs::File::options().write(true).open(&program).is_ok();
    let began = Instant::now();
    while !is_free() {
        assert!(began.elapsed() < Duration::from_secs(5), "it goes on without Link");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn what_went_wrong_is_said() {
    for (how, why) in [("old processor", "processor can't do"), ("no window", "never opened a window")] {
        let folder = tempfile::tempdir().unwrap();
        added(folder.path(), how);
        let done = open(folder.path()).wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&done.stderr).into_owned();
        assert!(!done.status.success() && said.starts_with("Fort stopped by itself.") && said.contains(why), "{said}");
    }
}

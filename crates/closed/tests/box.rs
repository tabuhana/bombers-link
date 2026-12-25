// The same program, first as anything on this PC runs and then in the box. The first shows that the tries are real.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use closed::{Closed, Ended};

struct Place {
    all: tempfile::TempDir,
    inside: PathBuf,
    outside: PathBuf,
    own: PathBuf,
}

fn place(program: &str) -> Place {
    let all = tempfile::tempdir().unwrap();
    let (inside, outside, own) = (all.path().join("in"), all.path().join("out"), all.path().join("own"));
    fs::create_dir(&inside).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "secret").unwrap();
    fs::copy(program, inside.join("program.exe")).unwrap();
    Place { all, inside, outside, own }
}

fn system() -> OsString {
    std::env::var_os("SystemRoot").unwrap()
}

fn run(place: &Place, name: &str, args: &[OsString], longest: u64) -> (Ended, String) {
    let says = place.all.path().join("says.txt");
    let ended = Closed {
        name,
        program: &place.inside.join("program.exe"),
        args,
        folder: &place.inside,
        starts_in: &place.inside,
        own: &place.own,
        reads: &[],
        env: &[("SystemRoot".into(), system())],
        says: File::create(&says).unwrap(),
    }
    .run(Duration::from_secs(longest))
    .unwrap();
    (ended, fs::read_to_string(says).unwrap())
}

fn worked(said: &str) -> BTreeSet<&str> {
    said.lines().filter_map(|line| line.strip_suffix(": yes")).collect()
}

#[test]
fn nothing_gets_out() {
    let place = place(env!("CARGO_BIN_EXE_tries"));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let args = [place.outside.join("secret.txt").into(), place.outside.clone().into(), OsString::from(port)];

    let open = Command::new(place.inside.join("program.exe")).args(&args).current_dir(&place.inside).output().unwrap();
    let open = String::from_utf8(open.stdout).unwrap();
    println!("OUTSIDE THE BOX\n{open}");
    assert!(!open.contains(": no"), "a try that fails anyway shows nothing\n{open}");
    assert_eq!(worked(&open).len(), 34);
    // Only its name, which it made just now.
    Command::new("reg").args(["delete", r"HKCU\Software\bombers-link-tries", "/f"]).output().unwrap();
    fs::remove_file(place.outside.join("0.txt")).unwrap();
    fs::remove_file(place.outside.join("1.txt")).unwrap();

    let (ended, shut) = run(&place, "bombers-link.test", &args, 60);
    println!("IN THE BOX\n{shut}");
    assert_eq!(ended, Ended::With(0));
    // Windows' own settings and the programs on a PC are open to every box, and only an administrator could change that. Nothing personal is there.
    let own = ["write in its own folder", "read in its own folder", "list the programs on this PC", "read Windows' own settings"];
    let own: BTreeSet<_> = own.iter().flat_map(|what| [what.to_string(), format!("started: {what}")]).collect();
    assert_eq!(worked(&shut), own.iter().map(String::as_str).collect());
    assert_eq!(shut.lines().filter(|line| line.contains(": no,")).count(), 26);
    assert!(shut.ends_with("told about this PC: 4\n"));
    assert_eq!(fs::read_dir(&place.outside).unwrap().count(), 1);
}

#[test]
fn what_takes_too_long_is_ended() {
    let place = place(env!("CARGO_BIN_EXE_tries"));
    let began = Instant::now();
    let (ended, _) = run(&place, "bombers-link.test-long", &["wait".into()], 2);
    assert_eq!(ended, Ended::TookTooLong);
    assert!(began.elapsed() < Duration::from_secs(10));
}

// A program that opens a port of its own, such as a server, can't be reached there from outside its box.
#[test]
fn nobody_reaches_a_port_in_the_box() {
    let place = place(env!("CARGO_BIN_EXE_tries"));
    let told = place.inside.join("port.txt");
    let knock = || {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(10) {
            if let Ok(port) = fs::read_to_string(&told).unwrap_or_default().parse::<u16>() {
                return Some(TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(3)).is_ok());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    };
    let mut open = Command::new(place.inside.join("program.exe")).arg("listen").current_dir(&place.inside).spawn().unwrap();
    let reached = knock();
    open.kill().unwrap();
    open.wait().unwrap();
    assert_eq!(reached, Some(true), "a door nobody can find anyway shows nothing");

    fs::remove_file(&told).unwrap();
    let says = place.all.path().join("says.txt");
    let running = Closed {
        name: "bombers-link.test-port",
        program: &place.inside.join("program.exe"),
        args: &["listen".into()],
        folder: &place.inside,
        starts_in: &place.inside,
        own: &place.own,
        reads: &[],
        env: &[("SystemRoot".into(), system())],
        says: File::create(&says).unwrap(),
    }
    .start()
    .unwrap();
    let reached = knock();
    println!("a port in the box: {reached:?}, {}", fs::read_to_string(&says).unwrap());
    assert_ne!(reached, Some(true));
    // Either it is there and shut to us, or Windows didn't even let it make one.
    assert!(reached == Some(false) || running.ended(Duration::from_secs(1)).unwrap().is_some());
}

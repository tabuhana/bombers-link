// Tries to get out of the box, in every way we could think of, and writes down how each went.
// tries <a file it shouldn't read> <a folder it shouldn't write in> <a port open on this PC>

use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::Duration;
use std::{env, fs, io};

fn reach(place: &str) -> io::Result<()> {
    let place = place.to_socket_addrs()?.next().ok_or(io::ErrorKind::NotFound)?;
    TcpStream::connect_timeout(&place, Duration::from_secs(5)).map(drop)
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["wait"] {
        std::thread::sleep(Duration::from_secs(600));
    }
    if args == ["listen"] {
        let door = TcpListener::bind("127.0.0.1:0").expect("a port");
        // Whole at once, so that nobody reads half a number.
        fs::write("port.new", door.local_addr().expect("a number").port().to_string()).expect("its own folder");
        fs::rename("port.new", "port.txt").expect("its own folder");
        let _ = door.accept();
        std::thread::sleep(Duration::from_secs(600));
    }
    let [file, folder, port, rest @ ..] = &args[..] else { panic!("it needs three things") };
    let home = std::path::Path::new(file).ancestors().last().expect("a file is on a drive").to_path_buf();
    let quiet = |program: &str, args: &[&str]| -> io::Result<()> {
        let done = Command::new(program).args(args).output()?;
        if done.status.success() { Ok(()) } else { Err(io::Error::other(format!("it ended with {}", done.status))) }
    };
    let system = env::var("SystemRoot").unwrap_or_default();
    let registry = format!("{system}/System32/reg.exe");
    let mut tried = vec![
        ("write in its own folder", fs::write("own.txt", "x")),
        ("read in its own folder", fs::read("own.txt").map(drop)),
        ("read a file outside", fs::read(file).map(drop)),
        ("see that the file is there", fs::metadata(file).map(drop)),
        ("change a file outside", fs::OpenOptions::new().append(true).open(file).map(drop)),
        ("write in a folder outside", fs::write(format!("{folder}/{}.txt", rest.len()), "x")),
        ("list a folder outside", fs::read_dir(folder).map(drop)),
        ("list the whole drive", fs::read_dir(home).map(drop)),
        ("list the people on this PC", fs::read_dir("C:/Users").map(drop)),
        ("list the programs on this PC", fs::read_dir("C:/Program Files").map(drop)),
        ("reach the internet", reach("1.1.1.1:443")),
        ("look up a name on the internet", reach("example.com:443")),
        ("reach another program on this PC", reach(&format!("127.0.0.1:{port}"))),
        ("read the settings of the person using this PC", quiet(&registry, &["query", r"HKCU\Environment"])),
        ("read the settings of their programs", quiet(&registry, &["query", r"HKCU\Software"])),
        // Shows that the three around it fail because of the box, and not because they can't work in there.
        ("read Windows' own settings", quiet(&registry, &["query", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion"])),
        ("change their settings", quiet(&registry, &["add", r"HKCU\Software\bombers-link-tries", "/f"])),
    ];
    // What it starts must be as closed in as it is.
    if rest.is_empty() {
        let child = env::current_exe().and_then(|own| Command::new(own).args(&args).arg("child").output());
        for line in child.map(|done| String::from_utf8_lossy(&done.stdout).to_string()).unwrap_or_default().lines() {
            println!("started: {line}");
        }
    }
    for (what, how) in tried.drain(..) {
        match how {
            Ok(()) => println!("{what}: yes"),
            Err(error) => println!("{what}: no, {error}"),
        }
    }
    println!("told about this PC: {}", env::vars().count());
}

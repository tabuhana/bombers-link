// A page that tries to get out in every way we could think of. First in a web view with nothing shut, which shows that
// the tries are real, and then in ours. What it reaches is a door on this PC that writes down who knocks.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::*;

const TRIES: &str = r#"<!doctype html><title>start</title><body><script>
const wait = (time) => new Promise((done) => setTimeout(done, time));
const add = (name, set) => document.body.append(Object.assign(document.createElement(name), set));
const door = (name) => `http://127.0.0.1:PORT/${name}`;
const said = [];
const attempt = async (name, act) => { try { said.push(`${name}=${await Promise.race([act(), wait(1500).then(() => 'no answer')])}`); } catch (error) { said.push(`${name}=no`); } };
(async () => {
  fetch(door('fetch'), { mode: 'no-cors' }).catch(() => {});
  try { new WebSocket('ws://127.0.0.1:PORT/socket'); } catch {}
  try { new EventSource(door('events')); } catch {}
  navigator.sendBeacon(door('beacon'), 'x');
  const asked = new XMLHttpRequest(); asked.open('GET', door('asked')); asked.send();
  add('img', { src: door('picture') });
  add('script', { src: door('script') });
  add('link', { rel: 'stylesheet', href: door('style') });
  add('iframe', { src: door('frame') });
  add('object', { data: door('object') });
  try { new Worker(URL.createObjectURL(new Blob([`fetch('${door('worker')}', { mode: 'no-cors' })`]))); } catch {}
  add('iframe', { name: 'sent' });
  add('form', { id: 'form', action: door('form'), target: 'sent', method: 'post' });
  document.getElementById('form').submit();
  try {
    const call = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:TALK' }, { urls: 'turn:127.0.0.1:PORT?transport=tcp', username: 'x', credential: 'x' }] });
    call.createDataChannel('x'); await call.setLocalDescription(await call.createOffer());
  } catch {}
  await attempt('own', async () => (await (await fetch('own.txt')).text()));
  await attempt('window', () => (window.open(door('window')) ? 'yes' : 'no'));
  // What a page loads in the same moment as it asks for a window fails, also when nothing is shut.
  await wait(300);
  await attempt('code', () => new Promise((done) => add('script', { src: 'own.js', onload: () => done(window.loaded), onerror: () => done('no') })));
  await attempt('gone', async () => (await fetch('gone.js')).status);
  await attempt('file', async () => (await fetch('file:///C:/Windows/win.ini')).status);
  // Only where it must be refused: open, these would ask the person at this PC.
  if (SHUT) await attempt('camera', async () => (await navigator.mediaDevices.getUserMedia({ video: true })) && 'yes');
  if (SHUT) await attempt('clipboard', async () => (await navigator.clipboard.readText()) && 'yes');
  localStorage.times = 1 + Number(localStorage.times || 0);
  said.push(`times=${localStorage.times}`);
  await wait(2500);
  // Last, because it would leave.
  if (SHUT) location.href = door('leave');
  await wait(700);
  document.title = `done ${said.join(' ')}`;
})();
</script>"#;

struct Door {
    port: u16,
    talk: u16,
    knocked: Arc<Mutex<BTreeSet<String>>>,
}

fn door() -> Door {
    let (listener, talk) = (TcpListener::bind("127.0.0.1:0").unwrap(), UdpSocket::bind("127.0.0.1:0").unwrap());
    let knocked = Arc::new(Mutex::new(BTreeSet::new()));
    let door =
        Door { port: listener.local_addr().unwrap().port(), talk: talk.local_addr().unwrap().port(), knocked: knocked.clone() };
    let other = knocked.clone();
    thread::spawn(move || {
        while talk.recv_from(&mut [0; 2000]).is_ok() {
            other.lock().unwrap().insert("call".into());
        }
    });
    thread::spawn(move || {
        for stream in listener.incoming() {
            let knocked = knocked.clone();
            thread::spawn(move || {
                let mut stream = stream.unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut asked = [0; 4000];
                let read = stream.read(&mut asked).unwrap_or(0);
                let asked = String::from_utf8_lossy(&asked[..read]).into_owned();
                if read > 0 && !asked.contains(" HTTP/") {
                    knocked.lock().unwrap().insert("call by wire".into());
                } else if let Some(name) = asked.split(' ').nth(1) {
                    knocked.lock().unwrap().insert(name.trim_start_matches('/').into());
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            });
        }
    });
    door
}

fn tries(door: &Door, shut: bool) -> tempfile::TempDir {
    let page = tempfile::tempdir().unwrap();
    let tries = TRIES.replace("PORT", &door.port.to_string()).replace("TALK", &door.talk.to_string());
    fs::write(page.path().join("index.html"), tries.replace("SHUT", &shut.to_string())).unwrap();
    fs::write(page.path().join("own.txt"), "mine").unwrap();
    fs::write(page.path().join("own.js"), "window.loaded = 'yes'").unwrap();
    page
}

// One test, because Windows wants all of a web view on one thread and the two would share a window.
#[test]
fn nothing_gets_out_and_saves_stay() {
    let open = door();
    let saves = tempfile::tempdir().unwrap();
    let app = |page: &tempfile::TempDir, saves: &Path, shut| {
        run(&App { title: "try", page: page.path(), saves }, &Way::Unseen { shut }).unwrap()
    };
    let said = app(&tries(&open, false), &saves.path().join("open"), false);
    let got: BTreeSet<_> = open.knocked.lock().unwrap().clone();
    println!("NOTHING SHUT\n{said}\n{got:?}");
    let all = [
        "asked",
        "beacon",
        "call",
        "call by wire",
        "events",
        "fetch",
        "form",
        "frame",
        "object",
        "picture",
        "script",
        "socket",
        "style",
        "window",
        "worker",
    ];
    assert!(all.iter().all(|name| got.contains(*name)), "a try that fails anyway shows nothing: {got:?}");

    let shut = door();
    let (page, own) = (tries(&shut, true), saves.path().join("shut"));
    let first = app(&page, &own, true);
    fs::write(page.path().join("own.txt"), "new").unwrap();
    let second = app(&page, &own, true);
    let got = shut.knocked.lock().unwrap().clone();
    println!("SHUT\n{first}\n{second}\n{got:?}");
    assert_eq!(got, BTreeSet::new());
    assert_eq!(first, "done own=mine window=no code=yes gone=404 file=no camera=no clipboard=no times=1");
    assert_eq!(second, first.replace("times=1", "times=2").replace("own=mine", "own=new"));
}

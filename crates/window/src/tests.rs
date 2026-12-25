// A page that tries to get out in every way we could think of. First in a web view with nothing shut, which shows that
// the tries are real, and then in ours. What it reaches is a door on this PC that writes down who knocks.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::GetCurrentProcess;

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
  if (SHUT) said.push(`pickers=${['showSaveFilePicker', 'showOpenFilePicker', 'showDirectoryPicker'].filter((name) => name in window).length}`);
  localStorage.times = 1 + Number(localStorage.times || 0);
  said.push(`times=${localStorage.times}`);
  await wait(2500);
  // Last, because it would leave.
  if (SHUT) location.href = door('leave');
  await wait(700);
  document.title = `done ${said.join(' ')}`;
})();
</script>"#;

thread_local! {
    static OTHER: Cell<Option<ICoreWebView2Controller>> = const { Cell::new(None) };
}
// The programs whose windows may not show, and what showed anyway.
static OURS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static SHOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

// With nothing shut, the web view would open the window that the page asks for on the screen. It gets one that is never
// shown instead, and the page can't tell.
pub unsafe fn stay_unseen(environment: &ICoreWebView2Environment, view: &ICoreWebView2, window: HWND, shut: bool) -> Result<()> {
    let mut browser = 0;
    unsafe {
        view.BrowserProcessId(&mut browser)?;
        OURS.lock().unwrap().push(browser);
        if shut {
            return Ok(());
        }
        let environment = environment.clone();
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, asked| {
                let Some(asked) = asked else { return Ok(()) };
                // Said first, so that nothing shows when the rest fails.
                asked.SetHandled(true)?;
                let later = asked.GetDeferral()?;
                environment.CreateCoreWebView2Controller(
                    window,
                    &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |_, made| {
                        if let Some(made) = made {
                            asked.SetNewWindow(&made.CoreWebView2()?)?;
                            OTHER.set(Some(made));
                        }
                        later.Complete()
                    })),
                )
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

pub fn close_other() -> Result<()> {
    // SAFETY: it was made on this thread and is still open.
    OTHER.take().map_or(Ok(()), |other| unsafe { Ok(other.Close()?) })
}

unsafe extern "system" fn note(window: HWND, _: LPARAM) -> BOOL {
    let (mut program, mut name) = (0, [0; 200]);
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut program));
        if IsWindowVisible(window).as_bool() && OURS.lock().unwrap().contains(&program) {
            // The usual way to ask waits for the window's own thread.
            let long = InternalGetWindowText(window, &mut name) as usize;
            let name = String::from_utf16_lossy(&name[..long]);
            let mut shown = SHOWN.lock().unwrap();
            if !shown.contains(&name) {
                shown.push(name);
            }
        }
    }
    true.into()
}

// Whatever this starts ends with it, also when it breaks off halfway: Windows sees to that when the job is let go, and
// that happens as soon as this program is gone.
fn end_together() {
    // SAFETY: the limits are what Windows expects for this kind, and the job is left open on purpose.
    unsafe {
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size).unwrap();
        AssignProcessToJobObject(job, GetCurrentProcess()).unwrap();
    }
}

// Looks all the time for a window of ours that shows.
fn look_out() {
    OURS.lock().unwrap().push(std::process::id());
    thread::spawn(|| {
        loop {
            // SAFETY: `note` keeps nothing that Windows hands it.
            let _ = unsafe { EnumWindows(Some(note), LPARAM(0)) };
            thread::sleep(Duration::from_millis(10));
        }
    });
}

// One that counts as shown, but lies outside every screen: the look-out has to see it.
fn is_seen_by_it() {
    let title = w!("outside the screen");
    let no = Default::default();
    // SAFETY: the window is made and taken away here.
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            title,
            WS_POPUP | WS_VISIBLE,
            -32000,
            -32000,
            1,
            1,
            None,
            None,
            None,
            no,
        )
        .unwrap();
        thread::sleep(Duration::from_millis(200));
        DestroyWindow(window).unwrap();
    }
    assert_eq!(std::mem::take(&mut *SHOWN.lock().unwrap()), ["outside the screen"]);
}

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
    end_together();
    look_out();
    is_seen_by_it();
    let open = door();
    let saves = tempfile::tempdir().unwrap();
    let app = |page: &tempfile::TempDir, saves: &Path, shut| {
        run(&App { title: "try", from: From::Folder(page.path()), saves, may_save_files: false }, &Way::Unseen { shut }).unwrap()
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
    assert_eq!(first, "done own=mine window=no code=yes gone=404 file=no camera=no clipboard=no pickers=0 times=1");
    assert_eq!(second, first.replace("times=1", "times=2").replace("own=mine", "own=new"));
    assert_eq!(*SHOWN.lock().unwrap(), Vec::<String>::new(), "a window showed on the screen");
}

const SAVES: &str = r#"<!doctype html><title>start</title><body><script>
const link = Object.assign(document.createElement('a'), { href: URL.createObjectURL(new Blob(['a drawing'])), download: 'NAME' });
document.body.append(link); link.click();
setTimeout(() => { document.title = 'done'; }, 1500);
</script>"#;

static OFFERED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PLACE: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

#[test]
fn a_file_goes_only_where_the_person_says() {
    end_together();
    look_out();
    let folder = tempfile::tempdir().unwrap();
    let page = folder.path().join("page");
    fs::create_dir(&page).unwrap();
    file::PICKS.set(Some(|name| {
        OFFERED.lock().unwrap().push(name.into());
        PLACE.lock().unwrap().clone()
    }));
    let place = folder.path().join("mine.txt");
    // Each with saves of its own: what one was refused doesn't count for the next.
    let tries = |name: &str, picks: Option<&str>, may: bool| {
        fs::write(page.join("index.html"), SAVES.replace("NAME", name)).unwrap();
        *PLACE.lock().unwrap() = picks.map(|name| folder.path().join(name));
        let saves = folder.path().join("saves").join(name).join(may.to_string());
        thread::sleep(Duration::from_millis(2100));
        run(&App { title: "try", from: From::Folder(&page), saves: &saves, may_save_files: may }, &Way::Unseen { shut: true })
            .unwrap();
        assert_eq!(fs::read_dir(saves.join("files")).unwrap().count(), 0, "a piece of it was left behind");
        std::mem::take(&mut *OFFERED.lock().unwrap())
    };
    assert_eq!(tries("art.txt", Some("mine.txt"), false), Vec::<String>::new());
    assert!(!place.exists());
    assert_eq!(tries("no.txt", None, true), ["no.txt"]);
    assert_eq!(tries("run.exe", Some("mine.txt"), true), Vec::<String>::new());
    assert_eq!(tries("b.txt", Some("mine.exe"), true), ["b.txt"]);
    assert!(!place.exists() && !place.with_extension("exe").exists());
    assert_eq!(tries("art.txt", Some("mine.txt"), true), ["art.txt"]);
    assert_eq!(fs::read_to_string(place).unwrap(), "a drawing");
}

const LIVES: &str = r#"<!doctype html><title>start</title><body><script>
const said = [];
const attempt = async (name, act) => { try { said.push(`${name}=${await act()}`); } catch (error) { said.push(`${name}=no`); } };
(async () => {
  if (location.search === '?again') { document.title = `done ${sessionStorage.said}`; return; }
  let slow = false;
  const waits = fetch('/slow').then((answer) => answer.text()).then((text) => { slow = true; return text; });
  await attempt('pieces', async () => (await fetch('/pieces')).text());
  said.push(`waited=${slow}`);
  await attempt('sent', async () => (await fetch('/sent?a=1', { method: 'POST', headers: { 'X-Own': 'é' }, body: 'dräwing' })).text());
  await attempt('big', async () => (await fetch('/sent', { method: 'PUT', body: 'x'.repeat(300000) })).text());
  await attempt('moved', async () => (await fetch('/moved')).text());
  await attempt('gone', async () => (await fetch('/gone')).status);
  await fetch('/cookie');
  await attempt('cookie', async () => (await fetch('/cookies')).text());
  await attempt('slow', () => waits);
  sessionStorage.said = said.join(' ');
  location.search = '?again';
})();
</script>"#;

// Stands in for an app in its box: a channel, and what a server says at it.
fn app_at(channel: &str) {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::*;

    let name = HSTRING::from(channel);
    // SAFETY: it is a file from here on, and closed as one.
    let make = move || unsafe {
        let how = PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS;
        let one = CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX, how, PIPE_UNLIMITED_INSTANCES, 65536, 65536, 0, None);
        assert!(!one.is_invalid());
        OwnedHandle::from_raw_handle(one.0)
    };
    let mut next = make();
    thread::spawn(move || {
        loop {
            use std::os::windows::io::AsRawHandle;
            // Also fails when somebody was there first, and that is just as good.
            // SAFETY: the channel is ours and open.
            let _ = unsafe { ConnectNamedPipe(HANDLE(next.as_raw_handle()), None) };
            let one = std::mem::replace(&mut next, make());
            thread::spawn(move || say(fs::File::from(one)));
        }
    });
}

fn say(mut channel: fs::File) {
    let (mut all, mut piece) = (Vec::new(), [0; 4096]);
    let end = loop {
        if let Some(at) = all.windows(4).position(|end| end == b"\r\n\r\n") {
            break at + 4;
        }
        match channel.read(&mut piece) {
            Ok(long) if long > 0 => all.extend_from_slice(&piece[..long]),
            _ => return,
        }
    };
    let head = String::from_utf8_lossy(&all[..end]).into_owned();
    let of = |name: &str| {
        let one = head.lines().find(|line| line.to_lowercase().starts_with(&format!("{name}:")));
        one.map(|line| line[name.len() + 1..].trim().to_string()).unwrap_or_default()
    };
    while all.len() - end < of("content-length").parse().unwrap_or(0) {
        let long = channel.read(&mut piece).unwrap();
        all.extend_from_slice(&piece[..long]);
    }
    let body = String::from_utf8_lossy(&all[end..]).into_owned();
    let mut words = head.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    let whole = |more: &str, text: &str| format!("HTTP/1.1 200 OK\r\n{more}Content-Length: {}\r\n\r\n{text}", text.len());
    let said = match path {
        "/" | "/?again" => whole("Content-Type: text/html; charset=utf-8\r\n", LIVES),
        "/pieces" => "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n1\r\nc\r\n0\r\n\r\n".into(),
        "/slow" => {
            thread::sleep(Duration::from_millis(1500));
            whole("", "late")
        }
        "/sent?a=1" => whole("", &format!("{method},{body},{}", of("origin"))),
        "/sent" => whole("", &format!("{method},{}", body.len())),
        "/moved" => "HTTP/1.1 302 Found\r\nLocation: /pieces\r\nContent-Length: 0\r\n\r\n".into(),
        "/cookie" => whole("Set-Cookie: who=me; Path=/; HttpOnly\r\n", ""),
        "/cookies" => whole("", &of("cookie")),
        _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into(),
    };
    let _ = channel.write_all(said.as_bytes());
    // The other side may still be reading, and what it hasn't read is lost when this is closed.
    let _ = channel.read(&mut piece);
}

#[test]
fn a_page_talks_to_its_own_app() {
    end_together();
    look_out();
    let channel = format!(r"\\.\pipe\bombers-link-test-{}", std::process::id());
    app_at(&channel);
    let saves = tempfile::tempdir().unwrap();
    let app = App { title: "try", from: From::Program(Path::new(&channel)), saves: saves.path(), may_save_files: false };
    let said = run(&app, &Way::Unseen { shut: true }).unwrap();
    let expected = "done pieces=abc waited=false sent=POST,dräwing,https://app.bombers.example big=PUT,300000 moved=abc \
                    gone=404 cookie=who=me slow=late";
    assert_eq!(said, expected);
    assert_eq!(*SHOWN.lock().unwrap(), Vec::<String>::new(), "a window showed on the screen");
}

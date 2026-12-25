// The private line to an app that keeps running in its box. What the page asks for goes to the app over a channel, in the
// same words a browser would use, and the answer comes back the same way. Nothing of it is on a network.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::take_pwstr;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

use crate::Answer;
use crate::page::ADDRESS;
use crate::view::{respond, text};

pub const ANSWERED: u32 = WM_APP + 2;

const HOST: &str = "app.bombers.example";
const ALL_IN_USE: i32 = 231;
const PATIENCE: Duration = Duration::from_secs(10);
const MOST_HEAD: u64 = 256_000;
const MOST_BODY: u64 = 1_000_000_000;

// These are about one connection, and each side of the line has its own.
const OURS: [&str; 7] =
    ["host", "connection", "keep-alive", "content-length", "accept-encoding", "transfer-encoding", "proxy-connection"];
// Nothing is kept, so that an old page can't show up under a new version.
const NOT_BACK: [&str; 5] = ["connection", "keep-alive", "content-length", "transfer-encoding", "cache-control"];

#[derive(Debug, Default)]
pub struct Asked {
    pub method: String,
    // With everything after it, such as `/boards?id=1`.
    pub path: String,
    pub heads: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone)]
pub struct Line(PathBuf);

impl Line {
    pub fn at(channel: &Path) -> Self {
        Self(channel.into())
    }

    pub fn ask(&self, asked: &Asked) -> io::Result<Answer> {
        let mut channel = self.open()?;
        channel.write_all(&written(asked)?)?;
        read(&mut BufReader::new(channel), asked.method == "HEAD")
    }

    fn open(&self) -> io::Result<File> {
        let began = Instant::now();
        loop {
            match File::options().read(true).write(true).open(&self.0) {
                Err(error) if error.raw_os_error() == Some(ALL_IN_USE) && began.elapsed() < PATIENCE => {
                    thread::sleep(Duration::from_millis(10));
                }
                done => return done,
            }
        }
    }
}

fn written(asked: &Asked) -> io::Result<Vec<u8>> {
    // With one of these inside, a value could be taken for something more.
    let all = asked.heads.iter().flat_map(|(name, value)| [name, value]).chain([&asked.method, &asked.path]);
    if all.into_iter().any(|text| text.contains(['\r', '\n'])) {
        return Err(Error::new(ErrorKind::InvalidInput, "a line end inside of what was asked"));
    }
    let mut head = format!("{} {} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n", asked.method, asked.path);
    for (name, value) in &asked.heads {
        if !OURS.contains(&name.to_lowercase().as_str()) {
            head += &format!("{name}: {value}\r\n");
        }
    }
    if !asked.body.is_empty() || matches!(asked.method.as_str(), "POST" | "PUT" | "PATCH") {
        head += &format!("Content-Length: {}\r\n", asked.body.len());
    }
    Ok([head.as_bytes(), b"\r\n", &asked.body].concat())
}

fn wrong(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, what)
}

fn one_line(from: &mut impl BufRead) -> io::Result<String> {
    let mut line = Vec::new();
    from.take(MOST_HEAD).read_until(b'\n', &mut line)?;
    if line.pop() != Some(b'\n') {
        return Err(wrong("it stopped halfway"));
    }
    line.pop_if(|last| *last == b'\r');
    // Each byte is one letter here, whatever it was meant as.
    Ok(line.into_iter().map(char::from).collect())
}

fn heads(from: &mut impl BufRead) -> io::Result<Vec<(String, String)>> {
    let (mut all, mut long) = (Vec::new(), 0);
    loop {
        let line = one_line(from)?;
        if line.is_empty() {
            return Ok(all);
        }
        long += line.len() as u64;
        let (name, value) = line.split_once(':').filter(|_| long < MOST_HEAD).ok_or_else(|| wrong("no name in front"))?;
        all.push((name.trim().into(), value.trim().into()));
    }
}

fn exactly(from: &mut impl BufRead, long: u64, to: &mut Vec<u8>) -> io::Result<()> {
    if to.len() as u64 + long > MOST_BODY {
        return Err(wrong("it is too big"));
    }
    if from.take(long).read_to_end(to)? as u64 != long {
        return Err(wrong("it stopped halfway"));
    }
    Ok(())
}

fn read(from: &mut impl BufRead, only_head: bool) -> io::Result<Answer> {
    let (code, why, all) = loop {
        let first = one_line(from)?;
        let mut words = first.splitn(3, ' ');
        let is_http = words.next().is_some_and(|word| word.starts_with("HTTP/1."));
        let code: i32 = words.next().and_then(|code| code.parse().ok()).filter(|_| is_http).ok_or_else(|| wrong("no number"))?;
        let why = words.next().unwrap_or_default().to_string();
        let all = heads(from)?;
        // Those below 200 only say that the answer is on its way.
        if code >= 200 {
            break (code, why, all);
        }
    };
    let of = |wanted: &str| all.iter().find(|(name, _)| name.eq_ignore_ascii_case(wanted)).map(|(_, value)| value.as_str());
    let mut body = Vec::new();
    if only_head || matches!(code, 204 | 304) {
    } else if of("transfer-encoding").is_some_and(|how| how.eq_ignore_ascii_case("chunked")) {
        loop {
            let size = one_line(from)?;
            let size = u64::from_str_radix(size.split(';').next().unwrap_or_default().trim(), 16);
            let size = size.map_err(|_| wrong("a piece without a size"))?;
            if size == 0 {
                heads(from)?;
                break;
            }
            exactly(from, size, &mut body)?;
            if !one_line(from)?.is_empty() {
                return Err(wrong("a piece of another size"));
            }
        }
    } else if let Some(long) = of("content-length") {
        exactly(from, long.parse().map_err(|_| wrong("a size that is no number"))?, &mut body)?;
    } else if from.take(MOST_BODY).read_to_end(&mut body)? as u64 == MOST_BODY {
        return Err(wrong("it is too big"));
    }
    let heads = all.into_iter().filter(|(name, _)| !NOT_BACK.contains(&name.to_lowercase().as_str())).map(|(name, value)| {
        // It only knows the line, and that isn't written the way the page's own address is.
        let own = format!("http://{HOST}/");
        let to = value.strip_prefix(&own).filter(|_| name.eq_ignore_ascii_case("location")).map(|to| format!("{ADDRESS}{to}"));
        (name, to.unwrap_or(value))
    });
    Ok(Answer { code, why, heads: heads.collect(), body })
}

struct Waiting {
    own: isize,
    asked: ICoreWebView2WebResourceRequestedEventArgs,
    later: ICoreWebView2Deferral,
    environment: ICoreWebView2Environment,
}

thread_local! {
    static WAITING: RefCell<HashMap<usize, Waiting>> = RefCell::new(HashMap::new());
}
static ANSWERS: Mutex<Option<HashMap<usize, io::Result<Answer>>>> = Mutex::new(None);
static NEXT: AtomicUsize = AtomicUsize::new(1);

// An app may take long over an answer on purpose, so each is waited for apart and the window goes on.
pub unsafe fn hand_on(
    environment: &ICoreWebView2Environment,
    line: &Line,
    own: HWND,
    asked: ICoreWebView2WebResourceRequestedEventArgs,
    path: &str,
) -> windows::core::Result<()> {
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let (line, own) = (line.clone(), own.0 as isize);
    let path = format!("/{}", path.split('#').next().unwrap_or_default());
    // SAFETY: all of it comes from the web view on this thread. Only plain text goes to the other one.
    unsafe {
        let what = Asked { method: text(|to| asked.Request()?.Method(to)), path, heads: said(&asked)?, body: sent(&asked) };
        let later = asked.GetDeferral()?;
        WAITING.with_borrow_mut(|all| all.insert(number, Waiting { own, asked, later, environment: environment.clone() }));
        thread::spawn(move || {
            let answer = line.ask(&what);
            answers().get_or_insert_default().insert(number, answer);
            // The window may be gone by now, and then nobody is waiting.
            if PostMessageW(Some(HWND(own as *mut _)), ANSWERED, WPARAM(number), LPARAM(0)).is_err() {
                answers().as_mut().and_then(|all| all.remove(&number));
            }
        });
    }
    Ok(())
}

fn answers() -> MutexGuard<'static, Option<HashMap<usize, io::Result<Answer>>>> {
    ANSWERS.lock().unwrap_or_else(|left| left.into_inner())
}

pub fn answered(number: usize) {
    let answer = answers().as_mut().and_then(|all| all.remove(&number));
    let waiting = WAITING.with_borrow_mut(|all| all.remove(&number));
    let (Some(answer), Some(waiting)) = (answer, waiting) else { return };
    let answer = answer.unwrap_or_else(|error| Answer {
        code: 502,
        why: "No answer".into(),
        heads: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
        body: format!("The app didn't answer: {error}").into_bytes(),
    });
    // SAFETY: it came from the web view on this thread, which waits for it.
    unsafe {
        let _ = respond(&waiting.environment, &waiting.asked, &answer, true);
        let _ = waiting.later.Complete();
    }
}

// Before the web view is closed: what is still waited for then is never going to be shown.
pub fn hang_up(own: HWND) {
    let own = own.0 as isize;
    let gone: Vec<_> = WAITING.with_borrow_mut(|all| all.extract_if(|_, one| one.own == own).collect());
    for (_, one) in gone {
        // SAFETY: as in `answered`.
        let _ = unsafe { one.later.Complete() };
    }
}

unsafe fn said(asked: &ICoreWebView2WebResourceRequestedEventArgs) -> windows::core::Result<Vec<(String, String)>> {
    let mut all = Vec::new();
    // SAFETY: the texts it hands out are freed by `text` and `take_pwstr`.
    unsafe {
        let each = asked.Request()?.Headers()?.GetIterator()?;
        let mut more = BOOL(0);
        each.HasCurrentHeader(&mut more)?;
        while more.as_bool() {
            let mut value = PWSTR::null();
            let name = text(|to| each.GetCurrentHeader(to, &mut value));
            all.push((name, take_pwstr(value)));
            each.MoveNext(&mut more)?;
        }
    }
    Ok(all)
}

// What a form or the page's code sends along. Most ask for something and send nothing.
unsafe fn sent(asked: &ICoreWebView2WebResourceRequestedEventArgs) -> Vec<u8> {
    let mut all = Vec::new();
    // SAFETY: each piece is read into a place of ours that is as big as is said.
    unsafe {
        let Ok(body) = asked.Request().and_then(|asked| asked.Content()) else { return all };
        let mut piece = vec![0u8; 64 * 1024];
        loop {
            let mut long = 0;
            let done = body.Read(piece.as_mut_ptr().cast(), piece.len() as u32, Some(&mut long));
            if done.is_err() || long == 0 {
                return all;
            }
            all.extend_from_slice(&piece[..long as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &str) -> io::Result<Answer> {
        read(&mut text.as_bytes(), false)
    }

    #[test]
    fn every_way_an_answer_ends() {
        let body = |text: &str| String::from_utf8(answer(text).unwrap().body).unwrap();
        assert_eq!(body("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcd"), "abc");
        assert_eq!(body("HTTP/1.1 200\r\n\r\nto the end"), "to the end");
        assert_eq!(
            body(
                "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;x=1\r\nabc\r\nA\r\n0123456789\r\n0\r\nX: y\r\n\r\n"
            ),
            "abc0123456789"
        );
        assert_eq!(body("HTTP/1.1 204 No Content\r\n\r\n"), "");
        for halfway in [
            "",
            "HTTP/1.1 200 OK\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nabc\r\n",
            "SSH-2.0 200 x\r\n\r\n",
        ] {
            assert!(answer(halfway).is_err(), "{halfway}");
        }
    }

    #[test]
    fn what_the_page_gets_to_hear() {
        let said = answer(
            "HTTP/1.1 302 Found\r\nLocation: http://app.bombers.example/a?b\r\nSet-Cookie: x=1\r\nSet-Cookie: y=2\r\n\
             Cache-Control: public\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        )
        .unwrap();
        let heads: Vec<_> = said.heads.iter().map(|(name, value)| format!("{name}: {value}")).collect();
        assert_eq!(heads, ["Location: https://app.bombers.example/a?b", "Set-Cookie: x=1", "Set-Cookie: y=2"]);
        assert_eq!((said.code, said.why.as_str()), (302, "Found"));
    }

    #[test]
    fn what_the_app_gets_to_hear() {
        let head = |name: &str, value: &str| (name.to_string(), value.to_string());
        let mut asked = Asked {
            method: "POST".into(),
            path: "/a?b=1".into(),
            heads: vec![head("Accept-Encoding", "gzip"), head("X-Own", "1"), head("Host", "other")],
            body: b"hey".to_vec(),
        };
        let text = String::from_utf8(written(&asked).unwrap()).unwrap();
        let expected =
            "POST /a?b=1 HTTP/1.1\r\nHost: app.bombers.example\r\nConnection: close\r\nX-Own: 1\r\nContent-Length: 3\r\n\r\nhey";
        assert_eq!(text, expected);
        asked.heads.push(head("X", "1\r\n\r\nGET /other"));
        assert!(written(&asked).is_err());
        assert!(written(&Asked { method: "GET".into(), path: "/ HTTP/1.1\r\nX: y".into(), ..Default::default() }).is_err());
    }
}

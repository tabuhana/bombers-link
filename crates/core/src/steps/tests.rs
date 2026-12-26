// The whole life of an app, from a GitHub of our own on this PC. The app is a tiny one of ours, in three versions.

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::web::tests::pretend;

// Which version GitHub has now, and its number for the repo.
static NOW: Mutex<(usize, u64)> = Mutex::new((1, 7));
// They share the one GitHub.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

// Where that GitHub is, which it has to say of its own files.
static SITE: Mutex<String> = Mutex::new(String::new());

const NODE: &str = "16.20.2";
const MAKES: &str = "const fs = require('fs'); fs.mkdirSync('dist'); fs.writeFileSync('dist/index.html', 'made VERSION');";

// Keeps running, and thinks that it waits for the whole world at a port.
const SERVES: &str = "
    const http = require('http'), fs = require('fs');
    fs.mkdirSync('drawn', { recursive: true });
    const server = http.createServer((asked, answer) => {
      if (asked.url === '/draw') fs.writeFileSync('drawn/one.txt', asked.headers['x-own']);
      if (asked.url === '/quit') process.exit(4);
      const drawn = fs.existsSync('drawn/one.txt') ? fs.readFileSync('drawn/one.txt', 'utf8') : 'nothing';
      answer.end(`VERSION ${drawn} ${server.address().port} ${asked.socket.remoteAddress}`);
    });
    server.listen(process.env.PORT, '0.0.0.0', () => console.log('ready'));";

#[derive(Default)]
struct Person {
    answers: Vec<&'static str>,
    heard: String,
}

impl Talk for Person {
    fn say(&mut self, text: &str) {
        self.heard += &format!("{text}\n");
    }

    fn ask(&mut self, question: &str) -> Result<String> {
        self.say(question);
        assert!(!self.answers.is_empty(), "nobody expected: {question}");
        Ok(self.answers.remove(0).into())
    }
}

fn github(path: &str, _: &str) -> (u16, Vec<u8>) {
    let (version, repo) = *NOW.lock().unwrap();
    let sha = version.to_string().repeat(40);
    match path {
        "/repos/Me/Toy" => {
            let said =
                format!(r#"{{"id":{repo},"name":"Toy","owner":{{"login":"Me"}},"archived":false,"default_branch":"main"}}"#);
            (200, said.into())
        }
        "/repos/Me/omarchy-dusk-theme" => {
            let said = r#"{"id":9,"name":"omarchy-dusk-theme","owner":{"login":"Me"},"archived":false,"default_branch":"main"}"#;
            (200, said.into())
        }
        "/repos/Me/omarchy-dusk-theme/commits?per_page=1&sha=main" => github("/repos/Me/Toy/commits?per_page=1&sha=main", ""),
        path if path == format!("/Me/omarchy-dusk-theme/zip/{sha}") => {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let colours = format!("background = '#00000{version}'\nforeground = '#ffffff'");
            for (name, text) in [("colors.toml", colours.as_str()), ("install.sh", "echo")] {
                zip.start_file(format!("dusk/{name}"), SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            (200, zip.finish().unwrap().into_inner())
        }
        "/repos/Me/Board" => {
            let said = r#"{"id":11,"name":"Board","owner":{"login":"Me"},"archived":false,"default_branch":"main"}"#;
            (200, said.into())
        }
        "/repos/Me/Board/commits?per_page=1&sha=main" => github("/repos/Me/Toy/commits?per_page=1&sha=main", ""),
        path if path == format!("/Me/Board/zip/{sha}") => {
            // The third can be built, and then doesn't start.
            let serves = if version == 3 {
                "console.log('no luck'); process.exit(3); require('http').createServer()".into()
            } else {
                SERVES.replace("VERSION", &version.to_string())
            };
            let list = r#"{"name":"board","scripts":{"build":"node make.js","start":"npm run build && node server.js"}}"#;
            let lock = r#"{"name":"board","lockfileVersion":2,"packages":{"":{"name":"board"}}}"#;
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let make = "require('fs').appendFileSync('made.txt', 'once ')";
            for (name, text) in [("package.json", list), ("package-lock.json", lock), ("make.js", make), ("server.js", &serves)] {
                zip.start_file(format!("Board-1/{name}"), SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            (200, zip.finish().unwrap().into_inner())
        }
        // In something Link has no tools for, with a finished program. The third isn't what its maker put there.
        "/repos/Me/Fort" => {
            let said = r#"{"id":12,"name":"Fort","owner":{"login":"Me"},"archived":false,"default_branch":"main"}"#;
            (200, said.into())
        }
        "/repos/Me/Fort/commits?per_page=1&sha=main" => github("/repos/Me/Toy/commits?per_page=1&sha=main", ""),
        path if path == format!("/repos/Me/Fort/commits?per_page=1&sha=v{version}") => {
            github("/repos/Me/Toy/commits?per_page=1&sha=main", "")
        }
        path if path == format!("/repos/Me/Fort/git/trees/{sha}?recursive=1") => {
            (200, br#"{"truncated":false,"tree":[{"path":"CMakeLists.txt"},{"path":"tools/package.json"}]}"#.to_vec())
        }
        "/repos/Me/Fort/releases/latest" => {
            let print = Sha256::digest(fort(if version == 3 { 1 } else { version }));
            let print: String = print.iter().map(|byte| format!("{byte:02x}")).collect();
            let site = SITE.lock().unwrap();
            let asset = format!(
                r#"{{"name":"fort-win64.zip","size":1,"digest":"sha256:{print}","browser_download_url":"{site}/Me/Fort/releases/download/v{version}/fort-win64.zip"}}"#
            );
            (
                200,
                format!(r#"{{"tag_name":"v{version}","published_at":"2026-02-0{version}T00:00:00Z","assets":[{asset}]}}"#).into(),
            )
        }
        path if path == format!("/Me/Fort/releases/download/v{version}/fort-win64.zip") => (200, fort(version)),
        "/repos/Me/Toy/commits?per_page=1&sha=main" => {
            (200, format!(r#"[{{"sha":"{sha}","commit":{{"committer":{{"date":"2026-01-0{version}T00:00:00Z"}}}}}}]"#).into())
        }
        path if path == format!("/Me/Toy/zip/{sha}") => {
            // The third can't be built.
            let makes = if version == 3 { "process.exit(3)".into() } else { MAKES.replace("VERSION", &version.to_string()) };
            let list = format!(r#"{{"name":"toy","version":"{version}.0.0","scripts":{{"build":"node make.js"}}}}"#);
            let lock = r#"{"name":"toy","lockfileVersion":2,"packages":{"":{"name":"toy"}}}"#;
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            let files = [
                ("package.json", list.as_str()),
                ("package-lock.json", lock),
                ("make.js", &makes),
                ("index.html", "source"),
                ("LICENSE.md", "terms"),
            ];
            for (name, text) in files {
                zip.start_file(format!("Toy-1/{name}"), SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            (200, zip.finish().unwrap().into_inner())
        }
        _ => (404, Vec::new()),
    }
}

// Its program is one of Windows' own, and is never run.
fn fort(version: usize) -> Vec<u8> {
    let windows = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let program = fs::read(windows.join("regedit.exe")).unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let level = format!("level {version}");
    let files = [
        ("Fort.exe", &program[..]),
        ("LICENSE.txt", b"Permission is hereby granted, free of charge"),
        ("art/level.txt", level.as_bytes()),
    ];
    for (name, bytes) in files {
        zip.start_file(format!("fort/{name}"), SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn node(path: &str, _: &str) -> (u16, Vec<u8>) {
    assert_eq!(path, "/index.json");
    (200, format!(r#"[{{"version":"v{NODE}","files":["win-x64-zip"],"lts":"Gallium"}}]"#).into())
}

fn link(folder: &Path) -> Link {
    let site = pretend(github);
    *SITE.lock().unwrap() = site.clone();
    Link {
        github: GitHub::pretend(&site),
        known: KnownList::pretend(&pretend(|_, _| (200, br#"{"results":[]}"#.to_vec()))),
        node: NodeSite::pretend(&pretend(node)),
        home: Home::at(folder),
        themes: Themes::at(&folder.join("themes")),
    }
}

fn set(version: usize, repo: u64) {
    *NOW.lock().unwrap() = (version, repo);
}

// Added without building, for what doesn't need a Node.
fn with_first(link: &Link) -> TempDir {
    set(1, 7);
    let page = tempfile::tempdir().unwrap();
    fs::write(page.path().join("index.html"), "made 1").unwrap();
    let version = link.github.find(&address::read("Me/Toy").unwrap()).unwrap();
    link.home.keep(&App::of(&version, &[], &[]), page.path()).unwrap();
    page
}

fn page(link: &Link) -> String {
    let app = link.home.find_app("toy").unwrap();
    fs::read_to_string(link.home.page(&app).join("index.html")).unwrap()
}

fn draw(link: &Link) {
    let saves = link.home.saves(&link.home.find_app("toy").unwrap());
    fs::create_dir_all(&saves).unwrap();
    fs::write(saves.join("drawing"), "mine").unwrap();
}

fn drawing(link: &Link) -> String {
    fs::read_to_string(link.home.saves(&link.home.find_app("toy").unwrap()).join("drawing")).unwrap()
}

#[test]
fn a_finished_program_from_adding_to_removing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|left| left.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let link = link(folder.path());
    set(1, 7);
    let mut person = Person { answers: vec!["no", "yes"], ..Default::default() };
    link.add("Me/Fort", &mut person).unwrap();
    assert!(person.heard.ends_with("Not added, and nothing of it is kept.\n"), "{}", person.heard);
    assert!(link.home.all().unwrap().is_empty());
    link.add("Me/Fort", &mut person).unwrap();
    for words in ["v1 from 2026-02-01, 3 files", "GitHub wrote down", "scanner found nothing", "1 program: Fort.exe", "MIT"] {
        assert!(person.heard.contains(words), "{words}\n{}", person.heard);
    }
    assert!(!person.heard.contains("safe"));
    let app = link.home.find_app("fort").unwrap();
    let level = || fs::read_to_string(link.home.page(&app).join("art").join("level.txt")).unwrap();
    assert_eq!(
        (app.ready.as_ref().unwrap().program.as_str(), app.day.as_str(), level().as_str()),
        ("Fort.exe", "2026-02-01", "level 1")
    );
    let listed = link.home.listed().unwrap().remove(0);
    assert!(listed.own_window && listed.keeps_running);
    assert_eq!(listed.icon.unwrap().size, 256);

    // It saves in the folder it was given, and also beside itself.
    let saved = link.home.saves(&app).join("own").join("saved");
    fs::create_dir_all(&saved).unwrap();
    fs::write(saved.join("town"), "mine").unwrap();
    fs::write(link.home.page(&app).join("settings.ini"), "loud").unwrap();
    link.update("fort", &mut person).unwrap();
    assert!(person.heard.ends_with("Fort is already the newest version, from 2026-02-01.\n"), "{}", person.heard);
    set(2, 7);
    person.answers = vec!["yes"];
    link.update("fort", &mut person).unwrap();
    set(3, 7);
    assert!(link.update("fort", &mut person).unwrap_err().to_string().contains("isn't what its maker put there"));
    assert_eq!(level(), "level 2");
    assert_eq!(fs::read_to_string(saved.join("town")).unwrap(), "mine");
    assert_eq!(fs::read_to_string(link.home.page(&app).join("settings.ini")).unwrap(), "loud");
    person.answers = vec!["delete"];
    link.remove("fort", &mut person).unwrap();
    assert!(link.home.all().unwrap().is_empty());
}

#[test]
fn what_an_update_refuses() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|left| left.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let link = link(folder.path());
    let mut person = Person::default();
    assert!(link.update("toy", &mut person).unwrap_err().to_string().contains("no app"));
    with_first(&link);
    assert!(link.add("Me/Toy", &mut person).unwrap_err().to_string().contains("already there"));
    link.update("toy", &mut person).unwrap();
    assert!(person.heard.contains("already the newest"), "{}", person.heard);
    // Someone else took the name.
    set(2, 8);
    assert!(link.update("toy", &mut person).unwrap_err().to_string().contains("another project"));
    set(2, 7);
    let window = link.home.while_open(&link.home.find_app("toy").unwrap()).unwrap();
    assert!(link.update("toy", &mut person).unwrap_err().to_string().contains("is open"));
    drop(window);
    let busy = link.home.while_busy().unwrap();
    assert!(link.update("toy", &mut person).unwrap_err().to_string().contains("busy"));
    drop(busy);
    assert_eq!(page(&link), "made 1");
}

#[test]
fn removing_asks_about_the_saves() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|left| left.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let link = link(folder.path());
    with_first(&link);
    let remove = |answer| {
        let mut person = Person { answers: vec![answer], ..Default::default() };
        link.remove("toy", &mut person).unwrap();
        person.heard
    };
    assert!(remove("").contains("hasn't saved anything"));
    draw(&link);
    for unclear in ["", "yes", "y", "remove"] {
        assert!(remove(unclear).contains("Nothing was removed"));
    }
    assert_eq!((page(&link), drawing(&link)), ("made 1".into(), "mine".into()));
    assert!(remove("Keep").contains("still here"));
    assert_eq!(drawing(&link), "mine");
    assert!(link.update("toy", &mut Person::default()).unwrap_err().to_string().contains("was removed"));
    assert!(remove("keep").contains("Nothing was removed"));
    assert_eq!(drawing(&link), "mine");
    assert!(remove("delete").contains("so is what it saved"));
    assert!(link.home.find_app("toy").is_err());
}

// Nobody is asked before it is added, because nothing in it runs.
#[test]
fn a_theme_goes_to_bombers_and_is_never_built() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|left| left.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let link = link(folder.path());
    let mut person = Person::default();
    set(1, 7);
    link.add("Me/omarchy-dusk-theme", &mut person).unwrap();
    assert!(person.heard.contains("in Bombers as dusk"), "{}", person.heard);
    set(2, 7);
    link.update("dusk", &mut person).unwrap();
    let own = folder.path().join("themes/dusk");
    let colours = fs::read_to_string(own.join("colors.toml")).unwrap();
    assert_eq!(colours, "background = \"#000002\"\nforeground = \"#ffffff\"\n");
    assert!(!own.join("install.sh").exists() && link.home.all().unwrap().is_empty());
    link.update("dusk", &mut person).unwrap();
    assert!(person.heard.contains("dusk is already the newest"));
    person.answers = vec!["no", "yes"];
    link.remove("dusk", &mut person).unwrap();
    assert!(own.exists());
    link.remove("dusk", &mut person).unwrap();
    assert!(!own.exists());
}

// Builds for real in the box, with the Node in Link's own folder, or it says that there is none. It takes half a minute:
// cargo test -p link -- --ignored
#[test]
#[ignore]
fn a_whole_life() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|left| left.into_inner());
    let own = Home::find().unwrap().tool("node", NODE);
    assert!(own.join("node.exe").is_file(), "this needs Node {NODE} in Link's own folder");
    let folder = tempfile::tempdir().unwrap();
    let link = link(folder.path());
    crate::build::copy(&own, &link.home.tool("node", NODE)).unwrap();
    let person = |answer| Person { answers: vec![answer], ..Default::default() };

    set(1, 7);
    let mut yes = person("yes");
    link.add("https://github.com/Me/Toy", &mut yes).unwrap();
    println!("{}", yes.heard);
    assert_eq!(page(&link), "made 1");
    assert_eq!(link.home.find_app("toy").unwrap().tools.unwrap(), [format!("node/{NODE}")]);
    draw(&link);

    set(2, 7);
    let mut no = person("no");
    link.update("toy", &mut no).unwrap();
    assert!(no.heard.contains("still there"));
    assert_eq!((page(&link), drawing(&link)), ("made 1".into(), "mine".into()));
    let mut yes = person("yes");
    link.update("toy", &mut yes).unwrap();
    println!("{}", yes.heard);
    assert_eq!((page(&link), drawing(&link)), ("made 2".into(), "mine".into()));
    assert_eq!(fs::read_to_string(link.home.apps().join("me-toy/licence/LICENSE.md")).unwrap(), "terms");

    set(3, 7);
    let error = format!("{:#}", link.update("toy", &mut person("yes")).unwrap_err());
    println!("{error}");
    assert!(error.contains("still there") && error.contains("failed (3)"));
    assert_eq!((page(&link), drawing(&link)), ("made 2".into(), "mine".into()));
    assert_eq!(link.home.find_app("toy").unwrap().day, "2026-01-02");

    link.remove("toy", &mut person("keep")).unwrap();
    assert!(!link.home.tools().exists() && !link.home.caches().exists());
    assert_eq!(drawing(&link), "mine");
    assert_eq!(fs::read_dir(folder.path().join("work")).unwrap().count(), 0);
}

// As above, for one that keeps running: what it says, where it can be reached, and that what it wrote among its own files
// survives.
#[test]
#[ignore]
fn a_whole_life_of_one_that_keeps_running() {
    use std::net::TcpStream;

    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|left| left.into_inner());
    let own = Home::find().unwrap().tool("node", NODE);
    assert!(own.join("node.exe").is_file(), "this needs Node {NODE} in Link's own folder");
    let folder = tempfile::tempdir().unwrap();
    let link = link(folder.path());
    crate::build::copy(&own, &link.home.tool("node", NODE)).unwrap();
    let person = |answer| Person { answers: vec![answer], ..Default::default() };
    let find = || link.home.find_app("board").unwrap();
    let start = || crate::run::start(&link.home, &find());
    let ask = |line: &Path, path: &str| {
        let heads = vec![("X-Own".to_string(), "mine".to_string())];
        let asked = window::Asked { method: "GET".into(), path: path.into(), heads, body: Vec::new() };
        window::Line::at(line).ask(&asked).map(|answer| String::from_utf8(answer.body).unwrap())
    };

    set(1, 7);
    let mut yes = person("yes");
    link.add("https://github.com/Me/Board", &mut yes).unwrap();
    println!("{}", yes.heard);
    assert!(yes.heard.contains("only its own window can reach it"));
    let listed = link.home.listed().unwrap();
    assert!(listed.len() == 1 && listed[0].keeps_running && listed[0].icon.is_none());
    // Building was part of how it starts, and it is done once.
    assert_eq!(find().start.unwrap().step.line, "node server.js");
    assert_eq!(fs::read_to_string(link.home.page(&find()).join("made.txt")).unwrap(), "once ");
    assert!(!link.home.has_saved(&find()));

    // Something else on this PC may have the port. Then it still has it, and it still isn't this.
    let port = || TcpStream::connect(("127.0.0.1", 3000)).is_ok();
    let before = port();
    let program = start().unwrap();
    assert_eq!(ask(&program.line, "/").unwrap(), "1 nothing 3000 127.0.0.1");
    assert_eq!(port(), before, "it can be reached from outside");
    assert_eq!(ask(&program.line, "/draw").unwrap(), "1 mine 3000 127.0.0.1");
    let line = program.line.clone();
    drop(program);
    assert!(ask(&line, "/").is_err());
    let program = start().unwrap();
    assert_ne!(program.line, line);
    assert_eq!(ask(&program.line, "/").unwrap(), "1 mine 3000 127.0.0.1");
    assert!(ask(&program.line, "/quit").is_err());
    program.finish().unwrap();

    set(2, 7);
    link.update("board", &mut person("yes")).unwrap();
    let program = start().unwrap();
    assert_eq!(ask(&program.line, "/").unwrap(), "2 mine 3000 127.0.0.1");
    drop(program);

    link.remove("board", &mut person("keep")).unwrap();
    assert!(!link.home.page(&find()).exists());
    crate::build::copy(&own, &link.home.tool("node", NODE)).unwrap();
    set(3, 7);
    link.add("Me/Board", &mut person("yes")).unwrap();
    let error = start().err().unwrap();
    println!("{error:#}");
    assert_eq!(error.to_string(), "Board stopped while it was starting (3)");
    assert!(format!("{error:#}").contains("no luck"));
    let kept = link.home.page(&find()).join("drawn/one.txt");
    assert_eq!(fs::read_to_string(kept).unwrap(), "mine");

    link.remove("board", &mut person("delete")).unwrap();
    assert_eq!(fs::read_dir(link.home.apps()).unwrap().count(), 0);
}

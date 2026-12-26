// What Bombers and Happy Mask ask of Link, asked the way they do: by running it.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use link::apps::App;
use link::get::Version;
use link::home::Home;
use window::{From, Holding};

fn bottle(home: &Path, says: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bottle"));
    command.env("LINK_HOME", home).env("BOMBERS_HOME", home.join("bombers")).args(says);
    command
}

#[test]
fn listed_and_held() {
    let folder = tempfile::tempdir().unwrap();
    let place = folder.path().join("home");
    let list = || {
        let done = bottle(&place, &["list", "--json"]).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        serde_json::from_slice::<serde_json::Value>(&done.stdout).unwrap()
    };
    assert_eq!(list(), serde_json::json!({ "apps": [] }));

    let home = Home::at(&place);
    let version = Version {
        repo: 7,
        owner: "Me".into(),
        name: "Art".into(),
        about: None,
        archived: false,
        commit: "1".into(),
        day: "2025-10-15".into(),
        folder: String::new(),
    };
    let (app, page) = (App::of(&version, &[], &[]), folder.path().join("made"));
    fs::create_dir(&page).unwrap();
    fs::write(page.join("index.html"), "one").unwrap();
    home.keep(&app, &page).unwrap();
    let art = serde_json::json!({
        "id": "me-art", "name": "Art", "owner": "Me", "day": "2025-10-15", "keeps_running": false, "own_window": false, "icon": null,
    });
    assert_eq!(list(), serde_json::json!({ "apps": [art] }));

    let mut holding = Holding::of(bottle(&place, &["hold", "me-art"])).unwrap();
    assert_eq!((holding.app().name.as_str(), &holding.app().from), ("Art", &From::Folder(home.page(&app))));
    assert!(!holding.has_ended());
    let (tell, hear) = std::sync::mpsc::channel();
    holding.when_ended(move || tell.send(()).unwrap());
    assert!(hear.recv_timeout(std::time::Duration::from_millis(300)).is_err());
    assert!(home.while_closed(&app).is_err(), "it could be changed while it is open");
    drop(holding);
    hear.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    home.while_alone(&app, std::time::Duration::from_secs(10)).unwrap();

    // Nobody reads what it says any more, as when Bombers was closed meanwhile.
    let mut alone = bottle(&place, &["hold", "me-art"]);
    alone.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = alone.spawn().unwrap();
    drop((child.stdout.take(), child.stderr.take()));
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    let error = Holding::of(bottle(&place, &["hold", "gone"])).err().unwrap();
    assert_eq!(error.to_string(), "there is no app called gone");
}

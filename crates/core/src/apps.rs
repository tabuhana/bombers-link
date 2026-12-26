// The apps Link looks after. Each has a folder with its finished page, what it saves, and where it came from.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::address::Address;
use crate::build::{Start, Times, copy, files};
use crate::files::Files;
use crate::get::Version;
use crate::home::Home;
use crate::icon::{self, Drawn, Icon};
use crate::theme::is_licence;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct App {
    // Such as `jvalen-pixel-art-react`. Also the name of its folder.
    pub id: String,
    pub name: String,
    pub owner: String,
    pub commit: String,
    pub day: String,
    // A folder in the repo, when the link was to one.
    pub folder: String,
    // GitHub's own number for the repo. A name can be given to another project later, and a number can't.
    #[serde(default)]
    pub repo: u64,
    // What came after the repo in its link, such as a branch. Updates come from there too.
    #[serde(default)]
    pub rest: Vec<String>,
    // Such as `node/16.20.2`. Apps from before this was written down don't say.
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub licence: Option<String>,
    // For one that keeps running while it is open. The others are only a page.
    #[serde(default)]
    pub start: Option<Start>,
    // For a program its maker had already built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
    #[serde(default, skip_serializing_if = "Icon::is_not_looked_for")]
    pub icon: Icon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    // The one that starts it, from the top of its folder.
    pub program: String,
    // What its maker calls this version, such as `v1.0.1`.
    pub release: String,
    // Of what was downloaded.
    pub fingerprint: String,
}

// What another program gets to know about an app, such as Bombers for its menu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub day: String,
    pub keeps_running: bool,
    // It can't be in a pane, because it opens a window itself.
    pub own_window: bool,
    pub icon: Option<Shown>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub file: PathBuf,
    pub size: u32,
}

impl App {
    pub fn of(version: &Version, rest: &[String], tools: &[String]) -> Self {
        let mut id = format!("{}-{}", version.owner, version.name);
        if !version.folder.is_empty() {
            id = format!("{id}-{}", version.folder);
        }
        let id = id.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        Self {
            id,
            name: version.name.clone(),
            owner: version.owner.clone(),
            commit: version.commit.clone(),
            day: version.day.clone(),
            folder: version.folder.clone(),
            repo: version.repo,
            rest: rest.into(),
            tools: Some(tools.into()),
            licence: None,
            start: None,
            ready: None,
            icon: Icon::default(),
        }
    }

    pub fn address(&self) -> Address {
        Address { owner: self.owner.clone(), name: self.name.clone(), rest: self.rest.clone() }
    }

    // Not only a page: something of it runs while it is open.
    pub fn keeps_running(&self) -> bool {
        self.start.is_some() || self.ready.is_some()
    }

    // What its box is called. Windows takes no more than 64 letters, and two apps never share a box.
    pub fn box_name(&self) -> String {
        let name = format!("bombers-link.{}", self.id);
        if name.len() <= 64 {
            return name;
        }
        let print: String = Sha256::digest(&self.id).iter().take(8).map(|byte| format!("{byte:02x}")).collect();
        format!("{}.{print}", &name[..47])
    }
}

// In the folder of an app that keeps running: when each file was last changed as Link put it there. The rest is the app's
// own doing, and that is what it saved.
const PUT: &str = ".bombers-link.json";

impl Home {
    fn app(&self, id: &str) -> PathBuf {
        self.apps().join(id)
    }

    pub fn page(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("page")
    }

    // Never touched by anything but the app itself, unless the person says to delete it.
    pub fn saves(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("saves")
    }

    // What it says while it runs.
    pub fn says(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("says.txt")
    }

    // Not when it was removed and only what it saved is still here.
    pub fn is_there(&self, app: &App) -> bool {
        let page = self.page(app);
        if app.keeps_running() { page.join(PUT).is_file() } else { page.join("index.html").is_file() }
    }

    // What an app wrote in its own folder, for when that folder is taken away.
    fn kept(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("kept")
    }

    // The files in its folder that it made or changed itself.
    fn made(&self, app: &App) -> Result<Vec<String>> {
        let page = self.page(app);
        if !page.join(PUT).exists() {
            return Ok(Vec::new());
        }
        let put: Times = serde_json::from_str(&fs::read_to_string(page.join(PUT))?)
            .with_context(|| format!("what {} saved can't be told from the rest of it", app.name))?;
        let now = files(&page)?.into_iter().filter(|(name, at)| name != PUT && put.get(name) != Some(at));
        Ok(now.map(|(name, _)| name).collect())
    }

    // Done again it only writes the newest over what is there, so nothing is lost when it is broken off.
    fn set_aside(&self, app: &App) -> Result<()> {
        bring(&self.page(app), &self.made(app)?, &self.kept(app))
    }

    pub fn has_saved(&self, app: &App) -> bool {
        let has = |folder| fs::read_dir(folder).is_ok_and(|mut saved| saved.next().is_some());
        // One that can't be told counts, so that nobody hears there is nothing to lose.
        has(self.saves(app)) || has(self.kept(app)) || self.made(app).map_or(true, |made| !made.is_empty())
    }

    // Held while the app is open. More than one window may.
    pub fn while_open(&self, app: &App) -> Result<File> {
        let file = self.lock(&app.id)?;
        file.try_lock_shared()
            .with_context(|| format!("{} is being updated or removed. Try again when that's done", app.name))?;
        Ok(file)
    }

    // Held while the app is changed, so that nothing is taken away under an open window.
    pub fn while_closed(&self, app: &App) -> Result<File> {
        let file = self.lock(&app.id)?;
        file.try_lock()
            .with_context(|| format!("{} is open. Close its window first, so that nothing you made is lost", app.name))?;
        Ok(file)
    }

    // As above, for one that may only be open once. One that was just closed is still busy saving for a moment.
    pub fn while_alone(&self, app: &App, patience: Duration) -> Result<File> {
        let began = Instant::now();
        loop {
            match self.while_closed(app) {
                Err(_) if began.elapsed() < patience => thread::sleep(Duration::from_millis(100)),
                done => return done,
            }
        }
    }

    // Held while anything is added, updated or removed: they share tools and can't tidy up under each other.
    pub fn while_busy(&self) -> Result<File> {
        let file = self.lock("link itself")?;
        file.try_lock().context("Link is still busy with another app. Try again when that's done")?;
        Ok(file)
    }

    fn lock(&self, name: &str) -> Result<File> {
        let folder = self.locks();
        fs::create_dir_all(&folder)?;
        Ok(File::options().create(true).truncate(false).write(true).open(folder.join(name))?)
    }

    // Puts a finished page in place of the one that was there. What the app saved stays as it is.
    pub fn keep(&self, app: &App, page: &Path) -> Result<()> {
        let new = self.app(&app.id).join("page.new");
        clear(&new)?;
        copy(page, &new)?;
        if !new.join("index.html").is_file() {
            bail!("the finished page has no first page");
        }
        self.put(app, &new)
    }

    // The same for one that keeps running. All of it is moved, because it needs its packages too, and what it wrote in its
    // own folder before is in the new one.
    pub fn keep_program(&self, app: &App, made: &Path, times: &Times) -> Result<()> {
        let new = self.app(&app.id).join("page.new");
        clear(&new)?;
        fs::create_dir_all(self.app(&app.id))?;
        aside(made, &new).context("the finished app couldn't be moved")?;
        no_links(&new)?;
        self.set_aside(app)?;
        let kept = self.kept(app);
        if kept.exists() {
            bring(&kept, Files::open(&kept)?.names(), &new)?;
        }
        fs::write(new.join(PUT), serde_json::to_string(times)?)?;
        self.put(app, &new)?;
        clear(&kept)
    }

    fn put(&self, app: &App, new: &Path) -> Result<()> {
        self.set_aside(app)?;
        let folder = self.app(&app.id);
        let (now, old) = (folder.join("page"), folder.join("page.old"));
        clear(&old)?;
        if now.exists() {
            aside(&now, &old).context("the version that was there couldn't be put aside")?;
        }
        if let Err(error) = aside(new, &now) {
            let _ = aside(&old, &now);
            return Err(error).context("the finished page couldn't be put in place");
        }
        self.write_down(app)?;
        clear(&old)
    }

    fn write_down(&self, app: &App) -> Result<()> {
        // Whole or not at all: without it the app is gone from the list.
        let folder = self.app(&app.id);
        let new = folder.join("app.json.new");
        fs::write(&new, serde_json::to_string_pretty(app)?)?;
        Ok(fs::rename(new, folder.join("app.json"))?)
    }

    fn icon(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("icon.png")
    }

    // Its own picture, or none when it has none any more.
    pub fn keep_icon(&self, app: &App, drawn: Option<&Drawn>) -> Result<()> {
        let file = self.icon(app);
        match drawn {
            Some(drawn) => Ok(fs::write(file, &drawn.png)?),
            None if file.exists() => Ok(fs::remove_file(file)?),
            None => Ok(()),
        }
    }

    // The apps that can be opened.
    pub fn listed(&self) -> Result<Vec<Listed>> {
        let mut apps: Vec<_> = self.all()?.into_iter().filter(|app| self.is_there(app)).collect();
        if apps.iter().any(|app| app.icon.is_not_looked_for()) {
            // While Link is busy with one of them it can wait for the next time.
            if let Ok(_busy) = self.while_busy() {
                for app in apps.iter_mut().filter(|app| app.icon.is_not_looked_for()) {
                    let drawn = match &app.ready {
                        Some(ready) => icon::of_program(&self.page(app).join(&ready.program)),
                        None => icon::find(&self.page(app), app.start.is_some()),
                    };
                    app.icon = Icon::of(drawn.as_ref());
                    self.keep_icon(app, drawn.as_ref())?;
                    self.write_down(app)?;
                }
            }
        }
        let shown = |app: &App| {
            let (Icon::Size(size), file) = (app.icon, self.icon(app)) else { return None };
            file.is_file().then_some(Shown { file, size })
        };
        let listed = apps.into_iter().map(|app| Listed {
            icon: shown(&app),
            keeps_running: app.keeps_running(),
            own_window: app.ready.is_some(),
            id: app.id,
            name: app.name,
            owner: app.owner,
            day: app.day,
        });
        Ok(listed.collect())
    }

    // Its maker's terms stay with it, whatever becomes of the rest.
    pub fn keep_licence(&self, app: &App, repo: &Path) -> Result<()> {
        let to = self.app(&app.id).join("licence");
        clear(&to)?;
        for entry in fs::read_dir(repo)? {
            let entry = entry?;
            if is_licence(&entry.file_name().to_string_lossy()) && entry.file_type()?.is_file() {
                fs::create_dir_all(&to)?;
                fs::copy(entry.path(), to.join(entry.file_name()))?;
            }
        }
        Ok(())
    }

    // Takes its page away, and what it saved only when the person said so.
    pub fn remove(&self, app: &App, saves_too: bool) -> Result<()> {
        let folder = self.app(&app.id);
        if saves_too || !self.has_saved(app) {
            // First aside in one move. If something still has it open nothing has been lost yet.
            let gone = folder.with_file_name(format!("{}.gone", app.id));
            clear(&gone)?;
            aside(&folder, &gone).with_context(|| format!("{} couldn't be removed, and is still all there", app.name))?;
            return clear(&gone);
        }
        self.set_aside(app)?;
        let gone = folder.join("page.gone");
        clear(&gone)?;
        aside(&self.page(app), &gone).with_context(|| format!("{} couldn't be removed, and is still all there", app.name))?;
        for left in [gone, folder.join("licence"), folder.join("page.new"), folder.join("page.old")] {
            clear(&left)?;
        }
        for left in [self.says(app), self.icon(app)] {
            if left.exists() {
                fs::remove_file(left)?;
            }
        }
        Ok(())
    }

    // Tools that no app uses any more. An app that doesn't say which it uses keeps them all.
    pub fn tidy(&self) -> Result<()> {
        let apps: Vec<_> = self.all()?.into_iter().filter(|app| self.is_there(app)).collect();
        if apps.is_empty() {
            clear(&self.tools())?;
            return clear(&self.caches());
        }
        let Some(used) = apps.iter().map(|app| app.tools.as_deref()).collect::<Option<Vec<_>>>() else { return Ok(()) };
        let nodes = self.tools().join("node");
        if nodes.is_dir() {
            for entry in fs::read_dir(nodes)? {
                let entry = entry?;
                let name = format!("node/{}", entry.file_name().to_string_lossy());
                if !used.iter().any(|tools| tools.contains(&name)) {
                    clear(&entry.path())?;
                }
            }
        }
        Ok(())
    }

    // Also the ones that were removed, as long as what they saved is here.
    pub fn all(&self) -> Result<Vec<App>> {
        if !self.apps().is_dir() {
            return Ok(Vec::new());
        }
        let mut all = Vec::new();
        for entry in fs::read_dir(self.apps())? {
            let folder = entry?.path();
            let about = folder.join("app.json");
            if !about.is_file() || folder.extension().is_some() {
                continue;
            }
            let app: App = serde_json::from_str(&fs::read_to_string(&about)?)
                .with_context(|| format!("{} can't be read", about.display()))?;
            // Everything about an app is done in the folder its name points at, so it has to be this one.
            if folder.file_name().is_none_or(|name| name != app.id.as_str()) {
                bail!("{} is about another app", about.display());
            }
            all.push(app);
        }
        all.sort_by(|one: &App, other| one.id.cmp(&other.id));
        Ok(all)
    }

    // By its whole name or its short one.
    pub fn find_app(&self, wanted: &str) -> Result<App> {
        let wanted = wanted.to_lowercase();
        let mut found = self.all()?.into_iter().filter(|app| app.id == wanted || app.name.to_lowercase() == wanted);
        match (found.next(), found.next()) {
            (Some(app), None) => Ok(app),
            (None, _) => bail!("there is no app called {wanted}"),
            (Some(one), Some(other)) => bail!("two are called that: {} and {}", one.id, other.id),
        }
    }
}

// Another program can take a moment to let go of a file, such as the web view after its window has closed.
pub fn aside(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..20 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    fs::rename(from, to)
}

// Copies these files, and puts each in the same place there.
fn bring(from: &Path, names: &[String], to: &Path) -> Result<()> {
    for name in names {
        let place = |folder: &Path| name.split('/').fold(folder.to_path_buf(), |path, step| path.join(step));
        let to = place(to);
        fs::create_dir_all(to.parent().context("a file has a folder")?)?;
        fs::copy(place(from), &to).with_context(|| format!("{name} couldn't be brought along"))?;
    }
    Ok(())
}

// Takes away every shortcut a build may have made. They could lead out of the folder.
fn no_links(folder: &Path) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            // Only the shortcut goes, and what it leads to stays.
            fs::remove_dir(entry.path()).or_else(|_| fs::remove_file(entry.path()))?;
        } else if kind.is_dir() {
            no_links(&entry.path())?;
        }
    }
    Ok(())
}

pub fn clear(folder: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder).with_context(|| format!("{} couldn't be taken away", folder.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(owner: &str, commit: &str) -> App {
        let version = Version {
            repo: 7,
            owner: owner.into(),
            name: "Art.App".into(),
            about: None,
            archived: false,
            commit: commit.into(),
            day: "2025-10-15".into(),
            folder: String::new(),
        };
        App::of(&version, &[], &[format!("node/{commit}")])
    }

    // A home with one app in it that has saved something, and the page it was made from.
    fn home(folder: &Path) -> (Home, PathBuf) {
        let (home, page) = (Home::at(&folder.join("home")), folder.join("made"));
        fs::create_dir(&page).unwrap();
        fs::write(page.join("index.html"), "one").unwrap();
        fs::write(page.join("old.js"), "").unwrap();
        home.keep(&app("Me", "1"), &page).unwrap();
        fs::create_dir(home.saves(&app("Me", "1"))).unwrap();
        fs::write(home.saves(&app("Me", "1")).join("drawing"), "mine").unwrap();
        (home, page)
    }

    fn drawing(home: &Home) -> Option<String> {
        fs::read_to_string(home.saves(&app("Me", "1")).join("drawing")).ok()
    }

    #[test]
    fn a_new_version_leaves_the_saves_alone() {
        let folder = tempfile::tempdir().unwrap();
        let (home, page) = home(folder.path());
        let one = app("Me", "1");
        fs::write(page.join("index.html"), "two").unwrap();
        fs::remove_file(page.join("old.js")).unwrap();
        home.keep(&app("Me", "2"), &page).unwrap();
        assert_eq!(fs::read_to_string(home.page(&one).join("index.html")).unwrap(), "two");
        assert!(!home.page(&one).join("old.js").exists());
        assert_eq!(drawing(&home).unwrap(), "mine");
        assert_eq!(home.all().unwrap(), [app("Me", "2")]);
        // One that isn't whole doesn't take the place of one that is.
        fs::remove_file(page.join("index.html")).unwrap();
        assert!(home.keep(&app("Me", "3"), &page).is_err());
        assert!(home.is_there(&one));
        assert_eq!(home.all().unwrap(), [app("Me", "2")]);
    }

    // It writes among its own files, and only those are its doing.
    #[test]
    fn what_a_running_app_wrote_comes_along() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(&folder.path().join("home"));
        let step = crate::script::Step { line: "node a.js".into(), settings: Vec::new() };
        let one = App { start: Some(Start { folder: String::new(), step }), ..app("Me", "1") };
        let version = |text: &str| {
            let made = folder.path().join("made");
            fs::create_dir_all(made.join("node_modules/x")).unwrap();
            for name in ["a.js", "data.json", "node_modules/x/x.js"] {
                fs::write(made.join(name), text).unwrap();
            }
            let times = files(&made).unwrap();
            home.keep_program(&one, &made, &times)
        };
        version("one").unwrap();
        let read = |name: &str| fs::read_to_string(home.page(&one).join(name)).unwrap();
        assert!(home.is_there(&one) && !home.has_saved(&one));
        thread::sleep(Duration::from_millis(20));
        fs::write(home.page(&one).join("data.json"), "mine").unwrap();
        fs::create_dir(home.page(&one).join("drawn")).unwrap();
        fs::write(home.page(&one).join("drawn/b.json"), "a drawing").unwrap();
        assert!(home.has_saved(&one));
        for _ in 0..2 {
            version("two").unwrap();
            assert_eq!((read("a.js"), read("node_modules/x/x.js")), ("two".into(), "two".into()));
            assert_eq!((read("data.json"), read("drawn/b.json")), ("mine".into(), "a drawing".into()));
        }
        home.remove(&one, false).unwrap();
        assert!(!home.is_there(&one) && !home.page(&one).exists() && home.has_saved(&one));
        version("three").unwrap();
        assert_eq!((read("a.js"), read("data.json"), read("drawn/b.json")), ("three".into(), "mine".into(), "a drawing".into()));
        home.remove(&one, true).unwrap();
        assert_eq!(fs::read_dir(home.apps()).unwrap().count(), 0);
    }

    #[test]
    fn an_app_is_found_by_name() {
        let folder = tempfile::tempdir().unwrap();
        let (home, page) = home(folder.path());
        assert_eq!(home.find_app("art.app").unwrap().id, "me-art-app");
        home.keep(&app("You", "1"), &page).unwrap();
        assert!(home.find_app("art.app").is_err() && home.find_app("other").is_err());
        assert_eq!(home.find_app("you-art-app").unwrap().owner, "You");
    }

    #[test]
    fn removing_keeps_the_saves_until_told_otherwise() {
        let folder = tempfile::tempdir().unwrap();
        let (home, page) = home(folder.path());
        let one = app("Me", "1");
        home.remove(&one, false).unwrap();
        assert!(!home.is_there(&one) && !home.page(&one).exists());
        assert_eq!(drawing(&home).unwrap(), "mine");
        // Added again, it finds them back.
        home.keep(&one, &page).unwrap();
        assert!(home.is_there(&one) && home.has_saved(&one));
        home.remove(&one, true).unwrap();
        assert_eq!(home.all().unwrap(), []);
        assert_eq!(fs::read_dir(home.apps()).unwrap().count(), 0);
    }

    #[test]
    fn nothing_is_lost_when_something_still_has_it_open() {
        let folder = tempfile::tempdir().unwrap();
        let (home, _) = home(folder.path());
        let one = app("Me", "1");
        let held = File::open(home.saves(&one).join("drawing")).unwrap();
        assert!(home.remove(&one, true).is_err());
        assert!(home.is_there(&one));
        drop(held);
        assert_eq!(drawing(&home).unwrap(), "mine");
    }

    #[test]
    fn an_open_app_is_not_changed() {
        let folder = tempfile::tempdir().unwrap();
        let (home, _) = home(folder.path());
        let one = app("Me", "1");
        let windows = (home.while_open(&one).unwrap(), home.while_open(&one).unwrap());
        assert!(home.while_closed(&one).unwrap_err().to_string().contains("is open"));
        drop(windows);
        let changing = home.while_closed(&one).unwrap();
        assert!(home.while_open(&one).is_err());
        assert!(home.while_open(&app("You", "1")).is_ok());
        drop(changing);
        assert!(home.while_open(&one).is_ok());
    }

    #[test]
    fn every_app_has_a_box_of_its_own() {
        let named = |id: String| App { id, ..app("Me", "1") }.box_name();
        assert_eq!(named("me-art".into()), "bombers-link.me-art");
        let long = "a".repeat(80);
        let (one, two) = (named(format!("{long}-one")), named(format!("{long}-two")));
        assert!(one != two && one.len() == 64 && two.len() == 64);
    }

    // One from before Link looked for pictures gets its own when somebody asks.
    #[test]
    fn what_bombers_gets_to_know() {
        let folder = tempfile::tempdir().unwrap();
        let (home, page) = home(folder.path());
        let one = app("Me", "1");
        assert!(!fs::read_to_string(home.app(&one.id).join("app.json")).unwrap().contains("icon"));
        let listed = Listed {
            id: one.id.clone(),
            name: "Art.App".into(),
            owner: "Me".into(),
            day: "2025-10-15".into(),
            keeps_running: false,
            own_window: false,
            icon: None,
        };
        let busy = home.while_busy().unwrap();
        assert_eq!(home.listed().unwrap(), std::slice::from_ref(&listed));
        assert!(home.find_app(&one.id).unwrap().icon.is_not_looked_for());
        drop(busy);
        assert_eq!(home.listed().unwrap(), std::slice::from_ref(&listed));
        assert_eq!(home.find_app(&one.id).unwrap().icon, Icon::None);

        image::RgbaImage::from_pixel(20, 20, image::Rgba([9; 4])).save(page.join("favicon.ico")).unwrap();
        home.keep(&one, &page).unwrap();
        let shown = home.listed().unwrap().remove(0);
        let file = home.app(&one.id).join("icon.png");
        assert_eq!(shown, Listed { icon: Some(Shown { file: file.clone(), size: 20 }), ..listed });
        let said = serde_json::to_value(&shown).unwrap();
        assert_eq!((said["icon"]["size"].as_u64(), said["keeps_running"].as_bool()), (Some(20), Some(false)));

        home.remove(&one, false).unwrap();
        assert!(!file.exists() && home.listed().unwrap().is_empty());
    }

    #[test]
    fn only_tools_that_nobody_uses_go() {
        let folder = tempfile::tempdir().unwrap();
        let (home, page) = home(folder.path());
        let nodes = |versions: &[&str]| versions.iter().for_each(|one| fs::create_dir_all(home.tool("node", one)).unwrap());
        let left = || {
            let mut left: Vec<_> = ["1", "2", "3"].into_iter().filter(|one| home.tool("node", one).exists()).collect();
            left.sort();
            left
        };
        home.keep(&app("You", "2"), &page).unwrap();
        nodes(&["1", "2", "3"]);
        home.keep(&App { tools: None, ..app("They", "3") }, &page).unwrap();
        home.tidy().unwrap();
        assert_eq!(left(), ["1", "2", "3"]);
        home.remove(&app("They", "3"), true).unwrap();
        home.tidy().unwrap();
        assert_eq!(left(), ["1", "2"]);
        home.remove(&app("Me", "1"), false).unwrap();
        home.tidy().unwrap();
        assert_eq!(left(), ["2"]);
        home.remove(&app("You", "2"), true).unwrap();
        home.tidy().unwrap();
        assert!(!home.tools().exists());
        assert_eq!(drawing(&home).unwrap(), "mine");
    }

    #[test]
    fn a_folder_that_says_it_is_another_app_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let (home, _) = home(folder.path());
        let about = home.apps().join("me-art-app/app.json");
        let text = fs::read_to_string(&about).unwrap();
        fs::write(&about, text.replace("me-art-app", "../made")).unwrap();
        assert!(home.find_app("art.app").is_err());
        // From before some of it was written down.
        let old = r#"{"id":"me-art-app","name":"Art.App","owner":"Me","commit":"1","day":"","folder":""}"#;
        fs::write(&about, old).unwrap();
        assert_eq!(home.find_app("art.app").unwrap().tools, None);
    }
}

// The apps Link looks after. Each has a folder with its finished page, what it saves, and where it came from.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::build::copy;
use crate::get::Version;
use crate::home::Home;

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
}

impl App {
    pub fn of(version: &Version) -> Self {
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
        }
    }

    // What its box is called. Windows takes no more than 64 letters.
    pub fn box_name(&self) -> String {
        format!("bombers-link.{}", self.id).chars().take(64).collect()
    }
}

impl Home {
    fn app(&self, id: &str) -> PathBuf {
        self.apps().join(id)
    }

    pub fn page(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("page")
    }

    // Never touched by anything but the app itself.
    pub fn saves(&self, app: &App) -> PathBuf {
        self.app(&app.id).join("saves")
    }

    // Puts a finished page in place of the one that was there. What the app saved stays as it is.
    pub fn keep(&self, app: &App, page: &Path) -> Result<()> {
        let folder = self.app(&app.id);
        let (new, now, old) = (folder.join("page.new"), folder.join("page"), folder.join("page.old"));
        for left in [&new, &old] {
            if left.exists() {
                fs::remove_dir_all(left)?;
            }
        }
        copy(page, &new)?;
        if !new.join("index.html").is_file() {
            bail!("the finished page has no first page");
        }
        if now.exists() {
            fs::rename(&now, &old)?;
        }
        fs::rename(&new, &now).context("the finished page couldn't be put in place")?;
        fs::write(folder.join("app.json"), serde_json::to_string_pretty(app)?)?;
        if old.exists() {
            fs::remove_dir_all(old)?;
        }
        Ok(())
    }

    pub fn all(&self) -> Result<Vec<App>> {
        if !self.apps().is_dir() {
            return Ok(Vec::new());
        }
        let mut all = Vec::new();
        for entry in fs::read_dir(self.apps())? {
            let about = entry?.path().join("app.json");
            if about.is_file() {
                all.push(
                    serde_json::from_str(&fs::read_to_string(&about)?)
                        .with_context(|| format!("{} can't be read", about.display()))?,
                );
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn app(owner: &str, commit: &str) -> App {
        App::of(&Version {
            owner: owner.into(),
            name: "Art.App".into(),
            about: None,
            archived: false,
            commit: commit.into(),
            day: "2025-10-15".into(),
            folder: String::new(),
        })
    }

    #[test]
    fn a_new_version_leaves_the_saves_alone() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(&folder.path().join("home"));
        assert_eq!(home.all().unwrap(), []);
        let page = folder.path().join("made");
        fs::create_dir(&page).unwrap();
        assert!(home.keep(&app("Me", "1"), &page).is_err());
        fs::write(page.join("index.html"), "one").unwrap();
        fs::write(page.join("old.js"), "").unwrap();
        let one = app("Me", "1");
        home.keep(&one, &page).unwrap();
        fs::create_dir(home.saves(&one)).unwrap();
        fs::write(home.saves(&one).join("drawing"), "mine").unwrap();
        fs::write(page.join("index.html"), "two").unwrap();
        fs::remove_file(page.join("old.js")).unwrap();
        home.keep(&app("Me", "2"), &page).unwrap();
        assert_eq!(fs::read_to_string(home.page(&one).join("index.html")).unwrap(), "two");
        assert!(!home.page(&one).join("old.js").exists());
        assert_eq!(fs::read_to_string(home.saves(&one).join("drawing")).unwrap(), "mine");
        assert_eq!(home.all().unwrap(), [app("Me", "2")]);
    }

    #[test]
    fn an_app_is_found_by_name() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path());
        let page = folder.path().join("made");
        fs::create_dir(&page).unwrap();
        fs::write(page.join("index.html"), "").unwrap();
        home.keep(&app("Me", "1"), &page).unwrap();
        assert_eq!(home.find_app("art.app").unwrap().id, "me-art-app");
        home.keep(&app("You", "1"), &page).unwrap();
        assert!(home.find_app("art.app").is_err() && home.find_app("other").is_err());
        assert_eq!(home.find_app("you-art-app").unwrap().owner, "You");
    }
}

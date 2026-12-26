// What Link has to change in some projects before they work here. Always one small thing in one file, and the person is
// told before they say yes.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

pub struct Recipe {
    // GitHub's own number for the repo, so another one that takes its name isn't changed.
    repo: u64,
    file: &'static str,
    from: &'static str,
    to: &'static str,
    pub why: &'static str,
}

const ALL: &[Recipe] = &[
    // cracker0dks/whiteboard
    Recipe {
        repo: 120782381,
        file: "config.default.yml",
        from: "enableFileDatabase: false",
        to: "enableFileDatabase: true",
        why: "It forgets what you draw when it closes. Link switches on its own setting that keeps it.",
    },
];

// What some finished programs have to be told when they start, in place of a file that is changed.
pub struct Told {
    repo: u64,
    // `SAVES` is where the folder for its saves goes.
    words: &'static [&'static str],
    pub why: &'static str,
}

const TOLD: &[Told] = &[
    // SamG-Coder/hearth-and-levy
    Told {
        repo: 1502598388,
        words: &["--data", "SAVES"],
        why: "In the box it can't find where programs usually save. Link tells it where, with a setting of its own.",
    },
];

pub fn told(repo: u64) -> Option<&'static Told> {
    TOLD.iter().find(|one| one.repo == repo)
}

impl Told {
    pub fn words(&self, saves: &Path) -> Vec<OsString> {
        self.words.iter().map(|word| if *word == "SAVES" { saves.into() } else { word.into() }).collect()
    }
}

pub fn of(repo: u64) -> impl Iterator<Item = &'static Recipe> {
    ALL.iter().filter(move |one| one.repo == repo)
}

impl Recipe {
    pub fn follow(&self, project: &Path) -> Result<()> {
        let file = project.join(self.file);
        let text = fs::read_to_string(&file).unwrap_or_default();
        // A newer version may do it another way, and then a guess could lose what the person made.
        if text.matches(self.from).count() != 1 {
            bail!("{} isn't the way Link knows it any more, so Link can't change what it has to", self.file);
        }
        Ok(fs::write(file, text.replace(self.from, self.to))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_thing_is_changed_or_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let recipe = of(120782381).next().unwrap();
        let file = folder.path().join(recipe.file);
        assert!(recipe.follow(folder.path()).is_err());
        fs::write(&file, "a: 1\nenableFileDatabase: false\n").unwrap();
        recipe.follow(folder.path()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "a: 1\nenableFileDatabase: true\n");
        assert!(recipe.follow(folder.path()).is_err());
        assert_eq!(of(7).count(), 0);
    }

    #[test]
    fn it_is_told_where_to_save() {
        let words = told(1502598388).unwrap().words(Path::new("C:/a b"));
        assert_eq!(words, ["--data", "C:/a b"]);
        assert!(told(7).is_none());
    }
}

// Is there anything harmful in it? Still only from its files: nothing has run.

use std::path::Path;
use std::thread;

use anyhow::Result;

use crate::files::Files;
use crate::inside::{self, Inside};
use crate::kind::{Language, Part};
use crate::known::{Known, KnownList};
use crate::lists::{self, Listed};
use crate::look::{Look, What, look};
use crate::scanner::{Scan, scan};

pub struct Check {
    pub scan: Scan,
    pub packages: Packages,
    pub inside: Inside,
}

#[derive(Debug, Default)]
pub struct Packages {
    pub looked_up: LookedUp,
    // Packages of its own choosing from other places, which no list knows.
    pub elsewhere: Vec<(String, String)>,
    // Packages that want to run something when they are installed.
    pub run: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub enum LookedUp {
    #[default]
    NothingToAsk,
    Done(Known),
    // It has packages, and doesn't say which versions. That is only known once they have been got.
    NotExact,
    NotDone(String),
}

impl Check {
    // Something in it is known to do harm.
    pub fn is_harmful(&self) -> bool {
        matches!(self.scan, Scan::Found(_))
            || matches!(&self.packages.looked_up, LookedUp::Done(known) if !known.harmful.is_empty())
    }
}

pub fn check(folder: &Path, within: &str, known: &KnownList) -> Result<(Look, Check)> {
    thread::scope(|scope| {
        let scanning = scope.spawn(|| scan(folder));
        let look = look(folder, within)?;
        let files = Files::open(folder)?;
        let inside = inside::find(&files);
        let packages = match &look.what {
            What::Known(what) => packages(&files, &what.part, what.needs.packages.is_some(), known),
            What::Unknown(_) => Packages::default(),
        };
        let scan = scanning.join().unwrap_or_else(|_| Scan::NotDone("Windows' scanner couldn't be used".into()));
        Ok((look, Check { scan, packages, inside }))
    })
}

fn packages(files: &Files, part: &Part, has_some: bool, known: &KnownList) -> Packages {
    let Some(language) = part.language else { return Packages::default() };
    let tools: &[&str] = match language {
        Language::JavaScript => &["npm", "pnpm", "yarn", "bun"],
        Language::Python => &["uv", "poetry", "pdm"],
        Language::Rust => &["cargo"],
    };
    let Some(all) = lists::find(files, &part.folder, tools).and_then(|list| list.packages) else {
        return Packages { looked_up: if has_some { LookedUp::NotExact } else { LookedUp::NothingToAsk }, ..Packages::default() };
    };
    let looked_up = match known.look_up(language, &all) {
        Ok(known) if known.asked == 0 => LookedUp::NothingToAsk,
        Ok(known) => LookedUp::Done(known),
        Err(error) => LookedUp::NotDone(format!("{error:#}")),
    };
    let mut run: Vec<_> = all.iter().filter(|one| one.runs).map(|one| one.name.clone()).collect();
    run.sort();
    run.dedup();
    let elsewhere = |one: &Listed| Some((one.name.clone(), one.elsewhere.clone()?));
    Packages { looked_up, elsewhere: all.iter().filter_map(elsewhere).collect(), run }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;
    use crate::known::tests::known_list;

    const LIST: &str = r#"{"packages":{"":{},"node_modules/a":{"version":"1.0.0","hasInstallScript":true},
        "node_modules/b":{"version":"1.0.0","resolved":"git+https://x.example/b.git"}}}"#;

    #[test]
    fn a_whole_check() {
        let bad = LIST.replace("node_modules/a", "node_modules/bad");
        for (list, harmful) in [(LIST, false), (bad.as_str(), true)] {
            let (folder, _) = project(&[("package.json", r#"{"dependencies":{"react":"19"}}"#), ("package-lock.json", list)]);
            let (_, check) = check(folder.path(), "", &known_list()).unwrap();
            assert_eq!((check.scan.clone(), check.is_harmful()), (Scan::Clean, harmful));
            assert_eq!((check.packages.elsewhere.len(), check.packages.run.len()), (1, 1));
        }
    }

    #[test]
    fn without_exact_versions_it_says_so() {
        let (folder, _) = project(&[("package.json", r#"{"dependencies":{"react":"19"}}"#)]);
        let (_, check) = check(folder.path(), "", &known_list()).unwrap();
        assert_eq!(check.packages.looked_up, LookedUp::NotExact);
    }
}

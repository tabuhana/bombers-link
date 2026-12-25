// Builds a project in a closed box, and finds the finished page, or how to start it when it keeps running. This is the
// first time anything of it runs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{env, io};

use anyhow::{Context, Result, bail};
use closed::{Closed, Ended};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::files::{Files, join};
use crate::gather::Gathered;
use crate::home::Home;
use crate::{packages, recipes, script};

const LONGEST: Duration = Duration::from_secs(15 * 60);

// GitHub gives each repo a number, and what Link has to change in one goes by that.
pub struct Project<'a> {
    pub files: &'a Path,
    pub folder: &'a str,
    pub repo: u64,
    pub keeps_running: bool,
}

pub struct Built {
    // The folder that is the whole finished app.
    pub page: PathBuf,
    // Only for one that keeps running, with when each of its files was last changed.
    pub start: Option<(Start, Times)>,
    _work: TempDir,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Start {
    // Where in the app it is started.
    pub folder: String,
    pub step: script::Step,
}

// `name` is what its box is called.
pub fn build(project: &Project, gathered: Gathered, node: &Path, home: &Home, name: &str) -> Result<Built> {
    let Project { files: repo, folder, repo: number, keeps_running } = *project;
    let work = home.work()?;
    let (app, own) = (work.path().join("app"), work.path().join("own"));
    fs::create_dir(&own)?;
    copy(repo, &app)?;
    for modules in gathered.modules() {
        let to = app.join(&gathered.top).join(&modules);
        if to.exists() {
            bail!("it brings its own copy of its packages, and Link only uses the ones it got itself");
        }
        fs::rename(gathered.folder().join(&modules), to).context("its packages couldn't be put in place")?;
    }
    let project = folder.split('/').filter(|step| !step.is_empty()).fold(app.clone(), |path, step| path.join(step));
    let list = fs::read_to_string(project.join("package.json")).ok().and_then(|text| packages::json(&text));
    let list = list.context("it has no list that says how it is built")?;
    recipes::of(number).try_for_each(|recipe| recipe.follow(&project))?;
    let mut steps = match script::name(&list) {
        Some(script) => script::steps(&list, script)?,
        None if keeps_running => Vec::new(),
        None => bail!("it doesn't say how it is built"),
    };
    let mut start = None;
    if keeps_running {
        let (before, last) = script::start(&list, |file| project.join(file).is_file())?;
        steps.extend(before.into_iter().filter(|step| !steps.contains(step)).collect::<Vec<_>>());
        start = Some(last);
    }
    let before = files(&app)?;
    let began = SystemTime::now();
    let first = home.first()?;
    for step in steps {
        let says = work.path().join("says.txt");
        let ended = Closed {
            name,
            program: &node.join("node.exe"),
            args: &[first.join("step.js").into()],
            folder: &app,
            starts_in: &project,
            own: &own,
            reads: &[node, &first],
            env: &settings(&app, &project, &own, node, &first, &step, For::Building)?,
            says: File::create(&says)?,
        }
        .run(LONGEST)
        .context("the closed box couldn't be opened, so nothing was run")?;
        let said = String::from_utf8_lossy(&fs::read(&says)?).into_owned();
        match ended {
            Ended::With(0) => {}
            Ended::With(code) => bail!("the step `{}` failed ({code}). It said:\n{}", step.line, last(&said)),
            Ended::TookTooLong => bail!("the step `{}` was still going after 15 minutes, so it was stopped", step.line),
        }
    }
    if let Some(step) = start {
        let start = Start { folder: folder.into(), step };
        return Ok(Built { start: Some((start, files(&app)?)), page: app, _work: work });
    }
    let page = finished(&before, &files(&app)?, began).context("it was built, and no finished page came out of it")?;
    Ok(Built { page: app.join(page), start: None, _work: work })
}

pub enum For<'a> {
    Building,
    // With the name of the channel it waits at.
    Running(&'a str),
}

// Everything the box is told. None of this PC's own settings and keys are in it.
pub fn settings(
    app: &Path,
    project: &Path,
    own: &Path,
    node: &Path,
    first: &Path,
    step: &script::Step,
    what_for: For,
) -> Result<Vec<(OsString, OsString)>> {
    let system = PathBuf::from(env::var_os("SystemRoot").context("Windows doesn't say where it is")?);
    let bin = |folder: &Path| folder.join("node_modules").join(".bin");
    let places = [bin(project), bin(app), node.to_path_buf(), system.join("System32")];
    let mut all: BTreeMap<OsString, OsString> = BTreeMap::new();
    let mut set = |name: &str, value: OsString| all.insert(name.into(), value);
    set("PATH", env::join_paths(places)?);
    set("PATHEXT", ".COM;.EXE;.BAT;.CMD".into());
    set("ComSpec", system.join("System32").join("cmd.exe").into());
    set("SystemRoot", system.into());
    for name in ["HOME", "USERPROFILE", "APPDATA"] {
        set(name, own.into());
    }
    set("NO_UPDATE_NOTIFIER", "1".into());
    set("LINK_BOX", app.into());
    let mut node_says = format!(
        "--preserve-symlinks --preserve-symlinks-main --require \"{}\"",
        first.join("above.js").to_string_lossy().replace('\\', "/")
    );
    match what_for {
        For::Building => drop(set("CI", "true".into())),
        For::Running(line) => {
            node_says += &format!(" --require \"{}\"", first.join("line.js").to_string_lossy().replace('\\', "/"));
            for (name, value) in [("LINK_LINE", line), ("PORT", "3000"), ("HOST", "127.0.0.1"), ("NODE_ENV", "production")] {
                set(name, value.into());
            }
        }
    }
    for (name, value) in &step.settings {
        if name == "NODE_OPTIONS" {
            node_says = format!("{node_says} {value}");
        } else {
            set(name, value.into());
        }
    }
    set("NODE_OPTIONS", node_says.into());
    set("LINK_STEP", step.line.clone().into());
    Ok(all.into_iter().collect())
}

pub fn last(said: &str) -> String {
    let lines: Vec<_> = said.lines().filter(|line| !line.trim().is_empty()).map(crate::words::plain).collect();
    lines[lines.len().saturating_sub(30)..].join("\n")
}

pub type Times = BTreeMap<String, SystemTime>;

pub fn files(app: &Path) -> Result<Times> {
    let changed = |name: &String| Some((name.clone(), fs::metadata(app.join(name)).ok()?.modified().ok()?));
    Ok(Files::open(app)?.names().iter().filter_map(changed).collect())
}

// What is new, and the nearest folder above it with an `index.html`: that is the page. The project's own top doesn't
// count, because its `index.html` is what the page was made from.
fn finished(before: &Times, after: &Times, began: SystemTime) -> Option<String> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for (name, _) in after.iter().filter(|(name, at)| before.get(*name) != Some(at) || **at >= began) {
        let mut folder = name.as_str();
        while let Some((above, _)) = folder.rsplit_once('/') {
            folder = above;
            if after.contains_key(&join(folder, "index.html")) {
                *found.entry(folder.into()).or_default() += 1;
                break;
            }
        }
    }
    found.into_iter().max_by_key(|(folder, count)| (*count, std::cmp::Reverse(folder.len()))).map(|(folder, _)| folder)
}

// Only real files and folders. A shortcut could lead out of the folder, and something from outside would be copied.
pub fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, to) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy(&entry.path(), &to)?;
        } else if kind.is_file() {
            let mut file = File::create_new(&to).with_context(|| format!("{} couldn't be written", to.display()))?;
            io::copy(&mut File::open(entry.path())?, &mut file)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_finished_page_is_found() {
        let (old, new) = (SystemTime::UNIX_EPOCH, SystemTime::now());
        let times = |all: &[(&str, SystemTime)]| all.iter().map(|(name, at)| (name.to_string(), *at)).collect::<Times>();
        let before = times(&[("index.html", old), ("public/index.html", old), ("src/a.js", old), ("docs/index.html", old)]);
        let mut after = before.clone();
        after.extend(times(&[("dist/index.html", new), ("dist/js/a.js", new), ("dist/js/b/c.js", new), ("notes.txt", new)]));
        assert_eq!(finished(&before, &after, new).unwrap(), "dist");
        assert_eq!(finished(&before, &before, new), None);
    }

    #[test]
    fn a_step_is_told_nothing_of_this_pc() {
        let place = |name: &str| PathBuf::from("C:/box").join(name);
        let step = script::Step {
            line: "webpack".into(),
            settings: vec![("NODE_ENV".into(), "production".into()), ("NODE_OPTIONS".into(), "--openssl-legacy-provider".into())],
        };
        let told = |what_for| {
            settings(&place("app"), &place("app/web"), &place("own"), &place("node"), &place("a first"), &step, what_for).unwrap()
        };
        let of = |all: &[(OsString, OsString)], name: &str| {
            all.iter().find(|(own, _)| own == name).map(|(_, value)| value.to_string_lossy().into_owned()).unwrap()
        };
        let all = told(For::Building);
        assert_eq!((of(&all, "NODE_ENV"), of(&all, "LINK_STEP")), ("production".into(), "webpack".into()));
        assert!(of(&all, "NODE_OPTIONS").ends_with("--require \"C:/box/a first/above.js\" --openssl-legacy-provider"));
        assert_eq!(all.len(), 13);
        let all = told(For::Running("x"));
        assert_eq!((of(&all, "LINK_LINE"), of(&all, "PORT")), ("x".into(), "3000".into()));
        assert!(of(&all, "NODE_OPTIONS").ends_with("--require \"C:/box/a first/line.js\" --openssl-legacy-provider"));
        assert_eq!(all.len(), 15);
    }

    #[test]
    fn a_shortcut_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let (from, out, to) = (folder.path().join("from"), folder.path().join("out"), folder.path().join("to"));
        fs::create_dir_all(from.join("a")).unwrap();
        fs::create_dir(&out).unwrap();
        fs::write(from.join("a/b.txt"), "b").unwrap();
        fs::write(out.join("secret.txt"), "secret").unwrap();
        // The kind anybody can make, so a build could too.
        let made =
            std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(from.join("link")).arg(&out).output().unwrap();
        assert!(made.status.success() && from.join("link/secret.txt").exists());
        copy(&from, &to).unwrap();
        assert!(to.join("a/b.txt").exists() && !to.join("link").exists());
    }
}

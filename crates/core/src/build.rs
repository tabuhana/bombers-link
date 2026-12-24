// Builds a project in a closed box, and finds the finished page. This is the first time anything of it runs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{env, io};

use anyhow::{Context, Result, bail};
use closed::{Closed, Ended};
use tempfile::TempDir;

use crate::files::{Files, join};
use crate::gather::Gathered;
use crate::home::Home;
use crate::{packages, script};

const LONGEST: Duration = Duration::from_secs(15 * 60);

pub struct Built {
    // The folder that is the whole finished app.
    pub page: PathBuf,
    _work: TempDir,
}

// `repo` is where the files are, `folder` the project in them, and `name` what its box is called.
pub fn build(repo: &Path, folder: &str, gathered: Gathered, node: &Path, home: &Home, name: &str) -> Result<Built> {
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
    let Some(script) = script::name(&list) else { bail!("it doesn't say how it is built") };
    let before = files(&app)?;
    let began = SystemTime::now();
    let first = home.first()?;
    for step in script::steps(&list, script)? {
        let says = work.path().join("says.txt");
        let ended = Closed {
            name,
            program: &node.join("node.exe"),
            args: &[first.join("step.js").into()],
            folder: &app,
            starts_in: &project,
            own: &own,
            reads: &[node, &first],
            env: &settings(&app, &project, &own, node, &first, &step)?,
            says: File::create(&says)?,
            longest: LONGEST,
        }
        .run()
        .context("the closed box couldn't be opened, so nothing was run")?;
        let said = String::from_utf8_lossy(&fs::read(&says)?).into_owned();
        match ended {
            Ended::With(0) => {}
            Ended::With(code) => bail!("the step `{}` failed ({code}). It said:\n{}", step.line, last(&said)),
            Ended::TookTooLong => bail!("the step `{}` was still going after 15 minutes, so it was stopped", step.line),
        }
    }
    let page = finished(&before, &files(&app)?, began).context("it was built, and no finished page came out of it")?;
    Ok(Built { page: app.join(page), _work: work })
}

// Everything the box is told. None of this PC's own settings and keys are in it.
fn settings(
    app: &Path,
    project: &Path,
    own: &Path,
    node: &Path,
    first: &Path,
    step: &script::Step,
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
    set("CI", "true".into());
    set("NO_UPDATE_NOTIFIER", "1".into());
    set("LINK_BOX", app.into());
    let mut node_says = format!(
        "--preserve-symlinks --preserve-symlinks-main --require \"{}\"",
        first.join("above.js").to_string_lossy().replace('\\', "/")
    );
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

fn last(said: &str) -> String {
    let lines: Vec<_> = said.lines().filter(|line| !line.trim().is_empty()).map(crate::words::plain).collect();
    lines[lines.len().saturating_sub(30)..].join("\n")
}

type Times = BTreeMap<String, SystemTime>;

fn files(app: &Path) -> Result<Times> {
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
        let all = settings(&place("app"), &place("app/web"), &place("own"), &place("node"), &place("a first"), &step).unwrap();
        let of =
            |name: &str| all.iter().find(|(own, _)| own == name).map(|(_, value)| value.to_string_lossy().into_owned()).unwrap();
        assert_eq!((of("NODE_ENV"), of("LINK_STEP")), ("production".into(), "webpack".into()));
        assert!(of("NODE_OPTIONS").ends_with("--require \"C:/box/a first/above.js\" --openssl-legacy-provider"));
        assert_eq!(all.len(), 13);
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

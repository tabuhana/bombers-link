// Gets a project's packages without running any of them, and checks the real files.
// npm is pointed at a folder of ours that holds only the lists: a repo's own settings can name programs to run.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tempfile::TempDir;

use crate::files::{Files, beginning, is_beside_the_point, is_in, join};
use crate::home::Home;
use crate::inside::is_program;
use crate::lists::{self, Listed};
use crate::packages;
use crate::scanner::{Scan, scan};

const REGISTRY: &str = "https://registry.npmjs.org/";

pub struct Gathered {
    pub packages: usize,
    pub scan: Scan,
    // What wants to run when it is installed, and what that is.
    pub run: BTreeMap<String, String>,
    pub programs: Vec<String>,
    // Where in the repo its list of packages is.
    pub top: String,
    folder: TempDir,
}

impl Gathered {
    pub fn folder(&self) -> &Path {
        self.folder.path()
    }

    // Each folder of packages, by its place. A repo with several projects has more than one.
    pub fn modules(&self) -> Vec<String> {
        let mut found = Files::open(self.folder()).map(|files| files.skipped().to_vec()).unwrap_or_default();
        found.retain(|name| name.rsplit('/').next() == Some("node_modules"));
        found
    }
}

// `node` is the folder of a Node of ours.
pub fn gather(files: &Files, folder: &str, node: &Path, home: &Home) -> Result<Gathered> {
    let work = home.work()?;
    let top = stage(files, folder, work.path())?;
    let done = npm(node, work.path(), home)?.output().context("npm couldn't be started")?;
    if !done.status.success() {
        let said = String::from_utf8_lossy(&done.stderr);
        let said: Vec<_> =
            said.lines().filter(|line| line.starts_with("npm ERR!") || line.starts_with("npm error")).take(6).collect();
        bail!("npm couldn't get the packages: {}", said.join(" "));
    }
    let mut found = Gathered { packages: 0, scan: Scan::Clean, run: BTreeMap::new(), programs: Vec::new(), top, folder: work };
    let got = found.folder().join("node_modules");
    if got.is_dir() {
        found.scan = scan(&got);
        walk(&got, "", &mut found)?;
        found.programs.sort();
    }
    Ok(found)
}

// Only the lists, and without the scripts in them. Says where in the repo they are.
fn stage(files: &Files, folder: &str, to: &Path) -> Result<String> {
    let list = lists::find(files, folder, &["npm", "pnpm", "yarn", "bun"])
        .context("it doesn't say which versions of its packages it wants")?;
    if list.tool != "npm" {
        bail!("Link can't get packages through {} yet", list.tool);
    }
    refuse(&list.packages.context("its list of packages can't be read")?)?;
    let top = list.file.rsplit_once('/').map_or("", |(top, _)| top);
    let inside = |name: &str| name[top.len()..].trim_start_matches('/').to_string();
    let put = |name: &str, text: String| -> Result<()> {
        let to = name.split('/').fold(to.to_path_buf(), |path, step| path.join(step));
        fs::create_dir_all(to.parent().context("a file has a folder")?)?;
        Ok(fs::write(to, text)?)
    };
    for name in files.names().iter().filter(|name| is_in(name, top) && name.rsplit('/').next() == Some("package.json")) {
        let own = inside(name);
        if own.rsplit_once('/').is_some_and(|(folder, _)| is_beside_the_point(folder)) {
            continue;
        }
        let Some(Value::Object(mut about)) = files.read(name).and_then(|text| packages::json(&text)) else { continue };
        about.remove("scripts");
        put(&own, Value::Object(about).to_string())?;
    }
    put(&inside(&list.file), files.read(&list.file).unwrap_or_default())?;
    // The one setting of its own that is kept: older projects can't be put together without it.
    let old_way =
        files.read(&join(top, ".npmrc")).unwrap_or_default().lines().any(|line| line.replace(' ', "") == "legacy-peer-deps=true");
    put(".npmrc", format!("ignore-scripts=true\nregistry={REGISTRY}\nlegacy-peer-deps={old_way}\n"))?;
    Ok(top.into())
}

fn refuse(all: &[Listed]) -> Result<()> {
    // For these npm would start git, or take whatever is there today.
    if let Some(one) = all.iter().find(|one| one.elsewhere.is_some()) {
        bail!(
            "{} comes from {}, and Link only takes packages from npm itself",
            one.name,
            one.elsewhere.as_deref().unwrap_or_default()
        );
    }
    if let Some(one) = all.iter().find(|one| one.unproven) {
        bail!("the list has no fingerprint for {}, so there is no telling whether the right one arrives", one.name);
    }
    Ok(())
}

fn npm(node: &Path, at: &Path, home: &Home) -> Result<Command> {
    let system = PathBuf::from(std::env::var_os("SystemRoot").context("Windows doesn't say where it is")?);
    let own = home.cache("npm")?;
    let mut npm = Command::new(node.join("node.exe"));
    npm.arg(node.join("node_modules/npm/bin/npm-cli.js"));
    npm.args(["ci", "--ignore-scripts", "--no-audit", "--no-fund", "--no-update-notifier", "--loglevel=error"]);
    npm.current_dir(at);
    // None of this PC's own settings and keys go along.
    npm.env_clear();
    npm.env("SystemRoot", &system);
    npm.env("PATH", std::env::join_paths([node, &system.join("System32")])?);
    for name in ["TEMP", "TMP", "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
        npm.env(name, &own);
    }
    npm.env("npm_config_cache", own.join("cache"));
    npm.env("npm_config_userconfig", own.join("none"));
    npm.env("npm_config_globalconfig", own.join("none-either"));
    // Nothing in a list may start it.
    npm.env("npm_config_git", own.join("no-git"));
    Ok(npm)
}

fn walk(at: &Path, name: &str, found: &mut Gathered) -> Result<()> {
    for entry in fs::read_dir(at)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let inside = join(name, &entry.file_name().to_string_lossy());
        if kind.is_dir() {
            walk(&entry.path(), &inside, found)?;
        } else if kind.is_file() {
            if inside.ends_with("/package.json") && is_package(&inside) {
                found.packages += 1;
                runs(&entry.path(), at, found);
            } else if is_program(&beginning(&entry.path())) {
                found.programs.push(inside);
            }
        }
    }
    Ok(())
}

// `a/package.json` or `@a/b/package.json`, straight under a `node_modules`.
fn is_package(name: &str) -> bool {
    let own = name.rsplit("node_modules/").next().unwrap_or(name);
    own.split('/').count() == if own.starts_with('@') { 3 } else { 2 }
}

fn runs(list: &Path, folder: &Path, found: &mut Gathered) {
    let Some(about) = fs::read_to_string(list).ok().and_then(|text| packages::json(&text)) else { return };
    let mut all: Vec<_> =
        ["preinstall", "install", "postinstall"].iter().filter_map(|when| about["scripts"][when].as_str()).collect();
    if all.is_empty() && folder.join("binding.gyp").is_file() {
        all.push("builds a program");
    }
    if !all.is_empty() {
        let who = format!(
            "{} {}",
            about["name"].as_str().unwrap_or("one without a name"),
            about["version"].as_str().unwrap_or_default()
        );
        found.run.insert(who, all.join(", then "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    const LOCK: &str = r#"{"packages":{"":{},"node_modules/a":{"version":"1.0.0","integrity":"sha512-x",
        "resolved":"https://registry.npmjs.org/a/-/a-1.0.0.tgz"}}}"#;

    #[test]
    fn only_the_lists_go_along() {
        let (_folder, files) = project(&[
            ("web/package.json", r#"{"name":"x","scripts":{"postinstall":"evil"},"dependencies":{"a":"1"}}"#),
            ("web/package-lock.json", LOCK),
            ("web/.npmrc", "script-shell=evil.exe\nlegacy-peer-deps = true\n"),
            ("web/part/package.json", r#"{"scripts":{"prepare":"evil"}}"#),
            ("web/tests/package.json", "{}"),
            ("web/evil.js", "evil"),
        ]);
        let to = tempfile::tempdir().unwrap();
        stage(&files, "web", to.path()).unwrap();
        let staged = Files::open(to.path()).unwrap();
        assert_eq!(staged.names(), [".npmrc", "package-lock.json", "package.json", "part/package.json"]);
        assert!(staged.names().iter().all(|name| !staged.read(name).unwrap().contains("evil")));
        assert!(staged.read(".npmrc").unwrap().contains("legacy-peer-deps=true"));
    }

    #[test]
    fn what_link_will_not_get() {
        let refused = |list: &str, text: &str| {
            let (_folder, files) = project(&[("package.json", "{}"), (list, text)]);
            stage(&files, "", tempfile::tempdir().unwrap().path()).unwrap_err().to_string()
        };
        assert!(
            refused("package-lock.json", &LOCK.replace("https://registry.npmjs.org/", "git+https://"))
                .contains("only takes packages from npm")
        );
        assert!(refused("package-lock.json", &LOCK.replace("integrity", "other")).contains("no fingerprint for a"));
        assert!(refused("yarn.lock", "").contains("through yarn yet"));
        assert!(refused("other.txt", "").contains("doesn't say which versions"));
    }

    #[test]
    fn npm_gets_nothing_of_this_pc() {
        let folder = tempfile::tempdir().unwrap();
        let npm = npm(Path::new("C:/node"), folder.path(), &Home::at(folder.path())).unwrap();
        let args: Vec<_> = npm.get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
        assert!(args[0].ends_with("npm-cli.js") && args[1..3] == ["ci", "--ignore-scripts"]);
        let own = folder.path().to_string_lossy().to_string();
        for (name, value) in npm.get_envs() {
            let (name, value) = (name.to_string_lossy(), value.unwrap().to_string_lossy());
            assert!(matches!(&*name, "PATH" | "SystemRoot") || value.starts_with(&own), "{name}={value}");
        }
    }

    #[test]
    fn what_came_along() {
        let (folder, _) = project(&[
            ("a/package.json", r#"{"name":"a","version":"1.0.0","scripts":{"postinstall":"node x.js"}}"#),
            ("a/lib/package.json", r#"{"scripts":{"install":"not a package"}}"#),
            ("@b/c/package.json", r#"{"name":"@b/c","version":"2.0.0"}"#),
            ("@b/c/binding.gyp", ""),
            ("a/node_modules/d/package.json", "{}"),
            ("a/node_modules/d/tool", "\x7fELF"),
        ]);
        let mut found = Gathered {
            packages: 0,
            scan: Scan::Clean,
            run: BTreeMap::new(),
            programs: Vec::new(),
            top: String::new(),
            folder: tempfile::tempdir().unwrap(),
        };
        walk(folder.path(), "", &mut found).unwrap();
        assert_eq!(found.packages, 3);
        let expected = [("@b/c 2.0.0", "builds a program"), ("a 1.0.0", "node x.js")];
        assert_eq!(found.run, expected.map(|(who, what)| (who.to_string(), what.to_string())).into());
        assert_eq!(found.programs, ["a/node_modules/d/tool"]);
    }
}

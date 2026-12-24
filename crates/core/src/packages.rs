// The lists projects keep of what they are built on, for each language.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::files::{Files, join};
use crate::lists;

#[derive(Debug, Default)]
pub struct Packages {
    // What it runs with.
    pub runs: BTreeSet<String>,
    // The same, and what it is only built with.
    pub all: BTreeSet<String>,
}

impl Packages {
    pub fn first<'a>(&self, among: &[(&str, &'a str)]) -> Option<(String, &'a str)> {
        among.iter().find(|(name, _)| self.runs.contains(*name)).map(|(name, called)| (name.to_string(), *called))
    }
}

pub fn json(text: &str) -> Option<Value> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

pub fn toml(text: &str) -> Option<toml::Table> {
    text.trim_start_matches('\u{feff}').parse().ok()
}

pub fn names(json: &Value, list: &str) -> BTreeSet<String> {
    json[list].as_object().map(|list| list.keys().cloned().collect()).unwrap_or_default()
}

pub fn javascript(json: &Value) -> Packages {
    let runs: BTreeSet<_> = names(json, "dependencies").union(&names(json, "optionalDependencies")).cloned().collect();
    let all = runs.union(&names(json, "devDependencies")).cloned().collect();
    Packages { runs, all }
}

pub fn rust(cargo: &toml::Table) -> Packages {
    let mut runs = BTreeSet::new();
    let mut take = |table: &toml::Table| {
        if let Some(list) = table.get("dependencies").and_then(|list| list.as_table()) {
            for (name, how) in list {
                // A crate can be used under another name.
                let real = how.get("package").and_then(|name| name.as_str()).unwrap_or(name);
                runs.insert(real.replace('_', "-"));
            }
        }
    };
    take(cargo);
    for (_, target) in cargo.get("target").and_then(|list| list.as_table()).into_iter().flatten() {
        if let Some(target) = target.as_table() {
            take(target);
        }
    }
    Packages { all: runs.clone(), runs }
}

static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*([A-Za-z0-9][A-Za-z0-9._-]*)").unwrap());
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"["']([A-Za-z0-9][A-Za-z0-9._-]*)[^"']*["']"#).unwrap());

pub fn python(files: &Files, folder: &str) -> Packages {
    let mut runs = BTreeSet::new();
    let mut add = |name: &str| {
        if let Some(name) = NAME.captures(name) {
            runs.insert(name[1].to_lowercase().replace(['_', '.'], "-"));
        }
    };
    for list in ["requirements.txt", "requirements/base.txt", "requirements/main.txt"] {
        files.read(&join(folder, list)).unwrap_or_default().lines().for_each(&mut add);
    }
    if let Some(project) = files.read(&join(folder, "pyproject.toml")).and_then(|text| toml(&text)) {
        let list = project.get("project").and_then(|project| project.get("dependencies")).and_then(|list| list.as_array());
        list.into_iter().flatten().filter_map(|name| name.as_str()).for_each(&mut add);
        let poetry = project.get("tool").and_then(|tool| tool.get("poetry")).and_then(|poetry| poetry.get("dependencies"));
        poetry.and_then(|list| list.as_table()).into_iter().flatten().for_each(|(name, _)| add(name));
    }
    if let Some(setup) = files.read(&join(folder, "setup.py"))
        && let Some((_, list)) = setup.split_once("install_requires")
    {
        let list = list.split(']').next().unwrap_or_default();
        QUOTED.captures_iter(list).for_each(|name| add(&name[1]));
    }
    runs.remove("python");
    Packages { all: runs.clone(), runs }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Count {
    // What gets them, such as `npm`.
    pub tool: &'static str,
    pub packages: usize,
    // Whether the project says exactly which ones. If not, only those it names itself were counted.
    pub exact: bool,
}

pub fn count(files: &Files, folder: &str, tools: &[&str]) -> Option<Count> {
    let found = lists::find(files, folder, tools)?;
    let packages = found.packages.as_ref().map(Vec::len);
    Some(Count { tool: found.tool, packages: packages.unwrap_or_default(), exact: packages.is_some() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    #[test]
    fn python_lists_are_read_from_wherever_they_are() {
        let (_folder, files) = project(&[
            ("a/requirements.txt", "# hi\nFlask>=2\n-r other.txt\n\npsycopg2_binary==2 ; x\n"),
            (
                "b/pyproject.toml",
                "[project]\ndependencies = [\"gradio[oauth]>=4\"]\n[tool.poetry.dependencies]\npython = \"^3\"\nrich = \"1\"\n",
            ),
            ("c/setup.py", "setup(name='x', install_requires=['pygame>=2', \"numpy\"], y=['no'])"),
        ]);
        let of = |folder| python(&files, folder).runs.into_iter().collect::<Vec<_>>();
        assert_eq!(of("a"), ["flask", "psycopg2-binary"]);
        assert_eq!(of("b"), ["gradio", "rich"]);
        assert_eq!(of("c"), ["numpy", "pygame"]);
    }

    #[test]
    fn a_crate_under_another_name() {
        let cargo = toml(
            "[dependencies]\nui = { package = \"gpui\", version = \"0.3\" }\n[target.'cfg(windows)'.dependencies]\nserde_json = \"1\"\n",
        );
        assert_eq!(rust(&cargo.unwrap()).runs.into_iter().collect::<Vec<_>>(), ["gpui", "serde-json"]);
    }
}

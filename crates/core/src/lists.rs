// The exact lists: every package a project gets, by name and version. Each tool writes its own kind.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::files::{Files, join};
use crate::packages;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Listed {
    // Nothing when the list doesn't say.
    pub version: Option<String>,
    pub name: String,
    // Where it comes from, when that isn't the usual place for its language.
    pub elsewhere: Option<String>,
    // It wants to run something when it is installed. Only npm's list says so.
    pub runs: bool,
    // npm's list gives no fingerprint to check it against.
    pub unproven: bool,
}

pub struct Exact {
    pub tool: &'static str,
    pub file: String,
    // Nothing when the list is there and can't be read.
    pub packages: Option<Vec<Listed>>,
}

const LISTS: [(&str, &str); 10] = [
    ("package-lock.json", "npm"),
    ("npm-shrinkwrap.json", "npm"),
    ("pnpm-lock.yaml", "pnpm"),
    ("yarn.lock", "yarn"),
    ("bun.lock", "bun"),
    ("bun.lockb", "bun"),
    ("uv.lock", "uv"),
    ("poetry.lock", "poetry"),
    ("pdm.lock", "pdm"),
    ("Cargo.lock", "cargo"),
];

// The list can be further up, when one repo holds several projects.
pub fn find(files: &Files, folder: &str, tools: &[&str]) -> Option<Exact> {
    let mut at = Some(folder);
    while let Some(folder) = at {
        for (list, tool) in LISTS.iter().filter(|(_, tool)| tools.contains(tool)) {
            let file = join(folder, list);
            if let Some(text) = files.read(&file) {
                return Some(Exact { tool, file, packages: read(list, &text) });
            }
        }
        at = (!folder.is_empty()).then(|| folder.rsplit_once('/').map_or("", |(above, _)| above));
    }
    None
}

fn read(list: &str, text: &str) -> Option<Vec<Listed>> {
    match list {
        "package-lock.json" | "npm-shrinkwrap.json" => npm(&packages::json(text)?),
        "yarn.lock" => Some(yarn(text)),
        "pnpm-lock.yaml" => pnpm(text),
        "bun.lock" => bun(text),
        "bun.lockb" => None,
        _ => tables(text, list == "Cargo.lock"),
    }
}

fn one(name: &str, version: &str, elsewhere: Option<&str>) -> Listed {
    Listed {
        name: name.into(),
        version: (!version.is_empty()).then(|| version.into()),
        elsewhere: elsewhere.map(String::from),
        runs: false,
        unproven: false,
    }
}

static AT_NPM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^https://registry\.(?:npmjs\.org|yarnpkg\.com)/((?:@[^/%]+(?:/|%2[fF]))?([^/@%]+))/-/([^/?#]+)\.tgz(?:#[0-9a-f]*)?$",
    )
    .unwrap()
});

// A list can call a package one thing and point at another. Where it points is what would arrive.
fn arrives(name: &str, version: &str, from: Option<&str>) -> Listed {
    let Some(from) = from else { return one(name, version, None) };
    let real = AT_NPM.captures(from).and_then(|at| {
        let version = at[3].strip_prefix(&at[2])?.strip_prefix('-')?.to_string();
        Some((at[1].replace("%2f", "/").replace("%2F", "/"), version))
    });
    match real {
        Some((name, version)) => one(&name, &version, None),
        None => one(name, version, Some(from)),
    }
}

fn npm(lock: &Value) -> Option<Vec<Listed>> {
    let of = |name: &str, about: &Value| {
        let from = about["resolved"].as_str();
        let git = about["version"].as_str().filter(|version| version.contains("://") || version.contains(':'));
        let runs = about["hasInstallScript"] == true;
        let unproven = about["integrity"].is_null() && about["inBundle"] != true && about["bundled"] != true;
        Listed { runs, unproven, ..arrives(name, about["version"].as_str().unwrap_or_default(), from.or(git)) }
    };
    if let Some(all) = lock["packages"].as_object() {
        let theirs = all.iter().filter(|(place, about)| place.contains("node_modules/") && about["link"] != true);
        return Some(
            theirs
                .map(|(place, about)| {
                    let last = place.rsplit("node_modules/").next().unwrap_or_default();
                    // A package can be put there under another name.
                    of(about["name"].as_str().unwrap_or(last), about)
                })
                .collect(),
        );
    }
    let mut found = Vec::new();
    let mut left = vec![lock];
    while let Some(at) = left.pop() {
        for (name, about) in at["dependencies"].as_object()? {
            found.push(of(name, about));
            if about["dependencies"].is_object() {
                left.push(about);
            }
        }
    }
    Some(found)
}

// `@a/b@1.2` or `a@npm:1.2`, cut at the `@` that isn't the name's own.
fn cut(words: &str) -> Option<(&str, &str)> {
    let at = words.get(1..)?.find('@')? + 1;
    Some((&words[..at], &words[at + 1..]))
}

fn named(words: &str) -> Option<Listed> {
    let (name, version) = cut(words)?;
    let version = version.strip_prefix("npm:").unwrap_or(version);
    // A version is digits first. Anything else says where it comes from.
    let usual = version.starts_with(|c: char| c.is_ascii_digit());
    let version = version.split(['(', '#']).next().unwrap_or(version);
    Some(if usual { one(name, version, None) } else { one(name, "", Some(version)) })
}

fn is_own(from: &str) -> bool {
    ["workspace:", "link:", "file:", "portal:", "root:"].iter().any(|own| from.starts_with(own))
}

fn yarn(text: &str) -> Vec<Listed> {
    let mut found = Vec::new();
    let mut name = "";
    let mut version = "";
    let unquote = |words: &'_ str| -> String { words.trim().trim_matches('"').to_string() };
    for line in text.lines() {
        if let Some(words) = line.strip_prefix("  resolution:") {
            let words = unquote(words);
            // A patched package is listed as it was as well.
            found.extend(
                named(&words)
                    .filter(|one| !one.elsewhere.as_ref().is_some_and(|from| is_own(from) || from.starts_with("patch:"))),
            );
        } else if let Some(words) = line.strip_prefix("  version ") {
            version = words.trim().trim_matches('"');
        } else if let Some(from) = line.strip_prefix("  resolved ") {
            let from = unquote(from);
            found.push(arrives(name, version, Some(&from)));
        } else if !line.starts_with([' ', '#']) && line.ends_with(':') {
            let first = line.trim_end_matches(':').split(", ").next().unwrap_or_default().trim_matches('"');
            (name, version) = cut(first).unwrap_or((first, ""));
            // `short@npm:real@^1` is `real`.
            if let Some((real, _)) = version.strip_prefix("npm:").and_then(cut) {
                name = real;
            }
            version = "";
        }
    }
    found
}

// Before version 6 a slash stood between the name and the version: `/@a/b/1.2.0_react@19.0.0`.
static OLD_PNPM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/((?:@[^@/]+/)?[^@/]+)/(\d[^_/(]*)").unwrap());

fn pnpm(text: &str) -> Option<Vec<Listed>> {
    let after = text.split_once("\npackages:")?.1;
    let lines = after.lines().skip(1).take_while(|line| line.is_empty() || line.starts_with(' '));
    let names = lines.filter(|line| line.starts_with("  ") && !line.starts_with("   ") && line.trim_end().ends_with(':'));
    let of = |line: &str| {
        let words = line.trim().trim_end_matches(':').trim_matches(['\'', '"']);
        match OLD_PNPM.captures(words) {
            Some(old) => Some(one(&old[1], &old[2], None)),
            None => named(words.strip_prefix('/').unwrap_or(words)),
        }
    };
    Some(names.filter_map(of).filter(|one| !one.elsewhere.as_ref().is_some_and(|from| is_own(from))).collect())
}

fn bun(text: &str) -> Option<Vec<Listed>> {
    let after = text.split_once("\"packages\": {")?.1;
    let of = |line: &str| {
        let list = line.strip_prefix("    \"")?.split_once("[\"")?.1;
        named(list.split('"').next()?)
    };
    Some(after.lines().filter_map(of).filter(|one| !one.elsewhere.as_ref().is_some_and(|from| is_own(from))).collect())
}

// Rust's list and Python's are all tables of the same shape.
fn tables(text: &str, rust: bool) -> Option<Vec<Listed>> {
    let list = packages::toml(text)?;
    let mut found = Vec::new();
    for about in list.get("package").and_then(|all| all.as_array()).into_iter().flatten() {
        let word = |key: &str| about.get(key).and_then(|word| word.as_str());
        let Some(name) = word("name") else { continue };
        let source = about.get("source");
        let elsewhere = match source {
            // Rust leaves this out for the project's own.
            None if rust => continue,
            None => None,
            Some(toml::Value::String(from)) => {
                let usual = from.contains("github.com/rust-lang/crates.io-index") || from.contains("index.crates.io");
                (!usual).then(|| from.clone())
            }
            Some(from) if ["virtual", "editable", "directory"].iter().any(|own| from.get(own).is_some()) => continue,
            Some(from) => {
                let place = ["registry", "url", "git", "path"].iter().find_map(|key| from.get(key)?.as_str());
                place.filter(|place| !place.starts_with("https://pypi.org/")).map(String::from)
            }
        };
        found.push(Listed { elsewhere, ..one(name, word("version").unwrap_or_default(), None) });
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    fn of(list: &str, text: &str) -> Vec<(String, String, String)> {
        let words = |word: Option<String>| word.unwrap_or_default();
        let found = read(list, text).unwrap();
        found.into_iter().map(|one| (one.name, words(one.version), words(one.elsewhere))).collect()
    }

    fn three(name: &str, version: &str, elsewhere: &str) -> (String, String, String) {
        (name.into(), version.into(), elsewhere.into())
    }

    #[test]
    fn npm_lists() {
        let new = r#"{"packages":{"":{},"packages/mine":{},"node_modules/mine":{"link":true},
            "node_modules/@a/b":{"version":"1.2.0","resolved":"https://registry.npmjs.org/@a/b/-/b-1.2.0.tgz","hasInstallScript":true},
            "node_modules/@a/b/node_modules/c":{"version":"3.0.0"},
            "node_modules/short":{"name":"real","version":"1.0.0"},
            "node_modules/d":{"version":"4.0.0","resolved":"git+ssh://git@github.com/x/d.git#abc"}}}"#;
        let expected = [
            three("@a/b", "1.2.0", ""),
            three("c", "3.0.0", ""),
            three("d", "4.0.0", "git+ssh://git@github.com/x/d.git#abc"),
            three("real", "1.0.0", ""),
        ];
        let mut found = of("package-lock.json", new);
        found.sort();
        assert_eq!(found, expected);
        assert_eq!(read("package-lock.json", new).unwrap().iter().filter(|one| one.runs).count(), 1);

        let old = r#"{"dependencies":{"a":{"version":"1.0.0","dependencies":{"b":{"version":"2.0.0"}}},"c":{"version":"github:x/c#abc"}}}"#;
        let mut found = of("package-lock.json", old);
        found.sort();
        assert_eq!(found, [three("a", "1.0.0", ""), three("b", "2.0.0", ""), three("c", "github:x/c#abc", "github:x/c#abc")]);
    }

    #[test]
    fn a_list_that_lies() {
        let lies = r#"{"packages":{"node_modules/react":{"version":"19.0.0","resolved":"https://registry.npmjs.org/evil/-/evil-1.0.0.tgz"},
            "node_modules/vue":{"version":"3.0.0","resolved":"https://registry.npmjs.org/../x"}}}"#;
        let expected = [three("evil", "1.0.0", ""), three("vue", "3.0.0", "https://registry.npmjs.org/../x")];
        assert_eq!(of("package-lock.json", lies), expected);
        assert!(read("package-lock.json", lies).unwrap().iter().all(|one| one.unproven));
        assert_eq!(
            arrives("x", "", Some("https://registry.npmjs.org/@a%2fb/-/b-1.0.0-beta.1.tgz")),
            one("@a/b", "1.0.0-beta.1", None)
        );
    }

    #[test]
    fn yarn_lists() {
        let old = "# yarn lockfile v1\n\n\"@a/b@^1.0\", \"@a/b@^1.2\":\n  version \"1.2.0\"\n  resolved \"https://registry.yarnpkg.com/@a/b/-/b-1.2.0.tgz#abc\"\n  dependencies:\n    c \"^3\"\n\n\
            short@npm:real@^1:\n  version \"1.0.0\"\n  resolved \"https://registry.npmjs.org/real/-/real-1.0.0.tgz\"\n\n\"d@git+https://x.com/d.git\":\n  version \"4.0.0\"\n  resolved \"git+https://x.com/d.git#abc\"\n";
        let expected =
            [three("@a/b", "1.2.0", ""), three("real", "1.0.0", ""), three("d", "4.0.0", "git+https://x.com/d.git#abc")];
        assert_eq!(of("yarn.lock", old), expected);

        let new = "\"@a/b@npm:^1\":\n  version: 1.2.0\n  resolution: \"@a/b@npm:1.2.0\"\n\n\"me@workspace:.\":\n  resolution: \"me@workspace:.\"\n\n\
            \"d@https://x.com/d.git\":\n  resolution: \"d@https://x.com/d.git#commit=abc\"\n\n\"p@patch:p@1\":\n  resolution: \"p@patch:p@npm%3A1.0.0#x\"\n";
        assert_eq!(of("yarn.lock", new), [three("@a/b", "1.2.0", ""), three("d", "", "https://x.com/d.git")]);
    }

    #[test]
    fn pnpm_and_bun_lists() {
        let nine = "lockfileVersion: '9'\n\npackages:\n\n  '@a/b@1.2.0':\n    resolution: {x: y}\n\n  c@3.0.0(react@19.0.0):\n    x: y\n\n\
            \x20 d@https://codeload.github.com/x/d/tar.gz/abc:\n    x: y\n\nsnapshots:\n\n  c@3.0.0: {}\n";
        let expected =
            [three("@a/b", "1.2.0", ""), three("c", "3.0.0", ""), three("d", "", "https://codeload.github.com/x/d/tar.gz/abc")];
        assert_eq!(of("pnpm-lock.yaml", nine), expected);
        let five = "lockfileVersion: 5\n\npackages:\n\n  /@a/b/1.2.0:\n    x: y\n\n  /c/3.0.0_react@19.0.0:\n    x: y\n";
        assert_eq!(of("pnpm-lock.yaml", five), [three("@a/b", "1.2.0", ""), three("c", "3.0.0", "")]);

        let bun = "{\n  \"packages\": {\n    \"@a/b\": [\"@a/b@1.2.0\", \"\", {}, \"sha\"],\n\n    \"me\": [\"me@workspace:packages/me\"],\n\n    \"d\": [\"d@github:x/d#abc\", {}],\n  }\n}\n";
        assert_eq!(of("bun.lock", bun), [three("@a/b", "1.2.0", ""), three("d", "", "github:x/d")]);
        assert_eq!(read("bun.lockb", "x"), None);
    }

    #[test]
    fn rust_and_python_lists() {
        let cargo = "version = 4\n\n[[package]]\nname = \"mine\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n\
            [[package]]\nname = \"g\"\nversion = \"2.0.0\"\nsource = \"git+https://github.com/x/g#abc\"\n";
        assert_eq!(of("Cargo.lock", cargo), [three("a", "1.0.0", ""), three("g", "2.0.0", "git+https://github.com/x/g#abc")]);

        let uv = "version = 1\n\n[[package]]\nname = \"mine\"\nversion = \"0.1.0\"\nsource = { virtual = \".\" }\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = { registry = \"https://pypi.org/simple\" }\nwheels = []\n\n\
            [[package]]\nname = \"g\"\nversion = \"2.0.0\"\nsource = { git = \"https://github.com/x/g\" }\n";
        assert_eq!(of("uv.lock", uv), [three("a", "1.0.0", ""), three("g", "2.0.0", "https://github.com/x/g")]);

        let poetry = "[[package]]\nname = \"a\"\nversion = \"1.0.0\"\ndescription = \"\"\nfiles = []\n";
        assert_eq!(of("poetry.lock", poetry), [three("a", "1.0.0", "")]);
    }

    #[test]
    fn the_list_can_be_further_up() {
        let (_folder, files) =
            project(&[("yarn.lock", "a@1:\n  version \"1\"\n  resolved \"x\"\n"), ("apps/web/package.json", "{}")]);
        let found = find(&files, "apps/web", &["npm", "yarn"]).unwrap();
        assert_eq!((found.tool, found.file.as_str(), found.packages.map(|all| all.len())), ("yarn", "yarn.lock", Some(1)));
        assert!(find(&files, "apps/web", &["cargo"]).is_none());
    }
}

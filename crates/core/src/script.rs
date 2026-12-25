// Finds how a project says it is built, and takes that apart into steps. They are mostly written for Linux, where a
// setting can stand in front of a command. Windows doesn't know that, so those are handed over apart.

use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub line: String,
    pub settings: Vec<(String, String)>,
}

const NAMES: [&str; 8] = ["build", "build:prod", "build:production", "build-prod", "production", "bundle", "dist", "compile"];
// Others name it as something that happens along the way. Then it only counts when a tool that builds is in it.
const OTHERS: [&str; 5] = ["heroku-postbuild", "deploy", "postinstall", "prepare", "prepublishOnly"];
const STARTS: [&str; 5] = ["start:prod", "start:production", "start", "serve", "server"];
const MAINS: [&str; 4] = ["server.js", "index.js", "app.js", "main.js"];
const DEEPEST: usize = 8;

static BUILDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s/])(?:webpack|vite|rollup|parcel|esbuild|react-scripts|gulp|grunt|vue-cli-service|rspack|tsc)\b")
        .unwrap()
});
static SETTING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^([A-Za-z_][A-Za-z0-9_]*)=("[^"]*"|'[^']*'|\S*)(?:\s+|$)"#).unwrap());
static OWN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:npm run(?:-script)?|yarn(?: run)?|pnpm(?: run)?|bun run) ([\w:.-]+)$").unwrap());
static GETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:npm (?:install|ci|i)|yarn(?: install)?|pnpm (?:install|i)|bun install)$").unwrap());

// Such as `build`, or nothing when it doesn't say.
pub fn name(list: &Value) -> Option<&'static str> {
    let of = |name: &&&str| list["scripts"][**name].as_str().filter(|line| !line.trim().is_empty());
    NAMES
        .iter()
        .find(|name| of(name).is_some())
        .or_else(|| OTHERS.iter().find(|name| of(name).is_some_and(|line| BUILDS.is_match(line))))
        .copied()
}

pub fn steps(list: &Value, name: &str) -> Result<Vec<Step>> {
    let mut all = Vec::new();
    add(list, name, &[], 0, &mut all)?;
    Ok(all)
}

// How a project that keeps running is started. The last step is the one that keeps going, and what is before it is part
// of building it.
pub fn start(list: &Value, has: impl Fn(&str) -> bool) -> Result<(Vec<Step>, Step)> {
    let named = STARTS.iter().find(|name| list["scripts"][**name].as_str().is_some_and(|line| !line.trim().is_empty()));
    let mut all = match named {
        Some(name) => steps(list, name)?,
        None => {
            let main = list["main"].as_str().into_iter().chain(MAINS).find(|file| has(file.trim_start_matches("./")));
            main.map(|file| Step { line: format!("node \"{file}\""), settings: Vec::new() }).into_iter().collect()
        }
    };
    let Some(last) = all.pop() else { bail!("it doesn't say how it is started") };
    Ok((all, last))
}

fn add(list: &Value, name: &str, settings: &[(String, String)], deep: usize, all: &mut Vec<Step>) -> Result<()> {
    if deep > DEEPEST {
        bail!("its build steps go round in a circle");
    }
    for name in [format!("pre{name}"), name.to_string(), format!("post{name}")] {
        let Some(line) = list["scripts"][&name].as_str() else { continue };
        let mut settings = settings.to_vec();
        for part in split(line) {
            let mut left = part.trim();
            // These two only set settings, and that is done here.
            for tool in ["cross-env ", "cross-env-shell "] {
                left = left.strip_prefix(tool).unwrap_or(left).trim_start();
            }
            let mut here = settings.clone();
            while let Some(found) = SETTING.captures(left) {
                here.push((found[1].into(), found[2].trim_matches(['"', '\'']).into()));
                left = &left[found[0].len()..];
            }
            if let Some(set) = left.strip_prefix("export ").and_then(|set| SETTING.captures(set)) {
                settings.push((set[1].into(), set[2].trim_matches(['"', '\'']).into()));
            } else if let Some(own) = OWN.captures(left).filter(|own| list["scripts"][&own[1]].is_string()) {
                add(list, &own[1], &here, deep + 1, all)?;
            } else if !left.is_empty() && !GETS.is_match(left) {
                all.push(Step { line: left.into(), settings: here });
            }
        }
    }
    Ok(())
}

// At each `&&` that isn't inside quotes.
fn split(line: &str) -> Vec<&str> {
    let (mut parts, mut start, mut inside) = (Vec::new(), 0, None);
    for (at, letter) in line.char_indices() {
        match inside {
            Some(quote) if quote == letter => inside = None,
            None if matches!(letter, '"' | '\'') => inside = Some(letter),
            None if at >= start && line[at..].starts_with("&&") => {
                parts.push(&line[start..at]);
                start = at + 2;
            }
            _ => {}
        }
    }
    parts.push(&line[start..]);
    parts
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn step(line: &str, settings: &[(&str, &str)]) -> Step {
        Step { line: line.into(), settings: settings.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect() }
    }

    #[test]
    fn how_it_is_built() {
        let of = |scripts: Value| name(&json!({ "scripts": scripts }));
        assert_eq!(of(json!({ "build": "vite build", "postinstall": "webpack" })), Some("build"));
        assert_eq!(
            of(json!({ "deploy": "gh-pages -d dist", "postinstall": "NODE_ENV=production webpack" })),
            Some("postinstall")
        );
        assert_eq!(of(json!({ "deploy": "gh-pages -d dist", "prepare": "husky" })), None);
        assert_eq!(of(json!({ "build": " " })), None);
    }

    #[test]
    fn how_it_is_started() {
        let list = json!({ "scripts": {
            "build": "webpack",
            "start:dev": "node server.js --dev",
            "start:prod": "npm run build && npm run start",
            "start": "NODE_ENV=production node server.js",
        }});
        let last = step("node server.js", &[("NODE_ENV", "production")]);
        assert_eq!(start(&list, |_| false).unwrap(), (vec![step("webpack", &[])], last));
        let of = |list: Value| start(&list, |file| file == "lib/a b.js" || file == "app.js").map(|(_, last)| last.line);
        assert_eq!(of(json!({ "main": "./lib/a b.js" })).unwrap(), "node \"./lib/a b.js\"");
        assert_eq!(of(json!({ "main": "gone.js" })).unwrap(), "node \"app.js\"");
        assert!(start(&json!({}), |_| false).is_err());
    }

    #[test]
    fn the_steps() {
        let list = json!({ "scripts": {
            "prebuild": "rimraf dist",
            "build": "npm install && cross-env NODE_ENV=production A='b c' npm run js && echo \"a && b\"",
            "js": "NODE_ENV=other webpack --mode production",
        }});
        let expected = [
            step("rimraf dist", &[]),
            step("webpack --mode production", &[("NODE_ENV", "production"), ("A", "b c"), ("NODE_ENV", "other")]),
            step("echo \"a && b\"", &[]),
        ];
        assert_eq!(steps(&list, "build").unwrap(), expected);
        assert!(steps(&json!({ "scripts": { "a": "npm run b", "b": "npm run a" } }), "a").is_err());
        let exported = json!({ "scripts": { "a": "export X=1 && tool" } });
        assert_eq!(steps(&exported, "a").unwrap(), [step("tool", &[("X", "1")])]);
    }
}

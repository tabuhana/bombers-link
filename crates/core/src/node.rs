// Gets Node into Link's own folder, in the version a project asks for. Never installed on the PC itself.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use ureq::Agent;

use crate::home::Home;
use crate::unpack::unpack;
use crate::web;

const MOST_ZIP: u64 = 500_000_000;

pub struct NodeSite {
    agent: Agent,
    address: String,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    files: Vec<String>,
    // `false`, or the name of a line that is looked after for years.
    lts: Value,
}

type Number = (u32, u32, u32);

impl Default for NodeSite {
    fn default() -> Self {
        Self { agent: web::agent(true), address: "https://nodejs.org/dist".into() }
    }
}

impl NodeSite {
    #[cfg(test)]
    pub fn pretend(address: &str) -> Self {
        Self { agent: web::agent(false), address: address.into() }
    }

    // The newest that fits what the project asks for, such as `16.20.2`.
    pub fn pick(&self, asked: Option<&str>) -> Result<String> {
        let mut answer = self.agent.get(format!("{}/index.json", self.address)).call().context("nodejs.org can't be reached")?;
        let all: Vec<Release> = answer.body_mut().read_json().context("nodejs.org's list couldn't be read")?;
        let asked = asked.unwrap_or("lts/*").trim();
        let fits = all.iter().filter(|one| one.files.iter().any(|file| file == "win-x64-zip"));
        let mut fits: Vec<_> =
            fits.filter_map(|one| Some((number(&one.version)?, one))).filter(|(at, one)| is_asked(asked, *at, one)).collect();
        fits.sort_by_key(|(at, _)| *at);
        let newest_wanted = matches!(asked, "node" | "latest" | "current");
        let looked_after = fits.iter().rev().find(|(_, one)| one.lts.is_string() && !newest_wanted);
        let Some((at, _)) = looked_after.or(fits.last()) else { bail!("there is no Node for Windows that fits {asked:?}") };
        Ok(format!("{}.{}.{}", at.0, at.1, at.2))
    }

    // The folder with `node.exe` in it. Got once, then kept for every app that wants the same one.
    pub fn get(&self, version: &str, home: &Home) -> Result<PathBuf> {
        let kept = home.tool("node", version);
        if kept.join("node.exe").is_file() {
            return Ok(kept);
        }
        let work = home.work()?;
        let name = format!("node-v{version}-win-x64.zip");
        let zip = work.path().join("node.zip");
        web::download(&self.agent, &format!("{}/v{version}/{name}", self.address), &zip, MOST_ZIP)
            .context("Node couldn't be downloaded")?;
        let list = self.agent.get(format!("{}/v{version}/SHASUMS256.txt", self.address)).call();
        let list =
            list.and_then(|mut list| list.body_mut().read_to_string()).context("Node's list of fingerprints couldn't be read")?;
        let published =
            list.lines().find_map(|line| line.split_once("  ").filter(|(_, file)| *file == name)).map(|(print, _)| print);
        if published != Some(web::fingerprint(&zip)?.as_str()) {
            bail!("the Node that was downloaded isn't the one its maker published, so it was thrown away");
        }
        let files = work.path().join("files");
        fs::create_dir(&files)?;
        unpack(&zip, &files)?;
        put(&files, &kept)?;
        Ok(kept)
    }
}

// In one move, so a Node that is only half there can never be taken for a whole one.
fn put(files: &Path, kept: &Path) -> Result<()> {
    fs::create_dir_all(kept.parent().context("a tool has a folder")?)?;
    fs::rename(files, kept).with_context(|| format!("{} couldn't be put in its place", kept.display()))
}

fn number(version: &str) -> Option<Number> {
    let mut parts = version.trim_start_matches('v').split('.').map(|part| part.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

static ONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(>=|<=|>|<|=|\^|~)?\s*v?(\d+|[xX*])(?:\.(\d+|[xX*]))?(?:\.(\d+|[xX*]))?(?:[-+][0-9A-Za-z.-]+)?").unwrap()
});

fn is_asked(asked: &str, at: Number, one: &Release) -> bool {
    if matches!(asked, "" | "node" | "latest" | "current" | "stable") {
        return true;
    }
    if let Some(line) = asked.strip_prefix("lts") {
        let line = line.trim_start_matches('/');
        return one.lts.as_str().is_some_and(|name| matches!(line, "" | "*") || name.eq_ignore_ascii_case(line));
    }
    asked.split("||").any(|range| {
        let range = match range.split_once(" - ") {
            Some((from, to)) => format!(">={} <={}", from.trim(), to.trim()),
            None => range.to_string(),
        };
        let mut all = ONE.captures_iter(&range).peekable();
        all.peek().is_some() && all.all(|one| is_within(&one, at))
    })
}

fn is_within(one: &regex::Captures, at: Number) -> bool {
    let part = |n: usize| one.get(n).and_then(|part| part.as_str().parse::<u32>().ok());
    let Some(first) = part(2) else { return true };
    let (second, third) = (part(3), part(3).and(part(4)));
    let from = (first, second.unwrap_or(0), third.unwrap_or(0));
    // The first one after everything that was named: `16` is all of 16.
    let after = match (second, third) {
        (Some(second), Some(third)) => (first, second, third + 1),
        (Some(second), None) => (first, second + 1, 0),
        _ => (first + 1, 0, 0),
    };
    match one.get(1).map_or("", |sign| sign.as_str()) {
        ">=" => at >= from,
        ">" => at >= after,
        "<" => at < from,
        "<=" => at < after,
        "^" => at >= from && at < (first + 1, 0, 0),
        "~" => at >= from && at < second.map_or((first + 1, 0, 0), |second| (first, second + 1, 0)),
        _ => at >= from && at < after,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::web::tests::pretend;

    const LIST: &str = r#"[
        {"version":"v25.1.0","files":["win-x64-zip"],"lts":false},
        {"version":"v24.9.0","files":["win-x64-zip"],"lts":"Krypton"},
        {"version":"v24.10.0","files":["linux-x64"],"lts":"Krypton"},
        {"version":"v18.20.0","files":["win-x64-zip"],"lts":"Hydrogen"},
        {"version":"v16.20.2","files":["win-x64-zip"],"lts":"Gallium"},
        {"version":"v16.9.1","files":["win-x64-zip"],"lts":false}]"#;

    fn zip() -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        // The same bytes each time, so the fingerprint is too.
        zip.start_file(
            "node-v16.20.2-win-x64/node.exe",
            SimpleFileOptions::default().last_modified_time(zip::DateTime::default()),
        )
        .unwrap();
        zip.write_all(b"node").unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn answer(path: &str, _: &str) -> (u16, Vec<u8>) {
        match path {
            "/index.json" => (200, LIST.into()),
            "/v16.20.2/node-v16.20.2-win-x64.zip" | "/v18.20.0/node-v18.20.0-win-x64.zip" => (200, zip()),
            "/v16.20.2/SHASUMS256.txt" => {
                let folder = tempfile::tempdir().unwrap();
                fs::write(folder.path().join("z"), zip()).unwrap();
                let print = web::fingerprint(&folder.path().join("z")).unwrap();
                (200, format!("00  node-v16.20.2.tar.gz\n{print}  node-v16.20.2-win-x64.zip\n").into_bytes())
            }
            "/v18.20.0/SHASUMS256.txt" => (200, b"00  node-v18.20.0-win-x64.zip\n".to_vec()),
            _ => (404, Vec::new()),
        }
    }

    fn site() -> NodeSite {
        NodeSite::pretend(&pretend(answer))
    }

    #[test]
    fn the_version_it_asks_for() {
        let site = site();
        for (asked, expected) in [
            ("16.x.x", "16.20.2"),
            ("v16.9", "16.9.1"),
            ("16.9.1", "16.9.1"),
            (">=14", "24.9.0"),
            ("^16.10 || ^18", "18.20.0"),
            (">=16 <18", "16.20.2"),
            ("16 - 18", "18.20.0"),
            ("~16.9.0", "16.9.1"),
            (">24", "25.1.0"),
            ("<=16.9", "16.9.1"),
            ("lts/gallium", "16.20.2"),
            ("lts/*", "24.9.0"),
            ("node", "25.1.0"),
            ("*", "24.9.0"),
        ] {
            assert_eq!(site.pick(Some(asked)).unwrap(), expected, "{asked}");
        }
        assert_eq!(site.pick(None).unwrap(), "24.9.0");
        assert!(site.pick(Some("12")).is_err() && site.pick(Some("nonsense")).is_err());
    }

    #[test]
    fn it_is_only_kept_when_it_is_the_real_one() {
        let (site, folder) = (site(), tempfile::tempdir().unwrap());
        let home = Home::at(folder.path());
        let kept = site.get("16.20.2", &home).unwrap();
        assert_eq!(fs::read(kept.join("node.exe")).unwrap(), b"node");
        assert_eq!(site.get("16.20.2", &home).unwrap(), kept);
        assert!(site.get("18.20.0", &home).unwrap_err().to_string().contains("isn't the one its maker published"));
        assert!(!home.tool("node", "18.20.0").exists());
        assert_eq!(fs::read_dir(folder.path().join("work")).unwrap().count(), 0);
    }
}

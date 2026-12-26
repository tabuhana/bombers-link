// A program its maker has already built, from the releases of a repo. Link takes that as it is, where building it would
// need tools that Link doesn't have.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use tempfile::TempDir;

use super::{GitHub, MOST_ZIP, Version};
use crate::files::Files;
use crate::home::Home;
use crate::unpack::{Unpacked, unpack_all};
use crate::web;

#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    // The repo as it was for this release, and the day of the release.
    pub version: Version,
    // What its maker calls it, such as `v1.0.1`.
    pub release: String,
    pub file: String,
    pub bytes: u64,
    // The sha256 GitHub made of it when it was put there.
    pub fingerprint: Option<String>,
    // Where its maker wrote one down too, in a file beside it.
    own_fingerprint: Option<String>,
    url: String,
}

pub struct Taken {
    pub finished: Finished,
    pub fingerprint: String,
    // Whether its maker wrote down the same one.
    pub maker_agrees: bool,
    pub unpacked: Unpacked,
    // Where its files are, without the one folder they may all be in.
    pub files: PathBuf,
    // Which of them starts it.
    pub program: String,
    _work: TempDir,
}

#[derive(Deserialize)]
struct ReleaseSays {
    tag_name: String,
    published_at: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct Tree {
    tree: Vec<Entry>,
    truncated: bool,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
}

impl GitHub {
    // Every name in the repo, without getting the repo. Nothing when it has more than GitHub tells at once.
    pub fn names(&self, version: &Version) -> Result<Option<Vec<String>>> {
        let url = format!("{}/repos/{}/{}/git/trees/{}?recursive=1", self.api, version.owner, version.name, version.commit);
        let tree: Option<Tree> = self.ask(&url, None)?;
        Ok(tree.filter(|tree| !tree.truncated).map(|tree| tree.tree.into_iter().map(|entry| entry.path).collect()))
    }

    // From the newest release, or from the one that was linked to. Nothing when that has no zip for Windows.
    pub fn finished(&self, version: &Version, rest: &[String]) -> Result<Option<Finished>> {
        let which = if rest.is_empty() { "latest".into() } else { format!("tags/{}", rest.join("/")) };
        if !which.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+/".contains(c)) {
            return Ok(None);
        }
        let whole = format!("{}/{}", version.owner, version.name);
        let release: Option<ReleaseSays> = self.ask(&format!("{}/repos/{whole}/releases/{which}", self.api), None)?;
        let Some(release) = release else { return Ok(None) };
        let Some(asset) = for_windows(&release.assets) else { return Ok(None) };
        let ours = format!("{}/{whole}/releases/download/", self.site);
        if !asset.browser_download_url.starts_with(&ours) {
            bail!("the finished program of {whole} isn't on GitHub, so nothing was downloaded");
        }
        let beside = format!("{}.sha256", asset.name);
        let (commit, _) = self.commit(&whole, std::slice::from_ref(&release.tag_name), &release.tag_name)?;
        let day = release.published_at.chars().take(10).collect();
        Ok(Some(Finished {
            version: Version { commit: commit.sha, day, folder: String::new(), ..version.clone() },
            release: release.tag_name,
            file: asset.name.clone(),
            bytes: asset.size,
            fingerprint: asset.digest.as_deref().and_then(|digest| fingerprint_in(digest.strip_prefix("sha256:")?)),
            own_fingerprint: release
                .assets
                .iter()
                .find(|other| other.name == beside && other.browser_download_url.starts_with(&ours))
                .map(|other| other.browser_download_url.clone()),
            url: asset.browser_download_url.clone(),
        }))
    }

    // Nothing of it is unpacked before its fingerprint fits.
    pub fn take(&self, finished: Finished, home: &Home) -> Result<Taken> {
        let work = home.work()?;
        let zip = work.path().join("program.zip");
        self.download(&finished.url, &zip, MOST_ZIP)?;
        let fingerprint = web::fingerprint(&zip)?;
        let own = finished.own_fingerprint.as_deref().map(|url| self.written_down(url, work.path())).transpose()?.flatten();
        if finished.fingerprint.is_none() && own.is_none() {
            bail!("nobody wrote down a fingerprint of {}, so Link can't tell whether it is the right one", finished.file);
        }
        if finished.fingerprint.iter().chain(&own).any(|wanted| *wanted != fingerprint) {
            bail!("what was downloaded isn't what its maker put there, so nothing of it was used");
        }
        let files = work.path().join("files");
        std::fs::create_dir(&files)?;
        let unpacked = unpack_all(&zip, &files)?;
        let files = without_outer_folder(&files)?;
        let program = program(&Files::open(&files)?, &finished.version.name)?;
        Ok(Taken { fingerprint, maker_agrees: own.is_some(), finished, unpacked, files, program, _work: work })
    }

    fn written_down(&self, url: &str, work: &Path) -> Result<Option<String>> {
        let file = work.join("fingerprint.txt");
        self.download(url, &file, 10_000)?;
        Ok(fingerprint_in(&String::from_utf8_lossy(&std::fs::read(file)?)))
    }
}

// The first word of what makers write: the fingerprint, and then often the name of the file.
fn fingerprint_in(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?;
    (word.len() == 64 && word.chars().all(|c| c.is_ascii_hexdigit())).then(|| word.to_lowercase())
}

// The one zip that is a whole program for this kind of PC. Installers aren't taken: they would change the PC itself.
fn for_windows(assets: &[Asset]) -> Option<&Asset> {
    let words = |name: &str| name.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(String::from).collect::<Vec<_>>();
    let never = ["arm", "arm64", "aarch64", "debug", "pdb", "symbols", "src", "source", "setup", "installer", "sdk"];
    let fits = |asset: &&Asset| {
        let words = words(&asset.name);
        asset.name.to_lowercase().ends_with(".zip")
            && words.iter().any(|word| word.starts_with("win"))
            && !words.iter().any(|word| never.contains(&word.as_str()))
    };
    // The plainest name is the program itself, and longer ones are special kinds of it.
    assets.iter().filter(fits).min_by_key(|asset| (!asset.name.contains("64"), asset.name.len(), &asset.name))
}

// Some makers put everything in one folder and others don't.
fn without_outer_folder(files: &Path) -> Result<PathBuf> {
    let mut there = std::fs::read_dir(files)?.collect::<std::io::Result<Vec<_>>>()?;
    match there.pop() {
        Some(only) if there.is_empty() && only.file_type()?.is_dir() => Ok(only.path()),
        _ => Ok(files.into()),
    }
}

fn program(files: &Files, name: &str) -> Result<String> {
    let aside = ["unins", "setup", "install", "crash", "redist", "update", "helper"];
    let file = |path: &str| path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let mut all: Vec<_> = files
        .names()
        .iter()
        .filter(|path| file(path).ends_with(".exe") && !aside.iter().any(|word| file(path).contains(word)))
        .collect();
    let depth = |path: &str| path.matches('/').count();
    let top = all.iter().map(|path| depth(path)).min().context("there is no program in it that can be opened")?;
    all.retain(|path| depth(path) == top);
    let bare = |text: &str| text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let named: Vec<_> = all.iter().copied().filter(|path| bare(file(path).trim_end_matches(".exe")) == bare(name)).collect();
    let found = match (&all[..], &named[..]) {
        ([only], _) | (_, [only]) => only.to_string(),
        _ => {
            let all: Vec<_> = all.iter().map(|path| path.to_string()).collect();
            bail!("there are more programs in it, and Link can't tell which is the one to open: {}", crate::words::few(&all, 8));
        }
    };
    match processor(&files.start_of(&found)) {
        Some(0x8664 | 0x014c) => Ok(found),
        Some(_) => bail!("{found} is made for another kind of PC"),
        None => bail!("{found} isn't a program for Windows"),
    }
}

// Which kind of processor a program is made for, as Windows writes it down.
fn processor(start: &[u8]) -> Option<u16> {
    let at = u32::from_le_bytes(start.get(60..64)?.try_into().ok()?) as usize;
    let head = start.get(at..at.checked_add(6)?)?;
    (start.starts_with(b"MZ") && head.starts_with(b"PE\0\0")).then(|| u16::from_le_bytes([head[4], head[5]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    fn asset(name: &str) -> Asset {
        Asset { name: name.into(), size: 1, digest: None, browser_download_url: String::new() }
    }

    #[test]
    fn only_a_whole_program_for_this_pc() {
        let pick = |names: &[&str]| {
            let all: Vec<_> = names.iter().map(|name| asset(name)).collect();
            for_windows(&all).map(|asset| asset.name.clone())
        };
        assert_eq!(pick(&["a-linux64.tar.gz", "a-win64.zip", "a-win64.zip.sha256"]).as_deref(), Some("a-win64.zip"));
        assert_eq!(pick(&["a-win32.zip", "a-win64-extra.zip", "a-win64.zip"]).as_deref(), Some("a-win64.zip"));
        assert_eq!(pick(&["A_Windows_x86_64.zip", "A_Windows_arm64.zip"]).as_deref(), Some("A_Windows_x86_64.zip"));
        assert_eq!(pick(&["a-darwin-x64.zip", "a-win64-setup.zip", "a-win64.exe", "a-windows.msi", "a.zip"]), None);
    }

    #[test]
    fn a_fingerprint_is_read_the_ways_it_is_written() {
        let print = "04AA513a62cd434af4e88dddc015676b6b9f80d75eb878cb27851c3551b892f4";
        for text in [format!("{print} *a.zip\n"), format!("{print}  a.zip"), print.into()] {
            assert_eq!(fingerprint_in(&text), Some(print.to_lowercase()));
        }
        assert_eq!((fingerprint_in("Not Found"), fingerprint_in("")), (None, None));
    }

    fn exe(processor: u16) -> String {
        let mut bytes = b"MZ".to_vec();
        bytes.resize(60, 0);
        bytes.extend(64u32.to_le_bytes());
        bytes.extend(b"PE\0\0");
        // Both bytes of a real one aren't words, and this only has to be the same for the test.
        bytes.extend(processor.to_le_bytes());
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn which_file_is_the_program() {
        let pick = |files: &[&str], name: &str| {
            let (_folder, files) = project(&files.iter().map(|file| (*file, "x")).collect::<Vec<_>>());
            program(&files, name).unwrap_err().to_string()
        };
        // It gets as far as looking into the one it picked.
        assert!(pick(&["Any.exe", "tools/other.exe", "unins000.exe"], "art").starts_with("Any.exe isn't"));
        assert!(pick(&["HearthAndLevy.exe", "Editor.exe"], "hearth-and-levy").starts_with("HearthAndLevy.exe isn't"));
        assert!(pick(&["bin/a.exe", "readme.txt"], "b").starts_with("bin/a.exe isn't"));
        assert!(pick(&["a.exe", "b.exe"], "c").contains("a.exe, b.exe"));
        assert!(pick(&["setup.exe", "readme.txt"], "c").contains("no program"));
        let (_folder, files) = project(&[("a.exe", &exe(0x014c))]);
        assert_eq!(program(&files, "a").unwrap(), "a.exe");
        let (_folder, files) = project(&[("a.exe", &exe(0x0200))]);
        assert!(program(&files, "a").unwrap_err().to_string().contains("another kind"));
    }
}

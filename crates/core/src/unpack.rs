// Takes a zip apart without trusting it: nothing lands outside its folder, and nothing is ever run.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use zip::ZipArchive;

const MOST_FILES: usize = 200_000;
const MOST_BYTES: u64 = 4_000_000_000;

#[derive(Debug, Default)]
pub struct Unpacked {
    pub files: usize,
    pub bytes: u64,
    // Files this PC can't hold as they are, and shortcuts to other files.
    pub left_out: Vec<String>,
}

// `into` has to be there already. The one folder GitHub puts everything in is taken off.
pub fn unpack(zip: &Path, into: &Path) -> Result<Unpacked> {
    unpack_within(zip, into, 1, MOST_FILES, MOST_BYTES)
}

// The same with every folder as it is.
pub fn unpack_all(zip: &Path, into: &Path) -> Result<Unpacked> {
    unpack_within(zip, into, 0, MOST_FILES, MOST_BYTES)
}

fn unpack_within(zip: &Path, into: &Path, off: usize, most_files: usize, most_bytes: u64) -> Result<Unpacked> {
    // The long form of a path, which has no 260 letter limit.
    let into = into.canonicalize()?;
    let mut zip = ZipArchive::new(File::open(zip)?).context("the download isn't a zip that can be read")?;
    if zip.len() > most_files {
        bail!("it has {} files, more than Link takes", zip.len());
    }
    let mut done = Unpacked::default();
    let mut taken = HashSet::new();
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at)?;
        let name = entry.name()?.to_string();
        let Some(steps) = steps(&name, off)? else { continue };
        let inside = steps.join("/");
        if entry.is_symlink() || !steps.iter().all(|step| fits_windows(step)) {
            done.left_out.push(inside);
            continue;
        }
        let to: PathBuf = steps.iter().fold(into.clone(), |path, step| path.join(step));
        if entry.is_dir() {
            fs::create_dir_all(&to)?;
            continue;
        }
        // Two names that are one on Windows.
        if !taken.insert(inside.to_lowercase()) {
            done.left_out.push(inside);
            continue;
        }
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = File::create_new(&to).with_context(|| format!("{inside} couldn't be written"))?;
        let room = most_bytes - done.bytes;
        // The size a zip gives for itself can be a lie, so what comes out is counted.
        let wrote = io::copy(&mut entry.by_ref().take(room + 1), &mut file)?;
        if wrote > room {
            bail!("it unpacks to more than Link takes");
        }
        done.files += 1;
        done.bytes += wrote;
    }
    Ok(done)
}

// The steps of a name after the folders that come off, or nothing when that is all there is.
fn steps(name: &str, off: usize) -> Result<Option<Vec<&str>>> {
    let steps: Vec<_> = name.trim_end_matches('/').split('/').collect();
    if name.starts_with('/') || name.contains(['\\', '\0']) || steps.iter().any(|step| matches!(*step, "" | "." | "..")) {
        bail!("the zip tries to write outside its folder ({name:?}), so nothing of it was used");
    }
    Ok((steps.len() > off).then(|| steps[off..].to_vec()))
}

fn fits_windows(step: &str) -> bool {
    let stem = step.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let kept_by_windows = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|port| {
            stem.strip_prefix(port)
                .is_some_and(|n| n.chars().count() == 1 && n.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c)))
        });
    !kept_by_windows
        && !step.ends_with(['.', ' '])
        && !step.contains(['<', '>', ':', '"', '|', '?', '*'])
        && !step.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    struct Try {
        folder: tempfile::TempDir,
    }

    impl Try {
        fn new(entries: &[(&str, &str)]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let mut zip = ZipWriter::new(File::create(folder.path().join("a.zip")).unwrap());
            for (name, text) in entries {
                if let Some(to) = text.strip_prefix("-> ") {
                    zip.add_symlink(*name, to, SimpleFileOptions::default()).unwrap();
                } else if name.ends_with('/') {
                    zip.add_directory(*name, SimpleFileOptions::default()).unwrap();
                } else {
                    zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                    zip.write_all(text.as_bytes()).unwrap();
                }
            }
            zip.finish().unwrap();
            fs::create_dir(folder.path().join("in")).unwrap();
            Self { folder }
        }

        fn within(&self, files: usize, bytes: u64) -> Result<Unpacked> {
            unpack_within(&self.folder.path().join("a.zip"), &self.inside(), 1, files, bytes)
        }

        fn inside(&self) -> PathBuf {
            self.folder.path().join("in")
        }
    }

    #[test]
    fn the_outer_folder_comes_off() {
        let zip = Try::new(&[("r-1/", ""), ("r-1/package.json", "{}"), ("r-1/src/a.js", "hi")]);
        let done = zip.within(10, 100).unwrap();
        assert_eq!((done.files, done.bytes, done.left_out.len()), (2, 4, 0));
        assert_eq!(fs::read_to_string(zip.inside().join("src/a.js")).unwrap(), "hi");
    }

    #[test]
    fn or_every_folder_stays() {
        let zip = Try::new(&[("a.exe", "x"), ("art/one.png", "y")]);
        assert_eq!(unpack_all(&zip.folder.path().join("a.zip"), &zip.inside()).unwrap().files, 2);
        assert!(zip.inside().join("a.exe").is_file() && zip.inside().join("art/one.png").is_file());
        let out = Try::new(&[("../bad", "x")]);
        assert!(unpack_all(&out.folder.path().join("a.zip"), &out.inside()).is_err());
    }

    #[test]
    fn nothing_lands_outside() {
        for name in ["r/../../bad", "/bad", "r/..\\..\\bad", "../bad", "r//bad"] {
            let zip = Try::new(&[(name, "bad")]);
            assert!(zip.within(10, 100).is_err(), "{name}");
            assert!(!zip.folder.path().join("bad").exists(), "{name}");
        }
    }

    #[test]
    fn what_windows_cannot_hold_is_left_out() {
        let names = ["r/NUL", "r/con.txt", "r/COM1.js", "r/a:b", "r/C:/x", "r/dot.", "r/what?", "r/aux/x.js"];
        for name in names {
            let zip = Try::new(&[(name, "x"), ("r/fine.js", "x")]);
            let done = zip.within(10, 100).unwrap();
            assert_eq!((done.files, done.left_out.len()), (1, 1), "{name}");
        }
        let zip = Try::new(&[("r/Read.me", "one"), ("r/read.me", "two"), ("r/way-out", "-> ../../bad")]);
        assert_eq!(zip.within(10, 100).unwrap().left_out, ["read.me", "way-out"]);
        assert_eq!(fs::read_to_string(zip.inside().join("Read.me")).unwrap(), "one");
    }

    #[test]
    fn ordinary_names_stay() {
        for step in ["console.js", "nullable.ts", "com.rs", "COM10", "a b", ".env", "日本.md"] {
            assert!(fits_windows(step), "{step}");
        }
    }

    #[test]
    fn too_much_is_refused() {
        let zip = Try::new(&[("r/a", "12345"), ("r/b", "12345")]);
        assert!(zip.within(1, 100).is_err());
        assert!(zip.within(10, 9).is_err());
        assert!(Try::new(&[("r/a", "12345"), ("r/b", "12345")]).within(10, 10).is_ok());
    }
}

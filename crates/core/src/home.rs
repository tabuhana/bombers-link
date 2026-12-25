// Link's own folder. Everything it keeps is in here.

use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result};
use tempfile::TempDir;

const ABOVE: &str = include_str!("above.js");
const STEP: &str = include_str!("step.js");
const LINE: &str = include_str!("line.js");

pub struct Home {
    folder: PathBuf,
}

impl Home {
    pub fn find() -> Result<Self> {
        let folder = match env::var_os("LINK_HOME") {
            Some(folder) => PathBuf::from(folder),
            None => dirs::data_local_dir().context("this PC has no folder for programs to keep things in")?.join("bombers-link"),
        };
        Ok(Self::at(&folder))
    }

    pub fn at(folder: &Path) -> Self {
        Self { folder: folder.into() }
    }

    // Tools are shared by every app that asks for the same version.
    pub fn tool(&self, name: &str, version: &str) -> PathBuf {
        self.tools().join(name).join(version)
    }

    pub fn tools(&self) -> PathBuf {
        self.folder.join("tools")
    }

    pub fn caches(&self) -> PathBuf {
        self.folder.join("cache")
    }

    pub fn locks(&self) -> PathBuf {
        self.folder.join("locks")
    }

    pub fn apps(&self) -> PathBuf {
        self.folder.join("apps")
    }

    // What every Node in a box loads first.
    pub fn first(&self) -> Result<PathBuf> {
        let folder = self.tool("box", env!("CARGO_PKG_VERSION"));
        fs::create_dir_all(&folder)?;
        let own = env::current_exe()?;
        // Beside Link itself, or one up from where a test runs.
        let channels = own.ancestors().skip(1).take(2).map(|at| at.join("channels.dll")).find(|file| file.is_file());
        let channels = fs::read(channels.context("a part of Link is missing: channels.dll")?)?;
        let ours = [("above.js", ABOVE), ("step.js", STEP), ("line.js", LINE)].map(|(name, text)| (name, text.as_bytes()));
        for (name, now) in ours.into_iter().chain([("channels.dll", &channels[..])]) {
            let file = folder.join(name);
            if fs::read(&file).ok().as_deref() != Some(now) {
                fs::write(&file, now).with_context(|| format!("{} couldn't be written", file.display()))?;
            }
        }
        Ok(folder)
    }

    // Downloads a tool keeps for next time. It can be thrown away whenever.
    pub fn cache(&self, tool: &str) -> Result<PathBuf> {
        let cache = self.caches().join(tool);
        fs::create_dir_all(&cache).with_context(|| format!("{} couldn't be made", cache.display()))?;
        Ok(cache)
    }

    // A place to get and look at one repo. It is gone when the caller is done with it.
    pub fn work(&self) -> Result<TempDir> {
        let work = self.folder.join("work");
        fs::create_dir_all(&work).with_context(|| format!("{} couldn't be made", work.display()))?;
        Ok(tempfile::tempdir_in(work)?)
    }
}

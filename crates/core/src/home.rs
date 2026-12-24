// Link's own folder. Everything it keeps is in here.

use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result};
use tempfile::TempDir;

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
        self.folder.join("tools").join(name).join(version)
    }

    // Downloads a tool keeps for next time. It can be thrown away whenever.
    pub fn cache(&self, tool: &str) -> Result<PathBuf> {
        let cache = self.folder.join("cache").join(tool);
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

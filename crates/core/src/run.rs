// Runs an app in its closed box, for as long as its window is open. The box has no network. One with a server of its own
// waits at a channel that Link's window knows, and nobody else on this PC or in the house gets in. A finished program opens
// its own window.

use std::collections::hash_map::RandomState;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use closed::{Closed, Running};

use crate::apps::App;
use crate::build::{For, last, settings};
use crate::home::Home;
use crate::recipes;

const LONGEST: Duration = Duration::from_secs(60);
// Some write down what was made only a while after it was made.
pub const AFTER: Duration = Duration::from_secs(12);
const ALL_IN_USE: i32 = 231;

pub struct Program {
    // Where its window talks to it.
    pub line: PathBuf,
    running: Running,
}

// Comes back when it is ready for its window.
pub fn start(home: &Home, app: &App) -> Result<Program> {
    let start = app.start.as_ref().context("it doesn't keep running")?;
    let version = app.tools.iter().flatten().find_map(|tool| tool.strip_prefix("node/"));
    let node = home.tool("node", version.context("it doesn't say which Node it needs")?);
    if !node.join("node.exe").is_file() {
        bail!("the Node that {} needs isn't there any more. Remove the app, keep what it saved, and add it again", app.name);
    }
    let folder = home.page(app);
    let project = start.folder.split('/').filter(|step| !step.is_empty()).fold(folder.clone(), |path, step| path.join(step));
    let own = home.saves(app).join("own");
    fs::create_dir_all(&own)?;
    let (first, says) = (home.first()?, home.says(app));
    let name = format!("bombers-link-{:016x}{:016x}", random(), random());
    let running = Closed {
        name: &app.box_name(),
        program: &node.join("node.exe"),
        args: &[first.join("step.js").into()],
        folder: &folder,
        starts_in: &project,
        own: &own,
        reads: &[&node, &first],
        env: &settings(&folder, &project, &own, &node, &first, &start.step, For::Running(&name))?,
        says: File::create(&says)?,
    }
    .start()
    .context("the closed box couldn't be opened, so nothing was run")?;
    let line = running.channel(&name)?;
    let began = Instant::now();
    loop {
        if let Some(code) = running.ended(Duration::from_millis(50))? {
            let said = String::from_utf8_lossy(&fs::read(&says)?).into_owned();
            return Err(anyhow!("it said:\n{}", last(&said)))
                .context(format!("{} stopped while it was starting ({code})", app.name));
        }
        match File::options().read(true).write(true).open(&line) {
            Ok(_) => return Ok(Program { line, running }),
            Err(error) if error.raw_os_error() == Some(ALL_IN_USE) => return Ok(Program { line, running }),
            Err(_) if began.elapsed() > LONGEST => {
                let said = String::from_utf8_lossy(&fs::read(&says)?).into_owned();
                let why = format!("{} still wasn't ready after a minute, so it was stopped", app.name);
                return Err(anyhow!("it said:\n{}", last(&said))).context(why);
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

impl Program {
    pub fn has_ended(&self) -> Result<bool> {
        Ok(self.running.ended(Duration::ZERO)?.is_some())
    }

    // Once its window has closed. Everything of it has ended when this comes back.
    pub fn finish(self) -> Result<()> {
        self.running.wait(AFTER)?;
        Ok(())
    }
}

// A finished program, which has a window of its own.
pub struct Own {
    name: String,
    running: Running,
    says: PathBuf,
}

pub fn start_own(home: &Home, app: &App) -> Result<Own> {
    let ready = app.ready.as_ref().context("it isn't a finished program")?;
    let (folder, own, says) = (home.page(app), home.saves(app).join("own"), home.says(app));
    let saves = own.join("saved");
    fs::create_dir_all(&saves)?;
    let program = ready.program.split('/').fold(folder.clone(), |path, step| path.join(step));
    let args = recipes::told(app.repo).map(|told| told.words(&saves)).unwrap_or_default();
    let running = Closed {
        name: &app.box_name(),
        program: &program,
        args: &args,
        folder: &folder,
        starts_in: program.parent().unwrap_or(&folder),
        own: &own,
        reads: &[],
        env: &told(&own)?,
        says: File::create(&says)?,
    }
    .start()
    .with_context(|| format!("{} couldn't be started in the closed box, so it didn't run", app.name))?;
    Ok(Own { name: app.name.clone(), running, says })
}

// Where Windows is, and the box's own folder for everything that would be the person's.
fn told(own: &Path) -> Result<Vec<(OsString, OsString)>> {
    let system = PathBuf::from(env::var_os("SystemRoot").context("Windows doesn't say where it is")?);
    let mut all: Vec<(OsString, OsString)> = vec![("PATH".into(), system.join("System32").into())];
    all.extend(["USERPROFILE", "APPDATA", "TEMP", "TMP"].map(|name| (name.into(), own.into())));
    all.extend(["ProgramData", "ProgramFiles"].into_iter().filter_map(|name| Some((name.into(), env::var_os(name)?))));
    all.push(("SystemRoot".into(), system.into()));
    // NVIDIA's driver finds no place in the box for what it has prepared, and would do that again at every start.
    // It doesn't make the folder itself, and says nothing when there is none.
    let graphics = own.join("graphics");
    fs::create_dir_all(&graphics)?;
    all.push(("__GL_SHADER_DISK_CACHE_PATH".into(), graphics.into()));
    Ok(all)
}

impl Own {
    // Whether it has ended, with everything it started. It is an error when that wasn't how it should go: a program that
    // was never seen should have had a window.
    pub fn has_ended(&self, was_seen: bool) -> Result<bool> {
        let Some(code) = self.running.ended(Duration::ZERO)? else { return Ok(false) };
        if self.running.still_running()? > 0 {
            return Ok(false);
        }
        if let Some(why) = what_went_wrong(code, was_seen) {
            let said = last(&String::from_utf8_lossy(&fs::read(&self.says)?));
            let why = format!("{} stopped by itself. {why}", self.name);
            return Err(if said.is_empty() { anyhow!(why) } else { anyhow!("it said:\n{said}").context(why) });
        }
        Ok(true)
    }
}

fn what_went_wrong(code: u32, was_seen: bool) -> Option<String> {
    let known = match code {
        0xc000_001d => "This PC's processor can't do something it needs",
        0xc000_0135 | 0xc000_0138 | 0xc000_0139 | 0xc000_0142 => "It needs a part that isn't on this PC",
        0xc000_0017 | 0xc000_012d => "This PC had no memory left for it",
        // Closed from outside, such as in the Task Manager.
        1 if was_seen => return None,
        0xc000_0000.. => return Some(format!("It crashed ({code:#x})")),
        0 if !was_seen => "It never opened a window",
        _ if !was_seen => return Some(format!("It gave the number {code}, and never opened a window")),
        _ => return None,
    };
    Some(known.into())
}

fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_ended_is_said_plainly() {
        let said = |code, was_seen| what_went_wrong(code, was_seen).unwrap_or_default();
        assert!(said(0xc000_001d, false).contains("processor") && said(0xc000_0135, false).contains("a part"));
        assert_eq!(said(0xc000_0005, true), "It crashed (0xc0000005)");
        assert!(said(0, false).contains("never opened") && said(3, false).contains("the number 3"));
        assert!(said(0, true).is_empty() && said(1, true).is_empty() && said(3, true).is_empty());
    }
}

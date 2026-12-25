// Runs an app that has a server of its own, in its closed box, for as long as its window is open. The box has no
// network. The app waits at a channel that Link's window knows, and nobody else on this PC or in the house gets in.

use std::collections::hash_map::RandomState;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use closed::{Closed, Running};

use crate::apps::App;
use crate::build::{For, last, settings};
use crate::home::Home;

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

fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

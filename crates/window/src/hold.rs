// Another program holds an app open through `bottle hold`, which keeps it going and keeps it from being changed meanwhile.
// It lets go when this is dropped, or when that other program ends in any way. The app then still gets its moment to save.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;

use anyhow::{Context, Result, bail};

use crate::App;

const NO_WINDOW: u32 = 0x0800_0000;

pub struct Holding {
    app: App,
    child: Child,
    // Says nothing more, and is closed when Link's program ends.
    says: Option<BufReader<ChildStdout>>,
    // As long as this is open, it holds.
    _until: ChildStdin,
}

impl Holding {
    // Waits until the app is ready, which can take a while for one that has to start first.
    pub fn start(bottle: &Path, id: &str) -> Result<Self> {
        let mut command = Command::new(bottle);
        command.args(["hold", id]);
        Self::of(command)
    }

    // The same with more said to it, such as another folder of Link's.
    pub fn of(mut command: Command) -> Result<Self> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(NO_WINDOW);
        let mut child = command.spawn().context("Link couldn't be started")?;
        let (until, said) = (child.stdin.take(), child.stdout.take());
        let (Some(until), Some(said)) = (until, said) else { bail!("Link can't be talked to") };
        let (mut line, mut said) = (String::new(), BufReader::new(said));
        said.read_line(&mut line)?;
        if line.is_empty() {
            let mut why = String::new();
            if let Some(mut said) = child.stderr.take() {
                said.read_to_string(&mut why)?;
            }
            child.wait()?;
            bail!("{}", why.trim());
        }
        let app = serde_json::from_str(&line).context("Link said something else than was expected")?;
        Ok(Self { app, child, says: Some(said), _until: until })
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    // Called once, on another thread, when it lets go. Also by itself, such as when the app has stopped.
    pub fn when_ended(&mut self, tell: impl FnOnce() + Send + 'static) {
        if let Some(mut says) = self.says.take() {
            thread::spawn(move || {
                let _ = says.read_to_end(&mut Vec::new());
                tell();
            });
        }
    }

    pub fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

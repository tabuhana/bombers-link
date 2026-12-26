use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use link::address;
use link::apps::App;
use link::check::check;
use link::get::{GitHub, Got};
use link::home::Home;
use link::known::KnownList;
use link::look::look;
use link::run::{self, Own, Program};
use link::steps::{Link, Talk};
use link::theme::Themes;

/// Turns a GitHub repo into an app that opens in Bombers
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Say what a repo is and what it needs. Nothing in it is run, and nothing is kept
    Look {
        /// A GitHub link, or owner/name
        link: String,
    },
    /// The same, and look for anything harmful in it
    Check {
        /// A GitHub link, or owner/name
        link: String,
    },
    /// Check it, get what it needs, ask you, and then build it in a closed box
    Add {
        /// A GitHub link, or owner/name
        link: String,
    },
    /// Open an app that was added
    Open {
        /// Its name
        name: String,
        /// Say how far it is in JSON, for another program
        #[arg(long)]
        json: bool,
    },
    /// Keep an app going for a window of another program, until that program closes this one's input
    #[command(hide = true)]
    Hold {
        /// Its name
        name: String,
    },
    /// Get the newest version of an app, with the same checks and the same question. What it saved stays
    Update {
        /// Its name
        name: String,
    },
    /// Remove an app. It asks what to do with what the app saved
    Remove {
        /// Its name
        name: String,
    },
    /// The apps that were added
    List {
        /// In JSON, for another program. Only apps, and only those that can be opened
        #[arg(long)]
        json: bool,
    },
}

// The window of a program that just closed is still busy with it for a moment.
const PATIENCE: Duration = Duration::from_secs(run::AFTER.as_secs() + 3);

fn main() -> ExitCode {
    let command = Args::parse().command;
    let for_a_program =
        matches!(&command, Command::Open { json: true, .. } | Command::Hold { .. } | Command::List { json: true });
    match act(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let why = if for_a_program { short(&error.to_string()) } else { format!("{error:#}") };
            // Nobody may be listening any more.
            let _ = writeln!(io::stderr(), "{why}");
            ExitCode::FAILURE
        }
    }
}

// The person gets to read it in the other program, so only what it comes down to.
fn short(why: &str) -> String {
    why.lines().next().unwrap_or_default().chars().take(400).collect()
}

// The program that reads this may be closed while the app is still open, and that must not end the app.
fn say(text: impl std::fmt::Display) {
    let _ = writeln!(io::stdout(), "{text}");
}

fn act(command: Command) -> Result<()> {
    match command {
        Command::Look { link } => {
            let got = get(&link)?;
            println!("{got}\n{}", look(&got.files(), &got.version.folder)?);
            println!("Only its files were read. Nothing in it has run, and it hasn't been checked for anything harmful.");
        }
        Command::Check { link } => {
            let got = get(&link)?;
            println!("{got}\nLooking up its packages and scanning its files...\n");
            let (look, check) = check(&got.files(), &got.version.folder, &KnownList::default())?;
            println!("{look}\n{check}");
            println!("Nothing in it has run. This is what was found, and it can't prove that there is nothing else.");
        }
        Command::Add { link } => Link::find()?.add(&link, &mut Typed)?,
        Command::Update { name } => Link::find()?.update(&name, &mut Typed)?,
        Command::Remove { name } => Link::find()?.remove(&name, &mut Typed)?,
        Command::Open { name, json } => {
            let home = Home::find()?;
            let app = home.find_app(&name)?;
            let now = move |now: &str| {
                if json {
                    say(serde_json::json!({ "now": now }));
                }
            };
            let own = app.ready.is_some().then(|| home.page(&app));
            if window::to_front(&app.id) || own.as_deref().is_some_and(window::own_to_front) {
                now("open");
                return Ok(());
            }
            now("starting");
            if app.keeps_running() && !json {
                say(format!("Starting {} in its closed box...", app.name));
            }
            if let Some(folder) = own {
                return go_alone(&home, &app, &folder, move || now("open"));
            }
            let going = go(&home, &app)?;
            window::show(&going.app, move || now("open"))?;
            if going.program.is_some() && !json {
                say("Giving it a moment to save what you made...");
            }
            going.finish()?;
        }
        Command::Hold { name } => {
            let home = Home::find()?;
            let app = home.find_app(&name)?;
            if app.ready.is_some() {
                bail!("{} opens in a window of its own", app.name);
            }
            let going = go(&home, &app)?;
            say(serde_json::to_string(&going.app)?);
            let (tell, hear) = mpsc::channel::<()>();
            thread::spawn(move || {
                let _ = io::stdin().read_to_end(&mut Vec::new());
                drop(tell);
            });
            while hear.recv_timeout(Duration::from_secs(1)) == Err(RecvTimeoutError::Timeout) {
                if going.has_stopped()? {
                    bail!("{} stopped", going.app.name);
                }
            }
            going.finish()?;
        }
        Command::List { json: true } => println!("{}", serde_json::json!({ "apps": Home::find()?.listed()? })),
        Command::List { json: false } => {
            let home = Home::find()?;
            let all = home.all()?;
            let themes = Themes::find()?.all()?;
            if all.is_empty() && themes.is_empty() {
                println!("No apps yet. Add one with: bottle add <link>");
            }
            for app in all {
                let now = if home.is_there(&app) { "the version from" } else { "removed, what it saved is kept, from" };
                println!("{} by {}, {now} {}", app.name, app.owner, app.day);
            }
            for theme in themes {
                println!("{} by {}, a theme, the version from {}", theme.id, theme.owner, theme.day);
            }
        }
    }
    Ok(())
}

// An app that is ready for its window, and can't be changed meanwhile.
struct Going {
    app: window::App,
    program: Option<Program>,
    _open: File,
}

fn go(home: &Home, app: &App) -> Result<Going> {
    // Two of the same program would write over each other's files.
    let open = if app.start.is_some() { home.while_alone(app, PATIENCE)? } else { home.while_open(app)? };
    is_there(home, app)?;
    let program = app.start.as_ref().map(|_| run::start(home, app)).transpose()?;
    let from = match &program {
        Some(program) => window::From::Program(program.line.clone()),
        None => window::From::Folder(home.page(app)),
    };
    let app = window::App { id: app.id.clone(), name: app.name.clone(), saves: home.saves(app), from };
    Ok(Going { app, program, _open: open })
}

fn is_there(home: &Home, app: &App) -> Result<()> {
    if !home.is_there(app) {
        bail!("{} was removed, and only what it saved is still here. Add it again to use it", app.name);
    }
    Ok(())
}

// A finished program: it opens its window itself, and this comes back when it has ended.
fn go_alone(home: &Home, app: &App, folder: &Path, opened: impl Fn()) -> Result<()> {
    let _open = home.while_alone(app, PATIENCE)?;
    is_there(home, app)?;
    let program: Own = run::start_own(home, app)?;
    let mut was_seen = false;
    while !program.has_ended(was_seen)? {
        if !was_seen && window::has_window(folder) {
            was_seen = true;
            opened();
        }
        // Often while the person waits for it, and then only to hear that it has ended.
        thread::sleep(Duration::from_millis(if was_seen { 500 } else { 50 }));
    }
    Ok(())
}

impl Going {
    fn has_stopped(&self) -> Result<bool> {
        self.program.as_ref().map_or(Ok(false), Program::has_ended)
    }

    // The next one may only begin once this one has ended.
    fn finish(self) -> Result<()> {
        self.program.map_or(Ok(()), Program::finish)
    }
}

// In the window this was typed in.
struct Typed;

impl Talk for Typed {
    fn say(&mut self, text: &str) {
        println!("{text}");
    }

    fn ask(&mut self, question: &str) -> Result<String> {
        print!("{question}");
        io::stdout().flush()?;
        Ok(io::stdin().lines().next().transpose()?.unwrap_or_default())
    }
}

fn get(link: &str) -> Result<Got> {
    let github = GitHub::default();
    let version = github.find(&address::read(link)?)?;
    println!("Getting {}/{} to read its files...\n", version.owner, version.name);
    github.get(version, &Home::find()?)
}

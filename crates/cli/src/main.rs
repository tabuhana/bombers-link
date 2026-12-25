use std::io::{self, Write};

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use link::address;
use link::check::check;
use link::get::{GitHub, Got};
use link::home::Home;
use link::known::KnownList;
use link::look::look;
use link::run;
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
    List,
}

fn main() -> Result<()> {
    match Args::parse().command {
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
        Command::Open { name } => {
            let home = Home::find()?;
            let app = home.find_app(&name)?;
            // Two of the same program would write over each other's files.
            let _open = if app.start.is_some() { home.while_closed(&app)? } else { home.while_open(&app)? };
            if !home.is_there(&app) {
                bail!("{} was removed, and only what it saved is still here. Add it again to use it", app.name);
            }
            let program = match app.start {
                Some(_) => {
                    println!("Starting {} in its closed box...", app.name);
                    Some(run::start(&home, &app)?)
                }
                None => None,
            };
            let page = home.page(&app);
            window::show(&window::App {
                title: &app.name,
                from: match &program {
                    Some(program) => window::From::Program(&program.line),
                    None => window::From::Folder(&page),
                },
                saves: &home.saves(&app),
                may_save_files: true,
            })?;
            if let Some(program) = program {
                println!("Giving it a moment to save what you made...");
                program.finish()?;
            }
        }
        Command::List => {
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

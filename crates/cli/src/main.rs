use std::io::{self, Write};

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use link::address;
use link::apps::App;
use link::build::build;
use link::check::{Check, check};
use link::files::Files;
use link::gather::gather;
use link::get::{GitHub, Got};
use link::home::Home;
use link::kind::Kind;
use link::known::KnownList;
use link::look::{Look, What, look};
use link::node::NodeSite;
use link::scanner::Scan;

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
            checked(&link)?;
            println!("Nothing in it has run. This is what was found, and it can't prove that there is nothing else.");
        }
        Command::Add { link } => {
            let (got, look, check) = checked(&link)?;
            if check.is_harmful() {
                bail!("something in it is known to do harm, so nothing more was downloaded");
            }
            let What::Known(what) = look.what else { bail!("Link doesn't know what this is, so it can't tell what it needs") };
            let Some(("Node", asked)) = &what.needs.language else { bail!("Link can only get what a Node project needs so far") };
            let (home, site) = (Home::find()?, NodeSite::default());
            let version = site.pick(asked.as_deref())?;
            println!("Getting Node {version}...");
            let node = site.get(&version, &home)?;
            println!("Getting its packages and scanning them. This can take minutes...\n");
            let folder = &what.part.folder;
            let gathered = gather(&Files::open(&got.files())?, folder, &node, &home)?;
            println!("{gathered}");
            if matches!(gathered.scan, Scan::Found(_)) {
                bail!("something in its packages is known to do harm, so it wasn't built");
            }
            println!("Nothing in it has run. This is what was found, and it can't prove that there is nothing else.\n");
            if what.part.kind != Kind::Page && what.part.kind != Kind::Game {
                bail!("Link can only build projects that become a page so far");
            }
            print!("Build it in a closed box, without internet and without your files? Type yes: ");
            io::stdout().flush()?;
            if io::stdin().lines().next().transpose()?.is_none_or(|said| said.trim().to_lowercase() != "yes") {
                println!("\nNot built, and nothing of it is kept.");
                return Ok(());
            }
            println!("\nBuilding {}...", got.version.name);
            let app = App::of(&got.version);
            let built = build(&got.files(), folder, gathered, &node, &home, &app.box_name())?;
            home.keep(&app, &built.page)?;
            println!("It's ready. Open it with: bombers-link open {}", app.name);
        }
        Command::Open { name } => {
            let home = Home::find()?;
            let app = home.find_app(&name)?;
            window::show(&window::App { title: &app.name, page: &home.page(&app), saves: &home.saves(&app) })?;
        }
        Command::List => {
            let all = Home::find()?.all()?;
            if all.is_empty() {
                println!("No apps yet. Add one with: bombers-link add <link>");
            }
            for app in all {
                println!("{} by {}, the version from {}", app.name, app.owner, app.day);
            }
        }
    }
    Ok(())
}

fn checked(link: &str) -> Result<(Got, Look, Check)> {
    let got = get(link)?;
    println!("{got}\nLooking up its packages and scanning its files...\n");
    let (look, check) = check(&got.files(), &got.version.folder, &KnownList::default())?;
    println!("{look}\n{check}");
    Ok((got, look, check))
}

fn get(link: &str) -> Result<Got> {
    let github = GitHub::default();
    let version = github.find(&address::read(link)?)?;
    println!("Getting {}/{} to read its files...\n", version.owner, version.name);
    github.get(version, &Home::find()?)
}

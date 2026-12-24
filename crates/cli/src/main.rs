use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use link::address;
use link::check::{Check, check};
use link::files::Files;
use link::gather::gather;
use link::get::{GitHub, Got};
use link::home::Home;
use link::known::KnownList;
use link::look::{Look, What, look};
use link::node::NodeSite;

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
    /// Check it, then get its tools and packages into Link's own folder and check those too. Nothing in it is run
    Gather {
        /// A GitHub link, or owner/name
        link: String,
    },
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
        Command::Gather { link } => {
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
            println!("{}", gather(&Files::open(&got.files())?, &what.part.folder, &node, &home)?);
            println!("Nothing in it has run. This is what was found, and it can't prove that there is nothing else.");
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

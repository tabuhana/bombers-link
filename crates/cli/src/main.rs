use anyhow::Result;
use clap::{Parser, Subcommand};
use link::address;
use link::get::GitHub;
use link::home::Home;
use link::look::look;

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
}

fn main() -> Result<()> {
    match Args::parse().command {
        Command::Look { link } => {
            let github = GitHub::default();
            let version = github.find(&address::read(&link)?)?;
            println!("Getting {}/{} to read its files...\n", version.owner, version.name);
            let got = github.get(version, &Home::find()?)?;
            println!("{got}\n{}", look(&got.files(), &got.version.folder)?);
            println!("Only its files were read. Nothing in it has run, and it hasn't been checked for anything harmful yet.");
        }
    }
    Ok(())
}

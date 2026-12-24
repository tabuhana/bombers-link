// Looks at a folder that is already on this PC and checks it, for trying Link without getting anything.

use std::env;
use std::path::Path;

use link::check::check;
use link::known::KnownList;

fn main() -> anyhow::Result<()> {
    for folder in env::args().skip(1) {
        let (look, check) = check(Path::new(&folder), "", &KnownList::default())?;
        println!("{folder}\n{look}\n{check}");
    }
    Ok(())
}

// Builds a project that is already on this PC in the box, for trying Link without getting one.
// cargo run --example make -- <its folder> <a Node of Link's, such as 16.20.2>

use std::env;
use std::path::Path;

use link::build::{Project, build};
use link::files::Files;
use link::gather::gather;
use link::home::Home;

fn main() -> anyhow::Result<()> {
    let given: Vec<_> = env::args().skip(1).collect();
    let [folder, version] = &given[..] else { anyhow::bail!("it needs a folder and a version") };
    let (folder, home) = (Path::new(folder), Home::find()?);
    let node = home.tool("node", version);
    let got = gather(&Files::open(folder)?, "", &node, &home)?;
    let project = Project { files: folder, folder: "", repo: 0, keeps_running: false };
    let built = build(&project, got, &node, &home, "bombers-link.try")?;
    println!("{}", built.page.display());
    for name in Files::open(&built.page)?.names() {
        println!("  {name}");
    }
    Ok(())
}

// Looks at a folder already on this PC, for trying a change without downloading anything.
// cargo run --example folder -- <folder>

use std::path::Path;

fn main() -> anyhow::Result<()> {
    for folder in std::env::args().skip(1) {
        println!("{folder}\n{}", link::look::look(Path::new(&folder), "")?);
    }
    Ok(())
}

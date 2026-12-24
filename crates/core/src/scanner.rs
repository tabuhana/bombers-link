// Windows' own virus scanner, asked to look through one folder. It only reports; nothing is changed or removed.

use std::env;
use std::path::{self, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub enum Scan {
    Clean,
    Found(Vec<String>),
    // With the reason, because no answer isn't a good answer.
    NotDone(String),
}

// Found by its full place, never by name: a name could start a program that only calls itself that.
fn place() -> Option<PathBuf> {
    let place = PathBuf::from(env::var_os("ProgramFiles")?).join("Windows Defender").join("MpCmdRun.exe");
    place.is_file().then_some(place)
}

pub fn scan(folder: &Path) -> Scan {
    let Some(place) = place() else { return Scan::NotDone("Windows' scanner isn't on this PC".into()) };
    // It only takes a whole place, and calls anything shorter a failure.
    let Ok(folder) = path::absolute(folder) else { return Scan::NotDone("its folder can't be found".into()) };
    let asked = Command::new(place).args(["-Scan", "-ScanType", "3", "-DisableRemediation", "-File"]).arg(folder).output();
    match asked {
        Ok(answer) => read(answer.status.code(), &String::from_utf8_lossy(&answer.stdout)),
        Err(error) => Scan::NotDone(format!("Windows' scanner couldn't be started: {error}")),
    }
}

fn read(code: Option<i32>, said: &str) -> Scan {
    if code == Some(0) {
        return Scan::Clean;
    }
    let mut found: Vec<_> = said
        .lines()
        .filter_map(|line| Some(line.trim().strip_prefix("Threat ")?.trim_start().strip_prefix(':')?.trim().to_string()))
        .collect();
    found.sort();
    found.dedup();
    if found.is_empty() {
        // Its words are in the PC's own language, so without a name it can't be told apart from not finishing.
        return Scan::NotDone("Windows' scanner stopped, or found something and didn't say what".into());
    }
    Scan::Found(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says_is_understood() {
        assert_eq!(read(Some(0), "Scanning C:\\x found no threats.\r\n"), Scan::Clean);
        let said = "Scanning C:\\x found 2 threats.\r\n\r\n<=====LIST OF DETECTED THREATS=====>\r\n----- Threat information -----\r\n\
            Threat                  : Trojan:JS/One\r\nResources               : 1 total\r\n    file                : C:\\x\\a.js\r\n\
            Threat                  : Trojan:JS/One\r\n";
        assert_eq!(read(Some(2), said), Scan::Found(vec!["Trojan:JS/One".into()]));
        assert!(matches!(read(Some(2), "CmdTool: Failed with hr = 0x800106ba"), Scan::NotDone(_)));
        assert!(matches!(read(None, ""), Scan::NotDone(_)));
    }

    #[test]
    fn an_ordinary_folder_is_clean() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.js"), "hello()").unwrap();
        assert_eq!(scan(folder.path()), Scan::Clean);
        assert_eq!(scan(Path::new("examples")), Scan::Clean);
    }
}

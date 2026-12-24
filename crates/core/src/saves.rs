// Where a project keeps what a person makes in it, by the words in its code.

use std::sync::LazyLock;

use crate::code::{Code, Seen, Sign, seen};
use crate::kind::Kind;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    LocalStorage,
    BrowserDatabase,
    BrowserFiles,
    Cookies,
    Sqlite,
    Files,
}

const JS: &[&str] = &["js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte", "astro", "html", "htm"];
const PY: &[&str] = &["py"];
const RS: &[&str] = &["rs"];

static SIGNS: LazyLock<Vec<Sign<Place>>> = LazyLock::new(|| {
    vec![
        Sign::new(Place::LocalStorage, JS, r"\blocalStorage\b|redux-persist|createJSONStorage|atomWithStorage|\buseLocalStorage"),
        Sign::new(Place::BrowserDatabase, JS, r#"\bindexedDB\b|["'](?:dexie|idb|idb-keyval|localforage|pouchdb|rxdb)["']"#),
        Sign::new(Place::BrowserFiles, JS, r"storage\.getDirectory\("),
        Sign::new(Place::Cookies, JS, r#"document\.cookie\s*=|["'](?:js-cookie|universal-cookie|react-cookie)["']"#),
        Sign::new(Place::Sqlite, JS, r#"["'](?:better-sqlite3|node:sqlite|bun:sqlite|sqlite3?|sql\.js)["']"#),
        Sign::new(Place::Sqlite, PY, r"^\s*(?:import|from)\s+(?:sqlite3|aiosqlite)\b|sqlite://"),
        Sign::new(Place::Sqlite, RS, r"\brusqlite::|sqlite://"),
        Sign::new(
            Place::Files,
            JS,
            r#"\b(?:writeFile|writeFileSync|appendFile|appendFileSync|createWriteStream|outputJson)\(|["'](?:lowdb|electron-store)["']"#,
        ),
        Sign::new(Place::Files, PY, r#"\bopen\([^)]*,\s*(?:mode\s*=\s*)?["'][wax]|\.write_(?:text|bytes)\(|\bjson\.dump\("#),
        Sign::new(Place::Files, RS, r"\bfs::write\(|\bFile::create"),
    ]
});

pub fn find(code: &Code, kind: Kind) -> Vec<(Place, Seen)> {
    // A page can't write to the PC, so code in it that would is part of how it is built.
    let is_page = matches!(kind, Kind::Page | Kind::Game);
    seen(&SIGNS, code.lines(), |place, _| !(is_page && matches!(place, Place::Files | Place::Sqlite)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    fn places(files: &[(&str, &str)], kind: Kind) -> Vec<Place> {
        let (_folder, files) = project(files);
        find(&Code::read(&files, &[""]), kind).into_iter().map(|(place, _)| place).collect()
    }

    #[test]
    fn a_page_saves_in_the_browser() {
        let files = [
            ("src/a.js", "const x = 1;\nlocalStorage.setItem('a', x);\nlocalStorage.b = 2;\n// document.cookie = 'no'\n"),
            ("src/b.ts", "import Dexie from 'dexie';\n"),
            ("src/c.js", "fs.writeFileSync('x', y)"),
            ("tests/d.js", "document.cookie = 'no'"),
        ];
        assert_eq!(places(&files, Kind::Page), [Place::LocalStorage, Place::BrowserDatabase]);
        assert_eq!(places(&files, Kind::Served), [Place::LocalStorage, Place::BrowserDatabase, Place::Files]);
        let (_folder, files) = project(&files);
        let seen = find(&Code::read(&files, &[""]), Kind::Page).remove(0).1;
        assert_eq!(seen, Seen { file: "src/a.js".into(), line: 2, more: 1 });
    }

    #[test]
    fn a_program_saves_on_the_pc() {
        let python =
            [("a.py", "import sqlite3\nwith open('notes.txt', 'w') as f:\n"), ("b.py", "open('notes.txt')\nopen('a', 'r')\n")];
        assert_eq!(places(&python, Kind::Terminal), [Place::Sqlite, Place::Files]);
        assert_eq!(places(&[("src/main.rs", "std::fs::write(a, b)?;")], Kind::Terminal), [Place::Files]);
        assert_eq!(places(&[("a.py", "open('a', 'r')")], Kind::Terminal), []);
    }
}

// What was found, in plain words, for the typed command and for Bombers.

use std::fmt::{self, Display, Formatter};

use crate::code::Seen;
use crate::get::Got;
use crate::kind::{Kind, Language, Part};
use crate::look::{Known, Look, What};
use crate::needs::Needs;
use crate::saves::Place;

// Words out of a repo go on somebody's screen, so nothing in them may move the cursor or turn the writing around.
pub fn plain(text: &str) -> String {
    let hides = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    text.chars().filter(|c| !hides(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub fn number(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

pub fn what_it_is(part: &Part) -> String {
    let with = part.made_with.map(|name| format!(" made with {name}")).unwrap_or_default();
    let language = match part.language {
        Some(Language::JavaScript) => "JavaScript ",
        Some(Language::Python) => "Python ",
        Some(Language::Rust) => "Rust ",
        None => "",
    };
    match part.kind {
        Kind::Theme => "A theme. Only its colours and pictures are used, and nothing in it runs.".into(),
        Kind::Page => match part.made_with {
            Some("Angular" | "Astro" | "Ember") => {
                format!("An {} app. Once it is built, it is only a page.", part.made_with.unwrap_or_default())
            }
            Some(name) => format!("A {name} app. Once it is built, it is only a page."),
            None if part.language.is_some() => "A web app. Once it is built, it is only a page.".into(),
            None => "A web page, ready as it is.".into(),
        },
        Kind::Game => format!("A game{with}. It is a page."),
        Kind::Served => format!(
            "A {language}program with a page of its own{}. It keeps running on this PC while it is open.",
            with.replacen(" made", ", made", 1)
        ),
        Kind::Window if part.also_a_page => {
            format!("A program with its own window{with}. Its look is a page too, so it may open as one.")
        }
        Kind::Window => format!("A {language}program with its own window{with}. It can't open inside Bombers."),
        Kind::Terminal => format!("A {language}program for the terminal."),
        Kind::Library => format!("A {language}library, for other programs to use. There is nothing to open."),
    }
}

fn place(place: Place) -> &'static str {
    match place {
        Place::LocalStorage => "the browser's local storage",
        Place::BrowserDatabase => "the browser's database",
        Place::BrowserFiles => "the browser's own files",
        Place::Cookies => "cookies",
        Place::Sqlite => "a SQLite file",
        Place::Files => "files it writes",
    }
}

pub fn seen(seen: &Seen) -> String {
    let more = if seen.more > 0 { format!(", and {} more", number(seen.more)) } else { String::new() };
    format!("({}:{}{more})", plain(&seen.file), seen.line)
}

pub struct Rows<'a, 'b> {
    pub out: &'a mut Formatter<'b>,
}

impl Rows<'_, '_> {
    pub fn row(&mut self, name: &str, lines: &[String]) -> fmt::Result {
        for (at, line) in lines.iter().enumerate() {
            writeln!(self.out, "  {:<12}{line}", if at == 0 { name } else { "" })?;
        }
        Ok(())
    }
}

fn needs(needs: &Needs) -> Vec<String> {
    let mut lines = Vec::new();
    match &needs.language {
        Some((language, Some(version))) => lines.push(format!("{language} {}", plain(version))),
        Some((language, None)) => lines.push(format!("{language}, any version as far as it says")),
        None => {}
    }
    if let Some(count) = &needs.packages {
        let which = if count.exact { "" } else { " that it names, and whatever those need" };
        let one = if count.packages == 1 { "package" } else { "packages" };
        lines.push(format!("{} {one}{which}, through {}", number(count.packages), count.tool));
    }
    lines.extend(needs.outside.iter().map(|what| format!("maybe {what}, which Link can't bring along")));
    if !needs.settings.is_empty() {
        lines.push(format!("it reads these settings: {}", few(&needs.settings, 8)));
    }
    if lines.is_empty() {
        lines.push("nothing".into());
    }
    lines
}

pub fn few(all: &[String], most: usize) -> String {
    let shown = all.iter().take(most).map(|one| plain(one)).collect::<Vec<_>>().join(", ");
    if all.len() > most { format!("{shown} and {} more", all.len() - most) } else { shown }
}

fn known(rows: &mut Rows, known: &Known) -> fmt::Result {
    let part = &known.part;
    let mut what = vec![what_it_is(part)];
    if part.guessed {
        what.push("That is a guess: it has a way to start, and nothing says what it is.".into());
    }
    if !part.folder.is_empty() {
        what.push(format!("It is in the folder {}", plain(&part.folder)));
    }
    rows.row("What it is", &what)?;
    let others: Vec<_> =
        known.others.iter().map(|other| if other.folder.is_empty() { "the top".into() } else { other.folder.clone() }).collect();
    if !others.is_empty() {
        rows.row("Also in it", &[few(&others, 6)])?;
    }
    if part.kind == Kind::Theme {
        return Ok(());
    }
    rows.row("Needs", &needs(&known.needs))?;
    let mut saves: Vec<_> = known.saves.iter().map(|(what, at)| format!("{} {}", place(*what), seen(at))).collect();
    if saves.is_empty() {
        saves.push("nothing that was found".into());
    }
    rows.row("Saves in", &saves)?;
    let names =
        |only: bool| known.sites.iter().filter(|site| site.only_a_link == only).map(|site| site.name.clone()).collect::<Vec<_>>();
    let (used, linked) = (names(false), names(true));
    let mut sites = Vec::new();
    if !used.is_empty() {
        sites.push(format!("its code names {}", few(&used, 12)));
    }
    if !linked.is_empty() {
        sites.push(format!("{} it only links to", number(linked.len())));
    }
    if sites.is_empty() {
        sites.push("none in its own code".into());
    }
    rows.row("Sites", &sites)
}

impl Display for Look {
    fn fmt(&self, out: &mut Formatter) -> fmt::Result {
        let mut rows = Rows { out };
        match &self.what {
            What::Known(what) => known(&mut rows, what)?,
            What::Unknown(Some(language)) => {
                rows.row("What it is", &[format!("Something in {language}. Link can't work with that yet.")])?
            }
            What::Unknown(None) => rows.row("What it is", &["Link can't tell.".into()])?,
        }
        if !self.elsewhere.is_empty() {
            rows.row("Missing", &[format!("parts of it are in other repos: {}", few(&self.elsewhere, 6))])?;
        }
        if self.big_files_apart {
            rows.row("Missing", &["its big files are kept apart from the repo, so they weren't in the download".into()])?;
        }
        rows.row("Licence", &[self.licence.unwrap_or("it has none, so its maker hasn't said what you may do with it").into()])
    }
}

impl Display for Got {
    fn fmt(&self, out: &mut Formatter) -> fmt::Result {
        let version = &self.version;
        writeln!(out, "{} by {}", plain(&version.name), plain(&version.owner))?;
        if let Some(about) = &version.about {
            writeln!(out, "  {}", plain(about))?;
        }
        let short: String = version.commit.chars().take(7).collect();
        let (files, bytes) = (number(self.unpacked.files), size(self.unpacked.bytes));
        writeln!(out, "  version {short} from {}, {files} files, {bytes}", plain(&version.day))?;
        if version.archived {
            writeln!(out, "  Its maker has stopped working on it.")?;
        }
        if !self.unpacked.left_out.is_empty() {
            writeln!(out, "  Left out, because this PC can't hold them as they are: {}", few(&self.unpacked.left_out, 6))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;
    use crate::look::look;

    #[test]
    fn a_look_reads_plainly() {
        let (folder, _) = project(&[
            ("package.json", r#"{"engines":{"node":"16.x.x"},"dependencies":{"react":"16"}}"#),
            ("package-lock.json", r#"{"packages":{"":{},"node_modules/a":{}}}"#),
            ("src/a.jsx", "localStorage.a = 1;\nlocalStorage.b = 1;\nfetch('https://count.io')\n<a href=\"https://friend.org\">"),
        ]);
        let expected = "  What it is  A React app. Once it is built, it is only a page.\n\
            \x20 Needs       Node 16.x.x\n\
            \x20             1 package, through npm\n\
            \x20 Saves in    the browser's local storage (src/a.jsx:1, and 1 more)\n\
            \x20 Sites       its code names count.io\n\
            \x20             1 it only links to\n\
            \x20 Licence     it has none, so its maker hasn't said what you may do with it\n";
        assert_eq!(look(folder.path(), "").unwrap().to_string(), expected);
    }

    #[test]
    fn words_from_a_repo_cannot_play_tricks() {
        assert_eq!(plain("a\u{1b}[2Jb\nc\u{202e}d\u{200b}"), "a [2Jb cd");
    }

    #[test]
    fn numbers_and_sizes() {
        assert_eq!([number(0), number(999), number(1692), number(1_234_567)], ["0", "999", "1,692", "1,234,567"]);
        assert_eq!([size(1), size(6_600_000), size(2_000_000_000)], ["1 KB", "6.6 MB", "2.0 GB"]);
    }
}

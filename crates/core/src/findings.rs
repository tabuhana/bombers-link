// What the check found, in plain words. It never says that something is safe, because no check can know that.

use std::fmt::{self, Display, Formatter};

use crate::check::{Check, LookedUp};
use crate::gather::Gathered;
use crate::get::finished::Taken;
use crate::inside::{Does, Hidden, Inside};
use crate::scanner::Scan;
use crate::words::{Rows, few, number, plain, seen, size};

fn does(does: Does) -> &'static str {
    match does {
        Does::RunsPrograms => "starts other programs",
        Does::RunsText => "runs text as if it were code",
        Does::DownloadsToRun => "downloads something and runs it",
        Does::NamesSecrets => "names places where keys and passwords are kept",
        Does::ReadsAllSettings => "reads all of this PC's settings at once",
        Does::StartsWithThePc => "can make something start with the PC",
    }
}

fn hidden(hidden: Hidden) -> &'static str {
    match hidden {
        Hidden::Invisible => "letters nobody can see",
        Hidden::Scrambled => "code scrambled so it can't be read",
        Hidden::OffScreen => "code pushed far off to the side",
        Hidden::OneLine => "code squeezed onto one line, which is common and hard to read",
    }
}

fn counted(n: usize, one: &str, more: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { more })
}

fn scan(scan: &Scan) -> Vec<String> {
    match scan {
        Scan::Clean => vec!["Windows' scanner found nothing".into()],
        Scan::Found(what) => vec![format!("Windows' scanner found {}", few(what, 6))],
        Scan::NotDone(why) => vec![format!("not done. {}", plain(why))],
    }
}

fn packages(check: &Check) -> Vec<String> {
    let mut lines = Vec::new();
    match &check.packages.looked_up {
        LookedUp::NothingToAsk => lines.push("none to look up".into()),
        LookedUp::NotExact => lines.push("not looked up yet. It doesn't say which versions it gets".into()),
        LookedUp::NotDone(why) => lines.push(format!("not looked up. {}", plain(why))),
        LookedUp::Done(known) => {
            let bad = if known.harmful.is_empty() {
                "none is known to be harmful".into()
            } else {
                format!("{} known to be harmful:", number(known.harmful.len()))
            };
            lines.push(format!("{} looked up, {bad}", number(known.asked)));
            lines.extend(known.harmful.iter().map(|(who, why)| format!("  {}: {}", plain(who), plain(why))));
            if known.flawed > 0 {
                lines.push(format!(
                    "{} known weak spots. That is a mistake in it, not an attack",
                    counted(known.flawed, "has", "have")
                ));
            }
        }
    }
    let elsewhere: Vec<_> = check.packages.elsewhere.iter().map(|(name, from)| format!("{name} from {from}")).collect();
    if !elsewhere.is_empty() {
        lines.push(format!("{} from places no list covers: {}", counted(elsewhere.len(), "comes", "come"), few(&elsewhere, 4)));
    }
    lines
}

fn runs(check: &Check) -> Vec<String> {
    let mut lines: Vec<_> =
        check.inside.by_itself.iter().map(|(runs, file)| format!("when installed: {} ({})", plain(runs), plain(file))).collect();
    if !check.packages.run.is_empty() {
        let who = &check.packages.run;
        let how_many = if who.len() == 1 { "does 1".into() } else { format!("do {}", number(who.len())) };
        lines.push(format!("so {how_many} of its packages: {}", few(who, 8)));
    }
    lines.extend(check.inside.settings.iter().map(|(file, what)| format!("{} {what}", plain(file))));
    if lines.is_empty() {
        lines.push("nothing that was found".into());
    }
    lines
}

fn or_nothing(lines: Vec<String>) -> Vec<String> {
    if lines.is_empty() { vec!["nothing that was found".into()] } else { lines }
}

fn inside(rows: &mut Rows, inside: &Inside) -> fmt::Result {
    rows.row("Hidden", &or_nothing(inside.hidden.iter().map(|(what, at)| format!("{} {}", hidden(*what), seen(at))).collect()))?;
    let mut brought = Vec::new();
    if !inside.programs.is_empty() {
        brought.push(format!(
            "{}: {}",
            counted(inside.programs.len(), "ready-made program", "ready-made programs"),
            few(&inside.programs, 6)
        ));
    }
    if !inside.packed.is_empty() {
        brought.push(format!(
            "{} that Link can't look into: {}",
            counted(inside.packed.len(), "packed file", "packed files"),
            few(&inside.packed, 6)
        ));
    }
    if !inside.brought.is_empty() {
        brought.push(format!("folders only the virus scanner looked through: {}", few(&inside.brought, 4)));
    }
    rows.row("Brings", &or_nothing(brought))?;
    rows.row("Its code", &or_nothing(inside.does.iter().map(|(what, at)| format!("{} {}", does(*what), seen(at))).collect()))
}

impl Display for Check {
    fn fmt(&self, out: &mut Formatter) -> fmt::Result {
        if self.is_harmful() {
            writeln!(out, "  DON'T USE THIS ONE. Something in it is known to do harm.\n")?;
        }
        let mut rows = Rows { out };
        rows.row("Virus scan", &scan(&self.scan))?;
        rows.row("Packages", &packages(self))?;
        rows.row("Runs itself", &runs(self))?;
        inside(&mut rows, &self.inside)
    }
}

// A finished program and what little can be told about one.
pub struct Look {
    pub scan: Scan,
    // Who signed the program, when Windows trusts them.
    pub signer: Option<String>,
    pub programs: Vec<String>,
    pub parts: usize,
    pub licence: Option<&'static str>,
}

pub struct Report<'a>(pub &'a Taken, pub &'a Look);

impl Display for Report<'_> {
    fn fmt(&self, out: &mut Formatter) -> fmt::Result {
        let Self(taken, look) = self;
        let (finished, version) = (&taken.finished, &taken.finished.version);
        if matches!(look.scan, Scan::Found(_)) {
            writeln!(out, "  DON'T USE THIS ONE. Something in it is known to do harm.\n")?;
        }
        writeln!(out, "{} by {}", plain(&version.name), plain(&version.owner))?;
        if let Some(about) = &version.about {
            writeln!(out, "  {}", plain(about))?;
        }
        let (release, day) = (plain(&finished.release), plain(&version.day));
        let (files, bytes) = (number(taken.unpacked.files), size(taken.unpacked.bytes));
        writeln!(out, "  {release} from {day}, {files} files, {bytes}")?;
        if version.archived {
            writeln!(out, "  Its maker has stopped working on it.")?;
        }
        if !taken.unpacked.left_out.is_empty() {
            writeln!(out, "  Left out, because this PC can't hold them as they are: {}", few(&taken.unpacked.left_out, 6))?;
        }
        let mut rows = Rows { out };
        let what = "A finished Windows program with a window of its own. Its maker built it, and Link can't read what is in one.";
        rows.row("What it is", &[what.into()])?;
        let who = match (finished.fingerprint.is_some(), taken.maker_agrees) {
            (true, true) => "GitHub and its maker wrote down",
            (true, false) => "GitHub wrote down",
            _ => "its maker wrote down",
        };
        rows.row("Fingerprint", &[format!("the same as {who}, so this is the file that was put there")])?;
        rows.row("Virus scan", &scan(&look.scan))?;
        let signer = match &look.signer {
            Some(name) => format!("signed by {}", plain(name)),
            None => "nobody that Windows knows. Only its place on GitHub says who made it".into(),
        };
        rows.row("Signed by", &[signer])?;
        let parts = counted(look.parts, "part to go with it", "parts to go with it");
        let programs = counted(look.programs.len(), "program", "programs");
        rows.row("Brings", &[format!("{programs}: {}, and {parts}", few(&look.programs, 6))])?;
        rows.row("In the box", &["no internet, no other PC in the house, none of your files and not what you copied".into()])?;
        rows.row("Licence", &[look.licence.unwrap_or("it has none, so its maker hasn't said what you may do with it").into()])
    }
}

impl Display for Gathered {
    fn fmt(&self, out: &mut Formatter) -> fmt::Result {
        if matches!(self.scan, Scan::Found(_)) {
            writeln!(out, "  DON'T USE THIS ONE. Something in its packages is known to do harm.\n")?;
        }
        let mut rows = Rows { out };
        rows.row("Packages", &[format!("{} got, none of them run", number(self.packages))])?;
        rows.row("Virus scan", &scan(&self.scan))?;
        let run: Vec<_> = self.run.iter().map(|(who, what)| format!("{} wants to run: {}", plain(who), plain(what))).collect();
        rows.row("Runs itself", &or_nothing(run))?;
        let programs = (!self.programs.is_empty()).then(|| {
            format!("{}: {}", counted(self.programs.len(), "ready-made program", "ready-made programs"), few(&self.programs, 6))
        });
        rows.row("Brings", &or_nothing(programs.into_iter().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Packages;
    use crate::code::Seen;
    use crate::known::Known;

    #[test]
    fn nothing_found_is_never_called_safe() {
        let known = Known { asked: 1434, flawed: 1, ..Known::default() };
        let packages = Packages { looked_up: LookedUp::Done(known), ..Packages::default() };
        let said = Check { scan: Scan::Clean, packages, inside: Inside::default() }.to_string();
        let expected = "  Virus scan  Windows' scanner found nothing\n\
            \x20 Packages    1,434 looked up, none is known to be harmful\n\
            \x20             1 has known weak spots. That is a mistake in it, not an attack\n\
            \x20 Runs itself nothing that was found\n\
            \x20 Hidden      nothing that was found\n\
            \x20 Brings      nothing that was found\n\
            \x20 Its code    nothing that was found\n";
        assert_eq!(said, expected);
        assert!(!said.contains("safe"));
    }

    #[test]
    fn harm_comes_first() {
        let known = Known { asked: 2, harmful: vec![("bad 1.0.0".into(), "steals\u{1b} keys (MAL-1)".into())], flawed: 0 };
        let packages = Packages {
            looked_up: LookedUp::Done(known),
            elsewhere: vec![("b".into(), "git+https://x.example".into())],
            run: vec!["core-js".into(), "husky".into()],
        };
        let inside = Inside {
            by_itself: vec![("node evil.js".into(), "package.json".into())],
            programs: vec!["a.exe".into()],
            does: vec![(Does::NamesSecrets, Seen { file: "a.js".into(), line: 3, more: 1 })],
            ..Inside::default()
        };
        let said = Check { scan: Scan::NotDone("it isn't there".into()), packages, inside }.to_string();
        assert!(said.trim_start().starts_with("DON'T USE THIS ONE"));
        for words in [
            "not done. it isn't there",
            "1 known to be harmful:",
            "bad 1.0.0: steals  keys (MAL-1)",
            "1 comes from places no list covers: b from git+https://x.example",
            "when installed: node evil.js (package.json)",
            "so do 2 of its packages: core-js, husky",
            "1 ready-made program: a.exe",
            "names places where keys and passwords are kept (a.js:3, and 1 more)",
        ] {
            assert!(said.contains(words), "{words}\n{said}");
        }
    }
}

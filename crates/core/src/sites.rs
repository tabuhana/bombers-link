// The outside sites a project's code names. Naming one doesn't prove that it is called.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::code::{Code, Line, Seen, note};

#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub name: String,
    // Only ever somewhere to click through to, or a note about the page itself.
    pub only_a_link: bool,
    pub seen: Seen,
}

static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:https?|wss?)://(?:www\.)?([a-z0-9](?:[a-z0-9.-]*[a-z0-9])?\.[a-z]{2,})\b").unwrap());

// Names of formats that look like addresses, and made-up ones.
const NOT_SITES: [&str; 6] = ["w3.org", "schema.org", "json-schema.org", "example.com", "example.org", "example.net"];

pub fn find(code: &Code) -> Vec<Site> {
    let mut sites: BTreeMap<String, (Option<Seen>, Option<Seen>)> = BTreeMap::new();
    for line in code.lines() {
        for address in ADDRESS.captures_iter(line.line) {
            let name = address[1].to_lowercase();
            if NOT_SITES.iter().any(|not| name == *not || name.ends_with(&format!(".{not}")))
                || [".example", ".test", ".local", ".localhost"].iter().any(|end| name.ends_with(end))
            {
                continue;
            }
            let at = address.get(0).map_or(0, |found| found.start());
            // Part of a longer address, as in a link to an archived page.
            let word = line.line[..at].rsplit(|c: char| c.is_whitespace() || "\"'`<>()".contains(c)).next();
            if word.is_some_and(|word| word.contains("://")) {
                continue;
            }
            let (used, linked) = sites.entry(name).or_default();
            note(if is_a_link(&line, at) { linked } else { used }, &line);
        }
    }
    let site = |(name, (used, linked)): (String, (Option<Seen>, Option<Seen>))| {
        let only_a_link = used.is_none();
        Some(Site { name, only_a_link, seen: used.or(linked)? })
    };
    sites.into_iter().filter_map(site).collect()
}

fn is_a_link(line: &Line, at: usize) -> bool {
    let before = &line.text[..line.start + at];
    let Some(tag) = before.rfind('<') else { return false };
    let inside = &before[tag + 1..];
    let name: String = inside.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let gives = inside.trim_end_matches(['"', '\'', '`', '{', ' ']);
    match name.to_lowercase().as_str() {
        "a" => gives.ends_with("href="),
        "meta" => gives.ends_with("content="),
        "link" => ["canonical", "license", "author", "me"].iter().any(|what| inside.contains(&format!("rel=\"{what}\""))),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    #[test]
    fn used_and_only_linked_to() {
        let (_folder, files) = project(&[
            (
                "index.html",
                "<meta property=\"og:url\" content=\"https://www.mine.com/\" />\n<link rel=\"canonical\" href=\"https://mine.com\">\n\
                 <iframe\n  src=\"https://buttons.com/b.html\"></iframe>\n<svg xmlns=\"http://www.w3.org/2000/svg\">",
            ),
            (
                "src/a.jsx",
                "<a\n  target=\"_blank\"\n  href=\"https://friend.org/x\">hi</a>\n<A href={'https://both.io'} />\nfetch(`https://both.io/count`)\n\
                 new WebSocket('wss://live.both.io:80')\n// https://comment.com\nfetch(`https://${host}/x`)\nconst dev = 'http://localhost:3000' + 'https://api.example.com'\nconst old = 'https://both.io/web/2020/https://kept.com/x'",
            ),
        ]);
        let sites = find(&Code::read(&files, &[""]));
        let of = |only| sites.iter().filter(|site| site.only_a_link == only).map(|site| site.name.as_str()).collect::<Vec<_>>();
        assert_eq!(of(false), ["both.io", "buttons.com", "live.both.io"]);
        assert_eq!(of(true), ["friend.org", "mine.com"]);
        assert_eq!(sites[0].seen, Seen { file: "src/a.jsx".into(), line: 5, more: 1 });
    }
}

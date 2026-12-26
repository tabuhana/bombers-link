// Everything Link can tell about a project from its files alone.

use std::path::Path;

use anyhow::{Result, bail};

use crate::code::{Code, Seen};
use crate::files::Files;
use crate::kind::{self, Part};
use crate::needs::{self, Needs};
use crate::saves::{self, Place};
use crate::sites::{self, Site};

#[derive(Debug)]
pub struct Look {
    pub what: What,
    pub licence: Option<&'static str>,
    // Pieces of it that live in other repos, so they weren't in the download.
    pub elsewhere: Vec<String>,
    // Its big files are kept apart, and only notes about them were in the download.
    pub big_files_apart: bool,
}

#[derive(Debug)]
pub enum What {
    Known(Box<Known>),
    // With the language, when that much is clear.
    Unknown(Option<&'static str>),
}

#[derive(Debug)]
pub struct Known {
    pub part: Part,
    // What else is in the repo that could be opened.
    pub others: Vec<Part>,
    pub needs: Needs,
    pub saves: Vec<(Place, Seen)>,
    pub sites: Vec<Site>,
}

// `within` is a folder of the repo to keep to, or nothing for all of it.
pub fn look(folder: &Path, within: &str) -> Result<Look> {
    let files = Files::open(folder)?;
    // A link to one file is about the repo it is in.
    let within = if files.has(within) { "" } else { within };
    if !files.has_folder(within) {
        bail!("there is no folder called {within} in it");
    }
    let mut parts = kind::parts(&files, within);
    let what = if parts.is_empty() {
        What::Unknown(kind::other_language(&files))
    } else {
        let code = Code::read(&files, &kind::folders_of(&parts[0], &parts));
        let part = parts.remove(0);
        parts.retain(|other| other.kind != kind::Kind::Library);
        What::Known(Box::new(Known {
            needs: needs::find(&files, &part, &code),
            saves: saves::find(&code, part.kind),
            sites: sites::find(&code),
            others: parts,
            part,
        }))
    };
    Ok(Look { what, licence: licence(&files), elsewhere: elsewhere(&files), big_files_apart: big_files_apart(&files) })
}

pub fn licence(files: &Files) -> Option<&'static str> {
    let is_one = |name: &&String| {
        let name = name.to_lowercase();
        !name.contains('/') && ["license", "licence", "copying", "unlicense"].iter().any(|start| name.starts_with(start))
    };
    let text = files.read(files.names().iter().find(is_one)?)?;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let known = [
        ("gnu affero general public license", "AGPL"),
        ("gnu lesser general public license", "LGPL"),
        ("gnu general public license", "GPL"),
        ("mozilla public license", "MPL"),
        ("apache license", "Apache"),
        ("permission is hereby granted, free of charge", "MIT"),
        ("permission to use, copy, modify, and/or distribute", "ISC"),
        ("redistribution and use in source and binary forms", "BSD"),
        ("this is free and unencumbered software", "Unlicense"),
        ("cc0 1.0", "CC0"),
        ("creative commons", "Creative Commons"),
    ];
    // Some name others further down, so the one named first is it.
    let first = known.iter().filter_map(|(words, name)| Some((text.find(words)?, *name))).min_by_key(|(at, _)| *at);
    Some(first.map_or("one of its own", |(_, name)| name))
}

fn elsewhere(files: &Files) -> Vec<String> {
    let text = files.read(".gitmodules").unwrap_or_default();
    text.lines()
        .filter_map(|line| Some(line.trim().strip_prefix("path")?.trim_start().strip_prefix('=')?.trim().to_string()))
        .collect()
}

fn big_files_apart(files: &Files) -> bool {
    files.read(".gitattributes").is_some_and(|text| text.contains("filter=lfs"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;
    use crate::kind::Kind;

    #[test]
    fn a_whole_project() {
        let (folder, _) = project(&[
            ("package.json", r#"{"dependencies":{"react":"19"}}"#),
            ("src/a.jsx", "localStorage.a = 1; fetch('https://count.io')"),
            ("LICENSE.md", "The MIT License\n\nPermission is hereby granted,\nfree of charge, to any\nperson"),
            (".gitmodules", "[submodule \"x\"]\n\tpath = lib/x\n\turl = y\n"),
            (".gitattributes", "*.png filter=lfs"),
            ("tools/a.py", ""),
            ("tools/requirements.txt", "flask"),
        ]);
        let look = look(folder.path(), "").unwrap();
        assert_eq!((look.licence, look.elsewhere, look.big_files_apart), (Some("MIT"), vec!["lib/x".to_string()], true));
        let What::Known(known) = look.what else { panic!("it wasn't known") };
        assert_eq!((known.part.kind, known.saves.len(), known.sites.len()), (Kind::Page, 1, 1));
        assert_eq!(known.others.iter().map(|part| part.folder.as_str()).collect::<Vec<_>>(), ["tools"]);
    }

    #[test]
    fn only_the_folder_that_was_linked_to() {
        let (folder, _) = project(&[
            ("package.json", r#"{"dependencies":{"react":"19"}}"#),
            ("examples/fly/index.html", "<title>Game"),
            ("readme.md", "hi"),
        ]);
        let at = |within: &str| look(folder.path(), within).map(|look| look.what);
        assert!(
            matches!(at("examples/fly").unwrap(), What::Known(known) if known.part.folder == "examples/fly" && known.part.kind == Kind::Game)
        );
        assert!(matches!(at("readme.md").unwrap(), What::Known(known) if known.part.folder.is_empty()));
        assert!(at("gone").is_err());
    }

    #[test]
    fn nothing_known_and_no_licence() {
        let (folder, _) = project(&[("main.go", ""), ("go.mod", "")]);
        let look = look(folder.path(), "").unwrap();
        assert!(matches!(look.what, What::Unknown(Some("Go"))));
        assert_eq!(look.licence, None);
    }
}

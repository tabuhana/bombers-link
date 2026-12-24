// The code of what runs, read once and looked through line by line.

use crate::files::Files;

pub struct Code {
    texts: Vec<(String, String)>,
}

// Where something was first seen, and in how many more places.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub file: String,
    pub line: usize,
    pub more: usize,
}

impl Code {
    pub fn read(files: &Files, folders: &[&str]) -> Self {
        let names = folders.iter().flat_map(|folder| files.code(folder));
        Self { texts: names.filter_map(|name| Some((name.to_string(), files.read(name)?))).collect() }
    }

    // Each line that isn't only a comment: the whole text, where the line starts in it, and the place.
    pub fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        self.texts.iter().flat_map(|(file, text)| {
            let mut start = 0;
            text.split_inclusive('\n').enumerate().filter_map(move |(at, line)| {
                let here = Line { file, text, start, line, number: at + 1 };
                start += line.len();
                (!is_comment(file, line.trim_start())).then_some(here)
            })
        })
    }
}

pub struct Line<'a> {
    pub file: &'a str,
    pub text: &'a str,
    pub start: usize,
    pub line: &'a str,
    pub number: usize,
}

impl Line<'_> {
    pub fn is(&self, kinds: &[&str]) -> bool {
        self.file.rsplit('.').next().is_some_and(|kind| kinds.contains(&kind))
    }
}

pub fn note(seen: &mut Option<Seen>, line: &Line) {
    match seen {
        Some(seen) => seen.more += 1,
        None => *seen = Some(Seen { file: line.file.into(), line: line.number, more: 0 }),
    }
}

fn is_comment(file: &str, line: &str) -> bool {
    if file.ends_with(".py") {
        return line.starts_with('#');
    }
    ["//", "/*", "* ", "*/", "<!--"].iter().any(|start| line.starts_with(start))
}

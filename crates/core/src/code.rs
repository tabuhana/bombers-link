// The code of what runs, read once and looked through line by line.

use regex::Regex;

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
        Self::of(files, folders.iter().flat_map(|folder| files.code(folder)))
    }

    pub fn of<'a>(files: &Files, names: impl Iterator<Item = &'a str>) -> Self {
        Self { texts: names.filter_map(|name| Some((name.to_string(), files.read(name)?))).collect() }
    }

    // Each line that isn't only a comment.
    pub fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        self.every_line().filter(|line| !is_comment(line.file, line.line.trim_start()))
    }

    pub fn every_line(&self) -> impl Iterator<Item = Line<'_>> {
        self.texts.iter().flat_map(|(file, text)| {
            let mut start = 0;
            text.split_inclusive('\n').enumerate().map(move |(at, line)| {
                let here = Line { file, text, start, line, number: at + 1 };
                start += line.len();
                here
            })
        })
    }
}

pub struct Line<'a> {
    pub file: &'a str,
    // The whole file, and where in it this line starts.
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

// Words that give something away, in the languages they mean it in.
pub struct Sign<T> {
    what: T,
    kinds: &'static [&'static str],
    words: Regex,
}

impl<T> Sign<T> {
    pub fn new(what: T, kinds: &'static [&'static str], words: &str) -> Self {
        Self { what, kinds, words: Regex::new(words).expect("the words are ours") }
    }
}

// What the signs show, each once, in the order of the signs.
pub fn seen<'a, T: Copy + PartialEq>(
    signs: &[Sign<T>],
    lines: impl Iterator<Item = Line<'a>>,
    counts: impl Fn(T, &Line) -> bool,
) -> Vec<(T, Seen)> {
    let mut found: Vec<Option<Seen>> = vec![None; signs.len()];
    for line in lines {
        for (sign, seen) in signs.iter().zip(&mut found) {
            if line.is(sign.kinds) && sign.words.is_match(line.line) && counts(sign.what, &line) {
                note(seen, &line);
            }
        }
    }
    let mut all: Vec<(T, Seen)> = Vec::new();
    for (sign, seen) in signs.iter().zip(found) {
        let Some(seen) = seen else { continue };
        match all.iter_mut().find(|(what, _)| *what == sign.what) {
            Some((_, known)) => known.more += seen.more + 1,
            None => all.push((sign.what, seen)),
        }
    }
    all
}

fn is_comment(file: &str, line: &str) -> bool {
    if file.ends_with(".py") {
        return line.starts_with('#');
    }
    ["//", "/*", "* ", "*/", "<!--"].iter().any(|start| line.starts_with(start))
}

// The files of one project, by name, and reading them. Reading is all that is ever done with them.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

// Never somebody's own code: what tools put there.
const NOT_THEIRS: [&str; 6] = [".git", "node_modules", "target", ".venv", "venv", "__pycache__"];

// Theirs, but not part of what runs.
const NOT_RUN: [&str; 24] = [
    "docs",
    "doc",
    "documentation",
    "test",
    "tests",
    "__tests__",
    "__mocks__",
    "spec",
    "e2e",
    "cypress",
    "playwright",
    "example",
    "examples",
    "sample",
    "samples",
    "demo",
    "demos",
    "stories",
    "fixtures",
    "benchmarks",
    "dist",
    "build",
    "out",
    "coverage",
];

const CODE: [&str; 15] =
    ["js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte", "astro", "html", "htm", "css", "scss", "py", "rs"];

const SCRIPTS: [&str; 6] = ["sh", "ps1", "psm1", "bat", "cmd", "vbs"];

const MOST_TO_READ: u64 = 64_000_000;

pub struct Files {
    root: PathBuf,
    // From the root, with `/` between the steps, in order.
    names: Vec<String>,
    // Folders that were there and weren't gone into.
    skipped: Vec<String>,
}

impl Files {
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize().with_context(|| format!("{} isn't there", root.display()))?;
        let (mut names, mut skipped) = (Vec::new(), Vec::new());
        let mut left = vec![(root.clone(), String::new())];
        while let Some((folder, before)) = left.pop() {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else { continue };
                let kind = entry.file_type()?;
                if kind.is_dir() && NOT_THEIRS.contains(&name.as_str()) {
                    skipped.push(format!("{before}{name}"));
                } else if kind.is_dir() {
                    left.push((entry.path(), format!("{before}{name}/")));
                } else if kind.is_file() {
                    names.push(format!("{before}{name}"));
                }
            }
        }
        names.sort();
        skipped.sort();
        Ok(Self { root, names, skipped })
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn skipped(&self) -> &[String] {
        &self.skipped
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.binary_search_by(|known| known.as_str().cmp(name)).is_ok()
    }

    pub fn has_folder(&self, folder: &str) -> bool {
        self.names.iter().any(|name| is_in(name, folder))
    }

    // Bytes that aren't words become a mark, so an odd file is still read.
    pub fn read(&self, name: &str) -> Option<String> {
        if !self.has(name) {
            return None;
        }
        let path = self.path(name);
        let small = fs::metadata(&path).is_ok_and(|about| about.len() <= MOST_TO_READ);
        small.then(|| fs::read(&path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())).flatten()
    }

    pub fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.has(name).then(|| fs::read(self.path(name)).ok()).flatten()
    }

    fn path(&self, name: &str) -> PathBuf {
        name.split('/').fold(self.root.clone(), |path, step| path.join(step))
    }

    // Enough of a file to tell what kind it really is.
    pub fn start_of(&self, name: &str) -> Vec<u8> {
        beginning(&self.path(name))
    }

    // Everything that is code or a script, whether or not it is part of what runs.
    pub fn all_code(&self) -> impl Iterator<Item = &str> {
        let is_code = |name: &&String| {
            let kind = name.rsplit('.').next().unwrap_or_default().to_lowercase();
            CODE.contains(&kind.as_str()) || SCRIPTS.contains(&kind.as_str())
        };
        self.names.iter().filter(is_code).map(String::as_str)
    }

    // The code of what runs, leaving out tests, docs, and the settings of the tools that build it.
    pub fn code(&self, folder: &str) -> impl Iterator<Item = &str> {
        self.names.iter().filter(move |name| is_in(name, folder) && is_run(&name[start(folder)..])).map(String::as_str)
    }
}

pub fn beginning(file: &Path) -> Vec<u8> {
    let mut start = Vec::new();
    let read = fs::File::open(file).and_then(|file| file.take(4096).read_to_end(&mut start));
    read.map(|_| start).unwrap_or_default()
}

pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{folder}/{name}") }
}

pub fn is_in(name: &str, folder: &str) -> bool {
    folder.is_empty() || name.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

pub fn is_beside_the_point(folder: &str) -> bool {
    folder.split('/').any(|step| NOT_RUN.contains(&step.to_lowercase().as_str()) || step.starts_with('.'))
}

fn start(folder: &str) -> usize {
    if folder.is_empty() { 0 } else { folder.len() + 1 }
}

fn is_run(name: &str) -> bool {
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
    let mut dots = file.rsplit('.');
    let kind = dots.next().unwrap_or_default().to_lowercase();
    let before = dots.next().unwrap_or_default();
    if !CODE.contains(&kind.as_str()) || file.starts_with('.') || name.starts_with("scripts/") {
        return false;
    }
    let is_test = matches!(before, "test" | "spec" | "stories")
        || (kind == "py" && (file.starts_with("test_") || file == "conftest.py"))
        || matches!(file, "tests.rs" | "test.rs");
    let is_tool = matches!(before, "config" | "d")
        || file.contains(".config.")
        || matches!(file, "gulpfile.js" | "Gruntfile.js" | "setup.py" | "build.rs");
    !is_test && !is_tool && (folder.is_empty() || !is_beside_the_point(folder))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    // A project made for one test, on disk like a real one.
    pub fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Files) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let files = Files::open(folder.path()).unwrap();
        (folder, files)
    }

    #[test]
    fn only_what_runs_is_read_as_code() {
        let names = [
            "src/a.js",
            "src/a.test.js",
            "src/types.d.ts",
            "docs/b.js",
            "web/src/c.ts",
            "web/tests/c.ts",
            "node_modules/d/d.js",
            "webpack.production.config.js",
            "src/tests.rs",
            "vite.config.ts",
            ".eslintrc.js",
            "scripts/e.js",
            "readme.md",
            "index.html",
        ];
        let (_folder, files) = project(&names.map(|name| (name, "x")));
        assert_eq!(files.code("").collect::<Vec<_>>(), ["index.html", "src/a.js", "web/src/c.ts"]);
        assert_eq!(files.code("web").collect::<Vec<_>>(), ["web/src/c.ts"]);
        assert_eq!(files.code("docs").collect::<Vec<_>>(), ["docs/b.js"]);
        assert!(files.has("readme.md") && !files.has("node_modules/d/d.js") && files.has_folder("web/src"));
    }
}

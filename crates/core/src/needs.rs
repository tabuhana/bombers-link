// What has to be there before a project can run.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::code::Code;
use crate::files::{Files, join};
use crate::kind::{Kind, Language, Part};
use crate::packages::{self, Count, Packages};

#[derive(Debug, Default, PartialEq)]
pub struct Needs {
    // Such as `Node`, and the version it asks for in its own words.
    pub language: Option<(&'static str, Option<String>)>,
    pub packages: Option<Count>,
    // Things it can't bring along, such as a database.
    pub outside: Vec<&'static str>,
    // Settings it reads that somebody has to give it.
    pub settings: Vec<String>,
}

const OUTSIDE: [(&str, &str); 27] = [
    ("pg", "a PostgreSQL database"),
    ("postgres", "a PostgreSQL database"),
    ("psycopg2", "a PostgreSQL database"),
    ("psycopg2-binary", "a PostgreSQL database"),
    ("psycopg", "a PostgreSQL database"),
    ("asyncpg", "a PostgreSQL database"),
    ("tokio-postgres", "a PostgreSQL database"),
    ("mysql", "a MySQL database"),
    ("mysql2", "a MySQL database"),
    ("pymysql", "a MySQL database"),
    ("mongodb", "a MongoDB database"),
    ("mongoose", "a MongoDB database"),
    ("pymongo", "a MongoDB database"),
    ("redis", "a Redis database"),
    ("ioredis", "a Redis database"),
    ("@prisma/client", "a database"),
    ("sqlx", "a database"),
    ("firebase", "a Firebase account"),
    ("firebase-admin", "a Firebase account"),
    ("@supabase/supabase-js", "a Supabase account"),
    ("supabase", "a Supabase account"),
    ("@clerk/nextjs", "a Clerk account"),
    ("@clerk/clerk-react", "a Clerk account"),
    ("stripe", "a Stripe account"),
    ("openai", "an OpenAI key"),
    ("@anthropic-ai/sdk", "a Claude key"),
    ("anthropic", "a Claude key"),
];

static SETTING: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"([A-Z][A-Z0-9_]+)\b";
    let ways = [
        format!(r"process\.env\.{name}"),
        format!(r#"process\.env\[["']{name}"#),
        format!(r"import\.meta\.env\.{name}"),
        format!(r#"os\.environ(?:\.get\(|\[)\s*["']{name}"#),
        format!(r#"os\.getenv\(\s*["']{name}"#),
        format!(r#"env::var(?:_os)?\("{name}"#),
    ];
    Regex::new(&ways.join("|")).unwrap()
});

static GIVEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*(?:export\s+)?([A-Z][A-Z0-9_]+)\s*=").unwrap());

// What the tools and the PC fill in by themselves.
const FILLED_IN: [&str; 24] = [
    "NODE_ENV",
    "PORT",
    "HOST",
    "CI",
    "MODE",
    "DEV",
    "PROD",
    "SSR",
    "BASE_URL",
    "PUBLIC_URL",
    "HOME",
    "PATH",
    "USER",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "TMPDIR",
    "SHELL",
    "TERM",
    "DEBUG",
    "NEXT_RUNTIME",
    "NO_COLOR",
];

pub fn find(files: &Files, part: &Part, code: &Code) -> Needs {
    if part.kind == Kind::Theme {
        return Needs::default();
    }
    let read = |name: &str| files.read(&join(&part.folder, name)).or_else(|| files.read(name));
    let (language, packages, tools): (_, Packages, &[&str]) = match part.language {
        Some(Language::JavaScript) => {
            let list = read("package.json").and_then(|text| packages::json(&text)).unwrap_or_default();
            let word = |value: &serde_json::Value| value.as_str().map(String::from);
            let version = [".nvmrc", ".node-version"].iter().find_map(|name| first_line(read(name)?));
            let version = version.or_else(|| word(&list["volta"]["node"])).or_else(|| word(&list["engines"]["node"]));
            (Some(("Node", version)), packages::javascript(&list), &["npm", "pnpm", "yarn", "bun"])
        }
        Some(Language::Python) => {
            let project = read("pyproject.toml").and_then(|text| packages::toml(&text));
            let asked = project.and_then(|list| Some(list.get("project")?.get("requires-python")?.as_str()?.to_string()));
            let version = asked.or_else(|| first_line(read(".python-version")?));
            (Some(("Python", version)), packages::python(files, &part.folder), &["uv", "poetry", "pdm"])
        }
        Some(Language::Rust) => {
            let list = read("Cargo.toml").and_then(|text| packages::toml(&text)).unwrap_or_default();
            let pinned = read("rust-toolchain.toml").and_then(|text| packages::toml(&text));
            let pinned = pinned.and_then(|list| Some(list.get("toolchain")?.get("channel")?.as_str()?.to_string()));
            let lowest = || Some(list.get("package")?.get("rust-version")?.as_str()?.to_string());
            let version = pinned.or_else(|| first_line(read("rust-toolchain")?)).or_else(lowest);
            (Some(("Rust", version)), packages::rust(&list), &["cargo"])
        }
        None => (None, Packages::default(), &[]),
    };
    let named = if part.language == Some(Language::JavaScript) { packages.all.len() } else { packages.runs.len() };
    let usual = match part.language {
        Some(Language::Python) => "pip",
        Some(Language::Rust) => "cargo",
        _ => "npm",
    };
    let count = packages::count(files, &part.folder, tools)
        .map(|count| if count.exact { count } else { Count { packages: named, ..count } })
        .or_else(|| (named > 0).then_some(Count { tool: usual, packages: named, exact: false }));
    let mut outside: Vec<_> = OUTSIDE.iter().filter(|(name, _)| packages.runs.contains(*name)).map(|(_, what)| *what).collect();
    outside.dedup();
    Needs { language, packages: count, outside, settings: settings(files, &part.folder, code) }
}

fn first_line(text: String) -> Option<String> {
    text.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with('#')).map(String::from)
}

fn settings(files: &Files, folder: &str, code: &Code) -> Vec<String> {
    let mut found = BTreeSet::new();
    for line in code.lines() {
        for words in SETTING.captures_iter(line.line) {
            found.extend(words.iter().skip(1).flatten().map(|name| name.as_str().to_string()));
        }
    }
    for list in [".env.example", ".env.sample", ".env.template", ".env.local.example", "env.example"] {
        for text in [files.read(&join(folder, list)), files.read(list)].into_iter().flatten() {
            found.extend(GIVEN.captures_iter(&text).map(|words| words[1].to_string()));
        }
    }
    found.into_iter().filter(|name| !FILLED_IN.contains(&name.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;
    use crate::kind::parts;

    fn of(files: &[(&str, &str)]) -> Needs {
        let (_folder, files) = project(files);
        let part = parts(&files, "").remove(0);
        find(&files, &part, &Code::read(&files, &[&part.folder]))
    }

    #[test]
    fn a_page() {
        let list = r#"{"engines":{"node":"16.x.x"},"dependencies":{"react":"16","firebase":"9"},"devDependencies":{"vite":"7"}}"#;
        let files = [
            ("package.json", list),
            ("package-lock.json", r#"{"packages":{"":{},"node_modules/a":{}}}"#),
            ("src/a.js", "if (process.env.NODE_ENV) use(import.meta.env.VITE_MAP_KEY)"),
            (".env.example", "# a note\nVITE_API=\nPORT=3000\n"),
        ];
        let needs = of(&files);
        assert_eq!(needs.language, Some(("Node", Some("16.x.x".into()))));
        assert_eq!(needs.packages, Some(Count { tool: "npm", packages: 1, exact: true }));
        assert_eq!(needs.outside, ["a Firebase account"]);
        assert_eq!(needs.settings, ["VITE_API", "VITE_MAP_KEY"]);
    }

    #[test]
    fn python_and_rust() {
        let needs = of(&[
            ("requirements.txt", "flask\nopenai\nasyncpg\n"),
            (".python-version", "3.12\n"),
            ("a.py", "key = os.environ['MY_KEY']\nother = os.getenv(\"OTHER\", 'x')"),
        ]);
        assert_eq!(needs.language, Some(("Python", Some("3.12".into()))));
        assert_eq!(needs.packages, Some(Count { tool: "pip", packages: 3, exact: false }));
        assert_eq!(needs.outside, ["a PostgreSQL database", "an OpenAI key"]);
        assert_eq!(needs.settings, ["MY_KEY", "OTHER"]);

        let needs = of(&[
            ("Cargo.toml", "[package]\nname='a'\nrust-version='1.80'\n[dependencies]\ngpui='1'"),
            ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.100.1\"\n"),
            ("src/main.rs", ""),
        ]);
        assert_eq!(needs.language, Some(("Rust", Some("1.100.1".into()))));
        assert_eq!(needs.packages, Some(Count { tool: "cargo", packages: 1, exact: false }));
    }

    #[test]
    fn a_theme_or_a_plain_page_needs_nothing() {
        assert_eq!(of(&[("colors.toml", "")]), Needs::default());
        assert_eq!(of(&[("index.html", "<p>hi")]), Needs::default());
    }
}

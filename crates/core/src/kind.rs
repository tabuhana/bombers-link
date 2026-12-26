// What a project is. Worked out from its lists and file names, never by running anything.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use serde_json::Value;

use crate::files::{Files, is_beside_the_point, is_in, join};
use crate::packages::{self, Packages, names};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Theme,
    // Built once, and then only a page.
    Page,
    Game,
    // A program that keeps running and has a page.
    Served,
    // Opens a window of its own.
    Window,
    Terminal,
    // For other programs to use. There is nothing to open.
    Library,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Language {
    JavaScript,
    Python,
    Rust,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    // Where in the repo it is, or nothing for the top.
    pub folder: String,
    pub kind: Kind,
    pub language: Option<Language>,
    pub made_with: Option<&'static str>,
    // The file that says so.
    pub because: String,
    // It has a page of its own too, so it might also open as one.
    pub also_a_page: bool,
    // Only a way to start it was found, not what it is.
    pub guessed: bool,
}

const FRAMES: [(&str, &str); 9] = [
    ("react", "React"),
    ("preact", "Preact"),
    ("vue", "Vue"),
    ("svelte", "Svelte"),
    ("solid-js", "Solid"),
    ("@angular/core", "Angular"),
    ("lit", "Lit"),
    ("ember-source", "Ember"),
    ("astro", "Astro"),
];

const JS_SERVERS: [(&str, &str); 10] = [
    ("nuxt", "Nuxt"),
    ("@nestjs/core", "Nest"),
    ("@remix-run/node", "Remix"),
    ("@react-router/node", "React Router"),
    ("express", "Express"),
    ("fastify", "Fastify"),
    ("koa", "Koa"),
    ("hono", "Hono"),
    ("@hapi/hapi", "hapi"),
    ("polka", "Polka"),
];

const GAME_ENGINES: [(&str, &str); 6] = [
    ("phaser", "Phaser"),
    ("kaplay", "KAPLAY"),
    ("kaboom", "Kaboom"),
    ("excalibur", "Excalibur"),
    ("melonjs", "melonJS"),
    ("playcanvas", "PlayCanvas"),
];

// These draw games, and plenty that isn't one.
const DRAWING: [(&str, &str); 4] =
    [("three", "three.js"), ("@babylonjs/core", "Babylon.js"), ("babylonjs", "Babylon.js"), ("pixi.js", "PixiJS")];

const PY_SERVERS: [(&str, &str); 12] = [
    ("streamlit", "Streamlit"),
    ("gradio", "Gradio"),
    ("nicegui", "NiceGUI"),
    ("dash", "Dash"),
    ("reflex", "Reflex"),
    ("django", "Django"),
    ("fastapi", "FastAPI"),
    ("flask", "Flask"),
    ("sanic", "Sanic"),
    ("tornado", "Tornado"),
    ("bottle", "Bottle"),
    ("aiohttp", "aiohttp"),
];

const PY_WINDOWS: [(&str, &str); 11] = [
    ("pygame", "pygame"),
    ("pygame-ce", "pygame"),
    ("arcade", "Arcade"),
    ("pyglet", "pyglet"),
    ("pyqt6", "Qt"),
    ("pyqt5", "Qt"),
    ("pyside6", "Qt"),
    ("pyside2", "Qt"),
    ("kivy", "Kivy"),
    ("customtkinter", "Tk"),
    ("wxpython", "wxWidgets"),
];

const RUST_WINDOWS: [(&str, &str); 12] = [
    ("gpui", "GPUI"),
    ("tauri", "Tauri"),
    ("bevy", "Bevy"),
    ("macroquad", "macroquad"),
    ("ggez", "ggez"),
    ("eframe", "egui"),
    ("iced", "iced"),
    ("slint", "Slint"),
    ("dioxus", "Dioxus"),
    ("druid", "Druid"),
    ("fltk", "FLTK"),
    ("winit", "winit"),
];

const RUST_PAGES: [(&str, &str); 2] = [("yew", "Yew"), ("leptos", "Leptos")];

const RUST_SERVERS: [(&str, &str); 4] = [("axum", "axum"), ("actix-web", "Actix"), ("rocket", "Rocket"), ("warp", "warp")];

const BUILDERS: [&str; 5] = ["vite", "webpack", "parcel", "react-scripts", "@vue/cli-service"];

const PAGES: [&str; 6] =
    ["index.html", "public/index.html", "src/index.html", "app/index.html", "static/index.html", "www/index.html"];

// Every project in a folder of the repo, or in all of it, the one to open first.
pub fn parts(files: &Files, within: &str) -> Vec<Part> {
    let folders = folders(files).into_iter().filter(|folder| *folder == within || is_in(folder, within));
    let mut parts: Vec<_> = folders.flat_map(|folder| in_folder(files, folder)).collect();
    if parts.is_empty() {
        parts.extend(plain_pages(files, within));
    }
    if parts.iter().all(|part| part.kind == Kind::Library)
        && let Some(theme) = theme(files, within)
    {
        parts.insert(0, theme);
    }
    parts.sort_by_key(|part| {
        let depth = if part.folder.is_empty() { 0 } else { 1 + part.folder.matches('/').count() };
        (Reverse(worth(part, within)), depth, part.folder.clone())
    });
    parts
}

fn worth(part: &Part, within: &str) -> u8 {
    match part.kind {
        Kind::Library => 0,
        _ if part.folder != within && is_aside(&part.folder) => 1,
        _ if part.guessed => 2,
        // What is at the top is what the repo is about.
        _ if part.folder == within => 6,
        Kind::Terminal => 3,
        Kind::Window => 4,
        Kind::Theme | Kind::Page | Kind::Game | Kind::Served => 5,
    }
}

// A site about the project, not the project.
fn is_aside(folder: &str) -> bool {
    folder
        .split('/')
        .any(|step| matches!(step.to_lowercase().as_str(), "website" | "site" | "landing" | "marketing" | "blog" | "homepage"))
}

fn folders(files: &Files) -> BTreeSet<&str> {
    let lists = ["package.json", "Cargo.toml", "pyproject.toml", "requirements.txt", "setup.py"];
    files
        .names()
        .iter()
        .map(|name| name.rsplit_once('/').unwrap_or(("", name)))
        .filter(|(folder, file)| lists.contains(file) && folder.matches('/').count() < 4)
        .map(|(folder, _)| folder)
        .filter(|folder| folder.is_empty() || !is_beside_the_point(folder))
        .collect()
}

fn in_folder(files: &Files, folder: &str) -> Vec<Part> {
    let mut found = Vec::new();
    if let Some(list) = files.read(&join(folder, "package.json")).and_then(|text| packages::json(&text)) {
        found.extend(javascript(files, folder, &list));
    }
    if let Some(list) = files.read(&join(folder, "Cargo.toml")).and_then(|text| packages::toml(&text)) {
        found.extend(rust(files, folder, &list));
    }
    if ["pyproject.toml", "requirements.txt", "setup.py"].iter().any(|list| files.has(&join(folder, list))) {
        found.extend(python(files, folder));
    }
    found
}

fn part(folder: &str, kind: Kind, language: Language, made_with: Option<&'static str>, because: &str) -> Part {
    Part {
        folder: folder.into(),
        kind,
        language: Some(language),
        made_with,
        because: join(folder, because),
        also_a_page: false,
        guessed: false,
    }
}

fn javascript(files: &Files, folder: &str, list: &Value) -> Option<Part> {
    let packages = packages::javascript(list);
    let has = |name: &str| files.has(&join(folder, name));
    let page = PAGES.iter().find(|page| has(page));
    let is_page = |kind, made_with| Part { ..part(folder, kind, Language::JavaScript, made_with, "package.json") };
    let any =
        |among: &[(&str, &'static str)]| among.iter().find(|(name, _)| packages.all.contains(*name)).map(|(_, called)| *called);
    let frame = any(&FRAMES);

    if packages.all.contains("electron") {
        return Some(Part { also_a_page: frame.is_some(), ..is_page(Kind::Window, Some("Electron")) });
    }
    if files.has(&join(folder, "src-tauri/Cargo.toml")) {
        return Some(Part { also_a_page: true, ..is_page(Kind::Window, Some("Tauri")) });
    }
    // These hand out their own pages unless they are told to write them all out.
    if packages.all.contains("next") {
        let settings = ["next.config.js", "next.config.mjs", "next.config.ts", "next.config.cjs"];
        let text: String = settings.iter().filter_map(|name| files.read(&join(folder, name))).collect();
        let written_out = text.replace([' ', '"', '\''], "").contains("output:export");
        return Some(is_page(if written_out { Kind::Page } else { Kind::Served }, Some("Next.js")));
    }
    if packages.all.contains("@sveltejs/kit") {
        let written_out = packages.all.contains("@sveltejs/adapter-static");
        return Some(is_page(if written_out { Kind::Page } else { Kind::Served }, Some("SvelteKit")));
    }
    if starts_a_server(files, folder, list) {
        return Some(Part { also_a_page: page.is_some() || frame.is_some(), ..is_page(Kind::Served, frame) });
    }
    // The top of a repo that only holds others.
    let holds_others = !list["workspaces"].is_null() || has("pnpm-workspace.yaml") || has("lerna.json");
    if let Some((_, server)) = packages.first(&JS_SERVERS) {
        return Some(Part { also_a_page: frame.is_some(), ..is_page(Kind::Served, Some(server)) });
    }
    if holds_others && page.is_none() {
        return None;
    }
    let for_others = names(list, "peerDependencies");
    let offered = ["exports", "main", "module", "files"].iter().any(|key| !list[key].is_null()) && list["private"] != true;
    if page.is_none() && (FRAMES.iter().any(|(name, _)| for_others.contains(*name)) || (offered && frame.is_none())) {
        let kind = if list["bin"].is_null() { Kind::Library } else { Kind::Terminal };
        let serves = kind == Kind::Library && !list["scripts"]["start"].is_null() && opens_a_port(files, folder);
        return Some(is_page(if serves { Kind::Served } else { kind }, None));
    }
    if page.is_some() || frame.is_some() || BUILDERS.iter().any(|name| packages.all.contains(*name)) {
        if let Some(engine) = any(&GAME_ENGINES) {
            return Some(is_page(Kind::Game, Some(engine)));
        }
        let drawing = any(&DRAWING);
        return Some(match drawing {
            Some(drawing) if says_game(list) => is_page(Kind::Game, Some(drawing)),
            _ => is_page(Kind::Page, frame.or(drawing)),
        });
    }
    if !list["bin"].is_null() {
        return Some(is_page(Kind::Terminal, None));
    }
    if opens_a_port(files, folder) {
        return Some(is_page(Kind::Served, None));
    }
    let starts = !list["scripts"]["start"].is_null() || has("index.js") || has("index.ts");
    let kind = if starts { Kind::Terminal } else { Kind::Library };
    Some(Part { guessed: starts, ..is_page(kind, None) })
}

// Its way to start is a file of its own that opens a port, and not only the tool that builds its page.
fn starts_a_server(files: &Files, folder: &str, list: &Value) -> bool {
    let start = list["scripts"]["start"].as_str().unwrap_or_default();
    start.split_whitespace().any(|word| {
        let file = join(folder, word.trim_start_matches("./"));
        [".js", ".ts", ".mjs", ".cjs"].iter().any(|end| word.ends_with(end))
            && files.read(&file).is_some_and(|text| is_a_server(&text))
    })
}

fn is_a_server(text: &str) -> bool {
    ["createServer(", "Bun.serve(", "Deno.serve("].iter().any(|words| text.contains(words))
}

fn opens_a_port(files: &Files, folder: &str) -> bool {
    files.code(folder).any(|name| files.read(name).is_some_and(|text| is_a_server(&text)))
}

fn says_game(list: &Value) -> bool {
    let words = format!("{} {} {}", list["name"], list["description"], list["keywords"]).to_lowercase();
    words.split(|c: char| !c.is_alphanumeric()).any(|word| matches!(word, "game" | "games" | "gamedev"))
}

fn rust(files: &Files, folder: &str, list: &toml::Table) -> Option<Part> {
    list.get("package")?;
    let packages = packages::rust(list);
    let program =
        files.has(&join(folder, "src/main.rs")) || list.contains_key("bin") || files.has_folder(&join(folder, "src/bin"));
    // The other half of a Tauri program, which is found with its page.
    let half = folder.rsplit_once('/').map_or(folder, |(_, last)| last) == "src-tauri";
    let (kind, made_with) = if half || !program {
        (Kind::Library, None)
    } else if let Some((_, page)) = packages.first(&RUST_PAGES) {
        (Kind::Page, Some(page))
    } else if let Some((_, window)) = packages.first(&RUST_WINDOWS) {
        (Kind::Window, Some(window))
    } else if let Some((_, server)) = packages.first(&RUST_SERVERS) {
        (Kind::Served, Some(server))
    } else {
        (Kind::Terminal, None)
    };
    Some(part(folder, kind, Language::Rust, made_with, "Cargo.toml"))
}

fn python(files: &Files, folder: &str) -> Option<Part> {
    let packages: Packages = packages::python(files, folder);
    let list = ["pyproject.toml", "requirements.txt", "setup.py"].into_iter().find(|list| files.has(&join(folder, list)))?;
    let code: Vec<_> = files.code(folder).filter(|name| name.ends_with(".py")).collect();
    if code.is_empty() {
        return None;
    }
    let is = |kind, made_with| Some(part(folder, kind, Language::Python, made_with, list));
    if let Some((_, server)) = packages.first(&PY_SERVERS) {
        return is(Kind::Served, Some(server));
    }
    if let Some((_, window)) = packages.first(&PY_WINDOWS) {
        return is(Kind::Window, Some(window));
    }
    let mut starts = files
        .read(&join(folder, "pyproject.toml"))
        .and_then(|text| packages::toml(&text))
        .is_some_and(|list| list.get("project").is_some_and(|project| project.get("scripts").is_some()));
    for name in code {
        let text = files.read(name).unwrap_or_default();
        // Tk comes with Python, so no list names it.
        if text.lines().any(|line| line.starts_with("import tkinter") || line.starts_with("from tkinter")) {
            return Some(Part { because: name.into(), ..is(Kind::Window, Some("Tk"))? });
        }
        starts |= name.ends_with("__main__.py") || text.contains("__name__ ==");
    }
    is(if starts { Kind::Terminal } else { Kind::Library }, None)
}

// Pages with no list of packages. Without one at the top, each folder that has its own counts.
fn plain_pages(files: &Files, within: &str) -> Vec<Part> {
    if let Some(page) = PAGES.iter().map(|page| join(within, page)).find(|page| files.has(page)) {
        return vec![plain_page(files, within, page)];
    }
    let mut found: Vec<Part> = Vec::new();
    for name in files.names().iter().filter(|name| is_in(name, within)) {
        let Some(folder) = name.strip_suffix("/index.html") else { continue };
        let inside = if within.is_empty() { folder } else { &folder[within.len() + 1..] };
        let known = found.iter().any(|part| is_in(folder, &part.folder));
        if !known && inside.matches('/').count() < 3 && !is_beside_the_point(inside) {
            found.push(plain_page(files, folder, name.clone()));
        }
    }
    let beside = |name: &str| name.rsplit_once('/').map_or("", |(folder, _)| folder) == within;
    let mut alone = files.names().iter().filter(|name| beside(name) && name.ends_with(".html"));
    if let (true, Some(page), None) = (found.is_empty(), alone.next(), alone.next()) {
        found.push(plain_page(files, within, page.clone()));
    }
    found
}

fn plain_page(files: &Files, folder: &str, page: String) -> Part {
    let text = files.read(&page).unwrap_or_default().to_lowercase();
    let engine = GAME_ENGINES.iter().find(|(name, _)| text.contains(name)).map(|(_, called)| *called);
    let three = ["three.module", "three.min.js", "three@", "from 'three'", "from \"three\""];
    let three = three.iter().any(|words| text.contains(words)).then_some("three.js");
    let title = text.split_once("<title>").and_then(|(_, after)| after.split("</title>").next()).unwrap_or_default();
    let game = engine.is_some() || title.contains("game") || folder.split('/').any(|step| step.eq_ignore_ascii_case("games"));
    Part {
        folder: folder.into(),
        kind: if game { Kind::Game } else { Kind::Page },
        language: None,
        made_with: engine.or(three),
        because: page,
        also_a_page: false,
        guessed: false,
    }
}

fn theme(files: &Files, folder: &str) -> Option<Part> {
    let list = ["colors.toml", "alacritty.toml"].map(|list| join(folder, list)).into_iter().find(|list| files.has(list))?;
    Some(Part {
        folder: folder.into(),
        kind: Kind::Theme,
        language: None,
        made_with: None,
        because: list,
        also_a_page: false,
        guessed: false,
    })
}

// A language Link can't work with yet, by the file that gives it away.
pub fn other_language(files: &Files) -> Option<&'static str> {
    language_of(files.names())
}

// Told from the names alone, before the repo is got: its top has nothing for Link to build, and something for tools that
// Link doesn't have.
pub fn is_for_other_tools(names: &[String]) -> bool {
    let ours = ["package.json", "colors.toml", "alacritty.toml"];
    !names.iter().any(|name| ours.contains(&name.as_str()) || PAGES.contains(&name.as_str())) && language_of(names).is_some()
}

fn language_of(names: &[String]) -> Option<&'static str> {
    let known = [
        ("go.mod", "Go"),
        ("CMakeLists.txt", "C or C++"),
        ("Makefile", "C or something else with a Makefile"),
        ("pom.xml", "Java"),
        ("build.gradle", "Java or Kotlin"),
        ("build.gradle.kts", "Kotlin"),
        ("pubspec.yaml", "Flutter"),
        ("composer.json", "PHP"),
        ("Gemfile", "Ruby"),
        ("mix.exs", "Elixir"),
        ("project.godot", "Godot"),
        ("deno.json", "Deno"),
    ];
    let by_name = known.iter().find(|(wanted, _)| names.iter().any(|name| name == wanted)).map(|(_, language)| *language);
    let ends = |end: &str| names.iter().any(|name| name.ends_with(end));
    by_name
        .or_else(|| (ends(".csproj") || ends(".sln")).then_some("C#"))
        .or_else(|| ends(".py").then_some("Python, with no list of what it needs"))
}

// The folders whose code runs when this part does: its own, and what the repo keeps for its own use.
pub fn folders_of<'a>(part: &'a Part, parts: &'a [Part]) -> Vec<&'a str> {
    let mut folders = vec![part.folder.as_str()];
    for other in parts.iter().filter(|other| other.kind == Kind::Library && other.language == part.language) {
        if !folders.iter().any(|folder| is_in(&other.folder, folder) || other.folder == **folder) {
            folders.push(&other.folder);
        }
    }
    folders
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::project;

    fn first(files: &[(&str, &str)]) -> (Kind, Option<&'static str>, String) {
        let (_folder, files) = project(files);
        let parts = parts(&files, "");
        let first = parts.first().expect("nothing was found");
        (first.kind, first.made_with, first.folder.clone())
    }

    fn at_top(files: &[(&str, &str)], kind: Kind, made_with: Option<&'static str>) {
        assert_eq!(first(files), (kind, made_with, String::new()), "{files:?}");
    }

    #[test]
    fn pages() {
        let react = r#"{"main":"index.js","dependencies":{"react":"16"},"devDependencies":{"webpack":"5"}}"#;
        at_top(&[("package.json", react), ("public/index.html", "")], Kind::Page, Some("React"));
        at_top(&[("package.json", r#"{"private":true,"devDependencies":{"vite":"7","vue":"3"}}"#)], Kind::Page, Some("Vue"));
        at_top(&[("package.json", r#"{"devDependencies":{"vite":"7"}}"#), ("index.html", "")], Kind::Page, None);
        at_top(&[("index.html", "<p>hi")], Kind::Page, None);
        at_top(&[("clock.html", "<p>hi"), ("readme.md", "")], Kind::Page, None);
        let next = r#"{"dependencies":{"next":"15","react":"19"}}"#;
        at_top(&[("package.json", next)], Kind::Served, Some("Next.js"));
        at_top(
            &[("package.json", next), ("next.config.mjs", "export default { output: 'export' }")],
            Kind::Page,
            Some("Next.js"),
        );
        at_top(&[("Cargo.toml", "[package]\nname='a'\n[dependencies]\nyew='1'"), ("src/main.rs", "")], Kind::Page, Some("Yew"));
    }

    #[test]
    fn games() {
        at_top(
            &[("package.json", r#"{"dependencies":{"phaser":"3"},"devDependencies":{"vite":"7"}}"#)],
            Kind::Game,
            Some("Phaser"),
        );
        let racing = r#"{"description":"A racing game.","dependencies":{"three":"1"},"devDependencies":{"vite":"7"}}"#;
        at_top(&[("package.json", racing)], Kind::Game, Some("three.js"));
        let globe = r#"{"description":"A globe","dependencies":{"three":"1"},"devDependencies":{"vite":"7"}}"#;
        at_top(&[("package.json", globe)], Kind::Page, Some("three.js"));
        at_top(&[("index.html", "<title>My Game</title><script src=three.module.js>")], Kind::Game, Some("three.js"));
    }

    #[test]
    fn programs_with_a_page() {
        let notes = r#"{"dependencies":{"express":"4","react":"16"}}"#;
        at_top(&[("package.json", notes)], Kind::Served, Some("Express"));
        at_top(&[("package.json", r#"{"scripts":{"start":"node a.js"}}"#), ("a.js", "http.createServer(x)")], Kind::Served, None);
        let own = r#"{"scripts":{"start":"tsc && bun ./server/a.ts"},"dependencies":{"react":"19"}}"#;
        at_top(&[("package.json", own), ("server/a.ts", "Bun.serve({})"), ("index.html", "")], Kind::Served, Some("React"));
        at_top(&[("requirements.txt", "streamlit"), ("app.py", "")], Kind::Served, Some("Streamlit"));
        at_top(
            &[("Cargo.toml", "[package]\nname='a'\n[dependencies]\naxum='1'"), ("src/main.rs", "")],
            Kind::Served,
            Some("axum"),
        );
    }

    #[test]
    fn programs_with_a_window() {
        at_top(&[("package.json", r#"{"devDependencies":{"electron":"30","react":"19"}}"#)], Kind::Window, Some("Electron"));
        let tauri = [
            ("package.json", r#"{"dependencies":{"react":"19"}}"#),
            ("src-tauri/Cargo.toml", "[package]\nname='a'"),
            ("src-tauri/src/main.rs", ""),
        ];
        at_top(&tauri, Kind::Window, Some("Tauri"));
        at_top(
            &[("Cargo.toml", "[package]\nname='a'\n[dependencies]\ngpui='1'"), ("src/main.rs", "")],
            Kind::Window,
            Some("GPUI"),
        );
        at_top(&[("requirements.txt", "pygame"), ("a.py", "")], Kind::Window, Some("pygame"));
        at_top(&[("requirements.txt", "requests"), ("a.py", "import tkinter as tk")], Kind::Window, Some("Tk"));
    }

    #[test]
    fn terminal_programs_libraries_and_themes() {
        at_top(&[("package.json", r#"{"bin":"a.js","main":"a.js"}"#)], Kind::Terminal, None);
        at_top(&[("Cargo.toml", "[package]\nname='a'"), ("src/main.rs", "")], Kind::Terminal, None);
        at_top(&[("setup.py", ""), ("a/__main__.py", "")], Kind::Terminal, None);
        at_top(
            &[(
                "package.json",
                r#"{"main":"a.js","peerDependencies":{"react":"19"},"devDependencies":{"react":"19","vite":"7"}}"#,
            )],
            Kind::Library,
            None,
        );
        at_top(&[("Cargo.toml", "[package]\nname='a'"), ("src/lib.rs", "")], Kind::Library, None);
        at_top(&[("colors.toml", ""), ("backgrounds/a.png", "")], Kind::Theme, None);
        at_top(&[("alacritty.toml", ""), ("neovim.lua", "")], Kind::Theme, None);
    }

    #[test]
    fn a_repo_with_several_projects() {
        let react = r#"{"private":true,"dependencies":{"react":"19"}}"#;
        let held = r#"{"private":true,"workspaces":["packages/*"],"devDependencies":{"react":"19"}}"#;
        let kit = r#"{"main":"a.js","peerDependencies":{"react":"19"}}"#;
        let files = [
            ("package.json", held),
            ("packages/app/package.json", react),
            ("packages/kit/package.json", kit),
            ("examples/x/package.json", react),
        ];
        assert_eq!(first(&files), (Kind::Page, Some("React"), "packages/app".into()));
        let (_folder, files) = project(&files);
        let parts = parts(&files, "");
        assert_eq!(folders_of(&parts[0], &parts), ["packages/app", "packages/kit"]);

        let program = "[package]\nname='a'\n[dependencies]\ngpui='1'";
        assert_eq!(
            first(&[("crates/a/Cargo.toml", program), ("crates/a/src/main.rs", ""), ("website/package.json", react)]).2,
            "crates/a"
        );
        let both = r#"{"scripts":{"start":"run both"}}"#;
        assert_eq!(first(&[("package.json", both), ("client/package.json", react)]).2, "client");
    }

    #[test]
    fn a_folder_of_pages() {
        let kit = [
            ("games/a/index.html", "import x from 'three'"),
            ("games/a/more/index.html", ""),
            ("games/b/index.html", ""),
            ("docs/index.html", ""),
        ];
        let (_folder, files) = project(&kit);
        let parts = parts(&files, "");
        let found: Vec<_> = parts.iter().map(|part| (part.folder.as_str(), part.kind, part.made_with)).collect();
        assert_eq!(found, [("games/a", Kind::Game, Some("three.js")), ("games/b", Kind::Game, None)]);
    }

    #[test]
    fn what_isnt_known_is_said() {
        let (_folder, files) = project(&[("go.mod", ""), ("main.go", "")]);
        assert!(parts(&files, "").is_empty());
        let (_folder, buried) = project(&[("assets/page.html", ""), ("main.lua", "")]);
        assert!(parts(&buried, "").is_empty());
        assert_eq!(other_language(&files), Some("Go"));
        let only = |names: &[&str]| is_for_other_tools(&names.iter().map(|name| name.to_string()).collect::<Vec<_>>());
        assert!(only(&["CMakeLists.txt", "tools/package.json", "docs/index.html"]));
        assert!(!only(&["CMakeLists.txt", "package.json"]) && !only(&["Makefile", "index.html"]) && !only(&["readme.md"]));
    }
}

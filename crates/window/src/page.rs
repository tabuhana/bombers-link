// The files of a finished page, by the address the page asks for.

use std::fs;
use std::path::{Path, PathBuf};

// Never leaves this PC: the web view is given its answers here. Each app has saves of its own, so all can use this one.
pub const ADDRESS: &str = "https://app.bombers.example/";

pub struct Page(PathBuf);

impl Page {
    pub fn at(folder: &Path) -> std::io::Result<Self> {
        Ok(Self(folder.canonicalize()?))
    }

    // What is in the file, and what kind it is. Nothing when it isn't the page's.
    pub fn answer(&self, address: &str) -> Option<(Vec<u8>, &'static str)> {
        let asked = address.strip_prefix(ADDRESS)?.split(['?', '#']).next()?;
        let name = String::from_utf8(plain(asked.as_bytes())?).ok()?;
        if name.contains(['\\', ':', '\0']) || name.split('/').any(|step| step == "..") {
            return None;
        }
        let file = |name: &str| {
            let place = self.0.join(name).canonicalize().ok()?;
            // Also when something in the folder points out of it.
            (place.starts_with(&self.0) && place.is_file()).then_some(place)
        };
        let inside = name.trim_end_matches('/');
        let first = if inside.is_empty() { "index.html".to_string() } else { format!("{inside}/index.html") };
        // Many apps make up addresses of their own, and expect their first page to deal with them.
        let made_up = !inside.rsplit('/').next().unwrap_or_default().contains('.');
        let place = file(inside).or_else(|| file(&first)).or_else(|| file("index.html").filter(|_| made_up))?;
        Some((fs::read(&place).ok()?, kind(&place)))
    }
}

fn plain(asked: &[u8]) -> Option<Vec<u8>> {
    let mut name = Vec::new();
    let mut left = asked;
    while let Some((letter, rest)) = left.split_first() {
        if *letter == b'%' {
            name.push(u8::from_str_radix(std::str::from_utf8(rest.get(..2)?).ok()?, 16).ok()?);
            left = &rest[2..];
        } else {
            name.push(*letter);
            left = rest;
        }
    }
    Some(name)
}

fn kind(file: &Path) -> &'static str {
    match file.extension().and_then(|kind| kind.to_str()).unwrap_or_default().to_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" | "webmanifest" => "application/json; charset=utf-8",
        "txt" | "md" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "xml" => "text/xml; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_files_of_the_page() {
        let folder = tempfile::tempdir().unwrap();
        let own = folder.path().join("page");
        fs::create_dir_all(own.join("a b")).unwrap();
        fs::write(folder.path().join("secret.txt"), "secret").unwrap();
        fs::write(own.join("index.html"), "first").unwrap();
        fs::write(own.join("a b/c.js"), "code").unwrap();
        let page = Page::at(&own).unwrap();
        let of = |name: &str| page.answer(&format!("{ADDRESS}{name}")).map(|(text, _)| String::from_utf8(text).unwrap());
        assert_eq!(of("").unwrap(), "first");
        assert_eq!(of("a%20b/c.js?v=1#x").unwrap(), "code");
        assert_eq!(of("settings/colours").unwrap(), "first");
        for out in [
            "../secret.txt",
            "%2e%2e/secret.txt",
            "..%5csecret.txt",
            "a%20b/..%2f../secret.txt",
            "C:/Windows/win.ini",
            "gone.js",
            "%zz",
            "%",
        ] {
            assert_eq!(of(out), None, "{out}");
        }
        assert!(page.answer("https://other.example/index.html").is_none());
        assert_eq!(page.answer(&format!("{ADDRESS}a%20b/c.js")).unwrap().1, "text/javascript; charset=utf-8");
    }
}

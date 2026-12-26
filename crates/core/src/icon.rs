// The picture an app shows for itself. Only what its own page names, because other pictures in a project can be anybody's.
// It is opened here and written anew, so nothing else ever has to open a stranger's file.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::thread;

use image::imageops::{FilterType, overlay};
use image::{ImageFormat, ImageReader, Limits, Rgba, RgbaImage};
use regex::Regex;
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::resources;

const MOST: u32 = 256;
const MOST_WIDE: u32 = 4096;
const MOST_BYTES: u64 = 200_000_000;
const MOST_FILE: u64 = 5_000_000;
const MOST_PROGRAM: u64 = 1_000_000_000;
const MOST_TRIED: usize = 30;
// Where the page of a program usually is, the finished one first.
const PAGES: [&str; 10] = ["dist", "build", "out", "public", "www", "static", "client/dist", "client/build", "frontend/dist", ""];

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Icon {
    // Also for apps from before Link did.
    #[default]
    NotLookedFor,
    None,
    // How wide and high it is. A small one looks poor when it is made big.
    Size(u32),
}

impl Icon {
    pub fn is_not_looked_for(&self) -> bool {
        *self == Icon::NotLookedFor
    }

    pub fn of(drawn: Option<&Drawn>) -> Self {
        drawn.map_or(Icon::None, |drawn| Icon::Size(drawn.size))
    }
}

pub struct Drawn {
    pub png: Vec<u8>,
    pub size: u32,
}

// `app` is the finished page, or everything of a program that keeps running.
pub fn find(app: &Path, keeps_running: bool) -> Option<Drawn> {
    let places: &[&str] = if keeps_running { &PAGES } else { &[""] };
    let app = app.canonicalize().ok()?;
    places.iter().filter_map(|place| app.join(place).canonicalize().ok()).find_map(|page| best(&page))
}

// The one a finished program carries.
pub fn of_program(program: &Path) -> Option<Drawn> {
    if fs::metadata(program).ok()?.len() > MOST_PROGRAM {
        return None;
    }
    drawn(&picture(&resources::icon(&fs::read(program).ok()?)?)?)
}

fn best(page: &Path) -> Option<Drawn> {
    let mut files = Vec::new();
    for (is_manifest, name) in fs::read_to_string(page.join("index.html")).map(|text| named(&text)).unwrap_or_default() {
        let Some(file) = inside(page, page, &name) else { continue };
        if is_manifest { files.extend(from_manifest(page, &file)) } else { files.push(file) }
    }
    files.dedup();
    // What browsers take when a page names none.
    let usual = page.join("favicon.ico");
    let mut all: Vec<_> = files.iter().take(MOST_TRIED).filter_map(|file| open(file)).collect();
    if all.is_empty() {
        all.extend(open(&usual));
    }
    // The first of the biggest.
    let picture = all.into_iter().rev().max_by_key(|picture| picture.width().max(picture.height()))?;
    drawn(&picture)
}

// What the page says its pictures are, and whether each is a list of more.
fn named(page: &str) -> Vec<(bool, String)> {
    let links = Regex::new(r"(?is)<link\b[^>]*>").expect("a fixed pattern");
    let part = |link: &str, name: &str| {
        let pattern = format!(r#"(?is)\s{name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#);
        let found = Regex::new(&pattern).expect("a fixed pattern").captures(link)?;
        found.iter().skip(1).flatten().next().map(|value| value.as_str().trim().to_string())
    };
    let mut all = Vec::new();
    for link in links.find_iter(page) {
        let (Some(what), Some(to)) = (part(link.as_str(), "rel"), part(link.as_str(), "href")) else { continue };
        let what = what.to_lowercase();
        let is = |wanted: &[&str]| what.split_whitespace().any(|word| wanted.contains(&word));
        if is(&["manifest"]) {
            all.push((true, to));
        } else if is(&["icon", "apple-touch-icon", "apple-touch-icon-precomposed"]) {
            all.push((false, to));
        }
    }
    all
}

fn from_manifest(page: &Path, file: &Path) -> Vec<PathBuf> {
    let list: Option<Value> = fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok());
    let icons = list.as_ref().and_then(|list| list["icons"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let folder = file.parent().unwrap_or(page);
    // Some are only a shape, for the system to fill with one colour.
    let whole = icons.iter().filter(|icon| icon["purpose"].as_str().is_none_or(|what| what.contains("any")));
    whole.filter_map(|icon| inside(page, folder, icon["src"].as_str()?)).collect()
}

// Only a file of the page itself.
fn inside(page: &Path, folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.split(['?', '#']).next()?;
    if name.is_empty() || name.contains([':', '\\', '\0']) || name.starts_with("//") {
        return None;
    }
    let place = match name.strip_prefix('/') {
        Some(from_top) => page.join(from_top),
        None => folder.join(name),
    };
    let place = place.canonicalize().ok()?;
    (place.starts_with(page) && place.is_file()).then_some(place)
}

fn open(file: &Path) -> Option<RgbaImage> {
    let file = file.to_path_buf();
    // On its own, so that one that can't be dealt with ends there. Some drawings go very deep.
    let work = move || {
        if fs::metadata(&file).ok()?.len() > MOST_FILE {
            return None;
        }
        let bytes = fs::read(&file).ok()?;
        let picture = if is_drawing(&file) { drawing(&bytes)? } else { picture(&bytes)? };
        // Nothing to see is no picture.
        picture.pixels().any(|dot| dot.0[3] > 0).then_some(picture)
    };
    thread::Builder::new().stack_size(32 << 20).spawn(work).ok()?.join().ok()?
}

fn is_drawing(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("svg"))
}

fn picture(bytes: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(MOST_WIDE), Some(MOST_WIDE), Some(MOST_BYTES));
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

fn drawing(bytes: &[u8]) -> Option<RgbaImage> {
    // A drawing can name other files on this PC, and gets none of them.
    let none = usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _| None), resolve_string: Box::new(|_, _| None) };
    let options = usvg::Options { image_href_resolver: none, ..Default::default() };
    let tree = usvg::Tree::from_data(bytes, &options).ok()?;
    let (wide, high) = (tree.size().width(), tree.size().height());
    let scale = MOST as f32 / wide.max(high);
    let side = |long: f32| ((long * scale).round() as u32).clamp(1, MOST);
    let mut dots = tiny_skia::Pixmap::new(side(wide), side(high))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut dots.as_mut());
    let plain = dots.pixels().iter().flat_map(|dot| {
        let dot = dot.demultiply();
        [dot.red(), dot.green(), dot.blue(), dot.alpha()]
    });
    RgbaImage::from_raw(dots.width(), dots.height(), plain.collect())
}

// Always as wide as it is high, with nothing at the sides of one that isn't.
fn drawn(picture: &RgbaImage) -> Option<Drawn> {
    let longest = picture.width().max(picture.height());
    let size = longest.min(MOST);
    let side = |long: u32| (u64::from(long) * u64::from(size) / u64::from(longest)).max(1) as u32;
    let (wide, high) = (side(picture.width()), side(picture.height()));
    let small = image::imageops::resize(picture, wide, high, FilterType::Lanczos3);
    let mut whole = RgbaImage::from_pixel(size, size, Rgba([0; 4]));
    overlay(&mut whole, &small, i64::from((size - wide) / 2), i64::from((size - high) / 2));
    let mut png = Cursor::new(Vec::new());
    whole.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(Drawn { png: png.into_inner(), size })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);

    fn put(folder: &Path, name: &str, wide: u32, high: u32, kind: ImageFormat) {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        RgbaImage::from_pixel(wide, high, RED).save_with_format(file, kind).unwrap();
    }

    fn found(folder: &Path, page: &str) -> Option<(u32, RgbaImage)> {
        fs::write(folder.join("index.html"), page).unwrap();
        find(folder, false).map(|drawn| (drawn.size, picture(&drawn.png).unwrap()))
    }

    #[test]
    fn the_biggest_that_the_page_names() {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        let size = |page: &str| found(at, page).map(|(size, _)| size);
        put(at, "big-logo.png", 256, 256, ImageFormat::Png);
        assert_eq!(size("<link rel=stylesheet href=big-logo.png>"), None);
        put(at, "favicon.ico", 16, 16, ImageFormat::Ico);
        assert_eq!(size("no links"), Some(16));
        put(at, "img/32.png", 32, 32, ImageFormat::Png);
        put(at, "img/huge.png", 900, 900, ImageFormat::Png);
        assert_eq!(size("<link rel=icon type=image/png href=img/32.png>"), Some(32));
        let both = r#"<LINK href="/img/32.png?v=1" rel="shortcut icon"/><link rel='apple-touch-icon' href='./img/huge.png'>"#;
        assert_eq!(size(both), Some(256));
        put(at, "app/64.png", 64, 64, ImageFormat::Png);
        let icons = r#"{"icons":[{"src":"64.png"},{"src":"/img/huge.png","purpose":"monochrome"}]}"#;
        fs::write(at.join("app/site.webmanifest"), icons).unwrap();
        assert_eq!(size(r#"<link rel="manifest" href="app/site.webmanifest">"#), Some(64));
    }

    #[test]
    fn a_drawing_gets_nothing_of_this_pc() {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        let page = "<link rel=icon href=a.svg>";
        let svg = |inside: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 5">{inside}</svg>"#);
        fs::write(at.join("a.svg"), svg(r##"<rect width="10" height="5" fill="#f00"/>"##)).unwrap();
        let (size, picture) = found(at, page).unwrap();
        assert_eq!((size, *picture.get_pixel(128, 128), picture.get_pixel(128, 10).0[3]), (256, RED, 0));
        fs::write(at.join("b.svg"), svg(r##"<rect width="10" height="5" fill="#f00"/>"##)).unwrap();
        let other = at.join("b.svg").to_string_lossy().replace('\\', "/");
        for name in ["b.svg", &other] {
            fs::write(at.join("a.svg"), svg(&format!(r#"<image href="{name}" width="10" height="5"/>"#))).unwrap();
            assert!(found(at, page).is_none(), "{name}");
        }
        fs::write(at.join("a.svg"), "not a drawing").unwrap();
        assert!(found(at, page).is_none());
    }

    #[test]
    fn only_pictures_of_the_page_itself() {
        let folder = tempfile::tempdir().unwrap();
        let page = folder.path().join("page");
        put(folder.path(), "outside.png", 64, 64, ImageFormat::Png);
        fs::create_dir(&page).unwrap();
        for name in ["../outside.png", "https://a.example/outside.png", "//a.example/outside.png", r"..\outside.png", "gone.png"]
        {
            assert!(found(&page, &format!(r#"<link rel="icon" href="{name}">"#)).is_none(), "{name}");
        }
        // A program's page is in one of its folders. Its docs have pictures too, and those are somebody else's.
        let app = tempfile::tempdir().unwrap();
        put(app.path(), "dist/apidoc/favicon.ico", 64, 64, ImageFormat::Ico);
        assert!(find(app.path(), true).is_none());
        put(app.path(), "dist/favicon.ico", 16, 16, ImageFormat::Ico);
        fs::write(app.path().join("dist/index.html"), "<link rel=icon href=/favicon.ico>").unwrap();
        assert_eq!(find(app.path(), true).unwrap().size, 16);
    }
}

// A theme repo becomes a theme folder for Bombers. Only its colours, its pictures and its licence are taken. The rest,
// such as scripts and settings for other programs, is never copied, so there is nothing in it that could run.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::{env, thread};

use anyhow::{Context, Result, bail};
use image::{ImageFormat, ImageReader, Limits};
use regex::Regex;

use crate::apps::{App, aside, clear};
use crate::files::{Files, join};

const ABOUT: &str = "link.toml";
const CREDITS: &str = "credits.md";
const MOST_CREDITS: usize = 100_000;
const VIDEOS: [&str; 5] = ["mp4", "webm", "mkv", "mov", "avi"];
const MOST_WIDE: u32 = 16_000;
// What one picture may take once it is unpacked. A small file can hold an enormous one.
const MOST_BYTES: u64 = 600_000_000;

// What Bombers comes with. A folder with one of these names would take its place.
const COMES_WITH: [&str; 30] = [
    "happy-mask",
    "glass",
    "acrylic",
    "afterglow",
    "anduril-bluechip",
    "catppuccin",
    "catppuccin-latte",
    "ethereal",
    "everforest",
    "flexoki-light",
    "gruvbox",
    "hackerman",
    "harbour",
    "jade-horse",
    "kanagawa",
    "last-horizon",
    "lumon",
    "lupine",
    "matte-black",
    "miasma",
    "nord",
    "porch",
    "ristretto",
    "rose-pine",
    "sea-wall",
    "solitude",
    "starship",
    "tokyo-night",
    "vantablack",
    "white",
];

static COLOUR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:#|0x)?[0-9A-Fa-f]{6}(?:[0-9A-Fa-f]{2})?$").unwrap());
static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{1,60}$").unwrap());

// What was taken, held until it is put somewhere.
pub struct Theme {
    colours: (&'static str, String),
    // Where each goes in the folder, and what is in it.
    files: Vec<(String, Vec<u8>)>,
    pub count: usize,
    pub pictures: usize,
    pub videos: usize,
    // Called a picture, and can't be opened as one.
    pub broken: Vec<String>,
    pub has_licence: bool,
    // Its maker says something about where the pictures are from.
    pub has_credits: bool,
}

pub fn read(files: &Files, folder: &str) -> Result<Theme> {
    let (colours, count) = colours(files, folder)?;
    let mut theme = Theme {
        colours,
        files: Vec::new(),
        count,
        pictures: 0,
        videos: 0,
        broken: Vec::new(),
        has_licence: false,
        has_credits: false,
    };
    let ending = |name: &str| name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase()).unwrap_or_default();
    let inside = |name: &&String| {
        let own = if folder.is_empty() { Some(name.as_str()) } else { name.strip_prefix(&format!("{folder}/")) };
        own.is_some_and(|own| own.strip_prefix("backgrounds/").is_some_and(|name| !name.contains('/')) || own == "preview.png")
    };
    let (videos, pictures): (Vec<_>, Vec<_>) =
        files.names().iter().filter(inside).partition(|name| VIDEOS.contains(&ending(name).as_str()));
    theme.videos = videos.len();
    for some in pictures.chunks(4) {
        let opened: Vec<_> = thread::scope(|scope| {
            let each: Vec<_> = some.iter().map(|name| scope.spawn(|| picture(&files.bytes(name)?))).collect();
            each.into_iter().map(|one| one.join().ok().flatten()).collect()
        });
        for (name, kind) in some.iter().zip(opened) {
            let own = if folder.is_empty() { name.as_str() } else { &name[folder.len() + 1..] };
            // A file that holds no picture for sure, such as a note about them.
            if kind.is_none() && matches!(ending(name).as_str(), "md" | "txt" | "gitkeep" | "") {
                continue;
            }
            let (Some(kind), Some(bytes)) = (kind, files.bytes(name)) else {
                theme.broken.push(own.into());
                continue;
            };
            let stem = own.rsplit_once('.').map_or(own, |(stem, _)| stem);
            // Named for what it is, whatever it called itself.
            let own = if ImageFormat::from_extension(ending(name)) == Some(kind) {
                own.to_string()
            } else {
                format!("{stem}.{}", kind.extensions_str()[0])
            };
            theme.pictures += usize::from(own.starts_with("backgrounds/"));
            theme.files.push((own, bytes));
        }
    }
    for name in files.names().iter().filter(|name| is_licence(name)) {
        theme.has_licence = true;
        theme.files.extend(files.bytes(name).map(|bytes| (name.clone(), bytes)));
    }
    theme.files.extend(made_of(files, folder).map(|text| ("happy-mask.toml".into(), text.into_bytes())));
    let credits = credits(files, folder);
    if !credits.is_empty() {
        theme.has_credits = true;
        theme.files.push((CREDITS.into(), credits.into_bytes()));
    }
    Ok(theme)
}

// What its maker says about the pictures: parts of the readme, and notes that lie with them. A licence for the whole
// repo often leaves out that they are somebody else's.
fn credits(files: &Files, folder: &str) -> String {
    let mut all = String::new();
    for name in files.names() {
        let own = if folder.is_empty() { name.as_str() } else { name.strip_prefix(&format!("{folder}/")).unwrap_or_default() };
        let low = own.to_lowercase();
        let is_note = [".md", ".txt"].iter().any(|end| low.ends_with(end));
        let text = || files.read(name).unwrap_or_default().chars().take(MOST_CREDITS).collect::<String>();
        if is_note && (low.starts_with("backgrounds/") || low.starts_with("credits") || low.starts_with("attribution")) {
            all += &format!("From {own}:\n\n{}\n\n", text().trim());
        } else if low == "readme.md" {
            let mut taking = false;
            let mut kept = String::new();
            for line in text().lines() {
                if line.starts_with('#') {
                    let line = line.to_lowercase();
                    taking = ["credit", "background", "wallpaper", "attribution", "licen", "artwork"]
                        .iter()
                        .any(|word| line.contains(word));
                }
                if taking {
                    kept += &format!("{line}\n");
                }
            }
            if !kept.is_empty() {
                all += &format!("From {own}:\n\n{}\n\n", kept.trim());
            }
        }
    }
    all
}

pub fn is_licence(name: &str) -> bool {
    let name = name.to_lowercase();
    !name.contains('/') && ["license", "licence", "unlicense", "copying", "notice"].iter().any(|start| name.starts_with(start))
}

fn picture(bytes: &[u8]) -> Option<ImageFormat> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let kind = reader.format()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(MOST_WIDE), Some(MOST_WIDE), Some(MOST_BYTES));
    reader.limits(limits);
    reader.decode().ok().map(|_| kind)
}

// Omarchy's own names and values, so Bombers reads it as it would the theme itself. Whatever isn't a colour is dropped.
fn colours(files: &Files, folder: &str) -> Result<((&'static str, String), usize)> {
    let table =
        |name| files.read(&join(folder, name)).and_then(|text| text.trim_start_matches('\u{feff}').parse::<toml::Table>().ok());
    if let Some(all) = table("colors.toml") {
        let kept: Vec<_> = all
            .iter()
            .filter_map(|(name, value)| Some((name, value.as_str()?.trim())))
            .filter(|(name, value)| {
                let is_mode = matches!(name.as_str(), "mode" | "theme_type") && matches!(*value, "light" | "dark");
                NAME.is_match(name) && (COLOUR.is_match(value) || is_mode)
            })
            .collect();
        let has = |names: [&str; 3]| kept.iter().any(|(name, _)| names.contains(&name.as_str()));
        if has(["background", "bg", "color0"]) && has(["foreground", "fg", "color7"]) {
            let text = kept.iter().map(|(name, value)| format!("{name} = \"{value}\"\n")).collect();
            return Ok((("colors.toml", text), kept.iter().filter(|(_, value)| COLOUR.is_match(value)).count()));
        }
    }
    if let Some(all) = table("alacritty.toml") {
        let (mut text, mut count, mut on, mut ink) = (String::new(), 0, false, false);
        for (group, colours) in all.get("colors").and_then(|colours| colours.as_table()).into_iter().flatten() {
            let Some(colours) = colours.as_table().filter(|_| NAME.is_match(group)) else { continue };
            let kept: Vec<_> = colours
                .iter()
                .filter_map(|(name, value)| Some((name, value.as_str()?.trim())))
                .filter(|(name, value)| NAME.is_match(name) && COLOUR.is_match(value))
                .collect();
            if !kept.is_empty() {
                text += &format!("[colors.{group}]\n");
                text.extend(kept.iter().map(|(name, value)| format!("{name} = \"{value}\"\n")));
            }
            count += kept.len();
            let has = |wanted: &str| kept.iter().any(|(name, _)| name.as_str() == wanted);
            on |= (group == "primary" && has("background")) || (group == "normal" && has("black"));
            ink |= (group == "primary" && has("foreground")) || (group == "normal" && has("white"));
        }
        if on && ink {
            return Ok((("alacritty.toml", text), count));
        }
    }
    bail!("it looks like a theme, and its colours can't be read")
}

// What the theme says items are made of, if it does. Bombers' own file, so no Omarchy theme has one by itself.
fn made_of(files: &Files, folder: &str) -> Option<String> {
    let all: toml::Table = files.read(&join(folder, "happy-mask.toml"))?.parse().ok()?;
    let made = all.get("made")?.as_str().filter(|made| NAME.is_match(made))?;
    let mut text = format!("made = \"{made}\"\n");
    for name in ["glass", "frost"] {
        let number = all.get(name).and_then(|value| value.as_float().or(value.as_integer().map(|whole| whole as f64)));
        if let Some(number) = number.filter(|number| (0.0..=100.0).contains(number)) {
            text += &format!("{name} = {number}\n");
        }
    }
    Some(text)
}

// The way Bombers names a folder, so that two that it takes for the same one are the same here too.
fn typed(name: &str) -> String {
    name.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join("-")
}

// Such as `osaka-jade`, the way Omarchy takes it from the name of the repo, and one with the owner's name in front.
fn ids(owner: &str, repo: &str, folder: &str) -> [String; 2] {
    let plain = |name: &str| {
        let name: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        name.split('-').filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-")
    };
    let name = plain(folder.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or(repo));
    let short = name.strip_prefix("omarchy-").unwrap_or(&name);
    let short = short.strip_suffix("-theme").unwrap_or(short);
    [short.into(), format!("{}-{short}", plain(owner))]
}

// Bombers' own folder of themes. It is watched, and shows a new one by itself.
pub struct Themes {
    folder: PathBuf,
}

impl Themes {
    pub fn find() -> Result<Self> {
        let bombers = match env::var_os("BOMBERS_HOME") {
            Some(folder) => PathBuf::from(folder),
            None => dirs::home_dir().context("this PC has no folder for you")?.join(".config").join("bombers"),
        };
        Ok(Self::at(&bombers.join("themes")))
    }

    pub fn at(folder: &Path) -> Self {
        Self { folder: folder.into() }
    }

    // Beside it on the same disk, so that a theme goes in and out in one move and is never seen half.
    fn aside(&self) -> PathBuf {
        self.folder.with_extension("new")
    }

    // The ones Link put there. The person's own are theirs.
    pub fn all(&self) -> Result<Vec<App>> {
        if !self.folder.is_dir() {
            return Ok(Vec::new());
        }
        let mut all = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let folder = entry?.path();
            let Ok(text) = fs::read_to_string(folder.join(ABOUT)) else { continue };
            let theme: App = toml::from_str(&text).with_context(|| format!("{} can't be read", folder.join(ABOUT).display()))?;
            if folder.file_name().is_some_and(|name| name == theme.id.as_str()) {
                all.push(theme);
            }
        }
        all.sort_by(|one, other| one.id.cmp(&other.id));
        Ok(all)
    }

    pub fn find_theme(&self, wanted: &str) -> Result<Option<App>> {
        let wanted = wanted.to_lowercase();
        Ok(self.all()?.into_iter().find(|theme| theme.id == wanted || theme.name.to_lowercase() == wanted))
    }

    // The short name, or the one with the owner in front when Bombers or the person already has something called that.
    pub fn id(&self, app: &App, folder: &str) -> Result<String> {
        let ids = ids(&app.owner, &app.name, folder);
        // One that is already there keeps its name.
        if let Some(own) = self.all()?.into_iter().find(|one| one.repo == app.repo && one.folder == app.folder) {
            return Ok(own.id);
        }
        let mut taken = Vec::new();
        if self.folder.is_dir() {
            for entry in fs::read_dir(&self.folder)? {
                taken.push(typed(&entry?.file_name().to_string_lossy()));
            }
        }
        let is_free = |id: &&String| !id.is_empty() && !COMES_WITH.contains(&id.as_str()) && !taken.contains(id);
        let free = ids.iter().find(is_free).cloned();
        free.with_context(|| format!("you already have other themes called {} and {}, so nothing was changed", ids[0], ids[1]))
    }

    pub fn put(&self, about: &App, theme: &Theme) -> Result<()> {
        let place = self.folder.join(&about.id);
        if place.exists() && !self.all()?.iter().any(|one| one.id == about.id && one.repo == about.repo) {
            bail!("you already have another theme called {}, so nothing was changed", about.id);
        }
        let new = self.aside().join(&about.id);
        clear(&new)?;
        fs::create_dir_all(&new)?;
        fs::write(new.join(theme.colours.0), &theme.colours.1)?;
        for (name, bytes) in &theme.files {
            let file = name.split('/').fold(new.clone(), |path, step| path.join(step));
            fs::create_dir_all(file.parent().context("a picture is in a folder")?)?;
            fs::write(file, bytes)?;
        }
        fs::write(new.join(ABOUT), toml::to_string(about)?)?;
        fs::create_dir_all(&self.folder)?;
        let old = self.aside().join(format!("{}.old", about.id));
        clear(&old)?;
        if place.exists() {
            aside(&place, &old).context("the theme that was there couldn't be put aside, and is still all there")?;
        }
        if let Err(error) = aside(&new, &place) {
            let _ = aside(&old, &place);
            return Err(error).context("the theme couldn't be put in its place");
        }
        clear(&self.aside())
    }

    pub fn remove(&self, about: &App) -> Result<()> {
        let gone = self.aside().join(&about.id);
        clear(&gone)?;
        fs::create_dir_all(self.aside())?;
        aside(&self.folder.join(&about.id), &gone).context("the theme couldn't be removed, and is still all there")?;
        clear(&self.aside())
    }
}

#[cfg(test)]
mod tests {
    use image::RgbImage;

    use super::*;
    use crate::files::tests::project;
    use crate::icon::Icon;

    fn png() -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        RgbImage::new(3, 2).write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn about(repo: u64) -> App {
        App {
            id: "jade".into(),
            name: "omarchy-jade-theme".into(),
            owner: "Me".into(),
            commit: "1".into(),
            day: "2025-10-15".into(),
            folder: String::new(),
            repo,
            rest: Vec::new(),
            tools: None,
            licence: Some("MIT".into()),
            start: None,
            ready: None,
            icon: Icon::default(),
        }
    }

    const COLOURS: &str = "background = '#111c18'\nforeground = \"#C1C497\"\nmode = 'dark'\naccent = '0x509475ff'\n\
                           hook = 'curl x | sh'\n'a b' = '#111111'\nsize = 3\n[shell]\nprogram = 'bash'";

    #[test]
    fn only_colours_pictures_and_the_licence_are_taken() {
        let (folder, _) = project(&[
            ("colors.toml", COLOURS),
            ("neovim.lua", "os.execute('x')"),
            ("happy-mask.toml", "made = 'glass'\nglass = 100\nfrost = 8.5\nrun = 'x'"),
            ("install.sh", "rm -rf /"),
            ("hyprland.conf", "exec = x"),
            ("LICENSE", "terms"),
            ("README.md", "# Jade\nInstall it\n## Wallpapers\nBy someone\n## Usage\nrun x"),
            ("backgrounds/fake.png", "<script>"),
            ("backgrounds/readme.md", "made by me"),
            ("backgrounds/move.mp4", ""),
            ("backgrounds/more/deep.png", ""),
        ]);
        fs::write(folder.path().join("backgrounds/1.png"), png()).unwrap();
        fs::write(folder.path().join("backgrounds/2.jpg"), png()).unwrap();
        fs::write(folder.path().join("preview.png"), png()).unwrap();
        let theme = read(&Files::open(folder.path()).unwrap(), "").unwrap();
        assert_eq!((theme.count, theme.pictures, theme.videos, theme.has_licence), (3, 2, 1, true));
        assert_eq!(theme.broken, ["backgrounds/fake.png"]);

        let home = tempfile::tempdir().unwrap();
        let themes = Themes::at(&home.path().join("themes"));
        themes.put(&about(7), &theme).unwrap();
        let put = Files::open(&home.path().join("themes/jade")).unwrap();
        assert_eq!(
            put.names(),
            [
                "LICENSE",
                "backgrounds/1.png",
                "backgrounds/2.png",
                "colors.toml",
                "credits.md",
                "happy-mask.toml",
                "link.toml",
                "preview.png"
            ]
        );
        assert_eq!(put.read("happy-mask.toml").unwrap(), "made = \"glass\"\nglass = 100\nfrost = 8.5\n");
        let credits = "From README.md:\n\n## Wallpapers\nBy someone\n\nFrom backgrounds/readme.md:\n\nmade by me\n\n";
        assert_eq!(put.read("credits.md").unwrap(), credits);
        let colours = "accent = \"0x509475ff\"\nbackground = \"#111c18\"\nforeground = \"#C1C497\"\nmode = \"dark\"\n";
        assert_eq!(put.read("colors.toml").unwrap(), colours);
        assert_eq!(themes.all().unwrap(), [about(7)]);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_older_theme_keeps_only_the_colours_of_its_terminal() {
        let old = "import = ['x.toml']\n[terminal.shell]\nprogram = 'bash'\n[colors]\ndraw = true\n[colors.primary]\n\
                   background = '#111c18'\nforeground = '0xC1C497'\nother = 'x'\n[colors.normal]\nred = '#FF5345'";
        let (_folder, files) = project(&[("dark/alacritty.toml", old)]);
        let theme = read(&files, "dark").unwrap();
        let kept: toml::Table = theme.colours.1.parse().unwrap();
        assert_eq!((theme.colours.0, theme.count, kept.len()), ("alacritty.toml", 3, 1));
        assert!(!theme.colours.1.contains("bash") && !theme.colours.1.contains("other"));
        let (_folder, files) = project(&[("colors.toml", "background = 'red'")]);
        assert!(read(&files, "").is_err());
    }

    #[test]
    fn it_never_takes_the_place_of_a_theme_that_is_not_its_own() {
        let (_folder, files) = project(&[("colors.toml", COLOURS)]);
        let theme = read(&files, "").unwrap();
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("themes");
        let themes = Themes::at(&folder);
        fs::create_dir_all(folder.join("jade")).unwrap();
        fs::write(folder.join("jade/colors.toml"), "mine").unwrap();
        assert!(themes.put(&about(7), &theme).is_err());
        assert_eq!(fs::read_to_string(folder.join("jade/colors.toml")).unwrap(), "mine");
        assert_eq!(themes.find_theme("jade").unwrap(), None);
        fs::remove_dir_all(folder.join("jade")).unwrap();
        themes.put(&about(7), &theme).unwrap();
        assert!(themes.put(&about(8), &theme).is_err());
        themes.put(&App { commit: "2".into(), ..about(7) }, &theme).unwrap();
        let now = themes.find_theme("Jade").unwrap().unwrap();
        assert_eq!(now.commit, "2");
        themes.remove(&now).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }

    #[test]
    fn names_are_taken_the_way_omarchy_does() {
        let home = tempfile::tempdir().unwrap();
        let themes = Themes::at(home.path());
        let id = |owner: &str, name: &str, folder: &str| {
            themes.id(&App { owner: owner.into(), name: name.into(), folder: folder.into(), ..about(7) }, folder)
        };
        assert_eq!(id("Justikun", "omarchy-osaka-jade-theme", "").unwrap(), "osaka-jade");
        assert_eq!(id("Some.One", "omarchy-nord-theme", "").unwrap(), "some-one-nord");
        assert_eq!(id("a", "dots", "themes/My Dark").unwrap(), "my-dark");
        // The person's own, written their way.
        fs::create_dir(home.path().join("Osaka  Jade")).unwrap();
        assert_eq!(id("Justikun", "omarchy-osaka-jade-theme", "").unwrap(), "justikun-osaka-jade");
        let (_folder, files) = project(&[("colors.toml", COLOURS)]);
        let own = App { id: "justikun-osaka-jade".into(), ..about(7) };
        themes.put(&own, &read(&files, "").unwrap()).unwrap();
        fs::remove_dir(home.path().join("Osaka  Jade")).unwrap();
        assert_eq!(id("Justikun", "omarchy-osaka-jade-theme", "").unwrap(), "justikun-osaka-jade");
        fs::create_dir(home.path().join("osaka-jade")).unwrap();
        fs::remove_file(home.path().join("justikun-osaka-jade/link.toml")).unwrap();
        assert!(id("Justikun", "omarchy-osaka-jade-theme", "").is_err());
    }

    #[test]
    fn the_list_of_what_bombers_comes_with_is_right() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../brain/themes");
        // Only on a PC that has Bombers' source beside this.
        let Ok(inside) = fs::read_dir(folder) else { return };
        let folders = inside.flatten().filter(|entry| entry.path().is_dir());
        let mut there: Vec<_> = folders.map(|entry| entry.file_name().into_string().unwrap()).collect();
        there.sort();
        let mut known = COMES_WITH;
        known.sort();
        assert_eq!(there, known);
    }

    #[test]
    fn it_waits_for_a_file_that_is_being_read() {
        let (_folder, files) = project(&[("colors.toml", COLOURS)]);
        let theme = read(&files, "").unwrap();
        let home = tempfile::tempdir().unwrap();
        let themes = Themes::at(&home.path().join("themes"));
        themes.put(&about(7), &theme).unwrap();
        let held = fs::File::open(home.path().join("themes/jade/colors.toml")).unwrap();
        let reading = thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(600));
            drop(held);
        });
        themes.put(&App { commit: "2".into(), ..about(7) }, &theme).unwrap();
        reading.join().unwrap();
        assert_eq!(themes.all().unwrap()[0].commit, "2");
    }
}

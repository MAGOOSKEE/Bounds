//! `bounds:` links, which the "Add to Bounds" buttons on the website use: `bounds://widgets/hands`, `bounds://themes/terminal`.
//!
//! Every web page and every program can open such a link, so it can say very little: the kind and the name of something
//! on Bounds' own website. There is no address, path or command in it, and anything that looks like one is refused.
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::pack::{self, Package};
use crate::script::{self, Header};
use crate::theme::{self, Theme};

/// The only place links, and the Store page, get anything from. (A build for testing can be made with a copy of the
/// website on this PC. It is decided when Bounds is built: nothing can change it later.)
const SITE: &str = match option_env!("BOUNDS_TEST_SITE") {
    Some(s) => s,
    None => "https://magooskee.github.io/Bounds/",
};
const PROTOCOL: &str = if option_env!("BOUNDS_TEST_SITE").is_some() { "=http,https" } else { "=https" };
const TOO_BIG: &str = "This file is too big.";
/// The largest theme taken (with its pictures; the ones on the website are far smaller).
const LARGEST_THEME: u64 = 8 << 20;
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Widget,
    Theme,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub what: What,
    pub name: String,
}

impl Link {
    pub fn parse(s: &str) -> Option<Link> {
        let rest = s.get(..7).filter(|p| p.eq_ignore_ascii_case("bounds:")).map(|_| &s[7..])?;
        // (Typed by hand it may have backslashes; some browsers put a slash at the end.)
        let rest = rest.trim_start_matches(['/', '\\']);
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (kind, name) = rest.split_once(['/', '\\'])?;
        let what = match kind.to_ascii_lowercase().as_str() {
            "widgets" => What::Widget,
            "themes" => What::Theme,
            _ => return None,
        };
        let plain = (1..=40).contains(&name.len()) && !name.starts_with('-') && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        plain.then(|| Link { what, name: name.to_string() })
    }

    /// Where it can be on the website, and how large it may be. A widget is a script, or a file with its pictures in it.
    fn paths(&self) -> Vec<(String, u64)> {
        match self.what {
            What::Widget => [("lua", script::LONGEST), (pack::EXTENSION, pack::LARGEST)].map(|(e, most)| (format!("wiki/files/widgets/{}.{e}", self.name), most)).to_vec(),
            What::Theme => vec![(format!("themes/{}.btheme", self.name), LARGEST_THEME)],
        }
    }

    /// Get what the link names from the website.
    pub fn fetch(&self) -> Result<Vec<u8>, String> {
        for (path, most) in self.paths() {
            match get_file(&path, most) {
                Err(e) if e == MISSING => {}
                r => return r,
            }
        }
        Err(format!("There is no {} called “{}” on the Bounds website.", if self.what == What::Widget { "widget" } else { "theme" }, self.name))
    }
}

pub(crate) const MISSING: &str = "This is not on the Bounds website.";

pub(crate) fn address_of(path: &str) -> String {
    format!("{SITE}{path}")
}

/// How everything is fetched. (No `-L`: the website is not to send Bounds on to another one.)
pub(crate) const CAREFUL: [&str; 10] = ["-q", "-s", "-S", "-g", "--proto", PROTOCOL, "--max-time", "20", "-H", "User-Agent: Bounds"];

pub(crate) fn quiet(c: &mut Command) -> &mut Command {
    c.stdin(Stdio::null()).creation_flags(NO_WINDOW)
}

/// A file from the website as text.
pub fn as_text(data: Vec<u8>) -> Result<String, String> {
    String::from_utf8(data).map(|t| t.trim_start_matches('\u{feff}').to_string()).map_err(|_| "This file cannot be read.".into())
}

/// Get a text file from the website.
pub(crate) fn get(path: &str, most: u64) -> Result<String, String> {
    get_file(path, most).and_then(as_text)
}

fn get_file(path: &str, most: u64) -> Result<Vec<u8>, String> {
    let mut c = Command::new(curl());
    c.args(CAREFUL).args(["--max-filesize", &most.to_string(), "-w", "\n%{http_code}", "--url", &address_of(path)]);
    let o = quiet(&mut c).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(match o.status.code() {
            Some(5..=7) => "The website cannot be reached. Is this PC online?".into(),
            Some(28) => "The website did not answer in time.".into(),
            Some(63) => TOO_BIG.into(),
            _ => String::from_utf8_lossy(&o.stderr).trim().to_string(),
        });
    }
    // (After the file comes one more line with the code.)
    let mut body = o.stdout;
    let end = body.iter().rposition(|b| *b == b'\n').ok_or("The website gave no answer.")?;
    let code = String::from_utf8_lossy(&body.split_off(end)).into_owned();
    match code.trim() {
        "200" if body.len() as u64 <= most => Ok(body),
        "200" => Err(TOO_BIG.into()),
        "404" => Err(MISSING.into()),
        n => Err(format!("The website answered with error {n}.")),
    }
}

/// The `curl.exe` that comes with Windows, by its full path: a file of that name beside a Bounds that was started from
/// the Downloads folder must not be taken for it.
pub fn curl() -> PathBuf {
    let mut buf = [0u16; 300];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buf)) } as usize;
    let p = PathBuf::from(String::from_utf16_lossy(&buf[..n.min(buf.len())])).join("curl.exe");
    if n > 0 && p.is_file() { p } else { "curl.exe".into() }
}

// ---------------------------------------------------------------- widgets

/// Whether this is a file with a widget and its pictures in it, not only a script.
fn is_package(data: &[u8]) -> bool {
    data.starts_with(b"PK")
}

/// What the top of a widget's script says, if it is one that can be used.
pub fn widget_head(data: &[u8]) -> Result<Header, String> {
    let text = if is_package(data) { Package::read(data.to_vec())?.script()? } else { String::from_utf8_lossy(data).trim_start_matches('\u{feff}').to_string() };
    if text.trim_start().starts_with('<') || !text.contains("draw") {
        return Err("This is not a widget.".into());
    }
    match Header::parse(&text) {
        (_, Some(f)) => Err(format!("This version of Bounds cannot read it. Line {}: {}", f.line, f.text)),
        (h, None) => Ok(h),
    }
}

/// Where a widget goes: the file that has exactly this one already, or a name nothing has yet. One that is there
/// is never written over: it may have been changed by hand, and what it was allowed is remembered by its name.
fn place_for(dir: &Path, name: &str, data: &[u8]) -> Option<(String, bool)> {
    let lines = |d: &[u8]| String::from_utf8_lossy(d).trim_start_matches('\u{feff}').lines().map(|l| l.to_string()).collect::<Vec<_>>();
    let same = |there: &[u8]| there == data || (!is_package(data) && !is_package(there) && lines(there) == lines(data));
    for i in 1..200 {
        let file = if i == 1 { name.to_string() } else { format!("{name} {i}") };
        if pack::is_free(dir, &file) {
            return Some((file, true));
        }
        // (Only what is in use under that name counts: a file that was unpacked to change it is another one now.)
        if pack::find(dir, &file).and_then(|(_, p)| std::fs::read(p).ok()).is_some_and(|there| same(&there)) {
            return Some((file, false));
        }
    }
    None
}

/// Put a widget in the widgets folder. Returns the name of its file, without the ending.
pub fn save_widget(name: &str, data: &[u8]) -> Result<String, String> {
    let dir = script::folder();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (file, new) = place_for(&dir, name, data).ok_or("There are too many widgets of this name.")?;
    if new {
        // (An answer can be left from a script of this name that was deleted. It was not about this one.)
        script::Answers::forget(&file).map_err(|e| e.to_string())?;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(format!("{file}.{}", if is_package(data) { pack::EXTENSION } else { "lua" }))).map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
    }
    Ok(file)
}

// ---------------------------------------------------------------- themes

/// A theme as it can be compared: without its id, and without its pictures, whose names change when they are unpacked.
fn bare(t: &Theme) -> String {
    let mut t = t.clone();
    t.id.clear();
    theme::drop_pictures(&mut t, |_| false);
    t.to_text()
}

/// What a theme is called, if this is one.
pub fn theme_name(text: &str) -> Result<String, String> {
    if text.trim_start().starts_with('<') || !text.lines().any(|l| l.starts_with("name=")) {
        return Err("This is not a theme.".into());
    }
    let name: String = Theme::parse("import-x", text).name.chars().filter(|c| !script::hidden(*c)).take(60).collect();
    Ok(if name.trim().is_empty() { "Theme".into() } else { name.trim().into() })
}

/// The same theme from an earlier time, if it is still in the library.
pub fn have_theme(text: &str) -> Option<String> {
    let new = bare(&Theme::parse("import-x", text));
    theme::load_all().into_iter().find(|t| !t.builtin && bare(t) == new).map(|t| t.id)
}

/// Put a theme in the library, unless it is there. Returns its id.
pub fn take_theme(link: &Link, text: &str) -> Result<String, String> {
    let Some(id) = have_theme(text) else { return save_theme(link, text) };
    remember(&link.name, &id);
    Ok(id)
}

pub fn save_theme(link: &Link, text: &str) -> Result<String, String> {
    let mut t = theme::import_as(&format!("import-{}", theme::new_id(&link.name)), text)?;
    // Only the pictures inside the file: it has no say in what else is read on this PC.
    let mine = theme::pictures_dir(&t.id);
    theme::drop_pictures(&mut t, |p| Path::new(p).starts_with(&mine));
    theme::save_user(&t)?;
    remember(&link.name, &t.id);
    Ok(t.id)
}

fn added_file() -> PathBuf {
    crate::model::data_dir().join("store-themes.txt")
}

/// Which theme in the library came from which one on the website: a line has the two names.
fn remember(name: &str, id: &str) {
    let before = std::fs::read_to_string(added_file()).unwrap_or_default();
    let others: String = before.lines().filter(|l| l.split('\t').next() != Some(name)).map(|l| format!("{l}\n")).collect();
    let _ = std::fs::write(added_file(), format!("{others}{name}\t{id}\n"));
}

/// The themes from the website that are in the library, by their name there.
pub fn added_themes(library: &[Theme]) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(added_file()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('\t')).filter(|(_, id)| library.iter().any(|t| t.id == *id)).map(|(n, id)| (n.to_string(), id.to_string())).collect()
}

/// Where the settings window looks for a theme it is to show.
fn show_file() -> PathBuf {
    crate::model::data_dir().join("show-theme.txt")
}

/// Ask the settings window, open or about to open, to show a theme.
pub fn show_theme(id: &str) {
    let _ = std::fs::write(show_file(), id);
}

/// Ask the open settings window to go to a page. (A theme that is waiting to be shown comes first.)
pub fn show_page(n: i32) {
    if !show_file().exists() {
        let _ = std::fs::write(show_file(), format!("page {n}"));
    }
}

/// What `show_theme` or `show_page` left: the id of a theme, or `page 18`.
pub fn to_show() -> Option<String> {
    let id = std::fs::read_to_string(show_file()).ok()?;
    let _ = std::fs::remove_file(show_file());
    Some(id.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_a_widget_or_a_theme() {
        let is = |s: &str, what, name: &str| assert_eq!(Link::parse(s), Some(Link { what, name: name.into() }), "{s}");
        is("bounds://widgets/hands", What::Widget, "hands");
        is("bounds://themes/high-contrast", What::Theme, "high-contrast");
        // As browsers and people write it.
        is("BOUNDS://Widgets/hands/", What::Widget, "hands");
        is("bounds:widgets/hands", What::Widget, "hands");
        is(r"bounds:\\themes\terminal", What::Theme, "terminal");
        let at = |s: &str| Link::parse(s).unwrap().paths().iter().map(|p| address_of(&p.0)).collect::<Vec<_>>();
        assert_eq!(at("bounds://widgets/hands"), ["https://magooskee.github.io/Bounds/wiki/files/widgets/hands.lua", "https://magooskee.github.io/Bounds/wiki/files/widgets/hands.bwidget"]);
        assert_eq!(at("bounds://themes/terminal"), ["https://magooskee.github.io/Bounds/themes/terminal.btheme"]);
    }

    #[test]
    fn a_link_can_say_nothing_else() {
        let long = format!("bounds://widgets/{}", "a".repeat(41));
        for s in [
            "",
            "bounds:",
            "bounds://",
            "bounds://widgets",
            "bounds://widgets/",
            "bounds://programs/x",
            "http://widgets/hands",
            "boundsx://widgets/hands",
            // Another place.
            "bounds://https://example.com/x.lua",
            "bounds://example.com/x.lua",
            "bounds://widgets/https://example.com/x",
            "bounds://widgets@example.com/x",
            "bounds://widgets/../../themes/x",
            r"bounds://widgets/..\x",
            "bounds://widgets/%2e%2e%2fx",
            "bounds://widgets//x",
            "bounds://widgets/a/b",
            "bounds://widgets/x.lua",
            "bounds://widgets/x?y=1",
            "bounds://widgets/x#y",
            // Something for the command line, or for curl.
            "bounds://widgets/x\" --uninstall-cleanup \"",
            "bounds://widgets/-o",
            "bounds://widgets/x y",
            "bounds://widgets/x\n",
            "bounds://widgets/x\0",
            // Letters that only look alike.
            "bounds://widgets/hаnds",
            "bоunds://widgets/hands",
            &long,
        ] {
            assert_eq!(Link::parse(s), None, "{s:?}");
        }
    }

    #[test]
    fn a_script_is_never_written_over() {
        let dir = std::env::temp_dir().join(format!("bounds-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let place = |t: &str| place_for(&dir, "hands", t.as_bytes()).unwrap();
        assert_eq!(place("one\ntwo"), ("hands".into(), true));
        std::fs::write(dir.join("hands.lua"), "one\r\ntwo\r\n").unwrap();
        // The same one again, however its lines end; and another one.
        assert_eq!(place("one\ntwo\n"), ("hands".into(), false));
        assert_eq!(place("one\nthree"), ("hands 2".into(), true));
        std::fs::write(dir.join("hands 2.lua"), "one\nthree").unwrap();
        assert_eq!(place("one\nthree"), ("hands 2".into(), false));
        // A file with pictures, and the same once it was unpacked to change it.
        std::fs::write(dir.join("hands 3.bwidget"), "PK1").unwrap();
        assert_eq!((place("PK1"), place("PK2")), (("hands 3".into(), false), ("hands 4".into(), true)));
        std::fs::write(dir.join("hands 3.lua"), "one").unwrap();
        assert_eq!(place("PK1"), ("hands 4".into(), true));
        std::fs::create_dir(dir.join("hands 4")).unwrap();
        assert_eq!(place("PK1"), ("hands 5".into(), true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_widgets_and_themes_are_taken() {
        assert!(widget_head(b"<!DOCTYPE html><p>draw</p>").is_err());
        assert!(widget_head(b"print(1)").is_err());
        assert!(widget_head(b"PK\x03\x04 draw").is_err());
        assert!(widget_head(b"-- needs: everything\nfunction draw() end").is_err());
        assert_eq!(widget_head(b"-- name: Hands\nfunction draw() end").unwrap().name, "Hands");
        assert!(theme_name("<html>\nname=x").is_err());
        assert!(theme_name("hello").is_err());
        assert_eq!(theme_name("name=Ter\u{202e}minal\n").unwrap(), "Terminal");
    }

    /// Everything the website offers can be added by a link.
    #[test]
    fn the_files_of_the_website_have_names_a_link_can_say() {
        let mut n = 0;
        for (kind, dir, ext) in [("widgets", "site/wiki/files/widgets", "lua"), ("themes", "site/themes", "btheme")] {
            for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)).unwrap().flatten() {
                let p = e.path();
                let package = kind == "widgets" && p.extension().unwrap() == pack::EXTENSION;
                assert!(package || p.extension().unwrap() == ext);
                let link = Link::parse(&format!("bounds://{kind}/{}", p.file_stem().unwrap().to_str().unwrap())).unwrap_or_else(|| panic!("{p:?}"));
                assert!(link.paths().iter().any(|(at, _)| at.ends_with(&format!("/{}", p.file_name().unwrap().to_str().unwrap()))));
                assert!(!package || !p.with_extension("lua").exists(), "{p:?} is there twice");
                let data = std::fs::read(&p).unwrap();
                if ext == "lua" {
                    assert!(!widget_head(&data).unwrap().name.is_empty());
                } else {
                    theme_name(&as_text(data).unwrap()).unwrap();
                }
                n += 1;
            }
        }
        assert!(n >= 15);
    }
}

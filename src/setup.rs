//! A whole setup in one file (`.bsetup`), to move to another computer: the bounds with the monitors
//! they were arranged for, your own themes with their pictures, and the settings. The files on the
//! desktop are not in it. It is plain text in parts that start with `#`; places in your user folder are
//! written as `<desktop>`, `<public>` and `<profile>`, because they are called something else elsewhere.
use std::path::Path;

use windows::core::GUID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Profile, FOLDERID_PublicDesktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use crate::layouts::{self, Kind, Meta};
use crate::model::{self, BoundData};
use crate::settings::{self, Settings};
use crate::theme::{self, Theme};

const FIRST_LINE: &str = "bounds-setup=1";
const MAX_FILE: u64 = 400 * 1024 * 1024;

/// What an opened setup file holds.
pub struct Setup {
    pub settings: Settings,
    /// Each theme's id and its text (with its pictures).
    pub themes: Vec<(String, String)>,
    pub mons: Vec<layouts::Mon>,
    pub bounds: Vec<BoundData>,
    pub icons: Vec<(String, i32, i32)>,
}

/// The user's folders and what they are called in the file. The desktops come first: they can be inside the profile.
struct Places([(&'static str, String); 3]);

impl Places {
    fn here() -> Places {
        let of = |id: &GUID| unsafe {
            SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s.trim_end_matches('\\').to_string()
            }).unwrap_or_default()
        };
        Places([("<desktop>", of(&FOLDERID_Desktop)), ("<public>", of(&FOLDERID_PublicDesktop)), ("<profile>", of(&FOLDERID_Profile))])
    }

    fn to_file(&self, path: &str) -> String {
        for (name, dir) in &self.0 {
            if let Some(rest) = after(path, dir) {
                return format!("{name}{rest}");
            }
        }
        path.to_string()
    }

    fn from_file(&self, path: &str) -> String {
        for (name, dir) in &self.0 {
            if let Some(rest) = after(path, name) {
                return format!("{dir}{rest}");
            }
        }
        path.to_string()
    }

    /// A desktop item: a program's shortcut can be on your own desktop on one computer and on everybody's on another.
    fn item(&self, path: &str, exists: &dyn Fn(&str) -> bool) -> String {
        let here = self.from_file(path);
        if !exists(&here) {
            let other = if let Some(r) = after(path, "<desktop>") { format!("<public>{r}") } else if let Some(r) = after(path, "<public>") { format!("<desktop>{r}") } else { return here };
            let other = self.from_file(&other);
            if exists(&other) {
                return other;
            }
        }
        here
    }
}

/// The rest of `path` if it is `dir` or something in it.
fn after<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let head = path.get(..dir.len())?;
    let rest = &path[dir.len()..];
    (!dir.is_empty() && head.eq_ignore_ascii_case(dir) && (rest.is_empty() || rest.starts_with('\\'))).then_some(rest)
}

/// The settings that belong to the person; what only records what happened on this computer stays here.
fn personal(s: Settings, here: &Settings) -> Settings {
    Settings { intro_shown: here.intro_shown, welcomed: here.welcomed, seen_version: here.seen_version.clone(), first_snapshot: here.first_snapshot, update_repo: here.update_repo.clone(), diagnostics: here.diagnostics, links: here.links, ..s }
}

fn to_text(s: &Setup, places: &Places) -> String {
    let mut out = format!("{FIRST_LINE}\nversion={}\n#settings\n{}", env!("CARGO_PKG_VERSION"), settings::to_text(&personal(s.settings.clone(), &Settings::default())));
    for (id, text) in &s.themes {
        out.push_str(&format!("#theme {id}\n{}\n", text.trim_end()));
    }
    let mut bounds = s.bounds.clone();
    for b in &mut bounds {
        b.portal = places.to_file(&b.portal);
        b.items.iter_mut().for_each(|i| *i = places.to_file(i));
    }
    out.push_str("#bounds\n");
    out.push_str(&layouts::with_header(&s.mons, &bounds, false));
    out.push_str("#icons\n");
    for (n, x, y) in &s.icons {
        out.push_str(&format!("icon={}\t{x}\t{y}\n", n.replace(['\t', '\n', '\r'], " ")));
    }
    out
}

fn parse(text: &str, places: &Places, exists: &dyn Fn(&str) -> bool) -> Result<Setup, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.lines().next().map(str::trim) != Some(FIRST_LINE) {
        return Err("that is not a Bounds setup file".into());
    }
    let mut parts: Vec<(&str, String)> = vec![];
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('#') {
            parts.push((name.trim(), String::new()));
        } else if let Some((_, body)) = parts.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    let part = |name: &str| parts.iter().find(|(n, _)| *n == name).map(|(_, b)| b.as_str()).unwrap_or_default();
    let mut bounds = model::parse(part("bounds"));
    for b in &mut bounds {
        b.portal = places.from_file(&b.portal);
        b.items.iter_mut().for_each(|i| *i = places.item(i, exists));
    }
    Ok(Setup {
        settings: settings::parse(part("settings")),
        themes: parts.iter().filter_map(|(n, b)| Some((n.strip_prefix("theme ")?.trim().to_string(), b.clone()))).collect(),
        mons: layouts::header_mons(part("bounds")),
        bounds,
        icons: part("icons").lines().filter_map(|l| l.strip_prefix("icon=")).flat_map(layouts::parse_icons).collect(),
    })
}

/// Write everything as it is now to a file.
pub fn export(path: &Path) -> Result<(), String> {
    let mons = layouts::monitors();
    let saved = model::load_text().map(|t| layouts::header_mons(&t)).filter(|m| !m.is_empty()).unwrap_or_else(|| mons.clone());
    let setup = Setup {
        settings: settings::load(),
        themes: theme::load_all().iter().filter(|t| !t.builtin).map(|t| (t.id.clone(), theme::export_text(t))).collect(),
        icons: layouts::read_icons(&saved),
        bounds: model::load(),
        mons: saved,
    };
    std::fs::write(path, to_text(&setup, &Places::here())).map_err(|e| e.to_string())
}

/// Read a setup file. Nothing changes until `apply`.
pub fn open(path: &Path) -> Result<Setup, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_FILE {
        return Err("that file is too big to be a Bounds setup".into());
    }
    let text = std::fs::read_to_string(path).map_err(|_| "that is not a Bounds setup file".to_string())?;
    parse(&text, &Places::here(), &|p| Path::new(p).exists())
}

impl Setup {
    /// What is in it, in words: "4 bounds and 2 themes".
    pub fn summary(&self) -> String {
        let count = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        let bounds = count(self.bounds.len(), "bound");
        if self.themes.is_empty() { bounds } else { format!("{bounds} and {}", count(self.themes.len(), "theme")) }
    }
}

/// The names the file's themes get here: a different theme of yours that has the same id is left alone.
fn free_id(id: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let mut name = id.to_string();
    let mut n = 2;
    while taken(&name) {
        name = format!("{id}-{n}");
        n += 1;
    }
    name
}

/// Bring a setup in: its themes join yours, its settings replace yours, and its bounds become a saved layout,
/// whose id is returned for Bounds to restore (none if the file has no bounds). How everything was is kept
/// in `before-import.bsetup` in the data folder.
pub fn apply(mut setup: Setup, now: u64) -> Result<Option<String>, String> {
    export(&model::data_dir().join("before-import.bsetup"))?;
    let here: Vec<Theme> = theme::load_all();
    for (id, text) in &setup.themes {
        if here.iter().any(|t| !t.builtin && t.id == *id && theme::export_text(t).trim_end() == text.trim_end()) {
            continue;
        }
        let new = free_id(id, &|n| here.iter().any(|t| t.id == n));
        theme::import_as(&new, text)?;
        if new != *id {
            setup.bounds.iter_mut().filter(|b| b.theme == *id).for_each(|b| b.theme = new.clone());
            if setup.settings.is_favourite(id) {
                setup.settings.set_favourite(id, false);
                setup.settings.set_favourite(&new, true);
            }
        }
    }
    let ids: Vec<u32> = setup.bounds.iter().map(|b| b.id).collect();
    setup.settings.sort_rules = crate::sort::keep(&setup.settings.sort_rules, &ids);
    let mine = settings::load();
    if setup.bounds.is_empty() {
        // The bounds stay as they are, and so do the rules for what goes into them.
        setup.settings.sort_rules = mine.sort_rules.clone();
    }
    settings::save(&personal(setup.settings, &mine));
    if setup.bounds.is_empty() {
        return Ok(None);
    }
    let meta = Meta {
        id: format!("{now}-setup"),
        name: "Imported setup".into(),
        kind: Kind::Manual,
        created: now,
        signature: layouts::signature(&setup.mons),
        origin: layouts::virtual_origin(&setup.mons),
        bounds: setup.bounds.iter().filter(|b| b.tab == 0).count(),
        mons: setup.mons,
    };
    if layouts::write(&meta, &setup.bounds, &setup.icons, None) { Ok(Some(meta.id)) } else { Err("the layout could not be saved".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(user: &str) -> Places {
        Places([("<desktop>", format!("C:\\Users\\{user}\\OneDrive\\Desktop")), ("<public>", "C:\\Users\\Public\\Desktop".into()), ("<profile>", format!("C:\\Users\\{user}"))])
    }

    #[test]
    fn a_setup_fits_the_other_computers_folders() {
        let mut a = BoundData::new(3, "Work", 10, 20);
        a.items = vec!["c:\\users\\ann\\onedrive\\desktop\\Notes.txt".into(), "C:\\Users\\Public\\Desktop\\App.lnk".into(), "::{645FF040-5081-101B-9F08-00AA002F954E}".into(), "C:\\Users\\Ann\\OneDrive\\Desktop\\Game.lnk".into()];
        let mut b = BoundData::new(4, "Photos", 10, 20);
        b.portal = "C:\\Users\\Ann\\Pictures".into();
        let mut c = BoundData::new(5, "Other", 0, 0);
        c.portal = "C:\\Users\\Annabel\\x".into();
        let mon = layouts::Mon { device: "\\\\.\\DISPLAY1".into(), rect: windows::Win32::Foundation::RECT { left: 0, top: 0, right: 2560, bottom: 1440 }, work: windows::Win32::Foundation::RECT { left: 0, top: 0, right: 2560, bottom: 1380 }, primary: true, dpi: 144 };
        let settings = Settings { roll_ms: 250, sort_rules: "links:3".into(), favourites: "hedge".into(), seen_version: "0.4.0".into(), ..Default::default() };
        let s = Setup { settings, themes: vec![("mine".into(), "name=Mine\nembed_image=a.png|QUJD\n".into())], mons: vec![mon], bounds: vec![a, b, c], icons: vec![("Recycle Bin".into(), 5, 6), ("#1 icon list".into(), 7, 8)] };
        let text = to_text(&s, &places("Ann"));
        assert!(!text.to_lowercase().contains("users\\ann\\") && !text.contains("0.4.0\n#"), "{text}");
        // On the other computer the game's shortcut is on everybody's desktop.
        let back = parse(&text, &places("Bob"), &|p| p == "C:\\Users\\Public\\Desktop\\Game.lnk").unwrap();
        assert_eq!(back.bounds[0].items, ["C:\\Users\\Bob\\OneDrive\\Desktop\\Notes.txt", "C:\\Users\\Public\\Desktop\\App.lnk", "::{645FF040-5081-101B-9F08-00AA002F954E}", "C:\\Users\\Public\\Desktop\\Game.lnk"]);
        assert_eq!((back.bounds[1].portal.as_str(), back.bounds[2].portal.as_str()), ("C:\\Users\\Bob\\Pictures", "C:\\Users\\Annabel\\x"));
        assert_eq!((back.settings.roll_ms, back.settings.sort_rules.as_str(), back.settings.seen_version.as_str()), (250, "links:3", ""));
        assert_eq!((back.mons[0].dpi, back.mons[0].work.bottom, &back.icons, &back.themes), (144, 1380, &s.icons, &s.themes));
        assert_eq!(back.summary(), "3 bounds and 1 theme");
        assert!(parse("name=Mine\n", &places("Bob"), &|_| true).is_err());
    }

    #[test]
    fn a_theme_of_the_same_name_is_left_alone() {
        assert_eq!(free_id("mine", &|n| n == "mine" || n == "mine-2"), "mine-3");
        assert_eq!(free_id("other", &|n| n == "mine"), "other");
    }
}

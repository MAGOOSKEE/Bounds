//! `settings.ini`: the options you can change in the settings window.
use crate::model::data_dir;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Buttons that draw a bound on the desktop: 1 left, 2 right, 3 both.
    pub create_buttons: u32,
    pub autosave: bool,
    pub max_autosaves: u32,
    pub auto_update: bool,
    pub update_repo: String,
    pub snap: bool,
    /// When a rolled-up bound opens for a look inside: 0 as soon as the pointer is on its title bar, 1 when it has
    /// stayed there for a moment, 2 on a click, 3 never (only unrolled for good).
    pub open_on: u32,
    /// Double-click an empty part of the desktop to hide or show everything.
    pub dblclick_hide: bool,
    /// The "Where did your Bounds go?" note has been shown.
    pub intro_shown: bool,
    /// How long a rolled-up bound takes to open or close, in milliseconds.
    pub roll_ms: u32,
    /// Write a log and screenshots of what is happening on the desktop (for troubleshooting).
    pub diagnostics: bool,
    /// What quick-hide hides: 0 everything, 1 only icons not in bounds, 2 only bounds.
    pub hide_mode: u32,
    /// Double-click a bound's title bar to roll it up.
    pub dblclick_roll: bool,
    /// Pointing at a tab switches to it.
    pub tab_hover: bool,
    /// Resizing keeps bounds to whole icon columns and rows.
    pub snap_cells: bool,
    /// The first-run welcome window has been shown.
    pub welcomed: bool,
    /// The version whose news the user has been told about (to announce what an update brought).
    pub seen_version: String,
    /// Explorer draws the icons inside bounds (they are real desktop icons placed in the bound).
    pub native_icons: bool,
    /// How tabs look: 0 menu only (no strip; the title-bar menu lists them), 1 flat, 2 segmented, 3 rounded.
    pub tab_style: u32,
    /// The "Before Bounds" snapshot of the desktop has been taken (on the very first start).
    pub first_snapshot: bool,
    /// When a bound shows its title bar: 0 always, 1 only while the pointer is over it, 2 never.
    pub titlebar: u32,
    /// How the right-click menus and the Create menu look: 0 follow Windows (dark when its apps are), 1 light, 2 dark.
    pub menu_mode: u32,
    /// What bounds do when the resolution changes: 0 best fit (keep their size in icon cells, keep their
    /// edge, no overlaps), 1 scale uniformly (the same relative place, sized with the resolution).
    pub resolution_scale: u32,
    /// Which bound each kind of new desktop item goes into (see `sort`); empty: they stay loose.
    pub sort_rules: String,
    /// The ids of the favourite themes, with commas between them.
    pub favourites: String,
    /// The "Add to Bounds" buttons on the website may open Bounds (see `link`).
    pub links: bool,
}

impl Settings {
    pub fn is_favourite(&self, id: &str) -> bool {
        !id.is_empty() && self.favourites.split(',').any(|f| f == id)
    }

    /// Make a theme a favourite, or no longer one.
    pub fn set_favourite(&mut self, id: &str, on: bool) {
        let mut ids: Vec<&str> = self.favourites.split(',').filter(|f| !f.is_empty() && *f != id).collect();
        if on && !id.is_empty() && !id.contains([',', '\n', '\r']) {
            ids.push(id);
        }
        self.favourites = ids.join(",");
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { create_buttons: 1, autosave: true, max_autosaves: 14, auto_update: true, update_repo: String::new(), snap: true, open_on: 0, dblclick_hide: true, intro_shown: false, roll_ms: 400, diagnostics: false, hide_mode: 0, dblclick_roll: true, tab_hover: false, snap_cells: true, welcomed: false, seen_version: String::new(), native_icons: false, tab_style: 3, titlebar: 0, first_snapshot: false, menu_mode: 0, resolution_scale: 0, sort_rules: String::new(), favourites: String::new(), links: true }
    }
}

fn path() -> std::path::PathBuf {
    data_dir().join("settings.ini")
}

pub fn load() -> Settings {
    std::fs::read_to_string(path()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn parse(t: &str) -> Settings {
    let mut s = Settings::default();
    for l in t.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = v.trim();
        let b = || v != "0";
        match k.trim() {
            "create_buttons" => {
                if let Ok(n) = v.parse::<u32>() {
                    if (1..=3).contains(&n) {
                        s.create_buttons = n;
                    }
                }
            }
            "max_autosaves" => s.max_autosaves = v.parse::<u32>().unwrap_or(14).clamp(1, 365),
            "autosave" => s.autosave = b(),
            "auto_update" => s.auto_update = b(),
            "update_repo" => s.update_repo = v.to_string(),
            "snap" => s.snap = b(),
            // (Up to 0.4.1 there was only on and off. It comes before the newer line.)
            "reveal_hover" => s.open_on = if b() { 0 } else { 3 },
            "open_on" => s.open_on = v.parse::<u32>().unwrap_or(0).min(3),
            "dblclick_hide" => s.dblclick_hide = b(),
            "intro_shown" => s.intro_shown = b(),
            "roll_ms" => s.roll_ms = v.parse::<u32>().unwrap_or(400).clamp(40, 2000),
            "diagnostics" => s.diagnostics = b(),
            "hide_mode" => s.hide_mode = v.parse::<u32>().unwrap_or(0).min(2),
            "dblclick_roll" => s.dblclick_roll = b(),
            "tab_hover" => s.tab_hover = b(),
            "snap_cells" => s.snap_cells = b(),
            "welcomed" => s.welcomed = b(),
            "seen_version" => s.seen_version = v.to_string(),
            "native_icons" => s.native_icons = b(),
            "first_snapshot" => s.first_snapshot = b(),
            "tab_style" => s.tab_style = v.parse::<u32>().unwrap_or(3).min(3),
            "titlebar" => s.titlebar = v.parse::<u32>().unwrap_or(0).min(2),
            "menu_mode" => s.menu_mode = v.parse::<u32>().unwrap_or(0).min(2),
            "sort_rules" => s.sort_rules = v.to_string(),
            "favourites" => s.favourites = v.to_string(),
            "links" => s.links = b(),
            "resolution_scale" => s.resolution_scale = v.parse::<u32>().unwrap_or(0).min(1),
            _ => {}
        }
    }
    s
}

pub fn save(s: &Settings) {
    let _ = std::fs::write(path(), to_text(s));
}

pub fn to_text(s: &Settings) -> String {
    format!(
        "create_buttons={}\nautosave={}\nmax_autosaves={}\nauto_update={}\nupdate_repo={}\nsnap={}\nreveal_hover={}\nopen_on={}\ndblclick_hide={}\nintro_shown={}\nroll_ms={}\ndiagnostics={}\nhide_mode={}\ndblclick_roll={}\ntab_hover={}\nsnap_cells={}\nwelcomed={}\nseen_version={}\nnative_icons={}\ntab_style={}\ntitlebar={}\nfirst_snapshot={}\nmenu_mode={}\nresolution_scale={}\nsort_rules={}\nfavourites={}\nlinks={}\n",
        s.create_buttons, s.autosave as i32, s.max_autosaves, s.auto_update as i32, s.update_repo, s.snap as i32, (s.open_on != 3) as i32, s.open_on, s.dblclick_hide as i32, s.intro_shown as i32, s.roll_ms, s.diagnostics as i32, s.hide_mode, s.dblclick_roll as i32, s.tab_hover as i32, s.snap_cells as i32, s.welcomed as i32, s.seen_version, s.native_icons as i32, s.tab_style, s.titlebar, s.first_snapshot as i32, s.menu_mode, s.resolution_scale, s.sort_rules, s.favourites, s.links as i32
    )
}

/// Every setting back to its usual value. What only records what has already happened (the
/// welcome and tutorial shown, the version last seen, the first snapshot taken) is kept, and so are the
/// favourite themes: they belong to the themes.
pub fn reset() -> Settings {
    let old = load();
    let s = Settings { intro_shown: old.intro_shown, welcomed: old.welcomed, seen_version: old.seen_version, first_snapshot: old.first_snapshot, favourites: old.favourites, ..Settings::default() };
    save(&s);
    s
}

/// Load, change and save in one go.
pub fn update(f: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = load();
    f(&mut s);
    save(&s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favourites_are_kept_once_each_and_in_order() {
        let mut s = Settings::default();
        for (id, on) in [("dark", true), ("castle", true), ("dark", true), ("hedge", true), ("castle", false), ("a,b", true), ("", true)] {
            s.set_favourite(id, on);
        }
        assert_eq!(s.favourites, "dark,hedge");
        assert!(s.is_favourite("hedge") && !s.is_favourite("castle") && !s.is_favourite("dar"));
    }

    #[test]
    fn how_rolled_up_bounds_open_is_kept_from_older_versions() {
        assert_eq!((parse("reveal_hover=0\n").open_on, parse("reveal_hover=1\n").open_on, parse("").open_on), (3, 0, 0));
        for n in 0..4 {
            assert_eq!(parse(&to_text(&Settings { open_on: n, ..Default::default() })).open_on, n);
        }
    }

    #[test]
    fn defaults_are_sensible() {
        let s = Settings::default();
        assert_eq!((s.create_buttons, s.max_autosaves, s.autosave, s.snap), (1, 14, true, true));
    }
}

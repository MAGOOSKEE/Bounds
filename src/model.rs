//! Bound data and its on-disk form (`%APPDATA%\Bounds\bounds.ini`).
use std::path::PathBuf;

use crate::order::Order;

#[derive(Clone, Debug)]
pub struct BoundData {
    pub id: u32,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub rolled: bool,
    pub locked: bool,
    /// Id of the theme (a built-in one or one from the library).
    pub theme: String,
    pub items: Vec<String>, // desktop-absolute parsing names
    pub portal: String,     // folder path; empty for a normal bound
    pub tab: u32,           // tab group id; 0 = not tabbed
    pub explore: bool,      // portal: navigate into folders inside the bound
    pub dpi: i32,           // display scaling the size was saved at (0 = unknown)
    /// Opened by double-clicking while resting on the taskbar: it stays open when put back there.
    pub keep_open: bool,
    /// The desktop's icon cell (width, height at 96 dpi) the size was saved at: a bound is a number of
    /// icon cells, so when the icon size changes its size follows (0 = unknown).
    pub cell_w: i32,
    pub cell_h: i32,
    /// When this bound shows its title bar: 0 as the setting for all bounds says, else 1 more than that
    /// setting's numbers (1 always, 2 only under the pointer, 3 never). A tab group goes by its first bound.
    pub bar: u32,
    /// The widget it shows instead of icons: one of `WIDGETS`, for a note with the name of its file after it
    /// (empty for a normal bound).
    pub widget: String,
    /// In which order a folder link shows what is in its folder. (In a normal bound the icons stay where they are put.)
    pub order: Order,
}

/// The widgets: as written in the bounds file, and as shown to people.
pub const WIDGETS: [(&str, &str); 5] = [("clock", "Clock"), ("calendar", "Calendar"), ("notes", "Notes"), ("system", "System"), ("playing", "Now Playing")];

impl BoundData {
    /// Which widget it shows, or "" for a bound with icons.
    pub fn widget_kind(&self) -> &str {
        self.widget.split(' ').next().unwrap_or("")
    }

    /// Whether desktop icons can be put in it (not in a folder link or a widget).
    pub fn takes_icons(&self) -> bool {
        self.portal.is_empty() && self.widget.is_empty()
    }

    pub fn new(id: u32, title: &str, x: i32, y: i32) -> Self {
        BoundData { id, title: title.into(), x, y, w: 420, h: 300, rolled: false, locked: false, theme: "dark".into(), items: vec![], portal: String::new(), tab: 0, explore: false, dpi: 0, keep_open: false, bar: 0, cell_w: 0, cell_h: 0, widget: String::new(), order: Order::Name }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Bounds");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn path() -> PathBuf {
    data_dir().join("bounds.ini")
}

pub fn load() -> Vec<BoundData> {
    let t = std::fs::read_to_string(path());
    let Ok(t) = t else { return vec![] };
    parse(&t)
}

pub fn parse(t: &str) -> Vec<BoundData> {
    let mut out: Vec<BoundData> = vec![];
    for line in t.lines() {
        let line = line.trim_end();
        if let Some(id) = line.strip_prefix("[bound ").and_then(|r| r.strip_suffix(']')).and_then(|r| r.parse().ok()) {
            out.push(BoundData::new(id, "Bound", 60, 60));
            continue;
        }
        let (Some(f), Some((k, v))) = (out.last_mut(), line.split_once('=')) else { continue };
        let n = || v.parse::<i32>().unwrap_or(0);
        match k {
            "title" => f.title = v.to_string(),
            "x" => f.x = n(),
            "y" => f.y = n(),
            "w" => f.w = n(),
            "h" => f.h = n(),
            "rolled" => f.rolled = n() != 0,
            "locked" => f.locked = n() != 0,
            // Older saves used a number for the style; it maps to the built-in themes in order.
            "style" => {
                if let Some(id) = crate::theme::BUILTIN_IDS.get(n().max(0) as usize) {
                    f.theme = id.to_string();
                }
            }
            "theme" => f.theme = v.to_string(),
            "portal" => f.portal = v.to_string(),
            "tab" => f.tab = n().max(0) as u32,
            "explore" => f.explore = n() != 0,
            "dpi" => f.dpi = n().max(0),
            "keep_open" => f.keep_open = n() != 0,
            "cell" => {
                if let Some((a, b)) = v.split_once(',') {
                    f.cell_w = a.trim().parse().unwrap_or(0);
                    f.cell_h = b.trim().parse().unwrap_or(0);
                }
            }
            "bar" => f.bar = n().clamp(0, 3) as u32,
            "widget" => f.widget = v.to_string(),
            "order" => f.order = Order::from_file(v),
            "item" => f.items.push(v.to_string()),
            _ => {}
        }
    }
    regroup(&mut out);
    out
}

/// Make every tab group whole: its first bound has no group number, the others have the first one's.
/// Versions up to 0.3.1 could save the first bound with its own number, or a group whose first bound was
/// deleted; at the next start such a group fell apart, or did not show at all.
pub fn regroup(bounds: &mut [BoundData]) {
    for b in bounds.iter_mut().filter(|b| b.tab == b.id) {
        b.tab = 0;
    }
    for i in 0..bounds.len() {
        let lost = bounds[i].tab;
        if lost != 0 && !bounds.iter().any(|b| b.id == lost && b.tab == 0) {
            let first = bounds[i].id;
            bounds[i].tab = 0;
            for b in bounds[i + 1..].iter_mut().filter(|b| b.tab == lost) {
                b.tab = first;
            }
        }
    }
}

pub fn save(bounds: &[BoundData]) {
    let _ = std::fs::write(path(), to_text(bounds));
}

/// Write the bounds file from ready-made text (with the monitor set-up at its top).
pub fn save_text(text: &str) {
    let _ = std::fs::write(path(), text);
}

/// The text of the bounds file, if there is one.
pub fn load_text() -> Option<String> {
    std::fs::read_to_string(path()).ok()
}

pub fn to_text(bounds: &[BoundData]) -> String {
    let mut s = String::new();
    for f in bounds {
        s.push_str(&format!(
            "[bound {}]\ntitle={}\nx={}\ny={}\nw={}\nh={}\nrolled={}\nlocked={}\ntheme={}\nportal={}\ntab={}\nexplore={}\ndpi={}\nkeep_open={}\ncell={},{}\n",
            f.id, f.title.replace(['\r', '\n'], " "), f.x, f.y, f.w, f.h, f.rolled as i32, f.locked as i32, f.theme, f.portal, f.tab, f.explore as i32, f.dpi, f.keep_open as i32, f.cell_w, f.cell_h
        ));
        if f.bar != 0 {
            s.push_str(&format!("bar={}\n", f.bar));
        }
        if !f.widget.is_empty() {
            s.push_str(&format!("widget={}\n", f.widget.replace(['\r', '\n'], " ")));
        }
        if f.order != Order::Name {
            s.push_str(&format!("order={}\n", f.order.in_file()));
        }
        for it in &f.items {
            s.push_str(&format!("item={it}\n"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A widget is still one after saving and loading, and takes no icons.
    #[test]
    fn a_widget_is_kept() {
        let mut d = BoundData::new(4, "Shopping", 10, 20);
        assert!(d.takes_icons() && d.widget_kind().is_empty());
        assert!(!to_text(std::slice::from_ref(&d)).contains("widget="));
        d.widget = "notes 18c9a2".into();
        let back = parse(&to_text(&[d]));
        assert_eq!((back[0].widget.as_str(), back[0].widget_kind(), back[0].takes_icons()), ("notes 18c9a2", "notes", false));
    }

    /// A bound's own choice for its title bar is kept, and one without a choice is written as before.
    #[test]
    fn a_title_bar_choice_is_kept() {
        let mut d = BoundData::new(4, "Games", 10, 20);
        assert!(!to_text(std::slice::from_ref(&d)).contains("bar="));
        d.bar = 3;
        assert_eq!(parse(&to_text(&[d]))[0].bar, 3);
        assert_eq!(parse("[bound 1]\nbar=9\n[bound 2]\nbar=-1\n").iter().map(|b| b.bar).collect::<Vec<_>>(), [3, 0]);
    }

    /// The order of a folder link is kept, and the usual one is not written down.
    #[test]
    fn the_order_of_a_folder_link_is_kept() {
        let mut d = BoundData::new(4, "Downloads", 10, 20);
        assert!(!to_text(std::slice::from_ref(&d)).contains("order="));
        d.order = Order::Newest;
        assert_eq!(parse(&to_text(&[d]))[0].order, Order::Newest);
    }

    /// The first bound of a tab group is the one without a group number, whatever an older version wrote.
    #[test]
    fn a_tab_group_stays_together() {
        let tabs = |t: &str| parse(t).iter().map(|b| (b.id, b.tab)).collect::<Vec<_>>();
        assert_eq!(tabs("[bound 3]\ntab=3\n[bound 4]\ntab=3\n[bound 7]\ntab=0\n"), [(3, 0), (4, 3), (7, 0)]);
        assert_eq!(tabs("[bound 3]\ntab=0\n[bound 4]\ntab=3\n"), [(3, 0), (4, 3)]);
        // The first bound was deleted: the next one takes its place.
        assert_eq!(tabs("[bound 4]\ntab=3\n[bound 7]\ntab=0\n[bound 5]\ntab=3\n[bound 6]\ntab=3\n"), [(4, 0), (7, 0), (5, 4), (6, 4)]);
    }
}

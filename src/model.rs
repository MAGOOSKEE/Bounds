//! Bound data and its on-disk form (`%APPDATA%\Bounds\bounds.ini`).
use std::path::PathBuf;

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
}

impl BoundData {
    pub fn new(id: u32, title: &str, x: i32, y: i32) -> Self {
        BoundData { id, title: title.into(), x, y, w: 420, h: 300, rolled: false, locked: false, theme: "dark".into(), items: vec![], portal: String::new(), tab: 0, explore: false, dpi: 0, keep_open: false, cell_w: 0, cell_h: 0 }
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
            "item" => f.items.push(v.to_string()),
            _ => {}
        }
    }
    out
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
        for it in &f.items {
            s.push_str(&format!("item={it}\n"));
        }
    }
    s
}

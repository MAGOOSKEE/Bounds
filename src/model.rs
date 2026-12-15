//! Fence data and its on-disk form (`%APPDATA%\Bounds\fences.ini`).
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct FenceData {
    pub id: u32,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub rolled: bool,
    pub locked: bool,
    pub style: usize,
    pub items: Vec<String>, // desktop-absolute parsing names
    pub portal: String,     // folder path; empty for a normal fence
    pub tab: u32,           // tab group id; 0 = not tabbed
    pub explore: bool,      // portal: navigate into folders inside the fence
    pub dpi: i32,           // display scaling the size was saved at (0 = unknown)
}

impl FenceData {
    pub fn new(id: u32, title: &str, x: i32, y: i32) -> Self {
        FenceData { id, title: title.into(), x, y, w: 420, h: 300, rolled: false, locked: false, style: 0, items: vec![], portal: String::new(), tab: 0, explore: false, dpi: 0 }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Bounds");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn path() -> PathBuf {
    data_dir().join("fences.ini")
}

pub fn load() -> Vec<FenceData> {
    let Ok(t) = std::fs::read_to_string(path()) else { return vec![] };
    parse(&t)
}

pub fn parse(t: &str) -> Vec<FenceData> {
    let mut out: Vec<FenceData> = vec![];
    for line in t.lines() {
        let line = line.trim_end();
        if let Some(id) = line.strip_prefix("[fence ").and_then(|r| r.strip_suffix(']')).and_then(|r| r.parse().ok()) {
            out.push(FenceData::new(id, "Fence", 60, 60));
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
            "style" => f.style = n().max(0) as usize,
            "portal" => f.portal = v.to_string(),
            "tab" => f.tab = n().max(0) as u32,
            "explore" => f.explore = n() != 0,
            "dpi" => f.dpi = n().max(0),
            "item" => f.items.push(v.to_string()),
            _ => {}
        }
    }
    out
}

pub fn save(fences: &[FenceData]) {
    let _ = std::fs::write(path(), to_text(fences));
}

pub fn to_text(fences: &[FenceData]) -> String {
    let mut s = String::new();
    for f in fences {
        s.push_str(&format!(
            "[fence {}]\ntitle={}\nx={}\ny={}\nw={}\nh={}\nrolled={}\nlocked={}\nstyle={}\nportal={}\ntab={}\nexplore={}\ndpi={}\n",
            f.id, f.title.replace(['\r', '\n'], " "), f.x, f.y, f.w, f.h, f.rolled as i32, f.locked as i32, f.style, f.portal, f.tab, f.explore as i32, f.dpi
        ));
        for it in &f.items {
            s.push_str(&format!("item={it}\n"));
        }
    }
    s
}

/// Names of the built-in fence styles, in the order the app draws them.
pub const STYLE_NAMES: [&str; 11] = ["Dark", "Light", "Solid", "Glass", "Blue", "Midnight", "Forest", "Sunset", "Paper", "Outline", "Mono"];

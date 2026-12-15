//! `settings.ini`: the options you can change in the settings window.
use crate::model::data_dir;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Buttons that draw a fence on the desktop: 1 left, 2 right, 3 both.
    pub create_buttons: u32,
    pub autosave: bool,
    pub max_autosaves: u32,
    pub auto_update: bool,
    pub update_repo: String,
    pub snap: bool,
    pub reveal_hover: bool,
    /// Double-click an empty part of the desktop to hide or show everything.
    pub dblclick_hide: bool,
    /// The "Where did your Bounds go?" note has been shown.
    pub intro_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { create_buttons: 1, autosave: true, max_autosaves: 14, auto_update: true, update_repo: String::new(), snap: true, reveal_hover: true, dblclick_hide: true, intro_shown: false }
    }
}

fn path() -> std::path::PathBuf {
    data_dir().join("settings.ini")
}

pub fn load() -> Settings {
    let mut s = Settings::default();
    let Ok(t) = std::fs::read_to_string(path()) else { return s };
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
            "reveal_hover" => s.reveal_hover = b(),
            "dblclick_hide" => s.dblclick_hide = b(),
            "intro_shown" => s.intro_shown = b(),
            _ => {}
        }
    }
    s
}

pub fn save(s: &Settings) {
    let t = format!(
        "create_buttons={}\nautosave={}\nmax_autosaves={}\nauto_update={}\nupdate_repo={}\nsnap={}\nreveal_hover={}\ndblclick_hide={}\nintro_shown={}\n",
        s.create_buttons, s.autosave as i32, s.max_autosaves, s.auto_update as i32, s.update_repo, s.snap as i32, s.reveal_hover as i32, s.dblclick_hide as i32, s.intro_shown as i32
    );
    let _ = std::fs::write(path(), t);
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
    fn defaults_are_sensible() {
        let s = Settings::default();
        assert_eq!((s.create_buttons, s.max_autosaves, s.autosave, s.snap), (1, 14, true, true));
    }
}

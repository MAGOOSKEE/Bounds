//! The settings window's search box: where each setting is, and the words people look for it with.

pub struct Place {
    pub page: i32,
    pub title: &'static str,
    /// Where that is, as the window names it.
    pub place: &'static str,
    /// Other words for it.
    words: &'static str,
}

const fn at(page: i32, title: &'static str, place: &'static str, words: &'static str) -> Place {
    Place { page, title, place, words }
}

/// (The numbers are those of the pages in `ui/settings.slint`.)
const PLACES: &[Place] = &[
    at(12, "Draw a bound with", "Settings", "mouse button left right both create drag desktop"),
    at(12, "Light or dark", "Settings", "mode theme colour color appearance window menus night black white"),
    at(12, "Start with Windows", "Settings", "startup start-up boot login sign in autostart run"),
    at(12, "Desktop right-click menu", "Settings", "context menu configure entry shortcut"),
    at(12, "“Add to Bounds” buttons", "Settings", "website links browser store"),
    at(12, "Move to another PC", "Settings", "backup export import transfer computer setup file save"),
    at(12, "Put my icons back", "Settings", "restore recover uninstall undo desktop lost missing"),
    at(12, "Reset themes", "Settings", "delete library start over default"),
    at(12, "Reset settings", "Settings", "default usual start over factory"),
    at(1, "Your bounds", "Bounds", "list rename name lock theme remove delete title bar widget"),
    at(1, "Lock a bound", "Bounds", "fixed move prevent pin position"),
    at(1, "Open folders in place", "Bounds", "explore folder link"),
    at(2, "Line bounds up when moving", "Bounds, Layouts", "snap align edges spacing gap grid several together group"),
    at(2, "Keep bounds sized to whole icons", "Bounds, Layouts", "resize size cells columns rows"),
    at(2, "When the resolution changes", "Bounds, Layouts", "monitor screen scale display dpi second docking"),
    at(2, "Saved layouts", "Bounds, Layouts", "backup restore arrangement save automatic snapshot preview"),
    at(6, "Themes", "Look", "style skin colour color appearance decorative favourite favorite import export"),
    at(15, "Simple editor", "Look", "one colour color make theme opacity transparent transparency"),
    at(7, "Theme editor", "Look", "colour color make custom edit"),
    at(7, "Fonts", "Look, Theme editor", "typeface text size bold italic underline title labels names"),
    at(7, "Opacity", "Look, Theme editor", "transparent transparency see-through glass"),
    at(7, "Rounded corners", "Look, Theme editor", "radius roundness square"),
    at(7, "Background picture", "Look, Theme editor", "image photo wallpaper header"),
    at(7, "Border and decorative top", "Look, Theme editor", "frame picture edge png"),
    at(16, "Tab style", "Look, Tabs and title bars", "rounded segmented flat menu only"),
    at(16, "When title bars show", "Look, Tabs and title bars", "titlebar hide always mouseover hover never header"),
    at(18, "Store", "Store", "download widgets themes more add weather"),
    at(17, "Sorting", "Features", "type file automatic rules downloads documents pictures name words invoice"),
    at(17, "Sort the desktop now", "Features, Sorting", "tidy clean organize organise"),
    at(8, "Folder links", "Features", "portal folder show files explorer search inside find"),
    at(8, "Sort by", "Features, Folder links", "order newest first name type size largest date arrange"),
    at(9, "Hide the desktop", "Features, Hide", "double-click icons show quick ctrl alt h hotkey shortcut"),
    at(10, "Rollup", "Features", "roll fold collapse title bar taskbar speed animation"),
    at(10, "Open rolled-up bounds", "Features, Rollup", "hover peek mouse pointer click pause delay under"),
    at(11, "Tabs", "Features", "stack group combine merge switch"),
    at(11, "Switch tabs by pointing", "Features, Tabs", "hover mouse"),
    at(3, "Check for updates", "Updates", "version new download install automatic"),
    at(14, "What's new", "Updates", "changes release notes version changelog history"),
    at(4, "Version", "About", "about licence license number"),
    at(4, "Your data", "About", "folder files location path appdata"),
    at(4, "Record what happens", "About", "diagnostics log troubleshoot problem bug report"),
    at(5, "Credits", "About", "people licence license made with contributors"),
    at(13, "Tutorial", "Home", "help learn how to guide start"),
];

/// The settings that fit what was typed: every word has to begin a word of the setting. Those with it in their
/// name come first.
pub fn find(typed: &str, store_build: bool) -> Vec<&'static Place> {
    let split = |s: &str| -> Vec<String> { s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect() };
    let asked = split(typed);
    if asked.is_empty() {
        return vec![];
    }
    let fits = |w: &str, words: &[String]| words.iter().any(|x| x.starts_with(w));
    let mut hits: Vec<(usize, &Place)> = PLACES
        .iter()
        .filter(|p| !(store_build && p.page == 3))
        .filter_map(|p| {
            let title = split(p.title);
            let all: Vec<String> = [title.clone(), split(p.place), split(p.words)].concat();
            asked.iter().all(|w| fits(w, &all)).then(|| (asked.iter().filter(|w| !fits(w, &title)).count(), p))
        })
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(q: &str) -> Vec<&'static str> {
        find(q, false).into_iter().map(|p| p.title).collect()
    }

    #[test]
    fn finds_by_name_and_by_other_words() {
        assert_eq!(titles("rollup")[0], "Rollup");
        assert_eq!(titles("transp")[0], "Simple editor");
        assert!(titles("startup").contains(&"Start with Windows"));
        assert_eq!(titles("Light")[0], "Light or dark");
        // Both words have to fit.
        assert_eq!(titles("tab style"), vec!["Tab style"]);
        assert!(titles("zebra").is_empty());
        assert!(titles("  ").is_empty());
    }

    #[test]
    fn the_store_version_has_no_updates_page() {
        assert!(find("updates", true).iter().all(|p| p.page != 3));
        assert!(find("updates", false).iter().any(|p| p.page == 3));
    }

    #[test]
    fn every_page_is_one_that_exists() {
        assert!(PLACES.iter().all(|p| (0..=18).contains(&p.page)));
    }
}

//! Putting new desktop items into the bound chosen for their kind (`bounds_core::sort`).
use super::*;
use bounds_core::sort;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// How long a new item waits before it is moved, so a new folder's name box has time to open.
const SETTLE_MS: u64 = 1200;

#[derive(Default)]
struct Watch {
    /// Every desktop item already dealt with (lower case). Only what is not in it gets sorted, so an
    /// item dragged out of a bound stays out. Kept in `seen.txt`, to catch what arrives while Bounds is closed.
    seen: HashSet<String>,
    /// New items still waiting, and since when.
    waiting: HashMap<String, u64>,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

fn seen_file() -> PathBuf {
    model::data_dir().join("seen.txt")
}

fn remember(seen: &HashSet<String>) {
    let mut all: Vec<&str> = seen.iter().map(String::as_str).collect();
    all.sort_unstable();
    let _ = std::fs::write(seen_file(), all.join("\n"));
}

/// Move a loose item into the bound its rule names. False if no rule applies.
fn file_away(data: &mut [BoundData], rules: &str, dirs: &[PathBuf], path: &str) -> bool {
    // Only files and folders lying on the desktop itself (never This PC, the Recycle Bin and such).
    let p = Path::new(path);
    if !p.parent().is_some_and(|parent| dirs.iter().any(|d| d == parent)) {
        return false;
    }
    if data.iter().any(|d| d.items.iter().any(|x| x.eq_ignore_ascii_case(path))) {
        return false;
    }
    let Some(id) = sort::target(rules, path, p.is_dir()) else { return false };
    let Some(d) = data.iter_mut().find(|d| d.id == id && d.portal.is_empty()) else { return false };
    d.items.push(path.to_string());
    true
}

/// The same item under a new name: one gone and one come, in the same folder with the same ending.
fn renamed_from(gone: &[String], new: &str) -> Option<usize> {
    let key = |s: &str| {
        let p = Path::new(s);
        (p.parent().map(|x| x.to_string_lossy().to_lowercase()), p.extension().map(|x| x.to_string_lossy().to_lowercase()))
    };
    gone.iter().position(|g| key(g) == key(new))
}

/// Look over the desktop listing for new items. Returns whether any bound changed, and whether
/// some are still waiting (so the listing needs another look shortly).
pub(crate) fn sort_new(a: &mut App) -> (bool, bool) {
    if a.desk.is_empty() {
        return (false, false);
    }
    let now: HashMap<String, String> = a.desk.iter().map(|i| (i.parse.to_lowercase(), i.parse.clone())).collect();
    WATCH.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_none() {
            // The first time ever, what is already there is not new.
            let seen = match std::fs::read_to_string(seen_file()) {
                Ok(t) => t.lines().map(str::to_string).collect(),
                Err(_) => {
                    let all: HashSet<String> = now.keys().cloned().collect();
                    remember(&all);
                    all
                }
            };
            *w = Some(Watch { seen, waiting: HashMap::new() });
        }
        let Some(w) = w.as_mut() else { return (false, false) };
        let mut gone: Vec<String> = w.seen.iter().filter(|s| !now.contains_key(*s)).cloned().collect();
        let fresh: Vec<&String> = now.keys().filter(|k| !w.seen.contains(*k)).collect();
        w.waiting.retain(|k, _| now.contains_key(k));
        let mut altered = !gone.is_empty();
        for g in &gone {
            w.seen.remove(g);
        }
        let rules = if fresh.is_empty() { String::new() } else { settings::load().sort_rules };
        let dirs = desktop_dirs();
        let t = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let renaming = !rules.is_empty() && native::renaming();
        let (mut changed, mut later) = (false, false);
        for key in fresh {
            if !rules.is_empty() {
                if let Some(i) = renamed_from(&gone, key) {
                    gone.remove(i);
                } else {
                    let since = *w.waiting.entry(key.clone()).or_insert(t);
                    if renaming || t.saturating_sub(since) < SETTLE_MS {
                        later = true;
                        continue;
                    }
                    changed |= file_away(&mut a.data, &rules, &dirs, &now[key]);
                }
            }
            w.waiting.remove(key);
            w.seen.insert(key.clone());
            altered = true;
        }
        if altered {
            remember(&w.seen);
        }
        (changed, later)
    })
}

/// "Sort the desktop now": every item that is in no bound goes where its rule says.
pub(crate) fn sort_now() {
    let rules = settings::load().sort_rules;
    let dirs = desktop_dirs();
    let moved = app(|a| {
        let loose: Vec<String> = a.desk.iter().map(|i| i.parse.clone()).collect();
        loose.iter().filter(|p| file_away(&mut a.data, &rules, &dirs, p)).count()
    })
    .unwrap_or(0);
    log(&format!("sorting: moved {moved} desktop items"));
    if moved > 0 {
        reload_all();
        save_all();
    }
}

/// Which kinds go into this bound, in the order of `sort::KINDS`.
pub(crate) fn kinds_of(id: u32) -> Vec<bool> {
    let rules = sort::parse(&settings::load().sort_rules);
    sort::KINDS.iter().map(|k| rules.iter().any(|(key, b)| key == k.key && *b == id)).collect()
}

pub(crate) fn toggle_kind(id: u32, kind: usize) {
    let Some(k) = sort::KINDS.get(kind) else { return };
    let on = kinds_of(id)[kind];
    settings::update(|s| s.sort_rules = sort::set(&s.sort_rules, k.key, (!on).then_some(id)));
}

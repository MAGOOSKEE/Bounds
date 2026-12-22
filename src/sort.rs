//! Type sorting: which bound each kind of new desktop item goes into. The rules are one line of
//! `settings.ini`, `key:bound id` pairs, where a key is a kind below or a file ending (`.psd`).

pub struct Kind {
    pub key: &'static str,
    pub label: &'static str,
    pub examples: &'static str,
    exts: &'static [&'static str],
}

pub const KINDS: [Kind; 7] = [
    Kind { key: "folders", label: "Folders", examples: "Any folder", exts: &[] },
    Kind { key: "programs", label: "Programs and shortcuts", examples: ".lnk .exe .msi .bat .cmd", exts: &[".lnk", ".exe", ".msi", ".appref-ms", ".bat", ".cmd"] },
    Kind { key: "documents", label: "Documents", examples: ".docx .pdf .txt .xlsx .pptx", exts: &[".doc", ".docx", ".pdf", ".txt", ".rtf", ".md", ".odt", ".xls", ".xlsx", ".csv", ".ods", ".ppt", ".pptx", ".odp", ".epub"] },
    Kind { key: "pictures", label: "Pictures", examples: ".png .jpg .gif .webp .heic", exts: &[".png", ".jpg", ".jpeg", ".gif", ".bmp", ".webp", ".tif", ".tiff", ".heic", ".svg", ".ico", ".psd"] },
    Kind { key: "media", label: "Music and video", examples: ".mp3 .flac .wav .mp4 .mkv", exts: &[".mp3", ".wav", ".flac", ".m4a", ".aac", ".ogg", ".wma", ".opus", ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".webm", ".m4v"] },
    Kind { key: "links", label: "Web links", examples: ".url .website", exts: &[".url", ".website"] },
    Kind { key: "archives", label: "Compressed files", examples: ".zip .7z .rar .gz .iso", exts: &[".zip", ".7z", ".rar", ".tar", ".gz", ".xz", ".iso"] },
];

pub fn parse(rules: &str) -> Vec<(String, u32)> {
    rules.split(',').filter_map(|r| r.rsplit_once(':')).filter_map(|(k, id)| Some((k.trim().to_string(), id.trim().parse().ok()?))).filter(|(k, _)| !k.is_empty()).collect()
}

fn format(rules: &[(String, u32)]) -> String {
    rules.iter().map(|(k, id)| format!("{k}:{id}")).collect::<Vec<_>>().join(",")
}

/// The rules with `key` sent to `bound`, or with its rule taken away.
pub fn set(rules: &str, key: &str, bound: Option<u32>) -> String {
    let mut r = parse(rules);
    match bound {
        Some(id) => match r.iter_mut().find(|(k, _)| k == key) {
            Some(rule) => rule.1 = id,
            None => r.push((key.to_string(), id)),
        },
        None => r.retain(|(k, _)| k != key),
    }
    format(&r)
}

/// Only the rules whose bound still exists (a new bound may be given an old one's id).
pub fn keep(rules: &str, bounds: &[u32]) -> String {
    let mut r = parse(rules);
    r.retain(|(_, id)| bounds.contains(id));
    format(&r)
}

/// What the user typed (`psd`, `*.PSD`, `.psd`) as a rule's key.
pub fn file_ending(typed: &str) -> Option<String> {
    let e = typed.trim().trim_start_matches('*').trim_start_matches('.').to_lowercase();
    let ok = !e.is_empty() && e.len() <= 30 && !e.ends_with('.') && !e.contains([' ', ',', ':', '=', '*', '?', '\\', '/', '"', '<', '>', '|']);
    ok.then(|| format!(".{e}"))
}

/// The bound a desktop item belongs in. A rule for its own file ending wins over the one for its kind.
pub fn target(rules: &str, path: &str, is_dir: bool) -> Option<u32> {
    let rules = parse(rules);
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase();
    let rule = |key: &str| rules.iter().find(|(k, _)| k == key).map(|r| r.1);
    if is_dir {
        return rule("folders");
    }
    if let Some((_, id)) = rules.iter().filter(|(k, _)| k.starts_with('.') && name.ends_with(k.as_str())).max_by_key(|(k, _)| k.len()) {
        return Some(*id);
    }
    KINDS.iter().find(|k| k.exts.iter().any(|e| name.ends_with(e))).and_then(|k| rule(k.key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_go_by_kind_and_a_file_ending_wins() {
        let r = "folders:1,pictures:2,.psd:3,.tar.gz:4,archives:5";
        assert_eq!(target(r, r"C:\d\Holiday", true), Some(1));
        assert_eq!(target(r, r"C:\d\a.JPG", false), Some(2));
        assert_eq!(target(r, r"C:\d\a.psd", false), Some(3));
        assert_eq!(target(r, r"C:\d\a.tar.gz", false), Some(4));
        assert_eq!(target(r, r"C:\d\a.gz", false), Some(5));
        assert_eq!(target(r, r"C:\d\a.docx", false), None);
        // A folder is never taken for a file by its name.
        assert_eq!(target("pictures:2", r"C:\d\shots.png", true), None);
    }

    #[test]
    fn rules_are_changed_and_pruned() {
        let r = set(&set("", "folders", Some(1)), "pictures", Some(2));
        assert_eq!(r, "folders:1,pictures:2");
        assert_eq!(set(&r, "folders", Some(7)), "folders:7,pictures:2");
        assert_eq!(set(&r, "folders", None), "pictures:2");
        assert_eq!(keep(&r, &[2]), "pictures:2");
        assert_eq!(file_ending(" *.PSD "), Some(".psd".into()));
        assert_eq!(file_ending("a b"), None);
        assert_eq!(file_ending("."), None);
    }
}

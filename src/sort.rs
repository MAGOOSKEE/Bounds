//! Type sorting: which bound each kind of new desktop item goes into. The rules are one line of
//! `settings.ini`, `key:bound id` pairs, where a key is a kind below, a file ending (`.psd`), or words of the
//! item's name after a quotation mark (`"invoice 2026`).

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

/// What the user typed as a rule's key for words of the name: in small letters, one space between them.
/// (Commas and colons divide the rules, so they are written another way.)
pub fn words(typed: &str) -> Option<String> {
    let w = typed.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = !w.is_empty() && w.chars().count() <= 60 && !w.contains(['*', '?', '\\', '/', '"', '<', '>', '|']) && !w.chars().any(char::is_control);
    ok.then(|| format!("\"{}", w.replace('%', "%25").replace(',', "%2c").replace(':', "%3a")))
}

/// The words of a rule's key, or nothing if it is a rule of another sort.
pub fn words_of(key: &str) -> Option<String> {
    key.strip_prefix('"').map(|w| w.replace("%3a", ":").replace("%2c", ",").replace("%25", "%"))
}

/// Is every one of the words in this name (in small letters)? A file's ending only counts for a word with a dot in it.
fn has_words(words: &str, name: &str, is_dir: bool) -> bool {
    let stem = if is_dir { name } else { name.rsplit_once('.').map_or(name, |(s, _)| s) };
    let mut words = words.split(' ').filter(|w| !w.is_empty()).peekable();
    words.peek().is_some() && words.all(|w| if w.contains('.') { name.contains(w) } else { stem.contains(w) })
}

/// The bound a desktop item belongs in. A rule for words in its name wins, then one for its own file ending, then the
/// one for its kind. Of two that fit, the longer one is the more exact one.
pub fn target(rules: &str, path: &str, is_dir: bool) -> Option<u32> {
    let rules = parse(rules);
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase();
    let rule = |key: &str| rules.iter().find(|(k, _)| k == key).map(|r| r.1);
    let named = rules.iter().filter_map(|(k, id)| Some((words_of(k)?, *id))).filter(|(w, _)| has_words(w, &name, is_dir));
    if let Some((_, id)) = named.max_by_key(|(w, _)| w.chars().count()) {
        return Some(id);
    }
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
    fn words_in_the_name_win() {
        let r = set(&set(&set("documents:1,.pdf:2,folders:3", &words(" Invoice ").unwrap(), Some(4)), &words("invoice  2026").unwrap(), Some(5)), &words("a, b: 100%").unwrap(), Some(6));
        let at = |name: &str, dir: bool| target(&r, &format!("C:\\d\\{name}"), dir);
        assert_eq!(at("March INVOICES.pdf", false), Some(4));
        // Every word, in any order; and the rule with more to it.
        assert_eq!(at("2026-03 invoice.docx", false), Some(5));
        assert_eq!(at("Invoices", true), Some(4));
        assert_eq!(at("report.pdf", false), Some(2));
        assert_eq!(at("report.docx", false), Some(1));
        assert_eq!(at("b: 100% a,", true), Some(6));
        assert_eq!(parse(&r).iter().filter_map(|(k, _)| words_of(k)).collect::<Vec<_>>(), ["invoice", "invoice 2026", "a, b: 100%"]);
        // The folder it is in does not count, and its ending only with a dot.
        assert_eq!(target(&r, "C:\\invoice\\x.zip", false), None);
        let pdf = format!("{}:1,{}:2", words("doc").unwrap(), words(".doc").unwrap());
        assert_eq!((target(&pdf, "a.docx", false), target(&pdf, "my doc.txt", false)), (Some(2), Some(1)));
        assert_eq!((words("  "), words("a*b"), words("a/b")), (None, None, None));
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

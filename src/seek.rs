//! Finding files by words in their names, in a folder and the ones inside it.
use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The most that is shown from the folders inside. (Another word narrows it down.)
pub const MOST: usize = 100;
/// How much is looked through before it gives up.
const LOOKED_AT: usize = 300_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// When it was last changed (a number that grows with time), and its size.
    pub changed: u64,
    pub size: u64,
}

pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split_whitespace().map(String::from).collect()
}

/// Are all these words in the name? They can be parts of words, in any order.
pub fn fits(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    words.iter().all(|w| name.contains(w.as_str()))
}

/// Look through the folders inside this one, the nearest first. What lies in the folder itself is not in the answer.
/// `go_on` is asked often, with what there is so far. Hidden files are left out, as they are in a bound, and links to
/// other folders are not followed: they could lead round in a circle.
pub fn look(folder: &Path, words: &[String], mut go_on: impl FnMut(&[Found]) -> bool) -> Vec<Found> {
    const HIDDEN: u32 = 0x2 | 0x4;
    let (mut found, mut seen) = (vec![], 0);
    let mut to_do = VecDeque::from([(folder.to_path_buf(), false)]);
    while let Some((dir, inside)) = to_do.pop_front() {
        if !go_on(&found) {
            break;
        }
        // (One that may not be opened is passed over.)
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > LOOKED_AT || (seen % 500 == 0 && !go_on(&found)) {
                return found;
            }
            let Ok(about) = entry.metadata() else { continue };
            if about.file_attributes() & HIDDEN != 0 {
                continue;
            }
            let path = entry.path();
            if inside && fits(&entry.file_name().to_string_lossy(), words) {
                found.push(Found { path: path.clone(), changed: about.last_write_time(), size: about.file_size() });
                if found.len() >= MOST {
                    return found;
                }
            }
            if about.is_dir() && !about.is_symlink() {
                to_do.push_back((path, true));
            }
        }
    }
    found
}

/// The folders one goes through from `from` to `to`, with `to` itself last.
pub fn steps(from: &Path, to: &Path) -> Vec<PathBuf> {
    let Ok(rest) = to.strip_prefix(from) else { return vec![to.to_path_buf()] };
    let mut at = from.to_path_buf();
    rest.components()
        .map(|c| {
            at.push(c);
            at.clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_fit_in_any_order() {
        assert_eq!(words("  Garden  PLAN "), ["garden", "plan"]);
        assert!(fits("Plan of the garden.pdf", &words("garden plan")));
        assert!(fits("Gardenplan.pdf", &words("den pl")) && !fits("Plan.pdf", &words("garden plan")));
        assert!(fits("anything", &words("  ")));
        assert!(fits("ÄRZTE.txt", &words("ärzte")));
    }

    #[test]
    fn folders_inside_are_looked_through() {
        let top = std::env::temp_dir().join(format!("bounds-seek-{}", std::process::id()));
        for dir in ["a/deep/deeper", "b invoice"] {
            std::fs::create_dir_all(top.join(dir)).unwrap();
        }
        for file in ["invoice here.txt", "a/invoice 1.txt", "a/deep/deeper/INVOICE 2.pdf", "a/other.txt", "b invoice/notes.txt"] {
            std::fs::write(top.join(file), "x").unwrap();
        }
        let names = |found: Vec<Found>| found.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        // What lies in the folder itself is known already.
        assert_eq!(names(look(&top, &words("invoice"), |_| true)), ["invoice 1.txt", "INVOICE 2.pdf"]);
        assert_eq!(look(&top, &words("invoice"), |_| false), []);
        assert!(look(&top.join("not there"), &words("x"), |_| true).is_empty());
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn the_way_to_a_folder() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(steps(&p(r"C:\a"), &p(r"C:\a\b\c")), [p(r"C:\a\b"), p(r"C:\a\b\c")]);
        assert_eq!(steps(&p(r"C:\a"), &p(r"D:\x")), [p(r"D:\x")]);
    }
}

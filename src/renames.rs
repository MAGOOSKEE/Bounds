//! A file keeps its place in its bound when it gets another name.
//!
//! Bounds knows a file by its name. The number Windows gives each file stays the same when it is renamed, whoever does
//! it: from one listing of the desktop to the next that tells where a file has gone. Some programs save by writing a
//! new file and giving it the name of the old one. There the name counts: the new file takes the old one's place.
use std::collections::{HashMap, HashSet};

/// The file's number. (Not together with when it was made: a file that takes a name which was free for a few seconds only
/// gets that date from the file that had the name before.)
pub type Id = u64;

/// How long a bound keeps the place of a file that is gone. Some programs delete the old one and then put the new one there.
pub const GONE_MS: u64 = 3_000;
/// For so long the old name can come back after a rename: then a program has moved the old file aside to write a new one.
const ASIDE_MS: u64 = 6_000;

/// Something on the desktop: its full path, the name under its icon, and its number if it has one.
pub struct Here<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub id: Option<Id>,
}

#[derive(Clone)]
struct Known {
    id: Option<Id>,
    name: String,
}

/// What is known from the last listing. (Paths in lower case, as Windows makes no difference.)
#[derive(Default)]
pub struct Files {
    known: HashMap<String, Known>,
    /// Files of bounds that are gone, since when.
    gone: HashMap<String, u64>,
    /// Files that were followed: from where, to where and when.
    followed: Vec<(String, String, u64)>,
}

#[derive(Default, Debug, PartialEq)]
pub struct News {
    /// The bounds have other paths in them, not only fewer.
    pub changed: bool,
    /// Icons that have another name now: the old one and the new one.
    pub names: Vec<(String, String)>,
    /// A file is gone, and its place is kept a little longer: look again after that.
    pub again: bool,
}

impl Files {
    /// Go through the files of the bounds with a new listing of the desktop: follow those with another name, and forget
    /// those that are gone.
    pub fn follow(&mut self, now: &[Here], bounds: &mut [&mut Vec<String>], t: u64) -> News {
        let here: HashMap<String, &Here> = now.iter().map(|h| (h.path.to_lowercase(), h)).collect();
        let by_id: HashMap<Id, &String> = here.iter().filter_map(|(p, h)| Some((h.id?, p))).collect();
        let was_at: HashMap<Id, &String> = self.known.iter().filter_map(|(p, k)| Some((k.id?, p))).collect();
        let held: HashSet<String> = bounds.iter().flat_map(|b| b.iter().map(|p| p.to_lowercase())).collect();
        self.followed.retain(|f| t.saturating_sub(f.2) < ASIDE_MS);

        // Where the file with this path is now: there still, elsewhere, or (None) nowhere.
        let place = |p: &String| -> Option<String> {
            let id = self.known.get(p).and_then(|k| k.id);
            let moved_to = || id.and_then(|i| by_id.get(&i)).filter(|q| **q != p && self.known.get(**q).is_none_or(|k| k.id != id)).map(|q| q.to_string());
            let Some(h) = here.get(p) else { return moved_to() };
            // Another file has its name now. If that one is from a bound too, they changed names among themselves.
            let other = id.is_some() && h.id.is_some() && h.id != id;
            if other && h.id.and_then(|i| was_at.get(&i)).is_some_and(|from| *from != p && held.contains(*from)) {
                return moved_to();
            }
            Some(p.clone())
        };
        let to: HashMap<&String, Option<String>> = held.iter().map(|p| (p, place(p))).collect();
        // Those that stay have the first right to their name.
        let mut taken: HashSet<String> = to.iter().filter(|(p, q)| q.as_ref() == Some(**p)).map(|(p, _)| p.to_string()).collect();
        let mut settled: Vec<(&String, Option<String>)> = held.iter().map(|p| (p, to[p].clone())).collect();
        settled.sort_unstable();
        for (p, q) in settled.iter_mut().filter(|(p, q)| q.as_ref() != Some(*p)) {
            if let Some(new) = q.take_if(|q| taken.insert(q.clone())) {
                for f in self.followed.iter_mut().filter(|f| f.1 == **p) {
                    f.1 = new.clone();
                }
                self.followed.push((p.to_string(), new.clone(), t));
                *q = Some(new);
            } else {
                *q = None;
            }
        }
        let mut names: Vec<(String, String)> = Vec::new();
        let mut gone = HashMap::new();
        for (p, q) in settled.iter_mut() {
            // The old name is back soon after: the file was only put aside.
            if let Some(i) = self.followed.iter().position(|f| Some(&f.1) == q.as_ref() && f.0 != f.1 && here.contains_key(&f.0) && !taken.contains(&f.0)) {
                let (from, aside, _) = self.followed.remove(i);
                let name = self.known.get(*p).map_or(here[&aside].name, |k| &k.name);
                names.push((name.to_string(), here[&from].name.to_string()));
                taken.remove(&aside);
                taken.insert(from.clone());
                *q = Some(from);
                continue;
            }
            if q.is_none() && !here.contains_key(*p) {
                let since = self.gone.get(*p).copied().unwrap_or(t);
                if t.saturating_sub(since) < GONE_MS {
                    gone.insert(p.to_string(), since);
                    *q = Some(p.to_string());
                }
            }
            // What its icon was called: by its path, or by its number where the bound had the new path already.
            if let Some(h) = q.as_ref().and_then(|q| here.get(q)) {
                let before = self.known.get(*p).or_else(|| h.id.and_then(|i| was_at.get(&i)).filter(|w| !here.contains_key(**w)).and_then(|w| self.known.get(*w)));
                names.extend(before.map(|k| (k.name.clone(), h.name.to_string())));
            }
        }
        names.retain(|(old, new)| old != new);
        let settled: HashMap<String, Option<String>> = settled.into_iter().map(|(p, q)| (p.clone(), q)).collect();

        let mut changed = false;
        for b in bounds.iter_mut() {
            b.retain_mut(|path| {
                let Some(Some(q)) = settled.get(&path.to_lowercase()) else { return false };
                // (As it is written now: it can differ in capital letters only.)
                if let Some(h) = here.get(q).filter(|h| h.path != path) {
                    *path = h.path.to_string();
                    changed = true;
                }
                true
            });
        }

        let mut known: HashMap<String, Known> = here
            .iter()
            .map(|(p, h)| (p.clone(), Known { id: h.id.or_else(|| self.known.get(p).and_then(|k| k.id)), name: h.name.to_string() }))
            .collect();
        for p in gone.keys() {
            if let Some(k) = self.known.get(p) {
                known.entry(p.clone()).or_insert_with(|| k.clone());
            }
        }
        let again = !gone.is_empty();
        (self.known, self.gone) = (known, gone);
        News { changed, names, again }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A desktop: names with the number of their file, and one bound.
    struct Desk {
        files: Files,
        bound: Vec<String>,
        t: u64,
    }

    impl Desk {
        fn new(held: &[&str], now: &[(&str, u64)]) -> Desk {
            let mut d = Desk { files: Files::default(), bound: held.iter().map(|s| format!("C:\\D\\{s}")).collect(), t: 1_000 };
            assert!(!d.look(0, now).changed);
            d
        }
        fn look(&mut self, after: u64, now: &[(&str, u64)]) -> News {
            self.t += after;
            let paths: Vec<String> = now.iter().map(|(n, _)| format!("C:\\D\\{n}")).collect();
            let list: Vec<Here> = now.iter().zip(&paths).map(|((n, id), p)| Here { path: p, name: n.split('.').next().unwrap(), id: (*id > 0).then_some(*id) }).collect();
            self.files.follow(&list, &mut [&mut self.bound], self.t)
        }
        fn held(&self) -> Vec<&str> {
            self.bound.iter().map(|p| p.trim_start_matches("C:\\D\\")).collect()
        }
    }

    #[test]
    fn a_renamed_file_keeps_its_place() {
        let mut d = Desk::new(&["a.txt", "b.txt", "c.txt"], &[("a.txt", 1), ("b.txt", 2), ("c.txt", 3), ("loose.txt", 4)]);
        let n = d.look(300, &[("a.txt", 1), ("New.md", 2), ("c.txt", 3), ("loose.txt", 4)]);
        assert_eq!(d.held(), ["a.txt", "New.md", "c.txt"]);
        assert_eq!(n, News { changed: true, names: vec![("b".into(), "New".into())], again: false });
        // The same list once more says nothing new, and it can be renamed again.
        assert_eq!(d.look(0, &[("a.txt", 1), ("New.md", 2), ("c.txt", 3), ("loose.txt", 4)]), News::default());
        d.look(300, &[("a.txt", 1), ("Newer.md", 2), ("c.txt", 3), ("other.txt", 4)]);
        assert_eq!(d.held(), ["a.txt", "Newer.md", "c.txt"]);
        // Undone, also when only the capital letters differ.
        d.look(9_000, &[("a.txt", 1), ("b.txt", 2), ("C.txt", 3)]);
        assert_eq!(d.held(), ["a.txt", "b.txt", "C.txt"]);
    }

    #[test]
    fn many_at_once_even_when_they_take_each_others_names() {
        let mut d = Desk::new(&["1.txt", "2.txt", "3.txt"], &[("1.txt", 1), ("2.txt", 2), ("3.txt", 3), ("4.txt", 4)]);
        d.look(300, &[("x (1).txt", 1), ("x (2).txt", 2), ("x (3).txt", 3), ("4.txt", 4)]);
        assert_eq!(d.held(), ["x (1).txt", "x (2).txt", "x (3).txt"]);
        // Each one number up, and two that swap.
        let mut d = Desk::new(&["1.txt", "2.txt", "3.txt"], &[("1.txt", 1), ("2.txt", 2), ("3.txt", 3)]);
        let mut n = d.look(300, &[("2.txt", 1), ("3.txt", 2), ("4.txt", 3)]);
        assert_eq!(d.held(), ["2.txt", "3.txt", "4.txt"]);
        n.names.sort();
        assert_eq!(n.names, [("1".into(), "2".into()), ("2".into(), "3".into()), ("3".into(), "4".into())]);
        d.look(300, &[("3.txt", 1), ("2.txt", 2), ("4.txt", 3)]);
        assert_eq!(d.held(), ["3.txt", "2.txt", "4.txt"]);
    }

    #[test]
    fn a_program_that_saves_by_renaming_does_not_lose_the_place() {
        let all = [("a.txt", 1), ("doc.txt", 2)];
        // A new file takes the name, all between two looks. The old one stays as a copy, or goes.
        let mut d = Desk::new(&["a.txt", "doc.txt"], &all);
        d.look(300, &[("a.txt", 1), ("doc.txt", 9), ("doc.bak", 2)]);
        assert_eq!(d.held(), ["a.txt", "doc.txt"]);
        d.look(300, &[("a.txt", 1), ("doc.txt", 10)]);
        assert_eq!(d.held(), ["a.txt", "doc.txt"]);
        // Seen half way: the new file still has its first name, the old one is aside already.
        let mut d = Desk::new(&["a.txt", "doc.txt"], &all);
        d.look(300, &[("a.txt", 1), ("doc.txt", 2), ("~w.tmp", 9)]);
        d.look(300, &[("a.txt", 1), ("doc.bak", 2), ("~w.tmp", 9)]);
        assert_eq!(d.held(), ["a.txt", "doc.bak"]);
        let n = d.look(300, &[("a.txt", 1), ("doc.txt", 9), ("doc.bak", 2)]);
        assert_eq!(d.held(), ["a.txt", "doc.txt"]);
        assert_eq!(n.names, []); // both are called "doc" on the desktop
        assert_eq!(d.look(300, &[("a.txt", 1), ("doc.txt", 9), ("doc.bak", 2)]), News::default());
        // The next time the copy is replaced as well.
        d.look(300, &[("a.txt", 1), ("doc.bak", 9), ("~w.tmp", 12)]);
        d.look(300, &[("a.txt", 1), ("doc.txt", 12), ("doc.bak", 9)]);
        assert_eq!(d.held(), ["a.txt", "doc.txt"]);
        // Deleted first, and then the new one is put there.
        let mut d = Desk::new(&["a.txt", "doc.txt"], &all);
        assert!(d.look(300, &[("a.txt", 1), ("~w.tmp", 9)]).again);
        d.look(800, &[("a.txt", 1), ("doc.txt", 9)]);
        assert_eq!(d.held(), ["a.txt", "doc.txt"]);
    }

    #[test]
    fn a_deleted_file_is_forgotten() {
        let mut d = Desk::new(&["a.txt", "b.txt"], &[("a.txt", 1), ("b.txt", 2)]);
        assert_eq!(d.look(300, &[("a.txt", 1), ("new.txt", 5)]), News { changed: false, names: vec![], again: true });
        assert_eq!(d.look(GONE_MS, &[("a.txt", 1), ("new.txt", 5)]), News::default());
        assert_eq!(d.held(), ["a.txt"]);
        // Put back later, it is a loose file like any other.
        d.look(9_000, &[("a.txt", 1), ("b.txt", 2)]);
        assert_eq!(d.held(), ["a.txt"]);
    }

    #[test]
    fn a_loose_file_does_not_get_into_a_bound() {
        // A second name for one and the same file.
        let mut d = Desk::new(&["a.txt"], &[("a.txt", 1), ("twin.txt", 1)]);
        d.look(300, &[("twin.txt", 1)]);
        d.look(GONE_MS, &[("twin.txt", 1)]);
        assert!(d.held().is_empty());
        // Without numbers (what is not a file, or a disk that has none) names are all there is.
        let mut d = Desk::new(&["a.txt", "bin"], &[("a.txt", 0), ("bin", 0)]);
        d.look(300, &[("b.txt", 0), ("bin", 0)]);
        d.look(GONE_MS, &[("b.txt", 0), ("bin", 0)]);
        assert_eq!(d.held(), ["bin"]);
    }

    #[test]
    fn renamed_in_the_bound_itself() {
        // Bounds has written the new path already, and the icon's name follows.
        let mut d = Desk::new(&["a.txt", "b.txt"], &[("a.txt", 1), ("b.txt", 2)]);
        d.bound[0] = "C:\\D\\c.txt".into();
        let n = d.look(300, &[("c.txt", 1), ("b.txt", 2)]);
        assert_eq!((d.held(), n.changed), (vec!["c.txt", "b.txt"], false));
        assert_eq!(n.names, [("a".into(), "c".into())]);
    }
}

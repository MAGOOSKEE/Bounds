//! The order in which files are shown: by name as in Explorer ("Part 2" before "Part 10"), the newest first, by type,
//! or the largest first.
use std::cmp::Reverse;

use windows::core::PCWSTR;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{LCMapStringEx, LCMAP_SORTKEY, NORM_IGNORECASE, SORT_DIGITSASNUMBERS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Name,
    Newest,
    Type,
    Largest,
}

/// Every order: as written in the bounds file, and as the menu says it.
pub const ORDERS: [(Order, &str, &str); 4] =
    [(Order::Name, "name", "Name"), (Order::Newest, "newest", "Newest first"), (Order::Type, "type", "Type"), (Order::Largest, "largest", "Largest first")];

impl Order {
    pub fn from_file(text: &str) -> Order {
        ORDERS.iter().find(|o| o.1 == text).map_or(Order::Name, |o| o.0)
    }

    pub fn in_file(self) -> &'static str {
        ORDERS.iter().find(|o| o.0 == self).map_or("name", |o| o.1)
    }
}

/// What the order goes by.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub folder: bool,
    pub name: String,
    /// The end of the file's name after its last dot ("" for a folder).
    pub ending: String,
    /// When it was last changed: any number that grows with time.
    pub changed: u64,
    pub size: u64,
}

/// Put these in order. Folders come first by name and by type, and last by size (theirs is not known).
pub fn arrange<T>(list: &mut [T], order: Order, about: impl Fn(&T) -> Entry) {
    list.sort_by_cached_key(|t| {
        let e = about(t);
        let (group, number, text) = match order {
            Order::Name => (!e.folder, 0, String::new()),
            Order::Newest => (false, e.changed, String::new()),
            Order::Type => (!e.folder, 0, if e.folder { String::new() } else { e.ending.to_lowercase() }),
            Order::Largest => (e.folder, if e.folder { 0 } else { e.size }, String::new()),
        };
        (group, Reverse(number), text, name_key(&e.name), e.name)
    });
}

/// Names compare as these bytes do: Windows' own order for the person's language, with numbers by their value.
pub fn name_key(name: &str) -> Vec<u8> {
    let text: Vec<u16> = name.encode_utf16().collect();
    if text.is_empty() {
        return vec![];
    }
    let how = LCMAP_SORTKEY | NORM_IGNORECASE.0 | SORT_DIGITSASNUMBERS.0;
    unsafe {
        // (A sort key is bytes, and its length is counted in bytes, also where Windows is told the room there is.)
        let n = LCMapStringEx(PCWSTR::null(), how, &text, None, None, None, LPARAM(0));
        let mut key = vec![0u16; n.max(0) as usize];
        let n = LCMapStringEx(PCWSTR::null(), how, &text, Some(&mut key), None, None, LPARAM(0));
        if n <= 0 {
            return name.to_lowercase().into_bytes();
        }
        key.iter().flat_map(|k| k.to_le_bytes()).take(n as usize).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, changed: u64, size: u64) -> Entry {
        Entry { folder: false, name: name.into(), ending: name.rsplit_once('.').map_or("", |n| n.1).into(), changed, size }
    }

    fn names(order: Order, list: &[Entry]) -> Vec<String> {
        let mut v = list.to_vec();
        arrange(&mut v, order, |e| e.clone());
        v.into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn files_are_in_the_order_asked_for() {
        let folder = Entry { folder: true, name: "Zoo".into(), changed: 5, ..Default::default() };
        let list = [file("part 10.txt", 9, 1), file("Part 2.txt", 1, 300), folder, file("apple.PNG", 4, 20), file("Écru.jpg", 7, 20)];
        assert_eq!(names(Order::Name, &list), ["Zoo", "apple.PNG", "Écru.jpg", "Part 2.txt", "part 10.txt"]);
        assert_eq!(names(Order::Newest, &list), ["part 10.txt", "Écru.jpg", "Zoo", "apple.PNG", "Part 2.txt"]);
        assert_eq!(names(Order::Type, &list), ["Zoo", "Écru.jpg", "apple.PNG", "Part 2.txt", "part 10.txt"]);
        assert_eq!(names(Order::Largest, &list), ["Part 2.txt", "apple.PNG", "Écru.jpg", "part 10.txt", "Zoo"]);
    }

    #[test]
    fn an_order_is_written_and_read_back() {
        for (o, text, _) in ORDERS {
            assert_eq!((o.in_file(), Order::from_file(text)), (text, o));
        }
        assert_eq!(Order::from_file("no such order"), Order::Name);
    }
}

//! Files that come with a custom widget: its pictures, and texts such as a list of sayings. While one is being made they
//! are in a folder beside the script, `Cat.lua` and `Cat\photo.png`. To hand it on, it is one file, `Cat.bwidget`: an
//! ordinary zip with the same things in it, which Bounds uses as it is.
//!
//! A package comes from someone else, so it is only ever read: its script, pictures and texts are taken out in memory,
//! anything else in it is left alone, and no name in it says where something goes on this PC.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::script::is_name;

/// The script in a package. (Any other name will do if it is the only `.lua` there.)
const SCRIPT: &str = "widget.lua";
pub const EXTENSION: &str = "bwidget";
/// The largest package taken, the largest picture and text in one, and the most all of it may be when unpacked.
pub const LARGEST: u64 = 8 << 20;
pub const LARGEST_PICTURE: usize = 4 << 20;
const LARGEST_TEXT: usize = 512 << 10;
const MOST_UNPACKED: usize = 32 << 20;
const MOST_FILES: usize = 300;
/// The most a picture may have in all, in pixels: a small file can hold a very large one.
pub const MOST_PIXELS: u64 = 25_000_000;
/// The kinds of files that can come with a widget, by how they end.
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];
const TEXTS: [&str; 4] = ["txt", "csv", "json", "md"];

const DAMAGED: &str = "The file is damaged.";
const TOO_BIG: &str = "There is too much in this file. A widget can have 8 MB with everything in it.";
const GONE: &str = "The widget's script is not there any more.";

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Whether a file with this name can be one of a widget's pictures.
pub fn is_picture(name: &str) -> bool {
    is_name(name) && PICTURES.contains(&ending(name).as_str())
}

fn is_text(name: &str) -> bool {
    is_name(name) && TEXTS.contains(&ending(name).as_str())
}

fn as_text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).trim_start_matches('\u{feff}').to_string()
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Which of these files is the script.
fn script_of<'a>(names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let all: Vec<&str> = names.filter(|n| is_name(n) && ending(n) == "lua").collect();
    all.iter().find(|n| same(n, SCRIPT)).or(all.first().filter(|_| all.len() == 1)).copied()
}

// ---------------------------------------------------------------- what a picture says about itself

/// A picture's width and height as it is to be seen, and how it is turned for that (1 to 8, as cameras write it).
/// None: it is not one of the kinds above. Only what this knows is ever given to Windows to read.
pub fn about_picture(d: &[u8]) -> Option<(u32, u32, u8)> {
    let big = |at: usize, n: usize| d.get(at..at + n).map(|b| b.iter().fold(0u32, |a, b| a << 8 | *b as u32));
    let small = |at: usize, n: usize| d.get(at..at + n).map(|b| b.iter().rev().fold(0u32, |a, b| a << 8 | *b as u32));
    let (w, h, turned) = if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        (big(16, 4)?, big(20, 4)?, 1)
    } else if d.starts_with(b"GIF8") {
        (small(6, 2)?, small(8, 2)?, 1)
    } else if d.starts_with(b"BM") {
        // (A height below zero: it begins at the top.)
        if small(14, 4)? == 12 { (small(18, 2)?, small(20, 2)?, 1) } else { (small(18, 4)?, (small(22, 4)? as i32).unsigned_abs(), 1) }
    } else if d.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let (mut at, mut turned) = (2, 1);
        loop {
            while big(at, 2)? == 0xFFFF {
                at += 1;
            }
            let (mark, len) = (big(at, 2)?, big(at + 2, 2)? as usize);
            match mark {
                0xFFC0..=0xFFCF if ![0xFFC4, 0xFFC8, 0xFFCC].contains(&mark) => break (big(at + 7, 2)?, big(at + 5, 2)?, turned),
                0xFFE1 => turned = d.get(at + 4..at + 2 + len).and_then(turned_by_camera).unwrap_or(turned),
                0xFFDA | 0xFFD9 => return None,
                0xFF00..=0xFFFF if len >= 2 => {}
                _ => return None,
            }
            at += 2 + len;
        }
    } else {
        return None;
    };
    if w == 0 || h == 0 {
        return None;
    }
    Some(if turned >= 5 { (h, w, turned) } else { (w, h, turned) })
}

/// How a photo has to be turned, from what the camera wrote into it.
fn turned_by_camera(d: &[u8]) -> Option<u8> {
    let t = d.strip_prefix(b"Exif\0\0")?;
    let little = t.starts_with(b"II");
    let n = |at: usize, n: usize| {
        let b = t.get(at..at.checked_add(n)?)?;
        let join = |a: usize, b: &u8| a << 8 | *b as usize;
        Some(if little { b.iter().rev().fold(0, join) } else { b.iter().fold(0, join) })
    };
    let list = n(4, 4)?;
    (0..n(list, 2)?.min(200)).map(|i| list + 2 + i * 12).find(|&at| n(at, 2) == Some(0x112)).and_then(|at| n(at + 8, 2)).filter(|v| (1..=8).contains(v)).map(|v| v as u8)
}

// ---------------------------------------------------------------- the zip

struct Entry {
    name: String,
    packed: bool,
    crc: u32,
    /// Where it is in the file, its length there, and its length when unpacked.
    at: usize,
    len: usize,
    size: usize,
}

/// A package that has been looked through: its script, and what comes with it.
pub struct Package {
    data: Vec<u8>,
    script: Entry,
    files: Vec<Entry>,
}

fn n16(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn n32(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// The checksum of a zip.
fn crc32(data: &[u8]) -> u32 {
    const STEPS: [u32; 256] = {
        let mut t = [0; 256];
        let mut i = 0;
        while i < 256 {
            let (mut c, mut k) = (i as u32, 0);
            while k < 8 {
                c = if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !data.iter().fold(!0u32, |c, b| c >> 8 ^ STEPS[((c ^ *b as u32) & 255) as usize])
}

/// A file's name in a zip: UTF-8, or the letters of an old code page, which is how Windows itself writes "Café.png".
fn name_in(b: &[u8]) -> String {
    use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let s = std::str::from_utf8(b).map(|s| s.to_string()).unwrap_or_else(|_| {
        let mut w = vec![0u16; b.len()];
        let n = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w)) };
        String::from_utf16_lossy(&w[..n.max(0) as usize])
    });
    s.replace('\\', "/")
}

/// Every file in a zip, by its whole name there. None: this is no zip, or a kind nobody makes for so little.
fn files(d: &[u8]) -> Option<Vec<(String, Entry)>> {
    // The list of files is at the end, and after it only a note, whose length has to be right.
    let last = d.len().checked_sub(22)?;
    let end = (last.saturating_sub(0xFFFF)..=last).rev().find(|&i| d[i..].starts_with(b"PK\x05\x06") && n16(d, i + 20) == Some(d.len() - i - 22))?;
    let (count, mut at) = (n16(d, end + 10)?, n32(d, end + 16)?);
    let mut all = vec![];
    for _ in 0..count {
        let h = d.get(at..at + 46).filter(|h| h.starts_with(b"PK\x01\x02"))?;
        let (flags, how, name_len) = (n16(h, 8)?, n16(h, 10)?, n16(h, 28)?);
        let name = name_in(d.get(at + 46..at + 46 + name_len)?);
        let (crc, len, size, start) = (n32(h, 16)? as u32, n32(h, 20)?, n32(h, 24)?, n32(h, 42)?);
        at += 46 + name_len + n16(h, 30)? + n16(h, 32)?;
        if name.ends_with('/') {
            continue;
        }
        // (0: as it is, 8: packed the usual way. With a password it cannot be read.)
        if flags & 1 == 1 || !(how == 8 || how == 0 && len == size) {
            return None;
        }
        d.get(start..).filter(|h| h.starts_with(b"PK\x03\x04"))?;
        let at = start + 30 + n16(d, start + 26)? + n16(d, start + 28)?;
        d.get(at..at.checked_add(len)?)?;
        all.push((name, Entry { name: String::new(), packed: how == 8, crc, at, len, size }));
    }
    Some(all)
}

impl Package {
    pub fn read(data: Vec<u8>) -> Result<Package, String> {
        if data.len() as u64 > LARGEST {
            return Err(TOO_BIG.into());
        }
        let all = files(&data).ok_or("This is not a widget file.")?;
        if all.len() > MOST_FILES {
            return Err(TOO_BIG.into());
        }
        // It may all be in one folder: that is how Windows packs a folder. The script that is nearest to the top counts,
        // and what is beside or below it, by its name alone.
        let split = |n: &str| n.rsplit_once('/').map_or((String::new(), n.to_string()), |(f, n)| (format!("{f}/"), n.to_string()));
        let mut homes: Vec<String> = all.iter().map(|(n, _)| split(n)).filter(|(_, n)| script_of([n.as_str()].into_iter()).is_some()).map(|(f, _)| f).collect();
        homes.sort_by_key(|f| (f.matches('/').count(), f.clone()));
        let home = homes.into_iter().next().ok_or("There is no script in this file.")?;
        let (mut scripts, mut files): (Vec<Entry>, Vec<Entry>) = (vec![], vec![]);
        for (whole, mut e) in all {
            let (folder, name) = split(&whole);
            let to = match ending(&name).as_str() {
                "lua" if folder == home => &mut scripts,
                _ if folder.starts_with(&home) && (is_picture(&name) || is_text(&name)) => &mut files,
                _ => continue,
            };
            // (Two of one name: what was looked at need not be what is used.)
            if to.iter().any(|o| same(&o.name, &name)) {
                return Err(format!("There are two files called {name} in this one."));
            }
            e.name = name;
            to.push(e);
        }
        let name = script_of(scripts.iter().map(|e| e.name.as_str())).ok_or(format!("The script in this file has to be called {SCRIPT}."))?.to_string();
        let at = scripts.iter().position(|e| e.name == name).ok_or(DAMAGED)?;
        let script = scripts.swap_remove(at);
        files.sort_by_cached_key(|e| crate::order::name_key(&e.name));
        if script.size as u64 > crate::script::LONGEST {
            return Err("Its script is too long.".into());
        }
        if let Some(e) = files.iter().find(|e| e.size > if is_picture(&e.name) { LARGEST_PICTURE } else { LARGEST_TEXT }) {
            return Err(format!("{} is too large. A picture can have {} MB, a text {} KB.", e.name, LARGEST_PICTURE >> 20, LARGEST_TEXT >> 10));
        }
        if files.iter().map(|e| e.size).sum::<usize>() > MOST_UNPACKED {
            return Err(TOO_BIG.into());
        }
        Ok(Package { data, script, files })
    }

    fn unpack(&self, e: &Entry) -> Result<Vec<u8>, String> {
        let d = self.data.get(e.at..e.at + e.len).ok_or(DAMAGED)?;
        let out = if e.packed { miniz_oxide::inflate::decompress_to_vec_with_limit(d, e.size).map_err(|_| DAMAGED)? } else { d.to_vec() };
        if out.len() == e.size && crc32(&out) == e.crc { Ok(out) } else { Err(DAMAGED.into()) }
    }

    pub fn script(&self) -> Result<String, String> {
        Ok(as_text(&self.unpack(&self.script)?))
    }

    fn file(&self, name: &str) -> Option<Vec<u8>> {
        self.files.iter().find(|e| same(&e.name, name)).and_then(|e| self.unpack(e).ok())
    }
}

/// Make a zip of these files, their names without any folder.
fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut list) = (vec![], vec![]);
    let n2 = |n: usize| (n as u16).to_le_bytes();
    let n4 = |n: usize| (n as u32).to_le_bytes();
    for (name, data) in files {
        let small = miniz_oxide::deflate::compress_to_vec(data, 9);
        // (Pictures are packed already, and would only grow.)
        let (how, body) = if small.len() < data.len() { (8, &small) } else { (0, data) };
        let start = out.len();
        // Needs version 2.0, names in UTF-8, how it is packed, and 1 January 2026 as its date.
        let mut head = vec![];
        for part in [n2(20), n2(0x800), n2(how), n2(0), n2(46 << 9 | 1 << 5 | 1)] {
            head.extend(part);
        }
        for part in [n4(crc32(data) as usize), n4(body.len()), n4(data.len())] {
            head.extend(part);
        }
        head.extend(n2(name.len()));
        head.extend(n2(0));
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(body);
        list.extend(b"PK\x01\x02");
        list.extend(n2(20));
        list.extend(&head);
        list.extend([0; 10]);
        list.extend(n4(start));
        list.extend(name.as_bytes());
    }
    let at = out.len();
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n2(files.len()));
    out.extend(n2(files.len()));
    out.extend(n4(list.len()));
    out.extend(n4(at));
    out.extend(n2(0));
    out
}

// ---------------------------------------------------------------- in the widgets folder

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `Name.lua`, and perhaps a folder `Name` with what comes with it
    Script,
    /// `Name.bwidget`
    Package,
}

/// What the widget of this name is, and which file. A script goes before a package: someone wants to change it.
pub fn find(dir: &Path, file: &str) -> Option<(Form, PathBuf)> {
    if !is_name(file) {
        return None;
    }
    [(Form::Script, "lua"), (Form::Package, EXTENSION)].into_iter().map(|(f, e)| (f, dir.join(format!("{file}.{e}")))).find(|(_, p)| p.is_file())
}

/// The names of all widgets in the folder.
pub fn all(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let mut v: Vec<String> = names.filter(|n| ["lua", EXTENSION].contains(&ending(n).as_str())).filter_map(|n| Some(n.rsplit_once('.')?.0.to_string())).filter(|n| find(dir, n).is_some()).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup_by_key(|n| n.to_lowercase());
    v
}

/// Whether nothing in the folder has this name yet.
pub fn is_free(dir: &Path, file: &str) -> bool {
    [format!("{file}.lua"), format!("{file}.{EXTENSION}"), file.to_string()].iter().all(|n| std::fs::symlink_metadata(dir.join(n)).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
}

/// What comes with a script: the files in its folder that can, in order, with what tells whether one was changed.
fn beside(folder: &Path) -> Vec<(String, SystemTime, u64)> {
    let mut v: Vec<(String, SystemTime, u64)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let (n, m) = (e.file_name().to_string_lossy().into_owned(), e.metadata().ok()?);
            (m.is_file() && (is_picture(&n) || is_text(&n))).then_some((n, m.modified().ok()?, m.len()))
        })
        .collect();
    v.sort_by_cached_key(|f| crate::order::name_key(&f.0));
    v
}

fn read_up_to(p: &Path, most: u64) -> Option<Vec<u8>> {
    let m = std::fs::metadata(p).ok()?;
    if m.is_file() && m.len() <= most { std::fs::read(p).ok() } else { None }
}

/// A widget that is opened to get its script or what comes with it.
pub enum Source {
    Script { script: PathBuf, folder: PathBuf },
    Package(Box<Package>),
}

impl Source {
    pub fn open(dir: &Path, file: &str) -> Option<Source> {
        let (form, p) = find(dir, file)?;
        Some(match form {
            Form::Script => Source::Script { script: p, folder: dir.join(file) },
            Form::Package => Source::Package(Box::new(Package::read(read_up_to(&p, LARGEST)?).ok()?)),
        })
    }

    pub fn script(&self) -> Option<String> {
        match self {
            Source::Script { script, .. } => read_up_to(script, crate::script::LONGEST).map(|b| as_text(&b)),
            Source::Package(p) => p.script().ok(),
        }
    }

    /// The names of its pictures, in the order Explorer has.
    pub fn pictures(&self) -> Vec<String> {
        let mut v: Vec<String> = match self {
            Source::Script { folder, .. } => beside(folder).into_iter().map(|f| f.0).collect(),
            Source::Package(p) => p.files.iter().map(|e| e.name.clone()).collect(),
        };
        v.retain(|n| is_picture(n));
        v
    }

    fn file(&self, name: &str, most: usize) -> Option<Vec<u8>> {
        match self {
            Source::Script { folder, .. } => read_up_to(&folder.join(name), most as u64),
            Source::Package(p) => p.file(name),
        }
    }

    /// One of its pictures. The reason why not is for whoever writes the script.
    pub fn picture(&self, name: &str) -> Result<Vec<u8>, String> {
        if !is_picture(name) {
            return Err(format!("\"{name}\" is not the name of a picture. It is written like \"cat.png\""));
        }
        let Some(d) = self.file(name, LARGEST_PICTURE) else {
            return Err(match self {
                Source::Script { folder, .. } if folder.join(name).is_file() => format!("The picture \"{name}\" is too large. It can have {} MB", LARGEST_PICTURE >> 20),
                Source::Script { .. } => format!("This widget has no picture called \"{name}\". Right-click it and choose Add pictures"),
                Source::Package(_) => format!("This widget has no picture called \"{name}\""),
            });
        };
        match about_picture(&d) {
            Some((w, h, _)) if w as u64 * h as u64 <= MOST_PIXELS => Ok(d),
            Some(_) => Err(format!("The picture \"{name}\" has too many pixels. It can have {} million", MOST_PIXELS / 1_000_000)),
            None => Err(format!("The picture \"{name}\" cannot be read")),
        }
    }

    /// One of its texts.
    pub fn text(&self, name: &str) -> Result<String, String> {
        if !is_text(name) {
            return Err(format!("\"{name}\" is not the name of a text. It is written like \"sayings.txt\", and can end in {}", TEXTS.join(", ")));
        }
        self.file(name, LARGEST_TEXT).map(|d| as_text(&d)).ok_or(format!("This widget has no text called \"{name}\", or it has more than {} KB", LARGEST_TEXT >> 10))
    }
}

/// Changes when the script does, or something that comes with it. (`texts`: those too. A script that writes files could
/// write one of them, and is not to start again each time.)
pub fn stamp(dir: &Path, file: &str, texts: bool) -> Option<(SystemTime, u64)> {
    let (form, p) = find(dir, file)?;
    let m = std::fs::metadata(&p).ok()?;
    let own = (m.modified().ok()?, m.len());
    if form == Form::Package {
        return Some(own);
    }
    Some(beside(&dir.join(file)).into_iter().filter(|f| texts || is_picture(&f.0)).fold(own, |a, f| {
        let name = f.0.bytes().fold(f.2, |n, b| n.wrapping_mul(31).wrapping_add(b as u64));
        (a.0.max(f.1), a.1.wrapping_mul(31).wrapping_add(name))
    }))
}

// ---------------------------------------------------------------- from one form to the other

/// Put what is in a package beside it, so that it can be changed: from then on the script counts. The package stays as it
/// was. Returns where the script is now.
pub fn unpack(dir: &Path, file: &str) -> Result<PathBuf, String> {
    let e = |e: std::io::Error| e.to_string();
    let p = Package::read(std::fs::read(dir.join(format!("{file}.{EXTENSION}"))).map_err(e)?)?;
    // (Everything is read before anything is written, so a damaged one leaves nothing half done.)
    let script = p.script()?;
    let files: Vec<(&str, Vec<u8>)> = p.files.iter().map(|f| p.unpack(f).map(|d| (f.name.as_str(), d))).collect::<Result<_, _>>()?;
    let (folder, to) = (dir.join(file), dir.join(format!("{file}.lua")));
    if !files.is_empty() {
        std::fs::create_dir_all(&folder).map_err(e)?;
    }
    for (n, data) in files {
        let at = folder.join(n);
        match std::fs::read(&at) {
            Ok(there) if there == data => {}
            Ok(_) => return Err(format!("There is another {n} in the folder {file} already.")),
            Err(_) => std::fs::write(&at, data).map_err(e)?,
        }
    }
    // The script comes last: once it is there, it is what runs.
    std::fs::write(&to, script).map_err(e)?;
    Ok(to)
}

/// Put a picture beside a widget's script. Returns the picture's name there.
pub fn add_picture(dir: &Path, file: &str, name: &str, data: &[u8]) -> Result<String, String> {
    let e = |e: std::io::Error| e.to_string();
    if !is_picture(name) || data.len() > LARGEST_PICTURE || about_picture(data).is_none() {
        return Err(format!("{name} is not a picture a widget can use."));
    }
    if find(dir, file).ok_or(GONE)?.0 == Form::Package {
        unpack(dir, file)?;
    }
    let to = dir.join(file);
    std::fs::create_dir_all(&to).map_err(e)?;
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, "png"));
    for i in 1..1000 {
        let n = if i == 1 { name.to_string() } else { format!("{stem} {i}.{end}") };
        match std::fs::read(to.join(&n)) {
            Ok(there) if there == data => return Ok(n),
            Err(x) if x.kind() == std::io::ErrorKind::NotFound => return std::fs::write(to.join(&n), data).map(|_| n).map_err(e),
            _ => {}
        }
    }
    Err("There are too many pictures of this name.".into())
}

/// Whether something comes with the script, so that it takes a package to hand it on.
pub fn has_files(dir: &Path, file: &str) -> bool {
    find(dir, file).is_some_and(|(f, _)| f == Form::Package || !beside(&dir.join(file)).is_empty())
}

/// A widget as one file, to hand it on.
pub fn package(dir: &Path, file: &str) -> Result<Vec<u8>, String> {
    let (form, p) = find(dir, file).ok_or(GONE)?;
    if form == Form::Package {
        return std::fs::read(p).map_err(|e| e.to_string());
    }
    let mut files = vec![(SCRIPT.to_string(), read_up_to(&p, crate::script::LONGEST).ok_or("The script cannot be read.")?)];
    let with = beside(&dir.join(file));
    // (Before all of it is read.)
    if with.len() >= MOST_FILES || with.iter().map(|f| f.2).sum::<u64>() > MOST_UNPACKED as u64 {
        return Err(TOO_BIG.into());
    }
    for (n, ..) in with {
        let data = std::fs::read(dir.join(file).join(&n)).map_err(|e| format!("{n}: {e}"))?;
        files.push((n, data));
    }
    let out = zip(&files);
    // What is too large for whoever gets it is said here already.
    Package::read(out.clone())?;
    Ok(out)
}

#[cfg(test)]
mod tests;

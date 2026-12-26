//! The Store page: the widgets and themes on Bounds' own website. `scripts\build_site.ps1` makes the list (`store.txt`)
//! from the files themselves, and the website's store shows the same one. It is fetched when the page is opened, and
//! what is in it is only shown: an item is got by its name, like a link (see `link.rs`), and never by an address.
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::link::{self, Link, What};
use crate::{credits, integration, model::data_dir, script};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub link: Link,
    /// Changes with the picture, so that a new one is not taken for the one kept here.
    picture: String,
    pub title: String,
    pub by: String,
    pub about: String,
    /// What a widget asks for, in a few words. (Bounds asks by what the script itself says.)
    pub asks: String,
}

/// A line is: widgets, packages or themes, name, picture, title, who made it, what it is, what it asks for. With tabs between.
/// (`packages` are widgets that need 0.5.1, such as those with pictures. Bounds 0.5.0 does not know the word, and leaves the
/// line out.)
fn parse(text: &str) -> Vec<Item> {
    let item = |l: &str| {
        let mut f = l.split('\t');
        let kind = f.next().map(|k| if k == "packages" { "widgets" } else { k })?;
        let link = Link::parse(&format!("bounds://{kind}/{}", f.next()?))?;
        let picture = f.next().filter(|p| (4..=64).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))?.to_string();
        let mut words = |most: usize| f.next().unwrap_or_default().chars().filter(|c| !script::hidden(*c)).take(most).collect::<String>().trim().to_string();
        let i = Item { link, picture, title: words(60), by: words(60), about: words(200), asks: words(200) };
        (!i.title.is_empty()).then_some(i)
    };
    text.lines().filter(|l| !l.starts_with('#')).filter_map(item).take(500).collect()
}

pub fn list() -> Result<Vec<Item>, String> {
    let text = link::get("store.txt", 500_000)
        .map_err(|e| if e == link::MISSING { "The store cannot be found on the website right now.".into() } else { e })?;
    let all = parse(&text);
    if all.is_empty() { Err("The list of the store cannot be read.".into()) } else { Ok(all) }
}

fn folder() -> PathBuf {
    data_dir().join("store")
}

impl Item {
    fn file(&self) -> String {
        format!("{}-{}-{}.jpg", if self.link.what == What::Widget { "widget" } else { "theme" }, self.link.name, self.picture)
    }

    /// Its picture, if it has been fetched.
    pub fn picture(&self) -> Option<PathBuf> {
        Some(folder().join(self.file())).filter(|p| p.is_file())
    }
}

/// Fetch the pictures that are not here yet, and drop those that are not in the list any more. Best effort: an item
/// without one shows its name.
pub fn fetch_pictures(all: &[Item]) {
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    for old in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if !all.iter().any(|i| old.file_name().to_string_lossy() == i.file()) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    // (curl is another program: in the Store version it does not see the app's own data folder by its usual name.)
    let for_curl = integration::path_for_others(&dir);
    let missing: Vec<&Item> = all.iter().filter(|i| i.picture().is_none()).collect();
    for some in missing.chunks(20) {
        let mut c = Command::new(link::curl());
        c.args(link::CAREFUL).args(["-f", "--max-filesize", "500000"]);
        for i in some {
            let at = format!("store/{}/{}.jpg", if i.link.what == What::Widget { "widgets" } else { "themes" }, i.link.name);
            c.arg("-o").arg(for_curl.join(format!("{}.part", i.file()))).args(["--url", &link::address_of(&at)]);
        }
        let _ = link::quiet(&mut c).stdout(Stdio::null()).stderr(Stdio::null()).status();
        for i in some {
            let part = dir.join(format!("{}.part", i.file()));
            let good = std::fs::read(&part).is_ok_and(|d| credits::extension(&d) == Some("jpg"));
            let _ = if good { std::fs::rename(&part, dir.join(i.file())) } else { std::fs::remove_file(&part) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list() {
        let all = parse("# made by a script\nwidgets\tweather\t0a1b2c3d\tWeather\tBounds\tNow and later.\tuse the internet (example.org)\r\nthemes\tterminal\tffff0000\tTerminal\tBounds\tGreen on black.\n");
        assert_eq!(all.len(), 2);
        assert_eq!(parse("packages\tphotos\t0a1b2c3d\tPhotos\tBounds\tYours.\t")[0].link, Link { what: What::Widget, name: "photos".into() });
        assert_eq!((all[0].title.as_str(), all[0].asks.as_str(), all[0].file().as_str()), ("Weather", "use the internet (example.org)", "widget-weather-0a1b2c3d.jpg"));
        assert_eq!((all[1].link.what, all[1].by.as_str(), all[1].asks.as_str()), (What::Theme, "Bounds", ""));
    }

    #[test]
    fn a_line_cannot_name_anything_else() {
        let bad = [
            "widgets\t../../x\t0a1b2c3d\tX\tY\tZ\t",
            "widgets\thttps://example.com/x\t0a1b2c3d\tX\tY\tZ\t",
            "programs\tx\t0a1b2c3d\tX\tY\tZ\t",
            "widgets\tx\t..\\..\\x\tX\tY\tZ\t",
            "widgets\tx\t0a1b2c3d\t\u{202e}\tY\tZ\t",
            "widgets\tx",
            "<html><body>Not found</body></html>",
            "",
        ];
        for l in bad {
            assert!(parse(l).is_empty(), "{l}");
        }
    }
}

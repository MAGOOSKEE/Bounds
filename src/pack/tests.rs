use super::*;

/// The head of a PNG of 3 x 2 pixels, and something after it.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x02 and so on, and so on, and so on, and so on";
const DRAW: &[u8] = b"function draw() end";

fn made(files: &[(&str, &[u8])]) -> Vec<u8> {
    zip(&files.iter().map(|(n, d)| (n.to_string(), d.to_vec())).collect::<Vec<_>>())
}

fn read(files: &[(&str, &[u8])]) -> Package {
    Package::read(made(files)).unwrap()
}

fn names(p: &Package) -> Vec<&str> {
    p.files.iter().map(|e| e.name.as_str()).collect()
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bounds-pack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_package_gives_its_script_and_what_comes_with_it() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    let p = read(&[("widget.lua", b"\xEF\xBB\xBF-- name: Cat\nfunction draw() end"), ("Cat 10.png", PNG), ("Cat 2.png", PNG), ("run.exe", b"MZ"), ("sayings.txt", b"One\nTwo")]);
    assert!(p.script().unwrap().starts_with("-- name: Cat"));
    assert_eq!(names(&p), ["Cat 2.png", "Cat 10.png", "sayings.txt"]);
    let s = Source::Package(Box::new(p));
    assert_eq!((s.pictures().len(), s.picture("cat 2.PNG").unwrap().as_slice(), s.text("sayings.txt").unwrap().as_str()), (2, PNG, "One\nTwo"));
    assert!(s.picture("run.exe").is_err() && s.text("run.exe").is_err() && s.picture("sayings.txt").is_err());
}

/// The ways people pack a widget: the folder with all of it, or the script and its folder; on Windows and on a Mac.
#[test]
fn a_package_can_have_folders() {
    assert_eq!(names(&read(&[("Cat/cat.lua", DRAW), ("Cat/a.png", PNG), ("other/c.png", PNG), ("d.png", PNG)])), ["a.png"]);
    assert_eq!(names(&read(&[("Cat.lua", DRAW), ("Cat\\a.png", PNG)])), ["a.png"]);
    assert_eq!(names(&read(&[("__MACOSX/._Cat.lua", b"x"), ("Cat.lua", DRAW), ("Cat/a.png", PNG), ("__MACOSX/Cat/._a.png", b"x")])), ["a.png"]);
    // What Windows wrote before it knew UTF-8 (the same letter in the code pages 437 and 850).
    let old = made(&[("widget.lua", DRAW), ("Caf#.png", PNG)]).iter().map(|b| if *b == b'#' { 0x82 } else { *b }).collect();
    assert_eq!(names(&Package::read(old).unwrap()).len(), 1);
}

#[test]
fn what_is_wrong_with_a_package_is_said() {
    let e = |d: Vec<u8>| Package::read(d).err().unwrap_or_else(|| "it was taken".into());
    assert!(e(b"hello".to_vec()).contains("not a widget"));
    assert!(e(vec![]).contains("not a widget"));
    assert!(e(made(&[("a.png", PNG)])).contains("no script"));
    assert!(e(made(&[("a.lua", DRAW), ("b.lua", DRAW)])).contains("widget.lua"));
    assert!(e(made(&[("widget.lua", DRAW), ("Widget.LUA", b"other")])).contains("two files"));
    assert!(e(made(&[("widget.lua", DRAW), ("a.png", PNG), ("x/A.png", PNG)])).contains("two files"));
    assert!(e(made(&[("widget.lua", &vec![b'a'; crate::script::LONGEST as usize + 1])])).contains("too long"));
    assert!(e(made(&[("widget.lua", DRAW), ("a.png", &vec![0; LARGEST_PICTURE + 1])])).contains("too large"));
    assert!(e(made(&[("widget.lua", DRAW), ("a.txt", &vec![0; LARGEST_TEXT + 1])])).contains("too large"));
    assert!(e(vec![0; LARGEST as usize + 1]).contains("too much"));
    let many: Vec<String> = (0..MOST_FILES).map(|i| format!("{i}.png")).collect();
    let many: Vec<(&str, &[u8])> = many.iter().map(|n| (n.as_str(), PNG)).chain([("widget.lua", DRAW)]).collect();
    assert!(e(made(&many)).contains("too much"));
}

/// Whatever is done to a file, reading it ends in an answer, and never gives something other than what was packed.
#[test]
fn a_damaged_package_does_no_harm() {
    let text = b"function draw() end function draw() end function draw() end";
    let good = made(&[("widget.lua", text), ("a.png", PNG)]);
    for i in 0..good.len() {
        for to in [0, 0xFF, good[i] ^ 1, good[i].wrapping_add(7)] {
            let mut bad = good.clone();
            bad[i] = to;
            if let Ok(p) = Package::read(bad) {
                assert!(p.script().is_err() || p.script().unwrap().as_bytes() == text);
                p.files.iter().for_each(|f| assert!(p.unpack(f).is_err() || p.unpack(f).unwrap() == PNG));
            }
        }
        assert!(Package::read(good[..i].to_vec()).is_err());
    }
    // One that says it is small and unpacks to much more.
    let mut bomb = made(&[("widget.lua", DRAW), ("a.png", &vec![0; 1 << 20])]);
    let at = bomb.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    bomb[at + 24..at + 28].copy_from_slice(&100u32.to_le_bytes());
    let p = Package::read(bomb).unwrap();
    assert!(p.unpack(&p.files[0]).is_err());
}

#[test]
fn names_say_nothing_about_places() {
    assert_eq!(names(&read(&[("../../widget.lua", DRAW), ("../../a.png", PNG), ("../../x/..\\C:\\b.png", PNG)])), ["a.png", "b.png"]);
    for bad in ["..\\a.png", "a/b.png", "C:a.png", ".png", "", "a.png ", "a.lua", "a.svg", "a.png:x.png"] {
        assert!(!is_picture(bad), "{bad}");
    }
}

#[test]
fn a_picture_says_how_large_it_is() {
    assert_eq!(about_picture(PNG), Some((3, 2, 1)));
    assert_eq!(about_picture(b"GIF89a\x05\0\x04\0..."), Some((5, 4, 1)));
    let bmp = |h: i32| [&b"BM"[..], &[0; 12], &40u32.to_le_bytes(), &7u32.to_le_bytes(), &h.to_le_bytes()].concat();
    assert_eq!((about_picture(&bmp(6)), about_picture(&bmp(-6))), (Some((7, 6, 1)), Some((7, 6, 1))));
    // A photo from a phone that was held upright: 40 x 30, to be turned.
    let exif = |turned: u8| [&b"\xFF\xE1\0\x22Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0"[..], &[turned], &[0; 6]].concat();
    let jpg = |turned: u8| [&b"\xFF\xD8\xFF\xE0\0\x04ab"[..], &exif(turned), b"\xFF\xC4\0\x03x\xFF\xC2\0\x08\x08\0\x1E\0\x28\x03\xFF\xDA"].concat();
    assert_eq!((about_picture(&jpg(1)), about_picture(&jpg(6)), about_picture(&jpg(9))), (Some((40, 30, 1)), Some((30, 40, 6)), Some((40, 30, 1))));
    for d in [PNG.to_vec(), bmp(6), jpg(6)] {
        (0..d.len()).for_each(|n| {
            let _ = about_picture(&d[..n]);
        });
    }
    assert_eq!((about_picture(b"<svg/>"), about_picture(b"RIFF....WEBP"), about_picture(b"\xFF\xD8\xFF\xDA\0\x04")), (None, None, None));
}

/// The widgets with pictures that the website offers: each is a folder here, and one file there.
#[test]
fn the_packages_of_the_store_are_right() {
    let all: Vec<PathBuf> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/site/packages")).unwrap().flatten().map(|e| e.path()).collect();
    assert!(!all.is_empty());
    for d in all {
        let name = d.file_name().unwrap().to_str().unwrap();
        assert!(crate::link::Link::parse(&format!("bounds://widgets/{name}")).is_some(), "{name}: a link cannot say this");
        let files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&d).unwrap().flatten().map(|e| (e.file_name().into_string().unwrap(), std::fs::read(e.path()).unwrap())).collect();
        assert!(files.iter().all(|f| f.0 == SCRIPT || is_picture(&f.0) || is_text(&f.0)), "{name} has something in it that a widget cannot use");
        let data = zip(&files);
        assert!(!crate::link::widget_head(&data).unwrap().name.is_empty());
        let s = Source::Package(Box::new(Package::read(data).unwrap()));
        s.pictures().iter().for_each(|p| drop(s.picture(p).unwrap()));
    }
}

#[test]
fn a_widget_goes_from_one_form_to_the_other() {
    let d = folder("forms");
    let text = "-- name: Cat\nfunction draw() end";
    std::fs::write(d.join("Cat.lua"), text).unwrap();
    let open = |n: &str| Source::open(&d, n).unwrap();
    assert!(!has_files(&d, "Cat") && open("Cat").picture("a.png").unwrap_err().contains("Add pictures"));
    // Pictures go beside the script, and one of the same name does not replace another.
    let other = [PNG, b"!"].concat();
    let add = |data: &[u8]| add_picture(&d, "Cat", "photo.png", data).unwrap();
    assert_eq!((add(PNG), add(PNG), add(&other)), ("photo.png".into(), "photo.png".into(), "photo 2.png".into()));
    assert!(add_picture(&d, "Cat", "photo.png", b"no picture").is_err() && add_picture(&d, "Cat", "..\\x.png", PNG).is_err() && add_picture(&d, "Dog", "x.png", PNG).is_err());
    assert!(has_files(&d, "Cat") && d.join("Cat.lua").exists());
    // A change of a picture is seen, and one of a text if wanted.
    let now = |texts| stamp(&d, "Cat", texts);
    let (a, b) = (now(false), now(true));
    std::fs::write(d.join("Cat").join("list.txt"), "One").unwrap();
    assert!(now(false) == a && now(true) != b);
    std::fs::write(d.join("Cat").join("third.png"), PNG).unwrap();
    assert!(now(false) != a);
    // As one file, and back.
    std::fs::write(d.join("Cat 2.bwidget"), package(&d, "Cat").unwrap()).unwrap();
    let s = open("Cat 2");
    assert_eq!((s.script().as_deref(), s.pictures().len(), s.picture("photo 2.png").unwrap(), s.text("list.txt").unwrap()), (Some(text), 3, other.clone(), "One".into()));
    unpack(&d, "Cat 2").unwrap();
    assert_eq!((find(&d, "Cat 2").unwrap().0, open("Cat 2").picture("photo 2.png").unwrap()), (Form::Script, other));
    // A picture put into a package unpacks it first.
    std::fs::write(d.join("Cat 3.bwidget"), made(&[("widget.lua", DRAW)])).unwrap();
    add_picture(&d, "Cat 3", "a.png", PNG).unwrap();
    assert_eq!((find(&d, "Cat 3").unwrap().0, open("Cat 3").pictures()), (Form::Script, vec!["a.png".to_string()]));
    // What was in a folder of that name stays.
    std::fs::write(d.join("Cat 4.bwidget"), made(&[("widget.lua", DRAW), ("a.png", PNG)])).unwrap();
    std::fs::create_dir(d.join("Cat 4")).unwrap();
    std::fs::write(d.join("Cat 4").join("a.png"), "mine").unwrap();
    assert!(unpack(&d, "Cat 4").is_err());
    assert_eq!((std::fs::read(d.join("Cat 4").join("a.png")).unwrap(), find(&d, "Cat 4").unwrap().0), (b"mine".to_vec(), Form::Package));
    std::fs::create_dir(d.join("empty")).unwrap();
    assert_eq!(all(&d), ["Cat", "Cat 2", "Cat 3", "Cat 4"]);
    assert!(is_free(&d, "Dog") && !is_free(&d, "Cat") && !is_free(&d, "Cat 4") && !is_free(&d, "empty"));
    std::fs::remove_dir_all(&d).unwrap();
}

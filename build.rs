//! Build step: packs the demonstration GIFs into reels, turns the icons into outlines, the logo into the
//! program icon (and a PNG for the settings window), and compiles the settings window's UI.
use resvg::{tiny_skia, usvg};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "src/reel.rs"]
mod reel;

const ICONS: [&str; 16] = ["bound", "menu", "close", "arrow_upward", "lock", "folder", "chevron_right", "widget", "clock", "calendar", "note", "system", "music", "custom", "add", "search"];
const LOGO_SIZES: [u32; 8] = [16, 20, 24, 32, 48, 64, 128, 256];

fn render(svg: &Path, px: u32) -> tiny_skia::Pixmap {
    let data = std::fs::read(svg).unwrap_or_else(|_| panic!("missing {}", svg.display()));
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).expect("svg");
    let mut pix = tiny_skia::Pixmap::new(px, px).unwrap();
    let s = px as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pix.as_mut());
    pix
}

/// An icon as outlines, which `src/icons.rs` fills at any size. One shape after the other, each made of closed lines
/// that are filled together: a byte (1: it has the second colour, red in the file; 2: filled by the even-odd rule), a
/// byte with the number of lines, and for each line the number of its corners and the corners (x and y), all in 16
/// bits. An icon is 24 * 1024 wide.
fn outlines(svg: &Path) -> Vec<u8> {
    fn walk(g: &usvg::Group, f: &mut dyn FnMut(&usvg::Path)) {
        for n in g.children() {
            match n {
                usvg::Node::Group(g) => walk(g, f),
                usvg::Node::Path(p) => f(p),
                _ => {}
            }
        }
    }
    let data = std::fs::read(svg).unwrap_or_else(|_| panic!("missing {}", svg.display()));
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).expect("svg");
    let k = 24.0 / tree.size().width();
    let mut out = vec![];
    let mut shape = |path: &tiny_skia::Path, paint: &usvg::Paint, even_odd: bool| {
        let lines: Vec<Vec<(f32, f32)>> = corners(path, k).into_iter().filter(|l| l.len() > 2).collect();
        let second = matches!(paint, usvg::Paint::Color(c) if c.red > 128 && c.green < 128);
        out.extend([second as u8 | (even_odd as u8) << 1, u8::try_from(lines.len()).unwrap()]);
        for l in lines {
            out.extend((l.len() as i16).to_le_bytes());
            for (x, y) in l {
                out.extend(((x * 1024.0).round() as i16).to_le_bytes());
                out.extend(((y * 1024.0).round() as i16).to_le_bytes());
            }
        }
    };
    walk(tree.root(), &mut |p| {
        let at = p.abs_transform();
        if let Some(f) = p.fill() {
            shape(&p.data().clone().transform(at).unwrap(), f.paint(), f.rule() == usvg::FillRule::EvenOdd);
        }
        if let Some(s) = p.stroke() {
            shape(&p.data().stroke(&s.to_tiny_skia(), 8.0).unwrap().transform(at).unwrap(), s.paint(), false);
        }
    });
    out
}

/// A path as closed lines with corners, close enough to its curves for an icon of 200 pixels.
fn corners(path: &tiny_skia::Path, k: f32) -> Vec<Vec<(f32, f32)>> {
    use tiny_skia::PathSegment::*;
    let mut lines: Vec<Vec<(f32, f32)>> = vec![];
    let p = |q: tiny_skia::Point| (q.x * k, q.y * k);
    let bend = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1);
    let steps = |bend: f32| ((bend / 0.06).sqrt().ceil() as i32).clamp(1, 24);
    for s in path.segments() {
        let from = lines.last().and_then(|l| l.last()).copied().unwrap_or_default();
        match s {
            MoveTo(a) => lines.push(vec![p(a)]),
            LineTo(a) => lines.last_mut().unwrap().push(p(a)),
            QuadTo(b, c) => {
                let (b, c) = (p(b), p(c));
                let n = steps(bend(from, b, c));
                lines.last_mut().unwrap().extend((1..=n).map(|i| {
                    let (t, u) = (i as f32 / n as f32, 1.0 - i as f32 / n as f32);
                    let f = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
                    (f(from.0, b.0, c.0), f(from.1, b.1, c.1))
                }));
            }
            CubicTo(b, c, d) => {
                let (b, c, d) = (p(b), p(c), p(d));
                let n = steps(3.0 * bend(from, b, c).max(bend(b, c, d)));
                lines.last_mut().unwrap().extend((1..=n).map(|i| {
                    let (t, u) = (i as f32 / n as f32, 1.0 - i as f32 / n as f32);
                    let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                    (f(from.0, b.0, c.0, d.0), f(from.1, b.1, c.1, d.1))
                }));
            }
            Close => {}
        }
    }
    lines
}

/// An icon frame in the classic format: a 32-bit BGRA bitmap (bottom-up, height doubled) and a 1-bit mask.
fn dib_bytes(pix: &tiny_skia::Pixmap) -> Vec<u8> {
    let (w, h) = (pix.width(), pix.height());
    let mut v = Vec::new();
    v.extend(40u32.to_le_bytes());
    v.extend((w as i32).to_le_bytes());
    v.extend((h as i32 * 2).to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(32u16.to_le_bytes());
    v.extend([0u8; 24]);
    for y in (0..h).rev() {
        for x in 0..w {
            let c = pix.pixel(x, y).unwrap().demultiply();
            v.extend([c.blue(), c.green(), c.red(), c.alpha()]);
        }
    }
    let row = (w.div_ceil(32) * 4) as usize;
    for y in (0..h).rev() {
        let mut bits = vec![0u8; row];
        for x in 0..w {
            if pix.pixel(x, y).unwrap().alpha() == 0 {
                bits[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        v.extend(bits);
    }
    v
}

fn png_bytes(pix: &tiny_skia::Pixmap) -> Vec<u8> {
    // tiny-skia stores premultiplied RGBA; PNG wants straight alpha.
    let mut rgba = pix.data().to_vec();
    for p in rgba.chunks_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, pix.width(), pix.height());
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&rgba).unwrap();
    }
    out
}

/// A GIF as a reel (see `src/reel.rs`).
fn reel_of(gif: &Path) -> Vec<u8> {
    let mut o = gif::DecodeOptions::new();
    o.set_color_output(gif::ColorOutput::RGBA);
    let mut d = o.read_info(std::fs::File::open(gif).unwrap()).unwrap();
    let (w, h, once) = (d.width() as usize, d.height() as usize, matches!(d.repeat(), gif::Repeat::Finite(0)));
    let mut canvas = vec![[0u8; 3]; w * h];
    let mut frames = vec![];
    while let Some(f) = d.read_next_frame().unwrap() {
        assert!(f.dispose != gif::DisposalMethod::Background, "{}: frames may only add to the one before", gif.display());
        let (l, t, fw) = (f.left as usize, f.top as usize, f.width as usize);
        for (i, p) in f.buffer.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 0) {
            canvas[(t + i / fw) * w + l + i % fw].copy_from_slice(&p[..3]);
        }
        frames.push((canvas.clone(), f.delay * 10));
    }
    reel::pack(w as u16, h as u16, once, &frames).unwrap_or_else(|| panic!("{} could not be packed (more than 255 colours?)", gif.display()))
}

/// Every recording in `assets/demos`, a few at a time. One that has not changed since it was packed is left alone.
fn pack_demos(demos: &Path, out: &Path) {
    println!("cargo:rerun-if-changed={}", demos.display());
    println!("cargo:rerun-if-changed=src/reel.rs");
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let made_by = time(&std::env::current_exe().unwrap());
    let mut todo: Vec<(PathBuf, PathBuf)> = std::fs::read_dir(demos).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "gif")).map(|p| (p.clone(), out.join(p.file_stem().unwrap()).with_extension("reel"))).collect();
    todo.retain(|(gif, reel)| time(reel).is_none() || time(reel) < time(gif) || time(reel) < made_by);
    let todo = std::sync::Mutex::new(todo);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().min(6)) {
            s.spawn(|| loop {
                let Some((gif, reel)) = todo.lock().unwrap().pop() else { break };
                std::fs::write(reel, reel_of(&gif)).unwrap();
            });
        }
    });
}

/// Lua, for the scripts of custom widgets, with the layer that puts limits on them (see vendor/lua/README.md).
fn build_lua(root: &Path) {
    let (lua, own) = (root.join("vendor/lua"), root.join("src/script"));
    println!("cargo:rerun-if-changed={}", lua.display());
    // (Not the whole folder: the Rust files in it are cargo's own business.)
    for f in ["glue.c", "strings.c"] {
        println!("cargo:rerun-if-changed={}", own.join(f).display());
    }
    let mut c = cc::Build::new();
    c.include(&lua).warnings(false).files([own.join("glue.c"), own.join("strings.c")]);
    // (`strings.c` brings lstrlib.c in itself.)
    c.files(std::fs::read_dir(&lua).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "c") && !p.ends_with("lstrlib.c")));
    c.compile("bounds_lua");
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // Settings window: its toolkit and an include path for the generated logo picture.
    let cfg = slint_build::CompilerConfiguration::new().with_style("fluent".into()).with_include_paths(vec![out.clone()]);

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        build_lua(&root);
    }

    pack_demos(&root.join("assets/demos"), &out);

    // Icons -> outlines. Those for widgets also as lists, sorted by name: the names, and the names with their outlines.
    for name in ICONS {
        let svg = root.join("assets/icons").join(format!("{name}.svg"));
        println!("cargo:rerun-if-changed={}", svg.display());
        std::fs::write(out.join(format!("{name}.icon")), outlines(&svg)).unwrap();
    }
    let folder = root.join("assets/icons/widgets");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().filter_map(|f| f.file_name().to_str()?.strip_suffix(".svg").map(String::from)).collect();
    names.sort();
    let lists = names.iter().map(|n| {
        let svg = folder.join(format!("{n}.svg"));
        println!("cargo:rerun-if-changed={}", svg.display());
        format!("({n:?}, &{:?}),\n", outlines(&svg))
    });
    std::fs::write(out.join("widget_icons.rs"), format!("&[{}]", lists.collect::<String>())).unwrap();
    std::fs::write(out.join("widget_icon_names.rs"), format!("&{names:?}")).unwrap();

    // The logo -> a PNG for the settings window and an .ico for the program.
    let logo = root.join("assets/icons/Logo.svg");
    println!("cargo:rerun-if-changed={}", logo.display());
    std::fs::write(out.join("logo-256.png"), png_bytes(&render(&logo, 256))).unwrap();
    // Small sizes as classic bitmaps (Explorer's menus cannot read small PNG frames), 256 as PNG.
    let frames: Vec<(u32, Vec<u8>)> = LOGO_SIZES.iter().map(|&s| (s, if s >= 256 { png_bytes(&render(&logo, s)) } else { dib_bytes(&render(&logo, s)) })).collect();
    let mut ico: Vec<u8> = vec![0, 0, 1, 0];
    ico.extend((frames.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * frames.len() as u32;
    for (s, data) in &frames {
        let b = if *s >= 256 { 0u8 } else { *s as u8 };
        ico.extend([b, b, 0, 0, 1, 0, 32, 0]);
        ico.extend((data.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &frames {
        ico.extend(data);
    }
    std::fs::write(out.join("logo.ico"), ico).unwrap();

    slint_build::compile_with_config("ui/settings.slint", cfg).expect("settings ui");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=app.manifest");
        let fwd = |p: &Path| p.display().to_string().replace('\\', "/");
        let rc = format!("1 ICON \"{}\"\n1 24 \"{}\"\n", fwd(&out.join("logo.ico")), fwd(&root.join("app.manifest")));
        let rc_path = out.join("app.rc");
        std::fs::write(&rc_path, rc).unwrap();
        let _ = embed_resource::compile(&rc_path, embed_resource::NONE);
    }
}

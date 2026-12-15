//! Build step: pre-renders the Material icons into small alpha masks, turns the logo into the
//! program icon (and a PNG for the settings window), and compiles the settings window's UI.
use resvg::{tiny_skia, usvg};
use std::path::{Path, PathBuf};

const ICONS: [&str; 7] = ["menu", "close", "arrow_upward", "lock", "folder", "chevron_right", "favorite"];
const N: u32 = 64;
const LOGO_SIZES: [u32; 8] = [16, 20, 24, 32, 48, 64, 128, 256];

fn render(svg: &Path, px: u32) -> tiny_skia::Pixmap {
    let data = std::fs::read(svg).unwrap_or_else(|_| panic!("missing {}", svg.display()));
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).expect("svg");
    let mut pix = tiny_skia::Pixmap::new(px, px).unwrap();
    let s = px as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pix.as_mut());
    pix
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

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // Settings window: its toolkit and an include path for the generated logo picture.
    let cfg = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()).with_include_paths(vec![out.clone()]);

    // Material icons -> alpha masks.
    for name in ICONS {
        let svg = root.join("assets/icons").join(format!("{name}.svg"));
        println!("cargo:rerun-if-changed={}", svg.display());
        let pix = render(&svg, N);
        let alpha: Vec<u8> = pix.data().chunks(4).map(|p| p[3]).collect();
        std::fs::write(out.join(format!("{name}.a8")), alpha).unwrap();
    }

    // The logo -> a PNG for the settings window and an .ico for the program.
    let logo = root.join("assets/icons/Logo.svg");
    println!("cargo:rerun-if-changed={}", logo.display());
    std::fs::write(out.join("logo-256.png"), png_bytes(&render(&logo, 256))).unwrap();
    let frames: Vec<(u32, Vec<u8>)> = LOGO_SIZES.iter().map(|&s| (s, png_bytes(&render(&logo, s)))).collect();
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

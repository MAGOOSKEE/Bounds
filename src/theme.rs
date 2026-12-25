//! Themes: how a bound looks. Several come with Bounds; you can make your own, keep them in a library
//! (one `.btheme` file each in `%APPDATA%\\Bounds\\themes`), and share them by sending the file.
use std::path::{Path, PathBuf};

use crate::frame::{Art, Fill, Frame, Pic};
use crate::model::data_dir;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub author: String,
    /// A line about it, shown in the library.
    pub description: String,
    pub builtin: bool,
    /// Colours are 0xRRGGBB.
    pub body: u32,
    pub band: u32,
    pub rule: u32,
    pub text: u32,
    pub dim: u32,
    pub sel: u32,
    pub sel_edge: u32,
    pub tab: u32,
    /// Overall opacity, 0 to 255.
    pub alpha: u8,
    pub shadow: bool,
    pub band_on_hover: bool,
    /// Corner roundness.
    pub radius: i32,
    pub outline: bool,
    pub outline_color: u32,
    pub outline_width: i32,
    pub gradient: bool,
    pub body2: u32,
    pub gradient_horizontal: bool,
    /// Empty family = the Windows system font; size 0 = the system size.
    pub title_font: String,
    pub title_size: i32,
    pub title_bold: bool,
    pub label_font: String,
    pub label_size: i32,
    pub title_italic: bool,
    pub title_underline: bool,
    pub label_bold: bool,
    pub label_italic: bool,
    pub label_underline: bool,
    /// Height of the title bar in pixels (at 100% scaling).
    pub header_h: i32,
    /// A separate picture for the title bar (same fields as the body picture). When both pictures
    /// are the same file it is drawn once across the whole bound.
    pub header_image: String,
    pub header_fit: u8,
    pub header_opacity: u8,
    /// A decorative top: a picture (PNG with transparency) laid along the top of the bound, `top_height`
    /// pixels tall, of which `top_over` stick out above it. `top_mode`: 0 stretch, 1 repeat, 2 fixed
    /// ends with a stretched middle, 3 fixed ends with a repeating middle. The ends are `top_cap`
    /// (left) and `top_cap_r` (right; 0 = same as left) source pixels wide.
    pub top_image: String,
    /// When the bound is a drop-down at the top of the screen (its label at the bottom): 0 hang the
    /// picture upside down from the bottom, 1 leave it at the top as it is, 2 hang `top_image_alt`
    /// (a picture of its own for that position) from the bottom.
    pub top_flip: u8,
    pub top_image_alt: String,
    pub top_height: i32,
    pub top_over: i32,
    pub top_mode: u8,
    pub top_cap: i32,
    pub top_cap_r: i32,
    /// How far the decorative top sticks out past each side of the bound.
    pub top_side: i32,
    /// A border all the way round: one picture cut in nine (used instead of the decorative top).
    pub frame: Frame,
    /// How far in from the left and right the menu and close buttons (and what is between them) stay, clear of
    /// pictures that lie over the title bar's ends.
    pub buttons_in: [i32; 2],
    /// Keep the look a bound has under the pointer (title bar, buttons, a backing behind the title),
    /// so they stay readable over pictures and decorative tops.
    pub keep_hover: bool,
    /// Always show the menu and close buttons (with a backing), not only under the pointer.
    pub keep_buttons: bool,
    /// Show the menu and close buttons at all (the title bar menu is also on a right-click).
    pub buttons: bool,
    /// Background picture (a file path), how it fits (0 cover, 1 stretch, 2 centre) and its opacity.
    pub image: String,
    pub image_fit: u8,
    pub image_opacity: u8,
    /// How opaque each colour is, 0 to 255, in the order body, title bar, divider, text, dim,
    /// selection, selection edge, tab, outline, gradient end. The body's own opacity sets how
    /// see-through the whole bound is; every other colour is laid over what is beneath it.
    pub opac: [u8; 10],
}

impl Theme {
    fn base(id: &str, name: &str) -> Theme {
        Theme {
            id: id.into(), name: name.into(), author: String::new(), description: String::new(), builtin: false,
            body: 0x15171b, band: 0x1f2229, rule: 0x2f343d, text: 0xeceef1, dim: 0x8a909b, sel: 0x1f3a63, sel_edge: 0x3b8cff, tab: 0x2f3540,
            alpha: 228, shadow: true, band_on_hover: false, radius: DEFAULT_RADIUS, outline: false, outline_color: 0x2f343d, outline_width: 1,
            gradient: false, body2: 0x0b0c0e, gradient_horizontal: false,
            title_font: String::new(), title_size: 0, title_bold: true, label_font: String::new(), label_size: 0,
            title_italic: false, title_underline: false, label_bold: false, label_italic: false, label_underline: false, header_h: DEFAULT_HEADER_H, header_image: String::new(), header_fit: 0, header_opacity: 255, top_image: String::new(), top_flip: 0, top_image_alt: String::new(), top_height: 64, top_over: 32, top_mode: 0, top_cap: 0, top_cap_r: 0, top_side: 0, frame: Frame::default(), buttons_in: [0; 2], keep_hover: false, keep_buttons: false, buttons: true,
            image: String::new(), image_fit: 0, image_opacity: 255, opac: [255; 10],
        }
    }

    /// Colour `i` (0..10, see `opac`) as 0xRRGGBB with its opacity applied over the body colour.
    pub fn solid(&self, i: usize) -> u32 {
        let c = [self.body, self.band, self.rule, self.text, self.dim, self.sel, self.sel_edge, self.tab, self.outline_color, self.body2][i];
        let a = self.opac[i] as u32;
        if i == 0 || a >= 255 {
            return c;
        }
        let mix = |sh: u32| (((c >> sh) & 0xFF) * a + ((self.body >> sh) & 0xFF) * (255 - a)) / 255;
        mix(16) << 16 | mix(8) << 8 | mix(0)
    }

    /// A starting point for a new theme.
    pub fn blank(name: &str) -> Theme {
        let mut t = Theme::base(&new_id(name), name);
        t.author = String::new();
        t
    }

    /// The themes that come with Bounds. The first eleven keep a fixed order (older saves refer to them by number).
    #[allow(clippy::vec_init_then_push)]
    pub fn builtins() -> Vec<Theme> {
        let mut v = Vec::new();
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x15171b, band: 0x1f2229, rule: 0x2f343d, text: 0xeceef1, dim: 0x8a909b, sel: 0x1f3a63, sel_edge: 0x3b8cff, tab: 0x2f3540, alpha: 228, shadow: true, band_on_hover: false, radius: 12, outline: false, outline_color: 0x2f343d, ..Theme::base("dark", "Dark") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0xeef1f6, band: 0xdce2ec, rule: 0xc4ccda, text: 0x181c24, dim: 0x6a7280, sel: 0xb4d0fa, sel_edge: 0x3b8cff, tab: 0xf8fafd, alpha: 228, shadow: false, band_on_hover: false, radius: 12, outline: false, outline_color: 0x2f343d, ..Theme::base("light", "Light") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x15171b, band: 0x24385c, rule: 0x3b8cff, text: 0xeceef1, dim: 0x9aa7bd, sel: 0x1f3a63, sel_edge: 0x3b8cff, tab: 0x3b5f99, alpha: 255, shadow: true, band_on_hover: false, radius: 12, outline: false, outline_color: 0x2f343d, ..Theme::base("solid", "Solid") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x0e1014, band: 0x1a1d23, rule: 0x2a2e36, text: 0xffffff, dim: 0xb0b6c0, sel: 0x2a4a7a, sel_edge: 0x6aa8ff, tab: 0x2c313b, alpha: 175, shadow: true, band_on_hover: true, radius: 12, outline: false, outline_color: 0x2f343d, ..Theme::base("glass", "Glass") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x121e34, band: 0x1e3864, rule: 0x2c4e86, text: 0xeef3fc, dim: 0x8fa6c8, sel: 0x2a4a7a, sel_edge: 0x6aa8ff, tab: 0x2c4e86, alpha: 228, shadow: true, band_on_hover: false, radius: 12, outline: false, outline_color: 0x2f343d, ..Theme::base("blue", "Blue") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x0a0c18, band: 0x141a34, rule: 0x24305c, text: 0xe6eaff, dim: 0x7c88b8, sel: 0x223066, sel_edge: 0x7a8cff, tab: 0x24305c, alpha: 232, shadow: true, band_on_hover: false, radius: 10, outline: true, outline_color: 0x2a3870, ..Theme::base("midnight", "Midnight") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x101e18, band: 0x183426, rule: 0x28503c, text: 0xe6f4ec, dim: 0x86a896, sel: 0x22563a, sel_edge: 0x3ddc84, tab: 0x28503c, alpha: 232, shadow: true, band_on_hover: false, radius: 12, outline: false, outline_color: 0x2f343d, ..Theme::base("forest", "Forest") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x22141c, band: 0x4a222c, rule: 0x70343c, text: 0xffece2, dim: 0xc89c94, sel: 0x783438, sel_edge: 0xfbb03b, tab: 0x70343c, alpha: 232, shadow: true, band_on_hover: false, radius: 14, outline: false, outline_color: 0x2f343d, ..Theme::base("sunset", "Sunset") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0xfaf7f0, band: 0xece6d8, rule: 0xd6ccb4, text: 0x28241e, dim: 0x807664, sel: 0xe0d6bc, sel_edge: 0xb4965a, tab: 0xf4eee0, alpha: 240, shadow: false, band_on_hover: false, radius: 6, outline: true, outline_color: 0xd6ccb4, ..Theme::base("paper", "Paper") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x0c0e12, band: 0x16191f, rule: 0x78808c, text: 0xffffff, dim: 0xb0b6c0, sel: 0x2a3244, sel_edge: 0xccd4e0, tab: 0x242832, alpha: 150, shadow: true, band_on_hover: true, radius: 14, outline: true, outline_color: 0x78808c, ..Theme::base("outline", "Outline") });
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x1c1c1c, band: 0x2c2c2c, rule: 0x404040, text: 0xeaeaea, dim: 0x909090, sel: 0x444444, sel_edge: 0xcccccc, tab: 0x3c3c3c, alpha: 238, shadow: true, band_on_hover: false, radius: 4, outline: false, outline_color: 0x2f343d, ..Theme::base("mono", "Mono") });
        // Crystal 7: translucent blue glass with a thin dark edge.
        v.push(Theme { author: "Bounds".into(), builtin: true, body: 0x004473, band: 0x2c6d9a, rule: 0x6c9bbc, text: 0xecf0f4, dim: 0xa7daff, sel: 0x1e86ce, sel_edge: 0x56b7fb, tab: 0x1a99f3, alpha: 165, shadow: true, band_on_hover: false, radius: 12, outline: true, outline_color: 0x0b3e61, outline_width: 1, gradient: false, body2: 0x00538d, ..Theme::base("crystal7", "Crystal 7") });
        // Every built-in skin writes its titles in the same face: Segoe UI Variable Display Semibold at
        // 12 pt (the semibold weight is part of the face, so the title is not also "bold"). Where that
        // face is missing (Windows 10) the title falls back to Segoe UI Semibold.
        for t in v.iter_mut() {
            t.title_font = DEFAULT_TITLE_FONT.into();
            t.title_size = DEFAULT_TITLE_SIZE;
            t.title_bold = false;
            // Every skin shares one bar height and one corner roundness (the ones of the custom dark theme
            // this was tuned on), so switching skins never changes how a bound is shaped.
            t.header_h = DEFAULT_HEADER_H;
            t.radius = DEFAULT_RADIUS;
        }
        for (t, about) in v.iter_mut().zip(ABOUT_PLAIN) {
            t.description = about.into();
        }
        // The decorative ones keep that bar and that face, with square corners behind their pictures.
        let pictures = decor_dir();
        v.extend(DECOR.iter().map(|(id, text)| {
            let mut t = Theme { builtin: true, ..Theme::parse(id, text) };
            t.frame.image = pictures.join(format!("{id}.png")).display().to_string();
            t
        }));
        v
    }
}

/// The longest description a theme can have, in characters.
pub const MAX_DESCRIPTION: usize = 160;

/// What the library says about the plain built-in themes, in their order. (The decorative ones carry theirs in
/// their theme files.)
const ABOUT_PLAIN: [&str; 12] = [
    "Dark grey that lets a little of the wallpaper through.",
    "Pale grey with dark text, for bright wallpapers.",
    "Dark with a blue title bar. Nothing shows through.",
    "Dark and very see-through.",
    "Deep navy with a brighter blue title bar.",
    "Almost black, with a hint of indigo.",
    "Dark green with bright green highlights.",
    "Plum and brick red with a warm yellow highlight.",
    "Cream with brown text.",
    "Clear dark glass inside a thin grey line.",
    "Greys only.",
    "Blue glass with a thin dark edge.",
];

/// The title face and size every built-in skin uses.
pub const DEFAULT_TITLE_FONT: &str = "Segoe UI Variable Display Semibold";
pub const DEFAULT_TITLE_SIZE: i32 = 12;
pub const DEFAULT_HEADER_H: i32 = 27;
/// Corner roundness of every built-in skin.
pub const DEFAULT_RADIUS: i32 = 4;

/// The quick colours: a name and the base colour each gives a whole look from.
pub const QUICK_COLOURS: [(&str, u32); 14] = [
    ("Graphite", 0x2b2f36),
    ("Slate", 0x3d4a5c),
    ("Blue", 0x2f6fe4),
    ("Sky", 0x3aa0e8),
    ("Teal", 0x1f9d8f),
    ("Green", 0x3a9d5d),
    ("Lime", 0x8ab83a),
    ("Yellow", 0xe0b83a),
    ("Orange", 0xe8803a),
    ("Red", 0xd9483f),
    ("Pink", 0xd9549b),
    ("Purple", 0x8a5ad9),
    ("White", 0xf3f4f6),
    ("Black", 0x101114),
];

fn to_hsl(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = (((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if (mx - mn).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h / 6.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let ch = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u32
    };
    (ch(h + 1.0 / 3.0) << 16) | (ch(h) << 8) | ch(h - 1.0 / 3.0)
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let m = |sh: u32| ((((a >> sh) & 255) as f32) * (1.0 - t) + (((b >> sh) & 255) as f32) * t).round() as u32;
    (m(16) << 16) | (m(8) << 8) | m(0)
}

impl Theme {
    /// A whole look from one colour: it is the body; the title bar, lines, tabs and selection are
    /// shades of it, and the text is light or dark to stay readable.
    pub fn from_colour(id: &str, name: &str, base: u32) -> Theme {
        let (h, s, l) = to_hsl(base);
        // Dark or light by how bright it looks (not by its lightness alone: yellow is light, blue is not).
        let lum = 0.299 * ((base >> 16) & 255) as f32 + 0.587 * ((base >> 8) & 255) as f32 + 0.114 * (base & 255) as f32;
        let dark = lum < 140.0;
        let sgn = if dark { 1.0 } else { -1.0 };
        let shade = |k: f32, sat: f32| from_hsl(h, s * sat, (l + k * sgn).clamp(0.03, 0.97));
        let text = if dark { from_hsl(h, (s * 0.25).min(0.25), 0.94) } else { from_hsl(h, (s * 0.4).min(0.4), 0.10) };
        let sel_edge = if s < 0.12 { 0x3b8cff } else { from_hsl(h, s.clamp(0.55, 0.95), if dark { 0.66 } else { 0.42 }) };
        let mut t = Theme::base(id, name);
        t.body = base;
        // The shadow is black: it helps light names, and makes dark ones hard to read.
        t.shadow = dark;
        t.body2 = shade(-0.08, 1.0);
        t.band = shade(0.06, 0.9);
        t.rule = shade(0.13, 0.8);
        t.outline_color = t.rule;
        t.tab = shade(0.17, 0.9);
        t.text = text;
        t.dim = mix_rgb(text, base, 0.45);
        t.sel_edge = sel_edge;
        t.sel = mix_rgb(base, sel_edge, 0.35);
        t.title_font = DEFAULT_TITLE_FONT.into();
        t.title_size = DEFAULT_TITLE_SIZE;
        t.title_bold = false;
        t.header_h = DEFAULT_HEADER_H;
        t
    }

    /// One-colour looks saved before 0.4.0 have a black shadow under dark names too, which blurs them.
    fn fix_old_colour(&mut self) {
        let sum = |c: u32| (c >> 16 & 255) + (c >> 8 & 255) + (c & 255);
        if self.id.starts_with("colour-") && sum(self.text) < sum(self.body) {
            self.shadow = false;
        }
    }

    /// The saved theme for a quick colour (made on first use, then reused).
    /// A one-colour look that lets the desktop show through: `pct` is how solid it is (100 = the
    /// usual look). Icons and names stay solid; only the background fades.
    pub fn quick_alpha(base: u32, pct: u32) -> Theme {
        let pct = pct.clamp(5, 100);
        if pct == 100 {
            return Theme::quick(base);
        }
        let rgb = base & 0xFF_FFFF;
        let mut t = Theme::from_colour(&format!("colour-{rgb:06x}-{pct}"), &format!("Colour #{rgb:06X} {pct}%"), rgb);
        t.alpha = (t.alpha as u32 * pct / 100).max(10) as u8;
        t
    }

    pub fn quick(base: u32) -> Theme {
        let id = format!("colour-{:06x}", base & 0xFF_FFFF);
        let name = QUICK_COLOURS.iter().find(|(_, c)| *c == base).map(|(n, _)| format!("Colour {n}")).unwrap_or_else(|| format!("Colour #{:06X}", base & 0xFF_FFFF));
        Theme::from_colour(&id, &name, base & 0xFF_FFFF)
    }
}

/// Where a theme is filed in the library: 0 Built-In, 1 Decorative (built-in, with a picture border),
/// 2 Custom (your own), 3 Imported (brought in from a file).
pub fn category(t: &Theme) -> usize {
    if t.builtin {
        usize::from(t.border().is_some())
    } else if t.id.starts_with("import-") {
        3
    } else {
        2
    }
}

/// How many categories there are.
pub const CATEGORIES: usize = 4;

/// The ids of the built-in themes in their fixed order (a number in an old save maps to one of these).
pub const BUILTIN_IDS: [&str; 11] = ["dark", "light", "solid", "glass", "blue", "midnight", "forest", "sunset", "paper", "outline", "mono"];

/// The decorative themes, as theme files. Each has its picture next to it under the same name.
const DECOR: [(&str, &str); 22] = [
    ("garden", include_str!("../assets/decor/garden.btheme")),
    ("hedge", include_str!("../assets/decor/hedge.btheme")),
    ("flower-bush", include_str!("../assets/decor/flower-bush.btheme")),
    ("burnout", include_str!("../assets/decor/burnout.btheme")),
    ("snowed-in", include_str!("../assets/decor/snowed-in.btheme")),
    ("cat-nap", include_str!("../assets/decor/cat-nap.btheme")),
    ("cherry-blossom", include_str!("../assets/decor/cherry-blossom.btheme")),
    ("mossy-log", include_str!("../assets/decor/mossy-log.btheme")),
    ("coral-reef", include_str!("../assets/decor/coral-reef.btheme")),
    ("castle", include_str!("../assets/decor/castle.btheme")),
    ("bookshelf", include_str!("../assets/decor/bookshelf.btheme")),
    ("night-city", include_str!("../assets/decor/night-city.btheme")),
    ("campfire", include_str!("../assets/decor/campfire.btheme")),
    ("haunted", include_str!("../assets/decor/haunted.btheme")),
    ("paper-files", include_str!("../assets/decor/paper-files.btheme")),
    ("candy-cane", include_str!("../assets/decor/candy-cane.btheme")),
    ("notebook", include_str!("../assets/decor/notebook.btheme")),
    ("corkboard", include_str!("../assets/decor/corkboard.btheme")),
    ("airmail", include_str!("../assets/decor/airmail.btheme")),
    ("fairy-lights", include_str!("../assets/decor/fairy-lights.btheme")),
    ("film-strip", include_str!("../assets/decor/film-strip.btheme")),
    ("blueprint", include_str!("../assets/decor/blueprint.btheme")),
];

/// Where the pictures of the decorative themes are kept on this computer.
fn decor_dir() -> PathBuf {
    data_dir().join("decor")
}

/// Write the pictures of the decorative themes to `%APPDATA%\\Bounds\\decor`, where themes (and the copies
/// people make of them) find them. Only the desktop part of Bounds calls this, so only it carries them.
pub fn install_pictures() {
    const PICTURES: [(&str, &[u8]); 22] = [
        ("garden.png", include_bytes!("../assets/decor/garden.png")),
        ("hedge.png", include_bytes!("../assets/decor/hedge.png")),
        ("flower-bush.png", include_bytes!("../assets/decor/flower-bush.png")),
        ("burnout.png", include_bytes!("../assets/decor/burnout.png")),
        ("snowed-in.png", include_bytes!("../assets/decor/snowed-in.png")),
        ("cat-nap.png", include_bytes!("../assets/decor/cat-nap.png")),
        ("cherry-blossom.png", include_bytes!("../assets/decor/cherry-blossom.png")),
        ("mossy-log.png", include_bytes!("../assets/decor/mossy-log.png")),
        ("coral-reef.png", include_bytes!("../assets/decor/coral-reef.png")),
        ("castle.png", include_bytes!("../assets/decor/castle.png")),
        ("bookshelf.png", include_bytes!("../assets/decor/bookshelf.png")),
        ("night-city.png", include_bytes!("../assets/decor/night-city.png")),
        ("campfire.png", include_bytes!("../assets/decor/campfire.png")),
        ("haunted.png", include_bytes!("../assets/decor/haunted.png")),
        ("paper-files.png", include_bytes!("../assets/decor/paper-files.png")),
        ("candy-cane.png", include_bytes!("../assets/decor/candy-cane.png")),
        ("notebook.png", include_bytes!("../assets/decor/notebook.png")),
        ("corkboard.png", include_bytes!("../assets/decor/corkboard.png")),
        ("airmail.png", include_bytes!("../assets/decor/airmail.png")),
        ("fairy-lights.png", include_bytes!("../assets/decor/fairy-lights.png")),
        ("film-strip.png", include_bytes!("../assets/decor/film-strip.png")),
        ("blueprint.png", include_bytes!("../assets/decor/blueprint.png")),
    ];
    let dir = decor_dir();
    for (name, bytes) in PICTURES {
        let p = dir.join(name);
        if std::fs::read(&p).ok().as_deref() != Some(bytes) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&p, bytes);
        }
    }
}

pub fn themes_dir() -> PathBuf {
    let d = data_dir().join("themes");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Delete every theme of the person's own (made, imported, saved); built-ins stay.
/// Returns how many files went.
pub fn reset_user_themes() -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(themes_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase());
            if matches!(ext.as_deref(), Some("btheme") | Some("theme")) && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
    }
    // The pictures that came with imported themes go with them.
    let _ = std::fs::remove_dir_all(themes_dir().join("pictures"));
    n
}

/// A fresh id for a new theme: the name made safe, plus the time.
pub fn new_id(name: &str) -> String {
    let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let slug = slug.trim_matches('-').chars().take(24).collect::<String>();
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    format!("{}-{:x}", if slug.is_empty() { "theme" } else { &slug }, t % 0xFFFF_FFFF)
}

fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

fn unhex(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim().trim_start_matches('#'), 16).ok().filter(|v| *v <= 0xFF_FFFF)
}

impl Theme {
    pub fn to_text(&self) -> String {
        let b = |v: bool| if v { 1 } else { 0 };
        format!(
            "name={}\nauthor={}\nbody={}\nband={}\nrule={}\ntext={}\ndim={}\nsel={}\nsel_edge={}\ntab={}\nalpha={}\nshadow={}\nband_on_hover={}\nradius={}\noutline={}\noutline_color={}\noutline_width={}\ngradient={}\nbody2={}\ngradient_horizontal={}\ntitle_font={}\ntitle_size={}\ntitle_bold={}\nlabel_font={}\nlabel_size={}\nimage={}\nimage_fit={}\nimage_opacity={}\n",
            one_line(&self.name), one_line(&self.author), hex(self.body), hex(self.band), hex(self.rule), hex(self.text), hex(self.dim), hex(self.sel), hex(self.sel_edge), hex(self.tab),
            self.alpha, b(self.shadow), b(self.band_on_hover), self.radius, b(self.outline), hex(self.outline_color), self.outline_width, b(self.gradient), hex(self.body2), b(self.gradient_horizontal),
            one_line(&self.title_font), self.title_size, b(self.title_bold), one_line(&self.label_font), self.label_size, one_line(&self.image), self.image_fit, self.image_opacity
        ) + &format!("title_italic={}\ntitle_underline={}\nlabel_bold={}\nlabel_italic={}\nlabel_underline={}\nheader_h={}\nheader_image={}\nheader_fit={}\nheader_opacity={}\n", b(self.title_italic), b(self.title_underline), b(self.label_bold), b(self.label_italic), b(self.label_underline), self.header_h, one_line(&self.header_image), self.header_fit, self.header_opacity)
            + &format!("top_image={}\ntop_flip={}\ntop_image_alt={}\ntop_height={}\ntop_over={}\ntop_mode={}\ntop_cap={}\ntop_cap_r={}\ntop_side={}\nkeep_hover={}\nkeep_buttons={}\nbuttons={}\n", one_line(&self.top_image), self.top_flip, one_line(&self.top_image_alt), self.top_height, self.top_over, self.top_mode, self.top_cap, self.top_cap_r, self.top_side, b(self.keep_hover), b(self.keep_buttons), b(self.buttons))
            + &frame_text(&self.frame)
            + &format!("description={}\nbuttons_in={},{}\n", one_line(&self.description), self.buttons_in[0], self.buttons_in[1])
            + &format!("opac={}\n", self.opac.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","))
    }

    pub fn parse(id: &str, text: &str) -> Theme {
        let mut t = Theme::base(id, id);
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            let n = || v.parse::<i32>().unwrap_or(0);
            let c = |cur: u32| unhex(v).unwrap_or(cur);
            match k.trim() {
                "name" => t.name = v.to_string(),
                "author" => t.author = v.to_string(),
                "description" => t.description = v.chars().take(MAX_DESCRIPTION).collect(),
                "body" => t.body = c(t.body),
                "band" => t.band = c(t.band),
                "rule" => t.rule = c(t.rule),
                "text" => t.text = c(t.text),
                "dim" => t.dim = c(t.dim),
                "sel" => t.sel = c(t.sel),
                "sel_edge" => t.sel_edge = c(t.sel_edge),
                "tab" => t.tab = c(t.tab),
                "alpha" => t.alpha = n().clamp(0, 255) as u8,
                "shadow" => t.shadow = n() != 0,
                "band_on_hover" => t.band_on_hover = n() != 0,
                "radius" => t.radius = n().clamp(0, 60),
                "outline" => t.outline = n() != 0,
                "outline_color" => t.outline_color = c(t.outline_color),
                "outline_width" => t.outline_width = n().clamp(1, 12),
                "gradient" => t.gradient = n() != 0,
                "body2" => t.body2 = c(t.body2),
                "gradient_horizontal" => t.gradient_horizontal = n() != 0,
                "title_font" => t.title_font = v.to_string(),
                "title_size" => t.title_size = n().clamp(0, 48),
                "title_bold" => t.title_bold = n() != 0,
                "label_font" => t.label_font = v.to_string(),
                "label_size" => t.label_size = n().clamp(0, 48),
                "image" => t.image = v.to_string(),
                "image_fit" => t.image_fit = n().clamp(0, 2) as u8,
                "image_opacity" => t.image_opacity = n().clamp(0, 255) as u8,
                "title_italic" => t.title_italic = n() != 0,
                "title_underline" => t.title_underline = n() != 0,
                "label_bold" => t.label_bold = n() != 0,
                "label_italic" => t.label_italic = n() != 0,
                "label_underline" => t.label_underline = n() != 0,
                "header_h" => t.header_h = n().clamp(16, 90),
                "header_image" => t.header_image = v.to_string(),
                "header_fit" => t.header_fit = n().clamp(0, 2) as u8,
                "header_opacity" => t.header_opacity = n().clamp(0, 255) as u8,
                "top_image" => t.top_image = v.to_string(),
                "top_flip" => t.top_flip = n().clamp(0, 2) as u8,
                "top_image_alt" => t.top_image_alt = v.to_string(),
                "top_height" => t.top_height = n().clamp(4, 400),
                "top_over" => t.top_over = n().clamp(0, 300),
                "top_mode" => t.top_mode = n().clamp(0, 3) as u8,
                "top_cap_r" => t.top_cap_r = n().clamp(0, 4000),
                "top_cap" => t.top_cap = n().clamp(0, 2000),
                "top_side" => t.top_side = n().clamp(0, 300),
                "frame_image" => t.frame.image = v.to_string(),
                "frame_slice" => t.frame.slice = four(v, 8000),
                "frame_out" => t.frame.out = four(v, 2000),
                "frame_size" => t.frame.size = n().clamp(2, 800),
                "frame_fill" => {
                    let (a, d) = v.split_once(',').unwrap_or((v, v));
                    t.frame.across = Fill::from_number(a.trim().parse().unwrap_or(0));
                    t.frame.down = Fill::from_number(d.trim().parse().unwrap_or(0));
                }
                "frame_lap" => {
                    let l = four(v, 1000);
                    t.frame.lap = [l[0], l[1]];
                }
                "frame_middle" => t.frame.middle = n() != 0,
                "frame_bar" => t.frame.bar = n().clamp(0, 2000),
                "frame_rule" => t.frame.rule = n().clamp(0, 8000),
                "buttons_in" => {
                    let l = four(v, 300);
                    t.buttons_in = [l[0], l[1]];
                }
                "keep_hover" => t.keep_hover = n() != 0,
                "keep_buttons" => t.keep_buttons = n() != 0,
                "buttons" => t.buttons = n() != 0,
                "opac" => {
                    for (i, p) in v.split(',').take(10).enumerate() {
                        t.opac[i] = p.trim().parse::<i32>().unwrap_or(255).clamp(0, 255) as u8;
                    }
                }
                _ => {}
            }
        }
        if t.name.is_empty() {
            t.name = id.to_string();
        }
        t
    }
}

/// The border's lines in a theme file (none for a theme without one).
fn frame_text(f: &Frame) -> String {
    if f.image.is_empty() {
        return String::new();
    }
    let four = |v: [i32; 4]| v.map(|n| n.to_string()).join(",");
    format!("frame_image={}\nframe_slice={}\nframe_out={}\nframe_size={}\nframe_fill={},{}\nframe_lap={},{}\nframe_middle={}\nframe_bar={}\nframe_rule={}\n", one_line(&f.image), four(f.slice), four(f.out), f.size, f.across as i32, f.down as i32, f.lap[0], f.lap[1], f.middle as i32, f.bar, f.rule)
}

/// Four numbers with commas between them: left, top, right, bottom.
fn four(s: &str, most: i32) -> [i32; 4] {
    let mut out = [0; 4];
    for (o, p) in out.iter_mut().zip(s.split(',')) {
        *o = p.trim().parse::<i32>().unwrap_or(0).clamp(0, most);
    }
    out
}

/// What decorates a bound: a border all the way round, or a picture along the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Border {
    frame: Frame,
    /// A decorative top is this tall (in 96ths of an inch); its own `slice` and `out` are then on-screen sizes
    /// too, except the ends, which are pixels of the picture. 0: a border, sized by `frame.size`.
    top_height: i32,
    /// For a drop-down at the top of the screen: 0 upside down, 1 as it is, 2 `alt` hanging below.
    pub flip: u8,
    pub alt: String,
    /// The theme's title bar height, for a picture that takes its place.
    header: i32,
}

impl Border {
    /// The picture to use, for a bound that is a drop-down at the top of the screen or is not.
    pub fn picture(&self, dropdown: bool) -> &str {
        if dropdown && self.flip == 2 && !self.alt.is_empty() {
            &self.alt
        } else {
            &self.frame.image
        }
    }

    /// The border ready to draw at a display scaling, from its picture's pixels.
    pub fn art(&self, src: &Pic, dpi: i32, dropdown: bool) -> Option<Art> {
        let bar = |art: Art, k: f32, low: bool| art.with_bar((self.frame.bar as f32 * k).round() as i32, self.header * dpi / 96, low);
        let art = if self.top_height > 0 {
            let k = (self.top_height * dpi / 96).max(1) as f32 / src.h.max(1) as f32;
            let back = |v: i32| ((v * dpi / 96) as f32 / k).round() as i32;
            let f = Frame { slice: [self.frame.slice[0], src.h, self.frame.slice[2], 0], out: self.frame.out.map(back), ..self.frame.clone() };
            Art::new(src, &f, k)?
        } else {
            let k = self.frame.size.max(1) as f32 / 100.0 * dpi as f32 / 96.0;
            if dropdown && self.flip == 2 && !self.alt.is_empty() {
                // A border's own picture is drawn the way it hangs: the same cuts, top and bottom swapped.
                let swap = |v: [i32; 4]| [v[0], v[3], v[2], v[1]];
                return Some(bar(Art::new(src, &Frame { slice: swap(self.frame.slice), out: swap(self.frame.out), ..self.frame.clone() }, k)?, k, true));
            }
            bar(Art::new(src, &self.frame, k)?, k, false)
        };
        Some(match (dropdown, self.flip) {
            (true, 2) if !self.alt.is_empty() => art.at_bottom(),
            (true, 1) if art.has_bar() => art.bar_below(),
            (true, 1) | (false, _) => art,
            _ => art.upside_down(),
        })
    }

    /// How far it sticks out on the left, top, right and bottom at a display scaling.
    pub fn overhang(&self, dpi: i32) -> [i32; 4] {
        let size = if self.top_height > 0 { 100 } else { self.frame.size };
        self.frame.out.map(|v| v * size / 100 * dpi / 96)
    }

    /// Does the picture take the title bar's place?
    pub fn covers_bar(&self) -> bool {
        self.top_height == 0 && self.frame.bar > 0
    }

    /// How tall the part of the picture is that takes the title bar's place (0: none does).
    pub fn bar_height(&self, dpi: i32) -> i32 {
        if self.covers_bar() { self.header * dpi / 96 } else { 0 }
    }

    /// Something that differs whenever the art would.
    pub fn key(&self, dpi: i32, dropdown: bool) -> String {
        let f = &self.frame;
        format!("{}|{:?}|{:?}|{}|{:?}|{:?}|{:?}|{}|{}|{}|{}|{}|{dropdown}|{dpi}", self.picture(dropdown), f.slice, f.out, f.size, f.across, f.down, f.lap, f.middle, f.bar, self.header, self.top_height, self.flip)
    }
}

impl Theme {
    pub fn border(&self) -> Option<Border> {
        if !self.frame.image.is_empty() {
            return Some(Border { frame: self.frame.clone(), top_height: 0, flip: self.top_flip, alt: self.top_image_alt.clone(), header: self.header_h });
        }
        if self.top_image.is_empty() && self.top_image_alt.is_empty() {
            return None;
        }
        let ends = if self.top_mode >= 2 { (self.top_cap, if self.top_cap_r > 0 { self.top_cap_r } else { self.top_cap }) } else { (0, 0) };
        let across = if matches!(self.top_mode, 1 | 3) { Fill::Repeat } else { Fill::Stretch };
        let frame = Frame { image: self.top_image.clone(), slice: [ends.0, 0, ends.1, 0], out: [self.top_side, self.top_over.min(self.top_height), self.top_side, 0], across, ..Default::default() };
        Some(Border { frame, top_height: self.top_height, flip: self.top_flip, alt: self.top_image_alt.clone(), header: self.header_h })
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Built-in themes first, then your own, by name.
pub fn load_all() -> Vec<Theme> {
    let mut all = Theme::builtins();
    let mut mine: Vec<Theme> = vec![];
    if let Ok(rd) = std::fs::read_dir(themes_dir()) {
        for e in rd.flatten() {
            let mut p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase());
            match ext.as_deref() {
                Some("btheme") => {}
                // Older versions used ".theme", which Windows uses for its own themes: move the file.
                Some("theme") => {
                    let new = p.with_extension("btheme");
                    if new.exists() {
                        continue;
                    }
                    if std::fs::rename(&p, &new).is_err() {
                        continue;
                    }
                    p = new;
                }
                _ => continue,
            }
            let id = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if let (true, Ok(t)) = (safe_id(&id), std::fs::read_to_string(&p)) {
                let mut t = Theme::parse(&id, &t);
                t.fix_old_colour();
                mine.push(t);
            }
        }
    }
    mine.sort_by_key(|a| a.name.to_lowercase());
    all.extend(mine);
    all
}

/// Save one of your own themes into the library.
pub fn save_user(t: &Theme) -> Result<(), String> {
    if t.builtin || !safe_id(&t.id) {
        return Err("built-in themes cannot be changed; save a copy instead".into());
    }
    std::fs::write(themes_dir().join(format!("{}.btheme", t.id)), t.to_text()).map_err(|e| e.to_string())
}

pub fn delete_user(id: &str) {
    if safe_id(id) && !BUILTIN_IDS.contains(&id) {
        let _ = std::fs::remove_file(themes_dir().join(format!("{id}.btheme")));
        let _ = std::fs::remove_file(themes_dir().join(format!("{id}.theme")));
        remove_unused_pictures(&themes_dir(), id);
    }
}

/// Remove the pictures that came with the imported theme `id`, unless another theme (a copy saved
/// from it) still uses one of them.
fn remove_unused_pictures(themes: &Path, id: &str) {
    let dir = themes.join("pictures").join(id);
    if !dir.is_dir() {
        return;
    }
    let shown = dir.display().to_string();
    let used = std::fs::read_dir(themes).map(|rd| rd.flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains(&shown)))).unwrap_or(true);
    if !used {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Read a `.btheme` file someone sent you (a `.theme` from an older version works too) and add it to the library (with a new id).
pub fn import(path: &Path) -> Result<Theme, String> {
    // A theme with its pictures is a few megabytes at most; anything far bigger is not one.
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > 80 * 1024 * 1024 {
        return Err("that file is too big to be a Bounds theme".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // The "import-" start of the id is what files it under Imported in the library.
    import_as(&format!("import-{}", new_id(&stem)), &text)
}

/// Add a theme to the library under an id, from the text of its file.
pub fn import_as(id: &str, text: &str) -> Result<Theme, String> {
    if !text.contains("name=") {
        return Err("that does not look like a Bounds theme".into());
    }
    if !safe_id(id) || BUILTIN_IDS.contains(&id) {
        return Err("the theme has no usable id".into());
    }
    let mut t = Theme::parse(id, text);
    t.builtin = false;
    let dir = pictures_dir(id);
    unpack_pictures(&mut t, text, &dir);
    // A file from someone else may name a picture on another computer, and Windows would sign in there to look for it.
    drop_pictures(&mut t, |p| on_this_pc(p, &dir));
    save_user(&t)?;
    Ok(t)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=') {
        let v = B64.iter().position(|&x| x == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The theme's pictures (body, title bar, decorative top and its drop-down twin, border), by field name.
fn picture_fields(t: &mut Theme) -> [(&'static str, &mut String); 5] {
    [("frame_image", &mut t.frame.image), ("image", &mut t.image), ("header_image", &mut t.header_image), ("top_image", &mut t.top_image), ("top_image_alt", &mut t.top_image_alt)]
}

/// Where the pictures of an imported theme are.
pub fn pictures_dir(id: &str) -> PathBuf {
    themes_dir().join("pictures").join(id)
}

/// Not a path to another computer. (Unless the themes folder itself is on one, as in some companies.)
fn on_this_pc(p: &str, dir: &Path) -> bool {
    !p.trim_start().starts_with(['\\', '/']) || Path::new(p).starts_with(dir)
}

/// Take the pictures out of a theme that it is not to have.
pub fn drop_pictures(t: &mut Theme, keep: impl Fn(&str) -> bool) {
    for (_, p) in picture_fields(t) {
        if !keep(p) {
            p.clear();
        }
    }
}

/// The pictures a theme uses that are no longer on this computer.
pub fn missing_pictures(t: &Theme) -> Vec<String> {
    let mut c = t.clone();
    picture_fields(&mut c).into_iter().filter(|(_, p)| !p.is_empty() && !Path::new(p.as_str()).exists()).map(|(_, p)| Path::new(p.as_str()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone())).collect()
}

/// Write a theme to a file to share it. Its pictures go inside the file, so the theme looks the same on
/// another computer (a picture that cannot be read is left out, and the theme keeps working without it).
pub fn export(t: &Theme, path: &Path) -> Result<(), String> {
    std::fs::write(path, export_text(t)).map_err(|e| e.to_string())
}

/// The text of a theme's file, its pictures included.
pub fn export_text(t: &Theme) -> String {
    const MAX_PICTURE: u64 = 12 * 1024 * 1024;
    let mut copy = t.clone();
    let mut embeds = String::new();
    for (field, p) in picture_fields(&mut copy) {
        if p.is_empty() {
            continue;
        }
        let src = PathBuf::from(p.as_str());
        let ok = std::fs::metadata(&src).map(|m| m.len() <= MAX_PICTURE).unwrap_or(false);
        match (ok, std::fs::read(&src)) {
            (true, Ok(bytes)) => {
                let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "picture.png".into());
                embeds.push_str(&format!("embed_{field}={}|{}\n", one_line(&name).replace('|', "_"), b64_encode(&bytes)));
                *p = name;
            }
            _ => p.clear(),
        }
    }
    copy.to_text() + &embeds
}

/// Put the pictures a shared theme carries into this computer's theme folder and point the theme at them.
fn unpack_pictures(t: &mut Theme, text: &str, dir: &Path) {
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("embed_") else { continue };
        let Some((field, val)) = rest.split_once('=') else { continue };
        let Some((name, data)) = val.split_once('|') else { continue };
        // A file name only: nothing from the file may place a picture anywhere else.
        let name: String = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Pictures only: a theme file must not be able to put any other kind of file on this computer.
        let picture = Path::new(&name).extension().and_then(|x| x.to_str()).is_some_and(|x| ["png", "jpg", "jpeg", "bmp", "gif"].contains(&x.to_ascii_lowercase().as_str()));
        if name.is_empty() || name.starts_with('.') || name.contains(':') || !picture {
            continue;
        }
        let Some(bytes) = b64_decode(data) else { continue };
        if std::fs::create_dir_all(dir).is_err() {
            continue;
        }
        let out = dir.join(&name);
        if std::fs::write(&out, bytes).is_err() {
            continue;
        }
        let out = out.display().to_string();
        for (f, p) in picture_fields(t) {
            if f == field {
                *p = out.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_from_someone_else_reaches_no_other_computer() {
        let mut t = Theme::parse("import-x", "name=x\nimage=\\\\server\\share\\a.png\nheader_image=//server/share/a.png\ntop_image=C:\\Pictures\\a.png\n");
        assert!(t.image.starts_with("\\\\server") && t.header_image.starts_with("//server"));
        drop_pictures(&mut t, |p| on_this_pc(p, Path::new("C:\\Themes\\pictures\\x")));
        assert_eq!((t.image.as_str(), t.header_image.as_str(), t.top_image.as_str()), ("", "", "C:\\Pictures\\a.png"));
        assert!(on_this_pc("\\\\files\\me\\Bounds\\themes\\pictures\\x\\a.png", Path::new("\\\\files\\me\\Bounds\\themes\\pictures\\x")));
        assert!(!on_this_pc("\\\\?\\UNC\\server\\a.png", Path::new("C:\\x")));
    }

    #[test]
    fn the_themes_on_the_website_load() {
        let dir = std::env::temp_dir().join(format!("bounds-site-themes-{}", std::process::id()));
        let mut n = 0;
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/site/themes")).unwrap().flatten() {
            let id = f.path().file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(f.path()).unwrap();
            let mut t = Theme::parse(&id, &text);
            unpack_pictures(&mut t, &text, &dir.join(&id));
            assert!(!t.name.is_empty() && !t.description.is_empty() && t.description.chars().count() <= 160, "{id}");
            assert_eq!(text.contains("embed_frame_image="), Path::new(&t.frame.image).is_file(), "{id}");
            // Each setting is one Bounds knows, so a slip in a name does not go unnoticed.
            let known = t.to_text();
            for key in text.lines().filter_map(|l| l.split_once('=')).map(|(k, _)| k).filter(|k| !k.starts_with("embed_")) {
                assert!(known.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| k == key)), "{id}: {key}");
            }
            n += 1;
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(n >= 8);
    }

    #[test]
    fn everything_the_border_editor_sets_is_kept() {
        let mut t = Theme::blank("mine");
        t.frame = Frame { image: "a.png".into(), slice: [11, 22, 33, 44], out: [1, 2, 3, 4], size: 55, across: Fill::Fit, down: Fill::Repeat, lap: [5, 6], middle: true, bar: 7, rule: 9 };
        (t.top_flip, t.top_image_alt) = (2, "b.png".into());
        (t.description, t.buttons_in) = ("A line about it, with = and #".into(), [8, 9]);
        let back = Theme::parse("mine", &t.to_text());
        assert_eq!((&back.description, back.buttons_in), (&t.description, [8, 9]));
        assert_eq!((&back.frame, back.top_flip, &back.top_image_alt), (&t.frame, 2, &t.top_image_alt));
    }

    #[test]
    fn a_top_can_be_the_title_bar() {
        let mut t = Theme::blank("mine");
        // 20 rows above the bound, 10 rows for the title bar and 2 rows that lie on the body; no other sides.
        t.frame = Frame { image: "a.png".into(), slice: [10, 32, 10, 0], out: [2, 20, 2, 0], size: 100, bar: 10, ..Default::default() };
        t.top_flip = 1;
        let src = Pic { px: (0..1200).map(|i| 0xFF000000 | (i as u32 / 30)).collect(), w: 30, h: 40 };
        let b = t.border().unwrap();
        assert!(b.covers_bar());
        for dpi in [96, 144] {
            let bar = t.header_h * dpi / 96;
            let art = b.art(&src, dpi, false).unwrap();
            // Whatever the picture's scale, its rows are exactly the title bar's height, also on a narrow bound.
            for (w, narrow) in [(200, false), (14, true)] {
                let (p, _, oy) = art.whole(w, 100);
                let row = |y: i32| p.px[((oy + y) * p.w + p.w / 2) as usize];
                // (Made smaller, neighbouring rows run into each other a little.)
                assert!(row(0) & 255 == 20 && (29..=29 + narrow as u32).contains(&(row(bar - 1) & 255)), "{dpi} {narrow}");
                assert!((30..32).contains(&(row(bar) & 255)));
                assert!(narrow || row(bar + 4) == 0);
            }
            // The title bar hidden: the picture stays where it was, so all of it but its last rows is above the body.
            let bare = b.art(&src, dpi, false).unwrap().above_body();
            assert_eq!(bare.whole(200, 100).2, art.whole(200, 100).2 + bar);
            // A drop-down: only that part, right way up, at the bottom, and nothing above.
            let low = b.art(&src, dpi, true).unwrap();
            let (p, _, oy) = low.whole(200, 100);
            let at = |y: i32| p.px[(y * p.w + p.w / 2) as usize];
            assert_eq!((oy, p.h, at(100 - bar) & 255, at(99) & 255, at(100 - bar - 1)), (0, 100, 20, 29, 0));
        }
        t.frame.bar = 0;
        assert!(!t.border().unwrap().covers_bar());
    }

    #[test]
    fn a_border_can_have_its_own_drop_down_picture() {
        let mut t = Theme::blank("mine");
        t.frame = Frame { image: "a.png".into(), slice: [10, 12, 10, 8], out: [2, 9, 2, 1], size: 100, ..Default::default() };
        t.top_flip = 2;
        // Every row its own colour, to see which part of the picture ends up where.
        let src = Pic { px: (0..900).map(|i| 0xFF000000 | (i as u32 / 30)).collect(), w: 30, h: 30 };
        // None chosen yet: the one picture, upside down.
        let b = t.border().unwrap();
        assert_eq!((b.picture(true), b.art(&src, 96, true).unwrap().cut), ("a.png", [10, 8, 10, 12]));
        t.top_image_alt = "b.png".into();
        let b = t.border().unwrap();
        assert_eq!((b.picture(false), b.picture(true)), ("a.png", "b.png"));
        // Cut with the same numbers, top and bottom swapped; the picture itself is not turned.
        let hung = b.art(&src, 96, true).unwrap();
        assert_eq!((hung.cut, hung.out), ([10, 8, 10, 12], [2, 1, 2, 9]));
        assert_eq!(b.art(&src, 96, false).unwrap().cut, [10, 12, 10, 8]);
        let (w, _, _) = hung.whole(60, 60);
        let row = |y: i32| w.px[(y * w.w) as usize] & 255;
        assert_eq!((row(0), row(7), row(w.h - 12), row(w.h - 1)), (0, 7, 18, 29));
        assert_ne!(b.key(96, true), b.key(96, false));
    }

    #[test]
    fn a_theme_file_can_only_unpack_pictures() {
        let dir = std::env::temp_dir().join(format!("bounds-unpack-test-{}", std::process::id()));
        let data = b64_encode(b"not a picture");
        let text = format!("name=x\nembed_image=run.exe|{data}\nembed_header_image=..|{data}\nembed_top_image=a.png:hidden|{data}\nembed_top_image_alt=../../up.png|{data}\n");
        let mut t = Theme::parse("import-x", &text);
        unpack_pictures(&mut t, &text, &dir);
        assert!(t.image.is_empty() && t.header_image.is_empty() && t.top_image.is_empty());
        // A path in the name is cut down to the file name, inside the folder.
        assert_eq!(Path::new(&t.top_image_alt), dir.join("up.png"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pictures_go_with_their_theme_unless_another_uses_them() {
        let root = std::env::temp_dir().join(format!("bounds-pictures-test-{}", std::process::id()));
        let pics = root.join("pictures").join("import-a");
        std::fs::create_dir_all(&pics).unwrap();
        std::fs::write(root.join("copy.btheme"), format!("image={}\n", pics.join("p.png").display())).unwrap();
        remove_unused_pictures(&root, "import-a");
        assert!(pics.exists(), "a copy still uses the picture");
        std::fs::remove_file(root.join("copy.btheme")).unwrap();
        remove_unused_pictures(&root, "import-a");
        assert!(!pics.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn base64_round_trips() {
        for data in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0u8, 255, 128, 7, 9, 200, 1][..]] {
            assert_eq!(b64_decode(&b64_encode(data)).unwrap(), data);
        }
        assert_eq!(b64_encode(b"Man"), "TWFu");
        assert_eq!(b64_encode(b"Ma"), "TWE=");
    }

    #[test]
    fn a_shared_theme_carries_its_pictures() {
        let dir = std::env::temp_dir().join(format!("bounds-theme-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pic = dir.join("leaf.png");
        std::fs::write(&pic, [137u8, 80, 78, 71, 1, 2, 3, 4, 5]).unwrap();
        let mut t = Theme::blank("Leafy");
        t.top_image = pic.display().to_string();
        t.image = dir.join("gone.png").display().to_string(); // a picture that is not there
        let file = dir.join("leafy.btheme");
        export(&t, &file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("embed_top_image=leaf.png|"));
        assert!(!text.contains(&dir.display().to_string()), "the file must not carry this computer's folders");
        // Reading it back unpacks the picture next to the theme library and points the theme at it.
        let mut back = Theme::parse("import-test", &text);
        unpack_pictures(&mut back, &text, &dir.join("unpacked"));
        let got = std::fs::read(&back.top_image).unwrap();
        assert_eq!(got, [137u8, 80, 78, 71, 1, 2, 3, 4, 5]);
        assert!(back.image.is_empty());
        assert!(missing_pictures(&back).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtin_ids_match_the_themes() {
        let b = Theme::builtins();
        // The numbered ones come first, in order; newer built-ins follow them.
        assert!(b.len() >= BUILTIN_IDS.len());
        for (t, id) in b.iter().zip(BUILTIN_IDS.iter()) {
            assert_eq!(&t.id, id);
        }
    }

    #[test]
    fn every_built_in_skin_shares_one_bar_height_and_roundness() {
        for t in Theme::builtins() {
            let radius = if t.border().is_some() { 0 } else { DEFAULT_RADIUS };
            assert_eq!((t.header_h, t.radius), (DEFAULT_HEADER_H, radius), "{}", t.id);
        }
        let n = Theme::blank("New");
        assert_eq!((n.header_h, n.radius), (27, 4));
    }

    #[test]
    fn decorative_themes_are_whole_and_readable() {
        let all = Theme::builtins();
        let mut ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "two themes share an id");
        let decor: Vec<&Theme> = all.iter().filter(|t| category(t) == 1).collect();
        assert_eq!(decor.len(), DECOR.len());
        let lum = |x: u32| 0.299 * ((x >> 16) & 255) as f32 + 0.587 * ((x >> 8) & 255) as f32 + 0.114 * (x & 255) as f32;
        for t in decor {
            assert!(safe_id(&t.id) && !t.name.is_empty() && t.name != t.id, "{}", t.id);
            for under in [t.body, t.band, t.sel] {
                assert!((lum(t.text) - lum(under)).abs() > 90.0, "{}: text too close to what is under it", t.id);
            }
            let f = &t.frame;
            assert!(f.image.ends_with(&format!("{}.png", t.id)) && f.size == 40, "{}", t.id);
            for i in 0..4 {
                assert!(f.out[i] <= f.slice[i], "{}: side {i} sticks out further than it is wide", t.id);
            }
            // On a top that is the title bar, either the text's or the body's colour is used: one light, one dark.
            if t.border().unwrap().covers_bar() {
                assert!((lum(t.text) > 128.0) != (lum(t.body) > 128.0), "{}: text and body are both light or both dark", t.id);
            }
            assert!(t.buttons_in.iter().all(|v| (0..=50).contains(v)), "{}", t.id);
            assert!(t.border().unwrap().overhang(96).iter().all(|v| (0..=110).contains(v)), "{}", t.id);
        }
    }

    #[test]
    fn every_built_in_skin_uses_the_default_title_font() {
        for t in Theme::builtins() {
            // Two short lines at most under its name in the library.
            assert!((10..=60).contains(&t.description.chars().count()), "{}: {}", t.id, t.description);
            assert_eq!(t.title_font, DEFAULT_TITLE_FONT, "{}", t.id);
            assert_eq!(t.title_size, 12, "{}", t.id);
            assert!(!t.title_bold, "{}", t.id);
        }
    }

    #[test]
    fn a_colour_makes_a_readable_whole_look() {
        for (name, c) in QUICK_COLOURS {
            let t = Theme::quick(c);
            // Text must stand clear of the body, in both the light and the dark cases.
            let lum = |x: u32| 0.299 * ((x >> 16) & 255) as f32 + 0.587 * ((x >> 8) & 255) as f32 + 0.114 * (x & 255) as f32;
            assert!((lum(t.text) - lum(t.body)).abs() > 90.0, "{name}: text too close to the body");
            assert!(t.id.starts_with("colour-") && safe_id(&t.id));
            assert_eq!(t.shadow, lum(t.text) > lum(t.body), "{name}: a black shadow only helps light names");
            // The same look as an older version saved it.
            let mut old = Theme { shadow: true, ..t.clone() };
            old.fix_old_colour();
            assert_eq!(old.shadow, t.shadow, "{name}");
        }
    }

    /// Writes every quick colour as a theme file into the folder named by BOUNDS_DUMP_THEMES (to look at them).
    #[test]
    #[ignore]
    fn dump_quick_colours() {
        let Some(dir) = std::env::var_os("BOUNDS_DUMP_THEMES") else { return };
        for (_, c) in QUICK_COLOURS {
            let t = Theme::quick(c);
            std::fs::write(std::path::Path::new(&dir).join(format!("{}.btheme", t.id)), t.to_text()).unwrap();
        }
    }

    #[test]
    fn a_theme_survives_a_round_trip() {
        let mut t = Theme::blank("My look");
        t.body = 0x123456;
        t.gradient = true;
        t.radius = 20;
        t.title_font = "Segoe UI".into();
        t.image = "C:\\pics\\a.png".into();
        let back = Theme::parse(&t.id, &t.to_text());
        assert_eq!(back, Theme { builtin: false, ..t });
    }

    #[test]
    fn ids_are_file_safe() {
        assert!(safe_id("my-look-1a2b"));
        assert!(!safe_id("..\\evil"));
        assert!(!safe_id("a/b"));
    }
}

#[cfg(test)]
mod opac_tests {
    use super::*;

    #[test]
    fn colour_opacity_blends_over_the_body() {
        let mut t = Theme::builtins().remove(0);
        t.body = 0x000000;
        t.text = 0xffffff;
        t.opac[3] = 128;
        let c = t.solid(3);
        assert!((0x7f..=0x81).contains(&(c & 0xFF)));
        let back = Theme::parse("x", &t.to_text());
        assert_eq!(back.opac[3], 128);
    }
}

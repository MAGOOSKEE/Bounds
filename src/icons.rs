//! Icons, filled at the size they are shown in. `build.rs` turns the SVG files into outlines (see `outlines` there
//! for the format). An icon can have parts in a second colour.
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;

macro_rules! icon {
    ($file:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $file, ".icon"))
    };
}
pub static MENU: &[u8] = icon!("menu");
pub static CLOSE: &[u8] = icon!("close");
pub static UP: &[u8] = icon!("arrow_upward");
pub static CHEVRON: &[u8] = icon!("chevron_right");
pub static LOCK: &[u8] = icon!("lock");
pub static FOLDER: &[u8] = icon!("folder");
// Drawn for Bounds (not Material Symbols): the lines of the Create menu.
pub static BOUND: &[u8] = icon!("bound");
pub static WIDGET: &[u8] = icon!("widget");
pub static CLOCK: &[u8] = icon!("clock");
pub static CALENDAR: &[u8] = icon!("calendar");
pub static NOTE: &[u8] = icon!("note");
pub static SYSTEM: &[u8] = icon!("system");
pub static MUSIC: &[u8] = icon!("music");
pub static CUSTOM: &[u8] = icon!("custom");
pub static ADD: &[u8] = icon!("add");
pub static SEARCH: &[u8] = icon!("search");

/// Those a widget can use, by name and in that order. (Also drawn for Bounds.)
static WIDGETS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/widget_icons.rs"));

pub fn named(name: &str) -> Option<&'static [u8]> {
    WIDGETS.binary_search_by(|x| x.0.cmp(name)).ok().map(|i| WIDGETS[i].1)
}

/// How many lines each row of pixels is looked at in.
const FINE: usize = 8;

/// From the top of an edge to its foot, and 1 if it was drawn that way (-1: upwards).
type Edge = (f32, f32, f32, f32, i32);

fn edge(a: (f32, f32), b: (f32, f32)) -> Option<Edge> {
    match a.1.partial_cmp(&b.1)? {
        std::cmp::Ordering::Less => Some((a.0, a.1, b.0, b.1, 1)),
        std::cmp::Ordering::Greater => Some((b.0, b.1, a.0, a.1, -1)),
        std::cmp::Ordering::Equal => None,
    }
}

/// How much of each pixel, `w` in a row and `h` rows of them, lies within the edges.
fn within(edges: &[Edge], even_odd: bool, w: usize, h: usize) -> Vec<f32> {
    let mut part = vec![0f32; w * h];
    let mut cross: Vec<(f32, i32)> = vec![];
    for line in 0..h * FINE {
        let y = (line as f32 + 0.5) / FINE as f32;
        cross.clear();
        cross.extend(edges.iter().filter(|e| e.1 <= y && y < e.3).map(|e| (e.0 + (y - e.1) / (e.3 - e.1) * (e.2 - e.0), e.4)));
        cross.sort_by(|a, b| a.0.total_cmp(&b.0));
        let row = &mut part[line / FINE * w..][..w];
        let mut turns = 0;
        for p in cross.windows(2) {
            turns += p[0].1;
            if if even_odd { turns & 1 == 0 } else { turns == 0 } {
                continue;
            }
            let (from, to) = (p[0].0.max(0.0), p[1].0.min(w as f32));
            let mut x = from as usize;
            while (x as f32) < to {
                row[x] += (to.min(x as f32 + 1.0) - from.max(x as f32)) / FINE as f32;
                x += 1;
            }
        }
    }
    part
}

/// The same for a shape from corner to corner, and back to the first.
pub fn cover_shape(corners: &[(f32, f32)], w: usize, h: usize) -> Vec<f32> {
    let edges: Vec<Edge> = (0..corners.len()).filter_map(|i| edge(corners[i], corners[(i + 1) % corners.len()])).collect();
    within(&edges, false, w, h)
}

/// How much of each pixel of a square `side` pixels wide an icon covers: the parts in its first colour, and those in
/// its second.
pub fn cover(icon: &[u8], side: usize) -> [Vec<f32>; 2] {
    let k = side as f32 / 24.0 / 1024.0;
    let mut out = [vec![0f32; side * side], vec![0f32; side * side]];
    let word = |i: usize| i16::from_le_bytes([icon[i], icon[i + 1]]);
    let mut at = 0;
    while at + 2 <= icon.len() {
        let (how, lines) = (icon[at], icon[at + 1]);
        at += 2;
        let mut edges: Vec<Edge> = vec![];
        for _ in 0..lines {
            let n = word(at) as usize;
            at += 2;
            let corner = |i: usize| (word(at + i % n * 4) as f32 * k, word(at + i % n * 4 + 2) as f32 * k);
            edges.extend((0..n).filter_map(|i| edge(corner(i), corner(i + 1))));
            at += n * 4;
        }
        let part = within(&edges, how & 2 != 0, side, side);
        for (o, p) in out[(how & 1) as usize].iter_mut().zip(part) {
            *o = 1.0 - (1.0 - *o) * (1.0 - p.min(1.0));
        }
    }
    out
}

/// Draw an icon in the middle of `r`, `pct` percent of its smaller side large.
pub fn draw(dc: HDC, icon: &[u8], r: &RECT, color: COLORREF, pct: i32) {
    draw_two(dc, icon, r, color, color, pct);
}

/// The same with a colour for its second parts.
pub fn draw_two(dc: HDC, icon: &[u8], r: &RECT, color: COLORREF, second: COLORREF, pct: i32) {
    let side = ((r.right - r.left).min(r.bottom - r.top) * pct / 100).clamp(6, 2000);
    let (x, y) = (r.left + ((r.right - r.left) - side) / 2, r.top + ((r.bottom - r.top) - side) / 2);
    let [a, b] = cover(icon, side as usize);
    let part = |c: COLORREF, s: u32| ((c.0 >> s) & 0xFF) as f32;
    // (Premultiplied, and BGRA where a COLORREF is RGB.)
    let px: Vec<u32> = a.iter().zip(&b).map(|(a, b)| {
        let a = a * (1.0 - b);
        let mix = |s: u32| (part(color, s) * a + part(second, s) * b).round() as u32;
        (((a + b) * 255.0).round() as u32) << 24 | mix(0) << 16 | mix(8) << 8 | mix(16)
    }).collect();
    blit_argb(dc, x, y, side, side, &px);
}

/// A perfectly round pill (a capsule with semicircular ends), anti-aliased, filling `r`.
pub fn pill(dc: HDC, r: &RECT, color: COLORREF, alpha: u32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w < 2 || h < 2 {
        return;
    }
    let (cr, cg, cb) = ((color.0 & 0xFF) as f32, ((color.0 >> 8) & 0xFF) as f32, ((color.0 >> 16) & 0xFF) as f32);
    let rad = (w.min(h) as f32) / 2.0;
    let (cx, y0, y1) = (w as f32 / 2.0, rad, h as f32 - rad);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            // Distance from this pixel centre to the capsule's centre line.
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cy = fy.clamp(y0, y1.max(y0));
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let cov = (rad + 0.5 - d).clamp(0.0, 1.0);
            let a = cov * alpha as f32 / 255.0;
            let (ai, rr, gg, bb) = ((a * 255.0) as u32, (cr * a) as u32, (cg * a) as u32, (cb * a) as u32);
            px[(y * w + x) as usize] = (ai << 24) | (rr << 16) | (gg << 8) | bb;
        }
    }
    blit_argb(dc, r.left, r.top, w, h, &px);
}

/// A translucent rectangle.
pub fn fill_alpha(dc: HDC, r: &RECT, color: COLORREF, alpha: u32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w < 1 || h < 1 {
        return;
    }
    let a = alpha;
    let (cr, cg, cb) = (color.0 & 0xFF, (color.0 >> 8) & 0xFF, (color.0 >> 16) & 0xFF);
    let px = vec![(a << 24) | ((cr * a / 255) << 16) | ((cg * a / 255) << 8) | (cb * a / 255); (w * h) as usize];
    blit_argb(dc, r.left, r.top, w, h, &px);
}

pub fn blit_argb(dc: HDC, x: i32, y: i32, w: i32, h: i32, px: &[u32]) {
    unsafe {
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
            let mem = CreateCompatibleDC(Some(dc));
            let old = SelectObject(mem, bmp.into());
            let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            let _ = AlphaBlend(dc, x, y, w, h, mem, 0, 0, w, h, bf);
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
        let _ = DeleteObject(bmp.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square from 6 to 18 of 24, and a smaller one in it that is left out by the even-odd rule only.
    fn square(how: u8) -> Vec<u8> {
        let mut v = vec![how, 2];
        for (a, b) in [(6i16, 18i16), (10, 14)] {
            v.extend(4i16.to_le_bytes());
            for (x, y) in [(a, a), (b, a), (b, b), (a, b)] {
                v.extend((x * 1024).to_le_bytes());
                v.extend((y * 1024).to_le_bytes());
            }
        }
        v
    }

    #[test]
    fn outlines_are_filled_right() {
        let sum = |v: &[f32]| v.iter().sum::<f32>();
        let [a, b] = cover(&square(0), 24);
        assert!((sum(&a) - 144.0).abs() < 0.01 && sum(&b) == 0.0);
        let [a, b] = cover(&square(3), 24);
        assert!((sum(&b) - 128.0).abs() < 0.01 && sum(&a) == 0.0);
        // At another size the edges fall inside pixels: 4.5 to 13.5 of 18.
        let [a, _] = cover(&square(0), 18);
        assert!((sum(&a) - 81.0).abs() < 0.01);
        assert!((a[4 * 18 + 9] - 0.5).abs() < 0.01 && (a[4 * 18 + 4] - 0.25).abs() < 0.01);
    }

    /// Every icon there is can be drawn, stays inside its square, and has something in it.
    #[test]
    fn every_icon_draws() {
        let names: Vec<&str> = WIDGETS.iter().map(|w| w.0).collect();
        assert_eq!(names, bounds_core::script::ICONS);
        for (name, icon) in WIDGETS.iter().copied().chain([("menu", MENU), ("folder", FOLDER), ("widget", WIDGET), ("custom", CUSTOM)]) {
            let [a, b] = cover(icon, 48);
            let full = a.iter().chain(&b).sum::<f32>() / (48.0 * 48.0);
            assert!((0.02..0.6).contains(&full), "{name} covers {full}");
            assert!((0..48).all(|i| [i, 47 * 48 + i, i * 48, i * 48 + 47].iter().all(|p| a[*p] + b[*p] < 0.6)), "{name} touches the edge");
        }
        assert!(named("sun").is_some() && named("nothing").is_none());
    }
}

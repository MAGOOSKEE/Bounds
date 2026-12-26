//! The pictures of custom widgets. Each is read and made to the size it is drawn in by a thread of its own, which ends
//! when it has nothing left to do: however large a photo is, the desktop does not wait for it.
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use bounds_core::pack::{self, Source};
use windows::Win32::Graphics::Imaging::*;

use super::*;

/// A picture's name, and how wide and high it is drawn, in pixels of the screen.
pub(crate) type Key = (String, i32, i32);

/// A picture in the size it is drawn in: premultiplied blue, green, red and opacity, the top row first.
pub(crate) struct Drawn {
    px: Vec<u32>,
    w: i32,
    h: i32,
}

/// Not one of its own, but the cover of what is playing.
pub(crate) fn is_cover(key: &Key) -> bool {
    key.0.starts_with(bounds_core::script::COVER)
}

struct Ask {
    widget: String,
    file: String,
    key: Key,
}

/// The number of the widget that asked, the picture, and what became of it.
pub(crate) type Came = (String, Key, Option<Arc<Drawn>>);

#[derive(Default)]
struct Queue {
    asked: VecDeque<Ask>,
    works: bool,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { asked: VecDeque::new(), works: false });
static CAME: Mutex<Vec<Came>> = Mutex::new(Vec::new());

/// Get these pictures for a widget. What it asked for before and has not got yet is no longer wanted: while a widget is
/// made larger, only the last size counts.
pub(crate) fn ask(widget: &str, file: &str, keys: Vec<Key>) {
    let Ok(mut q) = QUEUE.lock() else { return };
    q.asked.retain(|a| a.widget != widget);
    q.asked.extend(keys.into_iter().map(|key| Ask { widget: widget.into(), file: file.into(), key }));
    if !q.works && !q.asked.is_empty() {
        q.works = true;
        std::thread::spawn(work);
    }
}

/// What has come since the last time.
pub(crate) fn came() -> Vec<Came> {
    CAME.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
}

fn work() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // (The last widget stays open: its next picture is most likely in the same file.)
    let mut open: Option<(String, Option<Source>)> = None;
    loop {
        let next = QUEUE.lock().ok().and_then(|mut q| {
            let a = q.asked.pop_front();
            q.works = a.is_some();
            a
        });
        let Some(a) = next else { break };
        let made = if is_cover(&a.key) {
            playing::cover_in(&a.key.0, a.key.1, a.key.2)
        } else {
            if open.as_ref().is_none_or(|o| o.0 != a.file) {
                open = Some((a.file.clone(), Source::open(&bounds_core::script::folder(), &a.file)));
            }
            let source = open.as_ref().and_then(|o| o.1.as_ref());
            source.and_then(|s| s.picture(&a.key.0).ok()).and_then(|d| make(&d, a.key.1, a.key.2))
        };
        if let Ok(mut l) = CAME.lock() {
            l.push((a.widget, a.key, made.map(Arc::new)));
        }
        post_ctl(custom::WM_WIDGET_DATA, 0, LPARAM(0));
    }
    drop(open);
    unsafe { CoUninitialize() };
}

fn factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

fn converted(f: &IWICImagingFactory, from: &IWICBitmapSource, to: &windows::core::GUID) -> Option<IWICBitmapSource> {
    unsafe {
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(from, to, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        c.cast().ok()
    }
}

/// The middle of a picture that has the shape of `w` x `h`, in that size.
fn scaled(f: &IWICImagingFactory, frame: &IWICBitmapSource, solid: bool, (pw, ph): (u32, u32), (w, h): (i32, i32)) -> Option<Vec<u32>> {
    let (w, h) = (w.max(1) as u64, h.max(1) as u64);
    let (cw, ch) = if pw as u64 * h > ph as u64 * w { ((ph as u64 * w / h).max(1), ph as u64) } else { (pw as u64, (pw as u64 * h / w).max(1)) };
    unsafe {
        // See-through parts are taken into account before it is made smaller, or their hidden colour would show at the edges.
        // (A photo has none, and is made smaller much sooner before anything else is done with it.)
        let mut s = if solid { frame.clone() } else { converted(f, frame, &GUID_WICPixelFormat32bppPBGRA)? };
        if (cw, ch) != (pw as u64, ph as u64) {
            let clip = f.CreateBitmapClipper().ok()?;
            clip.Initialize(&s, &WICRect { X: ((pw as u64 - cw) / 2) as i32, Y: ((ph as u64 - ch) / 2) as i32, Width: cw as i32, Height: ch as i32 }).ok()?;
            s = clip.cast().ok()?;
        }
        if (cw, ch) != (w, h) {
            let scaler = f.CreateBitmapScaler().ok()?;
            scaler.Initialize(&s, w as u32, h as u32, WICBitmapInterpolationModeFant).ok()?;
            s = scaler.cast().ok()?;
        }
        if solid {
            s = converted(f, &s, &GUID_WICPixelFormat32bppPBGRA)?;
        }
        let mut px = vec![0u32; (w * h) as usize];
        let bytes = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4);
        s.CopyPixels(std::ptr::null(), w as u32 * 4, bytes).ok()?;
        Some(px)
    }
}

/// Turn a photo the way the camera was held (1 to 8, see `about_picture`). `w` and `h` are what it has afterwards.
fn upright(px: Vec<u32>, w: usize, h: usize, turned: u8) -> Vec<u32> {
    if !(2..=8).contains(&turned) {
        return px;
    }
    // (How wide and high it is as the file has it.)
    let (fw, fh) = if turned >= 5 { (h, w) } else { (w, h) };
    let from = |x: usize, y: usize| match turned {
        2 => (fw - 1 - x, y),
        3 => (fw - 1 - x, fh - 1 - y),
        4 => (x, fh - 1 - y),
        5 => (y, x),
        6 => (y, fh - 1 - x),
        7 => (fw - 1 - y, fh - 1 - x),
        _ => (fw - 1 - y, x),
    };
    (0..w * h).map(|i| from(i % w, i / w)).map(|(x, y)| px[y * fw + x]).collect()
}

/// A picture made to fill `w` x `h`.
fn make(d: &[u8], w: i32, h: i32) -> Option<Drawn> {
    let (pw, ph, turned) = pack::about_picture(d)?;
    let f = factory()?;
    let across = turned >= 5;
    let px = unsafe {
        let stream = SHCreateMemStream(Some(d))?;
        let frame = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut fw, mut fh) = (0u32, 0u32);
        frame.GetSize(&mut fw, &mut fh).ok()?;
        // (What Windows finds has to be what was looked at and found small enough.)
        if (fw, fh) != if across { (ph, pw) } else { (pw, ph) } {
            return None;
        }
        scaled(&f, &frame.cast().ok()?, d.starts_with(&[0xFF, 0xD8]), (fw, fh), if across { (h, w) } else { (w, h) })?
    };
    Some(Drawn { px: upright(px, w.max(1) as usize, h.max(1) as usize, turned), w: w.max(1), h: h.max(1) })
}

/// The same for one whose pixels are there already.
pub(crate) fn from_pixels(px: &[u32], pw: u32, ph: u32, w: i32, h: i32) -> Option<Drawn> {
    let f = factory()?;
    let px = unsafe {
        let bytes = std::slice::from_raw_parts(px.as_ptr() as *const u8, px.len() * 4);
        let from = f.CreateBitmapFromMemory(pw, ph, &GUID_WICPixelFormat32bppPBGRA, pw * 4, bytes).ok()?;
        scaled(&f, &from.cast().ok()?, false, (pw, ph), (w, h))?
    };
    Some(Drawn { px, w: w.max(1), h: h.max(1) })
}

// ---------------------------------------------------------------- drawing

impl Drawn {
    fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        let p = self.px[(y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize];
        [0, 8, 16, 24].map(|s| (p >> s & 255) as f32)
    }

    /// The colour at a place in it, mixed from the four pixels around it.
    fn between(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (l, t) = (x.floor(), y.floor());
        let (a, b, l, t) = (x - l, y - t, l as i32, t as i32);
        let four = [(self.pixel(l, t), (1.0 - a) * (1.0 - b)), (self.pixel(l + 1, t), a * (1.0 - b)), (self.pixel(l, t + 1), (1.0 - a) * b), (self.pixel(l + 1, t + 1), a * b)];
        std::array::from_fn(|i| four.iter().map(|(c, much)| c[i] * much).sum())
    }

    /// Draw it `w` x `h` large with its middle at (`cx`, `cy`). (It can still have another size for a moment.)
    pub(crate) fn draw(&self, dc: HDC, (cx, cy): (f32, f32), (w, h): (i32, i32), round: f32, turn: f32, opacity: f32) {
        let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
        let (sin, cos) = turn.to_radians().sin_cos();
        let (reach_x, reach_y) = (hw * cos.abs() + hh * sin.abs() + 1.0, hw * sin.abs() + hh * cos.abs() + 1.0);
        let exact = turn == 0.0 && (w, h) == (self.w, self.h) && (cx - hw).fract() == 0.0 && (cy - hh).fract() == 0.0;
        let round = round.clamp(0.0, hw.min(hh));
        custom::each_pixel(dc, (cx - reach_x, cy - reach_y, cx + reach_x, cy + reach_y), |x, y, p| {
            // Where this pixel is in the picture before that was turned.
            let (dx, dy) = (x - cx, y - cy);
            let (ux, uy) = (dx * cos + dy * sin, dy * cos - dx * sin);
            let seen = opacity * if exact && round == 0.0 { (ux.abs() < hw && uy.abs() < hh) as u8 as f32 } else { rr_coverage(ux, uy, 0.0, 0.0, hw, hh, round) };
            if seen <= 0.0 {
                return;
            }
            let c = if exact { self.pixel((ux + hw) as i32, (uy + hh) as i32) } else { self.between((ux + hw) * self.w as f32 / w as f32, (uy + hh) * self.h as f32 / h as f32) };
            let under = 1.0 - c[3] / 255.0 * seen;
            let mut v = *p & 0xFF00_0000;
            for (i, c) in c[..3].iter().enumerate() {
                v |= (((*p >> (8 * i) & 255) as f32 * under + c * seen).round().min(255.0) as u32) << (8 * i);
            }
            *p = v;
        });
    }
}

// ---------------------------------------------------------------- a picture is added

/// A picture from somewhere on this PC as a widget can have it, and its name: just as it is if it can be, else written
/// anew. That is so for a photo that is too large, and for the kinds only some PCs can read, such as HEIC from a phone.
pub(crate) fn prepared(path: &Path) -> Result<(String, Vec<u8>), String> {
    const LONGEST_SIDE: [u32; 4] = [2560, 1600, 1000, 600];
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let not = |why: &str| format!("{name}: {why}");
    let size = std::fs::metadata(path).map_err(|e| not(&e.to_string()))?.len();
    if size > 100 << 20 {
        return Err(not("this file is too large."));
    }
    let data = std::fs::read(path).map_err(|e| not(&e.to_string()))?;
    let about = pack::about_picture(&data);
    if data.len() <= pack::LARGEST_PICTURE && pack::is_picture(&name) && about.is_some_and(|(w, h, _)| w as u64 * h as u64 <= pack::MOST_PIXELS) {
        return Ok((name, data));
    }
    let turned = about.map_or(1, |a| a.2);
    let made = || -> Option<(Vec<u8>, &str)> {
        let f = factory()?;
        unsafe {
            let stream = SHCreateMemStream(Some(&data))?;
            let frame = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 || w as u64 * h as u64 > 400_000_000 {
                return None;
            }
            for side in LONGEST_SIDE {
                let k = (side as f64 / w.max(h) as f64).min(1.0);
                let (tw, th) = (((w as f64 * k).round() as i32).max(1), ((h as f64 * k).round() as i32).max(1));
                let px = scaled(&f, &frame.cast().ok()?, data.starts_with(&[0xFF, 0xD8]), (w, h), (tw, th))?;
                let (tw, th) = if turned >= 5 { (th, tw) } else { (tw, th) };
                let px = upright(px, tw as usize, th as usize, turned);
                let solid = px.iter().all(|p| p >> 24 == 255);
                let out = encoded(&f, &px, tw as u32, th as u32, solid)?;
                if out.len() <= pack::LARGEST_PICTURE {
                    return Some((out, if solid { "jpg" } else { "png" }));
                }
            }
            None
        }
    };
    let (out, end) = made().ok_or(not("Windows cannot read this picture."))?;
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
    let new = format!("{stem}.{end}");
    Ok((if pack::is_picture(&new) { new } else { format!("picture.{end}") }, out))
}

/// These pixels as a JPEG, or as a PNG if some are see-through.
fn encoded(f: &IWICImagingFactory, px: &[u32], w: u32, h: u32, solid: bool) -> Option<Vec<u8>> {
    unsafe {
        let bytes = std::slice::from_raw_parts(px.as_ptr() as *const u8, px.len() * 4);
        let from = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, bytes).ok()?;
        let from = converted(f, &from.cast().ok()?, if solid { &GUID_WICPixelFormat24bppBGR } else { &GUID_WICPixelFormat32bppBGRA })?;
        let to = SHCreateMemStream(None)?;
        let enc = f.CreateEncoder(if solid { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng }, std::ptr::null()).ok()?;
        enc.Initialize(&to, WICBitmapEncoderNoCache).ok()?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).ok()?;
        let frame = frame?;
        frame.Initialize(None).ok()?;
        frame.WriteSource(&from, std::ptr::null()).ok()?;
        frame.Commit().ok()?;
        enc.Commit().ok()?;
        let mut long = 0u64;
        to.Seek(0, STREAM_SEEK_END, Some(&mut long)).ok()?;
        to.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut out = vec![0u8; long as usize];
        let mut got = 0u32;
        to.Read(out.as_mut_ptr() as *mut c_void, out.len() as u32, Some(&mut got)).ok().ok()?;
        (got as usize == out.len() && pack::about_picture(&out).is_some()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;
    const BLUE: u32 = 0xFF00_00FF;

    fn near(a: u32, b: u32) -> bool {
        [0, 8, 16, 24].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) <= 12)
    }

    #[test]
    fn a_picture_is_made_to_its_size() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let f = factory().unwrap();
        // The left half red, the right half blue.
        let px: Vec<u32> = (0..64 * 32).map(|i| if i % 64 < 32 { RED } else { BLUE }).collect();
        for solid in [true, false] {
            let file = encoded(&f, &px, 64, 32, solid).unwrap();
            assert_eq!(pack::about_picture(&file), Some((64, 32, 1)));
            let d = make(&file, 16, 8).unwrap();
            assert!(d.px.len() == 128 && near(d.px[0], RED) && near(d.px[15], BLUE), "{:x} {:x}", d.px[0], d.px[15]);
            // Filling a high place shows the middle.
            let d = make(&file, 8, 16).unwrap();
            assert!(d.px.len() == 128 && near(d.px[0], RED) && near(d.px[127], BLUE));
            assert!(make(&file[..file.len() / 3], 16, 8).is_none_or(|d| d.px.len() == 128));
        }
        assert!(make(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x02", 3, 2).is_none());
    }

    #[test]
    fn a_photo_is_turned_upright() {
        // As cameras write it: 1 2 3 over 4 5 6 in the file.
        let is = |turned, w, h, to: [u32; 6]| assert_eq!(upright(vec![1, 2, 3, 4, 5, 6], w, h, turned), to, "{turned}");
        is(1, 3, 2, [1, 2, 3, 4, 5, 6]);
        is(2, 3, 2, [3, 2, 1, 6, 5, 4]);
        is(3, 3, 2, [6, 5, 4, 3, 2, 1]);
        is(4, 3, 2, [4, 5, 6, 1, 2, 3]);
        is(5, 2, 3, [1, 4, 2, 5, 3, 6]);
        is(6, 2, 3, [4, 1, 5, 2, 6, 3]);
        is(7, 2, 3, [6, 3, 5, 2, 4, 1]);
        is(8, 2, 3, [3, 6, 2, 5, 1, 4]);
    }

    /// A photo that is too large becomes one a widget can have; one that is not stays as it is.
    #[test]
    fn a_large_picture_is_made_smaller() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let f = factory().unwrap();
        let dir = std::env::temp_dir().join(format!("bounds-prepared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // (So many pixels that their file is too large, whatever they are packed with.)
        let mut n = 1u32;
        let mut noise = |alpha: u32| -> Vec<u32> {
            (0..2000 * 1500)
                .map(|_| {
                    n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    if alpha == 255 { n >> 8 | 0xFF00_0000 } else { let g = n >> 25; alpha << 24 | g << 16 | g << 8 | g }
                })
                .collect()
        };
        let save = |name: &str, d: &[u8]| {
            std::fs::write(dir.join(name), d).unwrap();
            dir.join(name)
        };
        let small = encoded(&f, &[RED; 16], 4, 4, false).unwrap();
        assert_eq!(prepared(&save("small.png", &small)).unwrap(), ("small.png".to_string(), small.clone()));
        // An ending that a widget does not know.
        assert_eq!(prepared(&save("Photo.JFIF", &small)).unwrap().0, "Photo.jpg");
        for (px, name, ending) in [(noise(255), "Beach.png", "Beach.jpg"), (noise(128), "Glass.png", "Glass.png")] {
            let bmp: Vec<u8> = [&b"BM"[..], &[0; 8], &54u32.to_le_bytes(), &40u32.to_le_bytes(), &2000u32.to_le_bytes(), &(-1500i32).to_le_bytes(), &[1, 0, 32, 0], &[0; 24]].concat();
            let big = if ending == "Beach.jpg" { [bmp, px.iter().flat_map(|p| p.to_le_bytes()).collect()].concat() } else { encoded(&f, &px, 2000, 1500, false).unwrap() };
            assert!(big.len() > pack::LARGEST_PICTURE);
            let (new, d) = prepared(&save(name, &big)).unwrap();
            let (w, h, _) = pack::about_picture(&d).unwrap();
            assert!(new == ending && d.len() <= pack::LARGEST_PICTURE && w <= 2000 && w * 3 == h * 4, "{new} {w} x {h}");
        }
        assert!(prepared(&save("words.png", b"hello")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

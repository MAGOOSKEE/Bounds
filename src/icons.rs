//! Material Symbols (Apache 2.0) used by the bound controls, pre-rendered by build.rs as
//! 64x64 alpha masks and tinted and scaled at draw time.
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;

pub static MENU: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/menu.a8"));
pub static CLOSE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/close.a8"));
pub static UP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/arrow_upward.a8"));
pub static CHEVRON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/chevron_right.a8"));
pub static LOCK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/lock.a8"));
pub static FOLDER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/folder.a8"));
// Drawn for Bounds (not Material Symbols): the lines of the Create menu.
pub static WIDGET: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/widget.a8"));
pub static CLOCK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/clock.a8"));
pub static CALENDAR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/calendar.a8"));
pub static NOTE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/note.a8"));
pub static SYSTEM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/system.a8"));
pub static CUSTOM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/custom.a8"));
pub static ADD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/add.a8"));

const SRC: i32 = 64;

/// Draw `mask` centred in `r`, `pct` percent of the smaller side, tinted with `color`.
pub fn draw(dc: HDC, mask: &[u8], r: &RECT, color: COLORREF, pct: i32) {
    let side = ((r.right - r.left).min(r.bottom - r.top) * pct / 100).max(6);
    let (x0, y0) = (r.left + ((r.right - r.left) - side) / 2, r.top + ((r.bottom - r.top) - side) / 2);
    let (cr, cg, cb) = (color.0 & 0xFF, (color.0 >> 8) & 0xFF, (color.0 >> 16) & 0xFF);
    let mut px = vec![0u32; (side * side) as usize];
    for y in 0..side {
        for x in 0..side {
            // Average the source pixels that fall under this destination pixel.
            let (sx0, sx1) = (x * SRC / side, ((x + 1) * SRC / side).max(x * SRC / side + 1).min(SRC));
            let (sy0, sy1) = (y * SRC / side, ((y + 1) * SRC / side).max(y * SRC / side + 1).min(SRC));
            let (mut sum, mut cnt) = (0u32, 0u32);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    sum += mask[(sy * SRC + sx) as usize] as u32;
                    cnt += 1;
                }
            }
            let a = if cnt == 0 { 0 } else { sum / cnt };
            // Premultiplied BGRA for AlphaBlend.
            px[(y * side + x) as usize] = (a << 24) | ((cr * a / 255) << 16) | ((cg * a / 255) << 8) | (cb * a / 255);
        }
    }
    unsafe {
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
            let mem = CreateCompatibleDC(Some(dc));
            let old = SelectObject(mem, bmp.into());
            let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            let _ = AlphaBlend(dc, x0, y0, side, side, mem, 0, 0, side, side, bf);
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
        let _ = DeleteObject(bmp.into());
    }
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

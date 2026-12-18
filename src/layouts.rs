//! Saved layouts: the bounds, the loose icon positions and the monitor set-up, with a preview
//! image. Manual saves are kept until you delete them; automatic (daily) saves are pruned to a
//! set number. Layouts made on one monitor set can be restored onto another.
use std::path::{Path, PathBuf};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

use crate::model::{self, data_dir, BoundData};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Manual,
    Auto,
}

#[derive(Clone, Debug)]
pub struct Mon {
    pub device: String,
    pub rect: RECT,
    pub primary: bool,
    pub dpi: u32,
}

#[derive(Clone, Debug)]
pub struct Meta {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub created: u64,
    pub signature: String,
    pub origin: (i32, i32),
    pub bounds: usize,
    pub mons: Vec<Mon>,
}

pub struct Loaded {
    pub meta: Meta,
    pub bounds: Vec<BoundData>,
    pub icons: Vec<(String, i32, i32)>,
}

pub fn root() -> PathBuf {
    let d = data_dir().join("layouts");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn preview_path(id: &str) -> PathBuf {
    let d = root().join(id);
    let j = d.join("preview.jpg");
    if j.exists() { j } else { d.join("preview.png") }
}

// ---------------------------------------------------------------- monitors

unsafe extern "system" fn mon_cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> windows::core::BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<Mon>) };
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        if GetMonitorInfoW(h, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            v.push(Mon { device: String::from_utf16_lossy(&mi.szDevice[..n]), rect: mi.monitorInfo.rcMonitor, primary: mi.monitorInfo.dwFlags & 1 != 0, dpi: dx.max(96) });
        }
    }
    true.into()
}

pub fn monitors() -> Vec<Mon> {
    let mut v: Vec<Mon> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_cb), LPARAM(&mut v as *mut Vec<Mon> as isize));
    }
    v.sort_by(|a, b| a.device.cmp(&b.device));
    v
}

pub fn signature(m: &[Mon]) -> String {
    m.iter().map(|m| format!("{}@{},{},{},{}", m.device, m.rect.left, m.rect.top, m.rect.right, m.rect.bottom)).collect::<Vec<_>>().join(";")
}

fn sig_hash(sig: &str) -> String {
    // FNV-1a: stable, no dependency.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in sig.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn virtual_origin(m: &[Mon]) -> (i32, i32) {
    (m.iter().map(|m| m.rect.left).min().unwrap_or(0), m.iter().map(|m| m.rect.top).min().unwrap_or(0))
}

// ---------------------------------------------------------------- per monitor-set layouts

fn config_path(sig: &str) -> PathBuf {
    let d = data_dir().join("configs");
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("{}.ini", sig_hash(sig)))
}

/// The newest layout remembered for this exact monitor set (written on every save).
pub fn write_config(sig: &str, bounds: &[BoundData]) {
    let _ = std::fs::write(config_path(sig), model::to_text(bounds));
}

pub fn read_config(sig: &str) -> Option<Vec<BoundData>> {
    std::fs::read_to_string(config_path(sig)).ok().map(|t| model::parse(&t))
}

// ---------------------------------------------------------------- files

fn kind_str(k: Kind) -> &'static str {
    if k == Kind::Auto { "auto" } else { "manual" }
}

fn meta_text(m: &Meta) -> String {
    let mut s = format!("name={}\nkind={}\ncreated={}\nsignature={}\norigin={},{}\nbounds={}\n", m.name.replace('\n', " "), kind_str(m.kind), m.created, m.signature, m.origin.0, m.origin.1, m.bounds);
    for mo in &m.mons {
        s.push_str(&format!("mon={}|{}|{}|{}|{}|{}\n", mo.device, mo.rect.left, mo.rect.top, mo.rect.right, mo.rect.bottom, mo.primary as i32));
    }
    s
}

fn parse_meta(id: &str, t: &str) -> Meta {
    let mut m = Meta { id: id.to_string(), name: id.to_string(), kind: Kind::Manual, created: 0, signature: String::new(), origin: (0, 0), bounds: 0, mons: vec![] };
    for l in t.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        match k {
            "name" => m.name = v.to_string(),
            "kind" => m.kind = if v == "auto" { Kind::Auto } else { Kind::Manual },
            "created" => m.created = v.parse().unwrap_or(0),
            "signature" => m.signature = v.to_string(),
            "origin" => {
                if let Some((a, b)) = v.split_once(',') {
                    m.origin = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
                }
            }
            "bounds" => m.bounds = v.parse().unwrap_or(0),
            "mon" => {
                let p: Vec<&str> = v.split('|').collect();
                if p.len() == 6 {
                    let n = |i: usize| p[i].parse::<i32>().unwrap_or(0);
                    m.mons.push(Mon { device: p[0].to_string(), rect: RECT { left: n(1), top: n(2), right: n(3), bottom: n(4) }, primary: p[5] == "1", dpi: 96 });
                }
            }
            _ => {}
        }
    }
    m
}

/// Write a layout folder. `preview` is a bitmap to store as `preview.png`.
pub fn write(meta: &Meta, bounds: &[BoundData], icons: &[(String, i32, i32)], preview: Option<HBITMAP>) -> bool {
    let dir = root().join(&meta.id);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ic = String::new();
    for (n, x, y) in icons {
        ic.push_str(&format!("{n}\t{x}\t{y}\n"));
    }
    let ok = std::fs::write(dir.join("meta.ini"), meta_text(meta)).is_ok()
        && std::fs::write(dir.join("bounds.ini"), model::to_text(bounds)).is_ok()
        && std::fs::write(dir.join("icons.txt"), ic).is_ok();
    if let Some(bmp) = preview {
        save_image(bmp, &dir.join("preview.jpg"), true);
    }
    ok
}

pub fn read(id: &str) -> Option<Loaded> {
    let dir = root().join(id);
    let meta = parse_meta(id, &std::fs::read_to_string(dir.join("meta.ini")).ok()?);
    let bounds = model::parse(&std::fs::read_to_string(dir.join("bounds.ini")).ok()?);
    let mut icons = vec![];
    if let Ok(t) = std::fs::read_to_string(dir.join("icons.txt")) {
        for l in t.lines() {
            let p: Vec<&str> = l.split('\t').collect();
            if p.len() == 3 {
                if let (Ok(x), Ok(y)) = (p[1].parse(), p[2].parse()) {
                    icons.push((p[0].to_string(), x, y));
                }
            }
        }
    }
    Some(Loaded { meta, bounds, icons })
}

/// All saved layouts, newest first.
pub fn list() -> Vec<Meta> {
    let mut v: Vec<Meta> = vec![];
    if let Ok(rd) = std::fs::read_dir(root()) {
        for e in rd.flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let id = e.file_name().to_string_lossy().into_owned();
            if let Ok(t) = std::fs::read_to_string(e.path().join("meta.ini")) {
                v.push(parse_meta(&id, &t));
            }
        }
    }
    v.sort_by(|a, b| b.created.cmp(&a.created));
    v
}

pub fn delete(id: &str) {
    if !id.is_empty() && !id.contains(['/', '\\', '.']) {
        let _ = std::fs::remove_dir_all(root().join(id));
    }
}

/// Keep only the newest `keep` automatic layouts. Manual layouts are never touched.
pub fn prune(keep: usize) -> usize {
    let autos: Vec<Meta> = list().into_iter().filter(|m| m.kind == Kind::Auto).collect();
    let mut n = 0;
    for m in autos.iter().skip(keep) {
        delete(&m.id);
        n += 1;
    }
    n
}

// ---------------------------------------------------------------- restoring onto other monitors

/// Move bounds saved on `saved` monitors so they land sensibly on the `now` monitors:
/// each bound keeps its monitor (matched by device name, then by position in the list, else the
/// primary) and its proportional position on it.
pub fn remap(bounds: &mut [BoundData], meta: &Meta, now: &[Mon]) {
    if now.is_empty() || meta.mons.is_empty() || meta.signature == signature(now) {
        return;
    }
    fit(bounds, &meta.mons, meta.origin, now);
}

/// Carry bounds from one monitor set-up to another. Each bound keeps its place on its monitor in
/// proportion, and a new resolution changes its size the same way (the contents keep their size:
/// only the display's scale setting changes that). A monitor whose scale setting also changed keeps
/// the bound's size, which the scale change looks after.
pub fn fit(bounds: &mut [BoundData], old: &[Mon], old_origin: (i32, i32), now: &[Mon]) {
    if now.is_empty() || old.is_empty() {
        return;
    }
    let cur_origin = virtual_origin(now);
    let primary = now.iter().position(|m| m.primary).unwrap_or(0);
    for d in bounds.iter_mut() {
        let (sx, sy) = (d.x + old_origin.0, d.y + old_origin.1);
        let (cx, cy) = (sx + d.w / 2, sy + 20);
        let si = old.iter().position(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom).unwrap_or(0);
        let sm = &old[si];
        let ci = now.iter().position(|m| m.device == sm.device).or(if si < now.len() { Some(si) } else { None }).unwrap_or(primary);
        let cm = &now[ci];
        let (sw, sh) = ((sm.rect.right - sm.rect.left).max(1), (sm.rect.bottom - sm.rect.top).max(1));
        let (cw, ch) = ((cm.rect.right - cm.rect.left).max(1), (cm.rect.bottom - cm.rect.top).max(1));
        if sw == cw && sh == ch && sm.rect.left - old_origin.0 == cm.rect.left - cur_origin.0 && sm.rect.top - old_origin.1 == cm.rect.top - cur_origin.1 {
            // Same monitor, same place: nothing to do.
            continue;
        }
        let mut nx = cm.rect.left + (sx - sm.rect.left) * cw / sw;
        let mut ny = cm.rect.top + (sy - sm.rect.top) * ch / sh;
        if sm.dpi == cm.dpi {
            d.w = d.w * cw / sw;
            d.h = d.h * ch / sh;
        }
        d.w = d.w.min(cw - 20).max(120);
        d.h = d.h.min(ch - 20).max(60);
        nx = nx.clamp(cm.rect.left, (cm.rect.right - d.w).max(cm.rect.left));
        ny = ny.clamp(cm.rect.top, (cm.rect.bottom - 40).max(cm.rect.top));
        d.x = nx - cur_origin.0;
        d.y = ny - cur_origin.1;
    }
}

// ---------------------------------------------------------------- images

fn factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

/// Encode a bitmap as a JPEG (previews) or PNG.
pub fn save_image(bmp: HBITMAP, path: &Path, jpeg: bool) -> bool {
    let Some(f) = factory() else { return false };
    let wp: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let run = || -> windows::core::Result<()> {
            let src = f.CreateBitmapFromHBITMAP(bmp, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
            let stream = f.CreateStream()?;
            stream.InitializeFromFilename(PCWSTR(wp.as_ptr()), 0x4000_0000)?; // GENERIC_WRITE
            let enc = f.CreateEncoder(if jpeg { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng }, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame: Option<IWICBitmapFrameEncode> = None;
            enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(windows::core::Error::empty)?;
            frame.Initialize(None)?;
            frame.WriteSource(&src, std::ptr::null())?;
            frame.Commit()?;
            enc.Commit()?;
            Ok(())
        };
        run().is_ok()
    }
}

/// The desktop wallpaper scaled to cover `w` x `h` (centre-cropped), as a 32-bit bitmap.
pub fn wallpaper(dc: HDC, w: i32, h: i32) -> Option<HBITMAP> {
    let mut path = [0u16; 520];
    unsafe {
        SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
    }
    if path[0] == 0 || w < 4 || h < 4 {
        return None;
    }
    let f = factory()?;
    unsafe {
        let dec = f.CreateDecoderFromFilename(PCWSTR(path.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?; // GENERIC_READ
        let frame = dec.GetFrame(0).ok()?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih).ok()?;
        let s = (w as f32 / iw as f32).max(h as f32 / ih as f32);
        let (sw, sh) = (((iw as f32 * s).ceil() as u32).max(w as u32), ((ih as f32 * s).ceil() as u32).max(h as u32));
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeFant).ok()?;
        let clip = f.CreateBitmapClipper().ok()?;
        let rect = WICRect { X: ((sw as i32 - w) / 2).max(0), Y: ((sh as i32 - h) / 2).max(0), Width: w, Height: h };
        clip.Initialize(&scaler, &rect).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&clip, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        if conv.CopyPixels(std::ptr::null(), (w * 4) as u32, buf).is_err() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let _ = Interface::as_raw(&conv);
        Some(bmp)
    }
}

/// "2026-12-15 19:54" in local time from a unix timestamp.
pub fn format_local(secs: u64) -> String {
    use windows::Win32::System::Time::{SystemTimeToTzSpecificLocalTime, FileTimeToSystemTime};
    let ticks = (secs + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (Default::default(), Default::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute)
}

/// Change a layout's display name.
pub fn rename(id: &str, name: &str) {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return;
    }
    let p = root().join(id).join("meta.ini");
    if let Ok(t) = std::fs::read_to_string(&p) {
        let name = name.replace(['\r', '\n'], " ");
        let mut out = String::new();
        for l in t.lines() {
            if l.starts_with("name=") {
                out.push_str(&format!("name={name}\n"));
            } else {
                out.push_str(l);
                out.push('\n');
            }
        }
        let _ = std::fs::write(p, out);
    }
}

/// Load an image file as a 32-bit bitmap: (bitmap, width, height).
pub fn load_bitmap(path: &Path) -> Option<(HBITMAP, i32, i32)> {
    load_with(path, &GUID_WICPixelFormat32bppBGR)
}

/// A picture with its transparency kept (premultiplied BGRA), for textures that overhang a bound.
pub fn load_bitmap_alpha(path: &Path) -> Option<(HBITMAP, i32, i32)> {
    load_with(path, &GUID_WICPixelFormat32bppPBGRA)
}

fn load_with(path: &Path, format: &windows::core::GUID) -> Option<(HBITMAP, i32, i32)> {
    let f = factory()?;
    let wp: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let dec = f.CreateDecoderFromFilename(PCWSTR(wp.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let dc = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, dc);
        let bmp = bmp.ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        if conv.CopyPixels(std::ptr::null(), w * 4, buf).is_err() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        Some((bmp, w as i32, h as i32))
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    fn mon(w: i32, h: i32, dpi: u32) -> Mon {
        Mon { device: "\\\\.\\DISPLAY1".into(), rect: RECT { left: 0, top: 0, right: w, bottom: h }, primary: true, dpi }
    }

    #[test]
    fn new_resolution_resizes_bounds_in_proportion() {
        let mut b = vec![BoundData::new(1, "A", 1000, 400)];
        b[0].w = 400;
        b[0].h = 300;
        fit(&mut b, &[mon(2560, 1440, 96)], (0, 0), &[mon(1280, 720, 96)]);
        assert_eq!((b[0].x, b[0].y, b[0].w, b[0].h), (500, 200, 200, 150));
    }

    #[test]
    fn scale_change_keeps_the_size_for_the_scale_handler() {
        let mut b = vec![BoundData::new(1, "A", 1000, 400)];
        b[0].w = 400;
        b[0].h = 300;
        fit(&mut b, &[mon(2560, 1440, 96)], (0, 0), &[mon(1280, 720, 192)]);
        assert_eq!((b[0].x, b[0].y, b[0].w, b[0].h), (500, 200, 400, 300));
    }
}

//! Keeping bounded icons out of sight on the real desktop, and putting them back.
use super::*;

// ---------------------------------------------------------------- icons taken off the desktop

thread_local! {
    /// The spots last given to Explorer (display name -> spot, or None = kept off-screen).
    pub(crate) static LAST_ASSIGN: RefCell<std::collections::HashMap<String, Option<(i32, i32)>>> = RefCell::new(std::collections::HashMap::new());
}

/// For every icon that belongs to a bound: None, to keep it out of sight (Bounds draws it itself).
pub(crate) fn native_assign(a: &App) -> std::collections::HashMap<String, Option<(i32, i32)>> {
    let mut out = std::collections::HashMap::new();
    for d in a.data.iter().filter(|d| d.portal.is_empty()) {
        for p in &d.items {
            if let Some(it) = a.desk.iter().find(|x| x.parse.eq_ignore_ascii_case(p)) {
                out.insert(it.name.clone(), None);
            }
        }
    }
    out
}

/// Bring Explorer's icons in line with the bounds (only what changed is sent).
pub(crate) fn native_layout(force: bool) {
    let assign = app(|a| native_assign(a)).unwrap_or_default();
    let same = LAST_ASSIGN.with(|l| *l.borrow() == assign);
    if !same || force {
        native::arrange(&assign);
        LAST_ASSIGN.with(|l| *l.borrow_mut() = assign);
        start_glide_timer();
    }
}

/// The bounds as they were when the display began to change. While it is set nothing is saved:
/// Windows resizes and rescales things on the way, and saving that would overwrite the layout that
/// belongs to the old resolution (and the way back to it).
pub(crate) static DISPLAY_SNAP: Mutex<Option<Vec<BoundData>>> = Mutex::new(None);

pub(crate) fn save_all() {
    if DISPLAY_SNAP.lock().map(|s| s.is_some()).unwrap_or(false) || SAVE_PAUSED.load(Ordering::Relaxed) {
        return;
    }
    let cell = cell96();
    app(|a| {
        for wi in 0..a.wins.len() {
            let r = rect_in_parent(a.wins[wi].hwnd);
            let rolled = a.data.iter().find(|d| d.id == a.wins[wi].group).map(|d| d.rolled).unwrap_or(false);
            let h = if rolled { a.wins[wi].full_h } else { r.bottom - r.top };
            // A rolled-up bound that is open right now (under the pointer) is saved where its bar rests, not
            // where the open window starts: one that pops up from the bottom would otherwise come back
            // popping down after a restart.
            let rest = a.wins[wi].rest;
            let open_now = r.bottom - r.top > head_px(a.wins[wi].hwnd) + 2;
            let (sx, sy) = if rolled && open_now && rest.right > rest.left { (rest.left, rest.top) } else { (r.left, r.top) };
            for mi in members(a, a.wins[wi].group) {
                let d = &mut a.data[mi];
                d.x = sx;
                d.y = sy;
                d.w = r.right - r.left;
                d.h = h;
                d.dpi = a.wins[wi].dpi;
                d.cell_w = cell.0;
                d.cell_h = cell.1;
            }
        }
        // (The monitors the bounds were placed for are written with them.)
        let mons = PREV_MONS.with(|p| p.borrow().clone());
        if mons.is_empty() {
            model::save(&a.data);
        } else {
            // Still exactly what was worked out from another set-up? Then say so (it is a poorer thing to start from).
            let derived = DERIVED_BASE.with(|d| {
                let mut d = d.borrow_mut();
                let same = d.as_ref().is_some_and(|b| same_fingerprint(b, &layout_fingerprint(&a.data)));
                if !same {
                    *d = None;
                }
                same
            });
            model::save_text(&layouts::with_header(&mons, &a.data, derived));
            layouts::write_config(&mons, &a.data, derived);
        }
    });
}

pub(crate) fn create_window(d: &BoundData, header: i32) -> HWND {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let parent = PARENT.with(|p| p.get());
        // Drawn through DirectComposition where it works (the desktop of Windows 11 24H2 and later
        // only shows those); otherwise as a per-pixel layered window.
        let ex = if use_comp() { WS_EX_TOOLWINDOW } else { WS_EX_LAYERED | WS_EX_TOOLWINDOW };
        let hwnd = CreateWindowExW(
            ex,
            w!("BoundsPanel"),
            w!("Bounds"),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            d.x,
            d.y,
            d.w.max(80),
            if d.rolled { 40 } else { d.h.max(56) },
            Some(parent),
            None,
            Some(hinst),
            None,
        )
        .unwrap_or_default();
        if !hwnd.is_invalid() {
            HEADER_H.with(|m| m.borrow_mut().insert(hwnd.0 as isize, header));
            if d.rolled {
                let h = header * dpi_of(hwnd) / 96;
                let _ = SetWindowPos(hwnd, None, 0, 0, d.w.max(80), h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let target: IDropTarget = BoundDrop { hwnd }.into();
            let _ = RegisterDragDrop(hwnd, &target);
        }
        hwnd
    }
}

/// The theme id of the bound group a window shows.
pub(crate) fn w_theme(a: &App, w: &Win) -> String {
    a.data.iter().find(|d| d.id == w.group).map(|d| d.theme.clone()).unwrap_or_default()
}

thread_local! {
    pub(crate) static FONT_CACHE: RefCell<std::collections::HashMap<String, HFONT>> = RefCell::new(std::collections::HashMap::new());
    pub(crate) static IMG_SRC: RefCell<std::collections::HashMap<String, Option<(HBITMAP, i32, i32)>>> = RefCell::new(std::collections::HashMap::new());
    pub(crate) static IMG_SCALED: RefCell<std::collections::HashMap<String, HBITMAP>> = RefCell::new(std::collections::HashMap::new());
}

/// A theme's own fonts, or the Windows system fonts when it names none.
pub(crate) fn style_fonts(a: &App, st: &Style, dpi: i32) -> (HFONT, HFONT) {
    let (bt, bl) = fonts_for(a, dpi);
    let t = if st.title_font.is_empty() && st.title_size == 0 && st.title_bold && !st.title_italic && !st.title_underline { bt } else { custom_font(bt, &st.title_font, st.title_size, st.title_bold, st.title_italic, st.title_underline, dpi, "t") };
    let l = if st.label_font.is_empty() && st.label_size == 0 && !st.label_bold && !st.label_italic && !st.label_underline { bl } else { custom_font(bl, &st.label_font, st.label_size, st.label_bold, st.label_italic, st.label_underline, dpi, "l") };
    (t, l)
}

pub(crate) unsafe extern "system" fn font_probe(_lf: *const LOGFONTW, _tm: *const windows::Win32::Graphics::Gdi::TEXTMETRICW, _ty: u32, lp: LPARAM) -> i32 {
    unsafe { *(lp.0 as *mut bool) = true };
    0
}

thread_local! { pub(crate) static FONT_SEEN: RefCell<std::collections::HashMap<String, bool>> = RefCell::new(std::collections::HashMap::new()); }

/// Is a font family installed? GDI names are at most 31 characters, so a longer name is cut the same way.
pub(crate) fn font_installed(family: &str) -> bool {
    let name: String = family.chars().take(31).collect();
    if let Some(b) = FONT_SEEN.with(|c| c.borrow().get(&name).copied()) {
        return b;
    }
    let mut found = false;
    unsafe {
        let dc = GetDC(None);
        let mut lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
        for (i, ch) in name.encode_utf16().enumerate() {
            lf.lfFaceName[i] = ch;
        }
        windows::Win32::Graphics::Gdi::EnumFontFamiliesExW(dc, &lf, Some(font_probe), LPARAM(&mut found as *mut bool as isize), 0);
        ReleaseDC(None, dc);
    }
    FONT_SEEN.with(|c| c.borrow_mut().insert(name, found));
    found
}

/// The family to ask Windows for: the theme's own, or (when it is not installed) the nearest one that is.
pub(crate) fn usable_family(family: &str) -> String {
    if family.is_empty() || font_installed(family) {
        return family.to_string();
    }
    if family.starts_with("Segoe UI Variable") && font_installed("Segoe UI Semibold") {
        return "Segoe UI Semibold".to_string();
    }
    String::new() // the Windows font
}

pub(crate) fn custom_font(base: HFONT, family: &str, size_pt: i32, bold: bool, italic: bool, underline: bool, dpi: i32, kind: &str) -> HFONT {
    let key = format!("{kind}|{family}|{size_pt}|{bold}|{italic}|{underline}|{dpi}|{}", base.0 as usize);
    if let Some(f) = FONT_CACHE.with(|c| c.borrow().get(&key).copied()) {
        return f;
    }
    let family = usable_family(family);
    let family = family.as_str();
    unsafe {
        let mut lf = LOGFONTW::default();
        GetObjectW(base.into(), std::mem::size_of::<LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut c_void));
        if !family.is_empty() {
            lf.lfFaceName = [0; 32];
            for (i, ch) in family.encode_utf16().take(31).enumerate() {
                lf.lfFaceName[i] = ch;
            }
        }
        if size_pt > 0 {
            lf.lfHeight = -(size_pt * dpi / 72);
        }
        lf.lfWeight = if bold { 700 } else { 400 };
        lf.lfItalic = italic as u8;
        lf.lfUnderline = underline as u8;
        lf.lfQuality = ANTIALIASED_QUALITY; // smooth grey edges: no coloured fringes on a see-through bound
        let f = CreateFontIndirectW(&lf);
        FONT_CACHE.with(|c| c.borrow_mut().insert(key, f));
        f
    }
}

pub(crate) fn gradient_fill(dc: HDC, r: &RECT, c1: COLORREF, c2: COLORREF, horizontal: bool) {
    let tv = |x: i32, y: i32, c: COLORREF| TRIVERTEX { x, y, Red: ((c.0 & 0xFF) as u16) << 8, Green: (((c.0 >> 8) & 0xFF) as u16) << 8, Blue: (((c.0 >> 16) & 0xFF) as u16) << 8, Alpha: 0 };
    let v = [tv(r.left, r.top, c1), tv(r.right, r.bottom, c2)];
    let g = GRADIENT_RECT { UpperLeft: 0, LowerRight: 1 };
    unsafe {
        let _ = GradientFill(dc, &v, &g as *const _ as *const c_void, 1, if horizontal { GRADIENT_FILL_RECT_H } else { GRADIENT_FILL_RECT_V });
    }
}

/// A theme picture, scaled once to the size of `dest` and kept, then blended into it.
pub(crate) fn theme_image(dc: HDC, dest: &RECT, path: &str, fit: u8, opacity: u8) {
    let (dw, dh) = (dest.right - dest.left, dest.bottom - dest.top);
    if dw < 4 || dh < 4 || path.is_empty() {
        return;
    }
    let key = format!("{path}|{dw}x{dh}|{fit}");
    let cached = IMG_SCALED.with(|c| c.borrow().get(&key).copied());
    let bmp = match cached {
        Some(b) => Some(b),
        None => {
            let src = IMG_SRC.with(|c| {
                let mut c = c.borrow_mut();
                *c.entry(path.to_string()).or_insert_with(|| layouts::load_bitmap(std::path::Path::new(path)))
            });
            src.map(|(sb, iw, ih)| unsafe {
                let screen = GetDC(None);
                let out = CreateCompatibleBitmap(screen, dw, dh);
                let (sdc, ddc) = (CreateCompatibleDC(Some(screen)), CreateCompatibleDC(Some(screen)));
                let (so, d_o) = (SelectObject(sdc, sb.into()), SelectObject(ddc, out.into()));
                SetStretchBltMode(ddc, HALFTONE);
                let (sw, sh, x, y) = match fit {
                    1 => (dw, dh, 0, 0),
                    2 => (iw, ih, (dw - iw) / 2, (dh - ih) / 2),
                    _ => {
                        let s = (dw as f32 / iw as f32).max(dh as f32 / ih as f32);
                        let (sw, sh) = (((iw as f32) * s).ceil() as i32, ((ih as f32) * s).ceil() as i32);
                        (sw, sh, (dw - sw) / 2, (dh - sh) / 2)
                    }
                };
                fill(ddc, &RECT { left: 0, top: 0, right: dw, bottom: dh }, rgb(0, 0, 0));
                let _ = StretchBlt(ddc, x, y, sw, sh, Some(sdc), 0, 0, iw, ih, SRCCOPY);
                SelectObject(sdc, so);
                SelectObject(ddc, d_o);
                let _ = DeleteDC(sdc);
                let _ = DeleteDC(ddc);
                ReleaseDC(None, screen);
                IMG_SCALED.with(|c| {
                    let mut c = c.borrow_mut();
                    if c.len() > 24 {
                        for (_, b) in c.drain() {
                            let _ = DeleteObject(b.into());
                        }
                    }
                    c.insert(key.clone(), out);
                });
                out
            })
        }
    };
    if let Some(b) = bmp {
        unsafe {
            let mem = CreateCompatibleDC(Some(dc));
            let old = SelectObject(mem, b.into());
            let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: opacity, AlphaFormat: 0 };
            let _ = AlphaBlend(dc, dest.left, dest.top, dw, dh, mem, 0, 0, dw, dh, bf);
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
    }
}

thread_local! {
    /// Decorative-top pictures as loaded (premultiplied), by path.
    pub(crate) static TEX_SRC: RefCell<std::collections::HashMap<String, Option<(HBITMAP, i32, i32)>>> = RefCell::new(std::collections::HashMap::new());
    /// Decorative tops laid out at a given size: (dc holding the picture, its bitmap).
    pub(crate) static TEX: RefCell<std::collections::HashMap<String, (HDC, HBITMAP)>> = RefCell::new(std::collections::HashMap::new());
    /// The window that shows the part of a bound's decorative top sticking out above it.
    /// (overhang window, how far it reaches left of and above the bound).
    pub(crate) static DECO: RefCell<std::collections::HashMap<isize, (HWND, i32, i32, bool)>> = RefCell::new(std::collections::HashMap::new());
}

/// The decorative top laid out `w` x `h` pixels (premultiplied alpha), kept for reuse.
/// Which picture a decorative top uses when its bound is a drop-down at the top of the screen
/// (`dropdown`): (path, hangs from the bottom, drawn upside down).
pub(crate) fn top_variant(st: &Style, dropdown: bool) -> (&str, bool, bool) {
    let at_bottom = dropdown && st.top_flip != 1;
    if at_bottom && st.top_flip == 2 && !st.top_image_alt.is_empty() {
        (&st.top_image_alt, true, false)
    } else {
        (&st.top_image, at_bottom, at_bottom)
    }
}

pub(crate) fn texture(st: &Style, w: i32, h: i32, dropdown: bool) -> Option<HDC> {
    let (path, _, invert) = top_variant(st, dropdown);
    if path.is_empty() || w < 2 || h < 2 {
        return None;
    }
    let key = format!("{}|{w}x{h}|{}|{}|{}|{invert}", path, st.top_mode, st.top_cap, st.top_cap_r);
    if let Some(dc) = TEX.with(|t| t.borrow().get(&key).map(|v| v.0)) {
        return Some(dc);
    }
    let (sb, iw, ih) = TEX_SRC.with(|c| *c.borrow_mut().entry(path.to_string()).or_insert_with(|| layouts::load_bitmap_alpha(std::path::Path::new(path))))?;
    unsafe {
        let screen = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut::<c_void>();
        let out = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let ddc = CreateCompatibleDC(Some(screen));
        let sdc = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        SelectObject(ddc, out.into());
        let so = SelectObject(sdc, sb.into());
        let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
        let ab = |dx: i32, dw: i32, sx: i32, sw: i32| {
            if dw > 0 && sw > 0 {
                let _ = AlphaBlend(ddc, dx, 0, dw, h, sdc, sx, 0, sw, ih, bf);
            }
        };
        match st.top_mode {
            1 => {
                // Repeat across, each copy scaled to the height.
                let tw = ((iw as f32) * h as f32 / ih as f32).round().max(1.0) as i32;
                let mut x = 0;
                while x < w {
                    ab(x, tw, 0, iw);
                    x += tw;
                }
            }
            2 | 3 => {
                // Fixed ends (they keep their shape at this height); the middle stretches (2) or repeats (3).
                let (cl, cr) = (st.top_cap.clamp(0, iw / 2), st.top_cap_r.clamp(0, iw / 2));
                let k = h as f32 / ih as f32;
                let (ol, or) = (((cl as f32) * k).round() as i32, ((cr as f32) * k).round() as i32);
                let (ol, or) = (ol.min(w / 2), or.min(w / 2));
                ab(0, ol, 0, cl);
                ab(w - or, or, iw - cr, cr);
                let (mw, sm) = (w - ol - or, iw - cl - cr);
                if st.top_mode == 2 {
                    ab(ol, mw, cl, sm);
                } else if sm > 0 {
                    let tw = ((sm as f32) * k).round().max(1.0) as i32;
                    let mut x = 0;
                    while x < mw {
                        let part = tw.min(mw - x);
                        // The last copy is cut, not squeezed.
                        let src_w = ((part as f32) / k).round().max(1.0) as i32;
                        ab(ol + x, part, cl, src_w.min(sm));
                        x += tw;
                    }
                }
            }
            _ => ab(0, w, 0, iw),
        }
        SelectObject(sdc, so);
        let _ = DeleteDC(sdc);
        if invert && !bits.is_null() {
            // Upside down: the rows in reverse order.
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
            let wu = w as usize;
            for y in 0..(h as usize / 2) {
                for x in 0..wu {
                    px.swap(y * wu + x, (h as usize - 1 - y) * wu + x);
                }
            }
        }
        TEX.with(|t| {
            let mut t = t.borrow_mut();
            if t.len() > 32 {
                for (_, (dc, b)) in t.drain() {
                    let _ = DeleteDC(dc);
                    let _ = DeleteObject(b.into());
                }
            }
            t.insert(key, (ddc, out));
        });
        Some(ddc)
    }
}

/// Keep a bound's overhang window in step with it: create, redraw, move or remove it.
pub(crate) fn deco_update(hwnd: HWND) {
    let info = app(|a| {
        let wi = win_index(a, hwnd)?;
        let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
        Some(style_of(a, &leader.theme))
    })
    .flatten();
    let key = hwnd.0 as isize;
    let existing = DECO.with(|d| d.borrow().get(&key).map(|v| v.0));
    let dpi = dpi_of(hwnd);
    let want = info.filter(|st| (!st.top_image.is_empty() || !st.top_image_alt.is_empty()) && (st.top_over > 0 || st.top_side > 0));
    let Some(st) = want else {
        if let Some(d) = existing {
            DECO.with(|m| m.borrow_mut().remove(&key));
            comp::drop_window(d);
            drop_surface(d);
            unsafe {
                let _ = DestroyWindow(d);
            }
        }
        return;
    };
    let rb = rect_in_parent(hwnd);
    let (bw, bh) = (rb.right - rb.left, rb.bottom - rb.top);
    let (h, over, side) = (st.top_height * dpi / 96, st.top_over * dpi / 96, st.top_side * dpi / 96);
    // The overhang window covers the whole decorative top; the part over the bound itself is
    // left empty there (the bound draws it, under its title and icons).
    let w = bw + 2 * side;
    let dropdown = is_flipped(hwnd);
    let (_, at_bottom, _) = top_variant(&st, dropdown);
    let Some(tdc) = texture(&st, w, h, dropdown) else { return };
    // Hanging from the bottom: the part on the bound is the first rows, the overhang the last.
    let on_bound = (h - over).max(0);
    let dy = if at_bottom { rb.bottom - on_bound } else { rb.top - over };
    unsafe {
        let d = match existing {
            Some(d) => d,
            None => {
                let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
                let d = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("BoundsDeco"), w!(""), WS_CHILD | WS_VISIBLE, rb.left - side, dy, w, h, Some(PARENT.with(|p| p.get())), None, Some(hinst), None).unwrap_or_default();
                if d.is_invalid() {
                    return;
                }
                if use_comp() {
                    // Its own pixels are all the key colour, so the window itself shows nothing and
                    // lets every click through; the picture is the composition visual on top.
                    let _ = SetLayeredWindowAttributes(d, COLORREF(0), 0, LWA_COLORKEY);
                }
                d
            }
        };
        DECO.with(|m| m.borrow_mut().insert(key, (d, side, if at_bottom { on_bound } else { over }, at_bottom)));
        let screen = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut::<c_void>();
        let Ok(bmp) = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            ReleaseDC(None, screen);
            return;
        };
        let mdc = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        SelectObject(mdc, bmp.into());
        let _ = BitBlt(mdc, 0, 0, w, h, Some(tdc), 0, 0, SRCCOPY);
        let _ = GdiFlush();
        if !bits.is_null() {
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
            let (y0, y1) = if at_bottom { ((on_bound - bh).max(0), on_bound.min(h)) } else { (over.max(0), (over + bh).min(h)) };
            for y in y0..y1 {
                for x in side..(side + bw).min(w) {
                    px[(y * w + x) as usize] = 0;
                }
            }
        }
        // Just under the bound, so the bound always stays in front of it.
        let _ = SetWindowPos(d, Some(hwnd), rb.left - side, dy, w, h, SWP_NOACTIVATE);
        if use_comp() && !bits.is_null() && comp::show(d, std::slice::from_raw_parts(bits as *const u32, (w * h) as usize), w, h) {
            let _ = DeleteDC(mdc);
            let _ = DeleteObject(bmp.into());
            let _ = ShowWindow(d, if IsWindowVisible(hwnd).as_bool() { SW_SHOWNA } else { SW_HIDE });
            return;
        }
        push_surface(d, mdc, w, h);
        drop_surface(d);
        SURF.with(|s| s.borrow_mut().insert(d.0 as isize, (mdc, bmp, w, h)));
        let _ = ShowWindow(d, if IsWindowVisible(hwnd).as_bool() { SW_SHOWNA } else { SW_HIDE });
    }
}

/// The bound moved: take its overhang along.
pub(crate) fn deco_follow(hwnd: HWND) {
    let Some((d, side, over, from_bottom)) = DECO.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()) else { return };
    let rb = rect_in_parent(hwnd);
    unsafe {
        let y = if from_bottom { rb.bottom - over } else { rb.top - over };
        let _ = SetWindowPos(d, Some(hwnd), rb.left - side, y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE);
    }
}

pub(crate) fn deco_destroy(hwnd: HWND) {
    if let Some((d, ..)) = DECO.with(|m| m.borrow_mut().remove(&(hwnd.0 as isize))) {
        comp::drop_window(d);
        drop_surface(d);
        unsafe {
            let _ = DestroyWindow(d);
        }
    }
}

/// Is the bottom of this window on (or within a few pixels of) the bottom of its screen's work area?
fn resting_on_bottom(hwnd: HWND) -> bool {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() && (r.bottom - mi.rcWork.bottom).abs() <= 6 * dpi_of(hwnd) / 96
    }
}

/// Themes changed on disk (or one was applied): reload the library and repaint every bound.
pub(crate) fn refresh_themes() {
    unsafe {
        IMG_SCALED.with(|c| {
            for (_, b) in c.borrow_mut().drain() {
                let _ = DeleteObject(b.into());
            }
        });
        TEX.with(|t| {
            for (_, (dc, b)) in t.borrow_mut().drain() {
                let _ = DeleteDC(dc);
                let _ = DeleteObject(b.into());
            }
        });
        TEX_SRC.with(|c| {
            for (_, v) in c.borrow_mut().drain() {
                if let Some((b, ..)) = v {
                    let _ = DeleteObject(b.into());
                }
            }
        });
        IMG_SRC.with(|c| {
            for (_, v) in c.borrow_mut().drain() {
                if let Some((b, ..)) = v {
                    let _ = DeleteObject(b.into());
                }
            }
        });
    }
    let hs = app(|a| {
        a.themes = theme::load_all();
        a.wins.iter().map(|w| (w.hwnd, style_of(a, &w_theme(a, w)).alpha)).collect::<Vec<_>>()
    })
    .unwrap_or_default();
    for (h, alpha) in hs {
        set_alpha(h, alpha);
        let hdr = app(|a| win_index(a, h).and_then(|wi| a.data.iter().find(|d| d.id == a.wins[wi].group).map(|d| (style_of(a, &d.theme).header, d.rolled && a.wins[wi].reveal == 0.0)))).flatten();
        if let Some((hd, rolled)) = hdr {
            HEADER_H.with(|m| m.borrow_mut().insert(h.0 as isize, hd));
            if rolled {
                let r = rect_in_parent(h);
                let tall = hd * dpi_of(h) / 96;
                // A bar resting on the bottom of the screen keeps resting there whatever height the
                // theme gives it (keeping its top instead would let it creep upwards with each change).
                let top = if resting_on_bottom(h) { r.bottom - tall } else { r.top };
                unsafe {
                    let _ = SetWindowPos(h, None, r.left, top, r.right - r.left, tall, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                app(|a| {
                    if let Some(wi) = win_index(a, h) {
                        a.wins[wi].rest = rect_in_parent(h);
                    }
                });
            }
        }
        round_corners(h);
        invalidate(h);
    }
}

/// Bounds' windows share the desktop's input queue, so keyboard focus or mouse capture left on one
/// of them could keep the desktop's icon list from selecting. Hand both back.
pub(crate) fn return_focus_to_desktop() {
    unsafe {
        let f = GetFocus();
        if !f.is_invalid() && app(|a| a.wins.iter().any(|w| w.hwnd == f && w.edit.is_none())).unwrap_or(false) {
            if let Some(lv) = native::listview() {
                let _ = SetFocus(Some(lv));
            }
        }
        let c = GetCapture();
        if !c.is_invalid() && app(|a| a.wins.iter().any(|w| w.hwnd == c && w.drag.is_none() && w.sb_drag.is_none() && w.marquee.is_none())).unwrap_or(false) {
            let _ = ReleaseCapture();
        }
    }
}

/// Windows (and Explorer) reorder things now and then, so bounds are brought back to the top.
pub(crate) fn raise_bounds() {
    let hwnds = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hwnds {
        unsafe {
            // Only reorder when something other than another bound is above this one.
            let above = GetWindow(h, GW_HWNDPREV).unwrap_or_default();
            if !above.is_invalid() {
                let mut cls = [0u16; 32];
                let n = GetClassNameW(above, &mut cls) as usize;
                let c = String::from_utf16_lossy(&cls[..n]);
                if c == "BoundsPanel" || c == "BoundsDeco" {
                    continue;
                }
            }
            let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            if let Some((d, ..)) = DECO.with(|m| m.borrow().get(&(h.0 as isize)).copied()) {
                let _ = SetWindowPos(d, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
}

/// Create the runtime window for the group led by `leader` (a bound id) if it has none.
pub(crate) fn ensure_window(a: &mut App, leader: u32) {
    if a.wins.iter().any(|w| w.group == leader) {
        return;
    }
    let Some(mut d) = a.data.iter().find(|d| d.id == leader).cloned() else { return };
    // A bound saved at another display scaling keeps its proportions on this one.
    let mut o = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
    }
    let cur_dpi = dpi_at(POINT { x: d.x + o.x + d.w / 2, y: d.y + o.y + 20 });
    if d.dpi > 0 && d.dpi != cur_dpi {
        d.w = d.w * cur_dpi / d.dpi;
        d.h = d.h * cur_dpi / d.dpi;
    }
    // Saved at another icon size: the same number of icons across and down at this one.
    let cell = cell96();
    let (fw0, fh0) = (cell.0 as f32 / d.cell_w.max(1) as f32, cell.1 as f32 / d.cell_h.max(1) as f32);
    if d.cell_w > 0 && d.cell_h > 0 && ((fw0 - 1.0).abs() > 0.03 || (fh0 - 1.0).abs() > 0.03) {
        let (pad, th) = (6 * cur_dpi / 96, style_of(a, &d.theme).header * cur_dpi / 96);
        let (fw, fh) = (fw0, fh0);
        d.w = scale_cells(d.w, 2 * pad, fw);
        d.h = scale_cells(d.h, th + 2 * pad, fh);
        log(&format!("bound {} was saved at icon cell {}x{}; now {}x{}: size {}x{}", d.id, d.cell_w, d.cell_h, cell.0, cell.1, d.w, d.h));
    }
    let hwnd = create_window(&d, style_of(a, &d.theme).header);
    if hwnd.is_invalid() {
        log(&format!("create_window FAILED for bound {leader}: {:?}", windows::core::Error::from_thread()));
        return;
    }
    {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
            log(&format!("bound window {:?} parent={:?} vis={} rect={},{} {}x{} dpi={}", hwnd.0, GetParent(hwnd).map(|p| p.0).unwrap_or(std::ptr::null_mut()), IsWindowVisible(hwnd).as_bool(), r.left, r.top, r.right - r.left, r.bottom - r.top, dpi_of(hwnd)));
        }
    }
    a.wins.push(Win { hwnd, group: leader, active: leader, sel: vec![], anchor: None, marquee: None, marquee_base: vec![], click_collapse: None, scroll: 0, items: vec![], nav: vec![], hover_win: false, hover: Hit::None, hover_item: None, drag: None, pending_item: None, edit: None, full_h: d.h.max(56), title_rect: Cell::new(RECT::default()), reveal: 0.0, reveal_to: 0.0, tick: 0, rest: RECT::default(), no_reveal: false, drop_at: None, seg_rects: RefCell::new(vec![]), sb_drag: None, dpi: cur_dpi });
}

pub(crate) fn add_bound(x: i32, y: i32, w: i32, h: i32, portal: Option<String>) {
    log(&format!("add_bound at {x},{y} size {w}x{h} portal={portal:?}"));
    let mut created = None;
    app(|a| {
        let id = a.next_id;
        a.next_id += 1;
        let mut d = BoundData::new(id, if portal.is_some() { "Folder link" } else { "New bound" }, x, y);
        d.w = w.max(200);
        d.h = h.max(120);
        if let Some(p) = &portal {
            d.title = PathBuf::from(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Folder link".into());
            d.portal = p.clone();
        }
        a.data.push(d);
        created = Some(id);
    });
    log(&format!("add_bound created={created:?}"));
    if let Some(id) = created {
        app(|a| ensure_window(a, id));
        let n = app(|a| a.wins.len());
        log(&format!("windows now {n:?}"));
        raise_bounds();
        reload_all();
        save_all();
    }
}

/// Move items into a bound (or portal folder). Paths come from a drop.
pub(crate) fn add_paths(bound_id: u32, paths: Vec<String>) {
    let (portal, dest) = app(|a| {
        let d = a.data.iter().find(|d| d.id == bound_id).cloned();
        match d {
            Some(d) if !d.portal.is_empty() => {
                let wi = a.wins.iter().position(|w| w.active == bound_id);
                let nav = wi.map(|i| a.wins[i].nav.clone()).unwrap_or_default();
                (true, Some(portal_folder(&d, &nav)))
            }
            Some(_) => (false, desktop_dirs().into_iter().next()),
            None => (false, None),
        }
    })
    .unwrap_or((false, None));
    let Some(dest) = dest else { return };
    let mut final_paths = vec![];
    for p in paths {
        let pb = PathBuf::from(&p);
        let same_dir = pb.parent().is_some_and(|par| par == dest || (!portal && desktop_dirs().iter().any(|d| d == par)));
        if same_dir {
            final_paths.push(p);
            continue;
        }
        // Dropped from elsewhere: bring it into the folder first (copy across drives or with Ctrl, otherwise move).
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let same_drive = pb.to_string_lossy().chars().next() == dest.to_string_lossy().chars().next();
        let mut from = wide(&p);
        from.push(0);
        let mut to = wide(&dest.to_string_lossy());
        to.push(0);
        let mut op = SHFILEOPSTRUCTW { wFunc: if ctrl || !same_drive { FO_COPY } else { FO_MOVE }, pFrom: PCWSTR(from.as_ptr()), pTo: PCWSTR(to.as_ptr()), fFlags: (FOF_ALLOWUNDO.0 | FOF_RENAMEONCOLLISION.0) as u16, ..Default::default() };
        if unsafe { SHFileOperationW(&mut op) } == 0 && !op.fAnyOperationsAborted.as_bool() {
            if let Some(name) = pb.file_name() {
                final_paths.push(dest.join(name).to_string_lossy().into_owned());
            }
        }
    }
    if !portal {
        app(|a| {
            for p in &final_paths {
                for d in a.data.iter_mut() {
                    d.items.retain(|x| !x.eq_ignore_ascii_case(p));
                }
                if let Some(d) = a.data.iter_mut().find(|d| d.id == bound_id) {
                    d.items.push(p.clone());
                }
            }
        });
    }
    reload_all();
    save_all();
}

/// Take items out of every bound and put their native icons at a desktop point.
pub(crate) fn release_items(items: &[(String, String)], screen: POINT) {
    app(|a| {
        for (parse, _) in items {
            for d in a.data.iter_mut() {
                d.items.retain(|x| !x.eq_ignore_ascii_case(parse));
            }
        }
    });
    reload_all();
    if let Some(lv) = native::listview() {
        let mut p = screen;
        unsafe {
            let _ = ScreenToClient(lv, &mut p);
        }
        let px = desktop_icon_px();
        let placed: Vec<(String, i32, i32)> = items.iter().enumerate().map(|(i, (_, n))| (n.clone(), (p.x - px / 2).max(0) + (i as i32 % 4) * 14, (p.y - px / 2).max(0) + (i as i32 / 4) * 14)).collect();
        native::place_many(&placed);
    }
    save_all();
}

pub(crate) fn delete_bound(id: u32) {
    let hwnd_to_kill = app(|a| {
        let Some(wi) = a.wins.iter().position(|w| w.active == id || w.group == id) else {
            // No window for it (it could not be drawn): still take it out of the list.
            a.data.retain(|d| d.id != id);
            return None;
        };
        let group = a.wins[wi].group;
        let mem = members(a, group);
        if mem.len() > 1 {
            // Remove just this tab.
            a.data.retain(|d| d.id != id);
            let remaining = members(a, group);
            if remaining.len() == 1 {
                let only = a.data[remaining[0]].id;
                a.data[remaining[0]].tab = 0;
                a.wins[wi].group = only;
                a.wins[wi].active = only;
            } else if a.wins[wi].active == id {
                a.wins[wi].active = a.data[remaining[0]].id;
            }
            None
        } else {
            a.data.retain(|d| d.id != id);
            let w = a.wins.remove(wi);
            for it in w.items {
                it.free();
            }
            Some(w.hwnd)
        }
    })
    .flatten();
    if let Some(h) = hwnd_to_kill {
        unsafe {
            let _ = RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
    }
    // A rule for a deleted bound must not pass to a later one given the same id.
    let ids: Vec<u32> = app(|a| a.data.iter().map(|d| d.id).collect()).unwrap_or_default();
    settings::update(|s| s.sort_rules = bounds_core::sort::keep(&s.sort_rules, &ids));
    reload_all();
    save_all();
}

/// A bound moved to a monitor with different scaling (or the scaling changed): keep it in proportion.
pub(crate) fn check_dpi(hwnd: HWND) {
    let now = dpi_of(hwnd);
    let change = app(|a| {
        let wi = win_index(a, hwnd)?;
        let old = a.wins[wi].dpi;
        a.wins[wi].dpi = now;
        if old == now || old <= 0 {
            return None;
        }
        a.wins[wi].full_h = a.wins[wi].full_h * now / old;
        Some(old)
    })
    .flatten();
    if let Some(old) = change {
        let rc = rect_in_parent(hwnd);
        unsafe {
            let _ = SetWindowPos(hwnd, None, rc.left, rc.top, (rc.right - rc.left) * now / old, (rc.bottom - rc.top) * now / old, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        save_all();
    }
}

/// Monitors or their scaling changed: rebuild fonts and sizes and reload the icons at the right sharpness.
pub(crate) fn refresh_display_metrics() {
    app(rebuild_fonts);
    let hs = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        check_dpi(h);
        round_corners(h);
        invalidate(h);
    }
    reload_all();
}

pub(crate) fn set_alpha(hwnd: HWND, _alpha: u8) {
    invalidate(hwnd);
}

pub(crate) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t) // ease-out cubic
}

/// How far a rolling bound has opened (0 to 1) at `reveal`: eased as `smooth` is, with a fifth of
/// plain even motion mixed in. A height moves in whole pixels, and on the cubic alone the flat end took
/// a sixth of the whole time to cross one: a bound opening seemed to stop short, and a closing one to
/// wait before it started.
fn roll_curve(reveal: f32) -> f32 {
    let t = reveal.clamp(0.0, 1.0);
    let eased = smooth(t);
    eased + (t - eased) * 0.2
}

/// A rolled-up bound slides open while the pointer is on its title bar and closes when it leaves.
pub(crate) fn reveal_set(hwnd: HWND, target: f32) {
    let go = app(|a| {
        let wi = win_index(a, hwnd)?;
        let leader_rolled = a.data.iter().find(|d| d.id == a.wins[wi].group).map(|d| d.rolled).unwrap_or(false);
        if !leader_rolled || a.wins[wi].reveal_to == target {
            return None;
        }
        if a.wins[wi].reveal == 0.0 && target > 0.0 {
            a.wins[wi].rest = rect_in_parent(hwnd);
        }
        a.wins[wi].reveal_to = target;
        a.wins[wi].tick = now_ms();
        Some(())
    })
    .flatten();
    if go.is_some() {
        unsafe {
            if target > 0.0 {
                let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            // Timers on windows inside Explorer's desktop are unreliable; the control window's are not.
            frame_clock::start(CTL.with(|c| c.get()), T_ANIM);
        }
        // The whole open picture is put up before the window first grows over it.
        present(hwnd);
    }
}

/// One animation frame for every bound that is still opening or closing.
pub(crate) fn anim_tick() {
    let hs = app(|a| a.wins.iter().filter(|w| w.reveal != w.reveal_to).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    if hs.is_empty() {
        frame_clock::stop(T_ANIM);
        return;
    }
    for h in hs {
        reveal_step(h);
    }
}

pub(crate) fn reveal_step(hwnd: HWND) {
    let cell = native::spacing();
    let now = now_ms();
    let step = app(|a| {
        let wi = win_index(a, hwnd)?;
        let dpi = dpi_of(hwnd);
        let title_h = lay(hwnd, &client(hwnd), false, cell, a.icon_px).title_h;
        let w = &mut a.wins[wi];
        let dt = now.saturating_sub(w.tick) as f32 / ROLL_MS.load(Ordering::Relaxed).max(20) as f32;
        w.tick = now;
        w.reveal = if w.reveal_to > w.reveal { (w.reveal + dt).min(w.reveal_to) } else { (w.reveal - dt).max(w.reveal_to) };
        let full = w.full_h.max(title_h + 10);
        let h = title_h + ((full - title_h) as f32 * roll_curve(w.reveal)) as i32;
        // Open downwards; if that would run off the screen, open upwards instead.
        let mut top = w.rest.top;
        let mut o = POINT { x: 0, y: 0 };
        unsafe {
            let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
            let sr = RECT { left: w.rest.left + o.x, top: w.rest.top + o.y, right: w.rest.right + o.x, bottom: w.rest.top + o.y + full };
            let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() && sr.bottom > mi.rcWork.bottom {
                top = w.rest.top + title_h - h;
            }
        }
        let done = w.reveal == w.reveal_to;
        let _ = dpi;
        Some((w.rest.left, top, w.rest.right - w.rest.left, h, done))
    })
    .flatten();
    let Some((x, y, w_, h, _done)) = step else { return };
    if full_picture_height(hwnd).is_some() {
        // Only the clip and the window move. The clip leads when growing and follows when shrinking, so it
        // is never the smaller of the two.
        let growing = h > client(hwnd).bottom;
        if growing {
            comp::reveal(hwnd, w_, h, corner_px(hwnd), true);
        }
        unsafe {
            let _ = SetWindowPos(hwnd, None, x, y, w_, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if !growing {
            comp::reveal(hwnd, w_, h, corner_px(hwnd), true);
        }
        round_corners(hwnd);
        deco_follow(hwnd);
    } else {
        unsafe {
            let _ = SetWindowPos(hwnd, None, x, y, w_, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        round_corners(hwnd);
        present(hwnd);
    }
}

pub(crate) fn cursor_in_window(hwnd: HWND) -> bool {
    let c = cursor_pos();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom
}

/// After a menu or drag ends, close any revealed bound the pointer is no longer over.
pub(crate) fn settle_reveals() {
    let hs = app(|a| a.wins.iter().filter(|w| w.reveal_to > 0.0).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        if !cursor_in_window(h) {
            reveal_set(h, 0.0);
        }
    }
}

/// Is the bound resting on the bottom of its screen (on the taskbar)?
pub(crate) fn docked_at_bottom(hwnd: HWND) -> bool {
    let r = rect_in_parent(hwnd);
    unsafe {
        let mut o = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
        let sr = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y };
        let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(mon, &mut mi).as_bool() && sr.bottom >= mi.rcWork.bottom - 24 * dpi_of(hwnd) / 96
    }
}

/// A bound put down on the taskbar rolls itself up, to open as the pointer comes. The exception:
/// one that was opened by double-clicking while it rested on the taskbar stays open when it is
/// moved away and put back there.
pub(crate) fn auto_roll_on_dock(hwnd: HWND) {
    let (rolled, keep, locked) = app(|a| {
        let wi = win_index(a, hwnd)?;
        let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
        Some((leader.rolled, leader.keep_open, leader.locked))
    })
    .flatten()
    .unwrap_or((true, false, true));
    if !rolled && !keep && !locked && (docked_at_bottom(hwnd) || docked_at_top(hwnd)) {
        toggle_rollup_by(hwnd, false);
    }
}

pub(crate) fn toggle_rollup(hwnd: HWND) {
    toggle_rollup_by(hwnd, false);
}

/// Roll a bound up or down; `double_click` says the double-click on its title did it.
pub(crate) fn toggle_rollup_by(hwnd: HWND, double_click: bool) {
    let docked = docked_at_bottom(hwnd) || docked_at_top(hwnd);
    let cr = client(hwnd);
    let target = app(|a| {
        let wi = win_index(a, hwnd)?;
        let group = a.wins[wi].group;
        let l = lay(hwnd, &cr, false, (100, 100), 48);
        let mem = members(a, group);
        let rolled = a.data[mem[0]].rolled;
        if !rolled {
            a.wins[wi].full_h = if a.wins[wi].reveal > 0.0 { a.wins[wi].full_h } else { cr.bottom };
            a.wins[wi].no_reveal = true; // must leave and come back to reveal again
        }
        // Rolling up plays the closing animation (the open picture folds into the title bar);
        // opening is done at once, as it always was.
        let animate = !rolled && unsafe { IsWindowVisible(hwnd).as_bool() } && cr.bottom > l.title_h + 4;
        a.wins[wi].reveal = if animate { 1.0 } else { 0.0 };
        a.wins[wi].reveal_to = 0.0;
        a.wins[wi].tick = now_ms();
        for m in &mem {
            a.data[*m].rolled = !rolled;
            // Opening it by double-click while it rests on the taskbar is remembered; rolling it up forgets it.
            a.data[*m].keep_open = rolled && double_click && docked;
        }
        Some(if rolled { a.wins[wi].full_h } else { l.title_h })
    })
    .flatten();
    if let Some(h) = target {
        // A bound resting on the bottom of the screen (or the taskbar) folds down to its bottom
        // edge and opens upwards, so it stays put against the bottom.
        let r = rect_in_parent(hwnd);
        let mut top = r.top;
        unsafe {
            let mut o = POINT { x: 0, y: 0 };
            let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
            let sr = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y };
            let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() && sr.bottom >= mi.rcWork.bottom - 24 * dpi_of(hwnd) / 96 {
                top = r.bottom - h;
            }
            let animating = app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].reveal > 0.0)).flatten().unwrap_or(false);
            if !animating {
                let _ = SetWindowPos(hwnd, None, r.left, top, cr.right, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                a.wins[wi].rest = RECT { left: r.left, top, right: r.right, bottom: top + h };
            }
        });
        // (If it is folding up, the frames come from here.)
        frame_clock::start(CTL.with(|c| c.get()), T_ANIM);
        round_corners(hwnd);
        invalidate(hwnd);
        save_all();
    }
}

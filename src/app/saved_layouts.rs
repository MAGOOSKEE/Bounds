//! Saving, restoring and re-fitting whole layouts.
use super::*;

// ---------------------------------------------------------------- layouts

pub(crate) static MAX_AUTOSAVES: AtomicU32 = AtomicU32::new(14);
pub(crate) const WM_LAYOUT_SAVE: u32 = WM_APP + 20;
pub(crate) const WM_LAYOUT_RESTORE: u32 = WM_APP + 21;
pub(crate) const T_AUTOSAVE: usize = 6;
pub(crate) const T_AUTOSAVE_FIRST: usize = 7;
pub(crate) const T_DISPLAY: usize = 8;
/// How often a change of the screens has waited for Explorer.
pub(crate) static DISPLAY_WAITS: AtomicU32 = AtomicU32::new(0);
pub(crate) const DAY_SECS: u64 = 86_400;

thread_local! { pub(crate) static CUR_SIG: RefCell<String> = const { RefCell::new(String::new()) }; }
thread_local! {
    /// The monitors as they were before the last change, to carry bounds over to a new resolution.
    pub(crate) static PREV_MONS: RefCell<Vec<layouts::Mon>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub(crate) fn local_stamp(with_time: bool) -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    if with_time {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
    } else {
        format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
    }
}

/// A small picture of the desktop: wallpaper, loose icons and every bound, over all monitors.
/// The whole desktop window, rendered by Windows into a `w` x `h` picture whose top-left is the
/// virtual-screen point (ox, oy). None if the capture came back empty.
pub(crate) fn capture_desktop(ox: i32, oy: i32, w: i32, h: i32) -> Option<HBITMAP> {
    let desk = PARENT.with(|p| p.get());
    if desk.is_invalid() || w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let mut dr = RECT::default();
        let _ = GetWindowRect(desk, &mut dr);
        let (dw, dh) = (dr.right - dr.left, dr.bottom - dr.top);
        if dw <= 0 || dh <= 0 {
            return None;
        }
        let screen = GetDC(None);
        let cap_dc = CreateCompatibleDC(Some(screen));
        let cap = CreateCompatibleBitmap(screen, dw, dh);
        let o1 = SelectObject(cap_dc, cap.into());
        // PW_RENDERFULLCONTENT: includes content drawn by DirectComposition.
        let ok = windows::Win32::Storage::Xps::PrintWindow(desk, cap_dc, windows::Win32::Storage::Xps::PRINT_WINDOW_FLAGS(2)).as_bool();
        let mut result = None;
        if ok {
            // A blank (all black) result means the capture did not work.
            let mut lit = 0;
            for i in 0..64 {
                let c = GetPixel(cap_dc, (i * 37) % dw, (i * 53) % dh);
                if c.0 & 0x00FF_FFFF != 0 {
                    lit += 1;
                }
            }
            if lit > 4 {
                let out_dc = CreateCompatibleDC(Some(screen));
                let out = CreateCompatibleBitmap(screen, w, h);
                let o2 = SelectObject(out_dc, out.into());
                fill(out_dc, &RECT { left: 0, top: 0, right: w, bottom: h }, rgb(0x0f, 0x10, 0x13));
                let _ = BitBlt(out_dc, dr.left - ox, dr.top - oy, dw, dh, Some(cap_dc), 0, 0, SRCCOPY);
                SelectObject(out_dc, o2);
                let _ = DeleteDC(out_dc);
                result = Some(out);
            }
        }
        SelectObject(cap_dc, o1);
        let _ = DeleteDC(cap_dc);
        let _ = DeleteObject(cap.into());
        ReleaseDC(None, screen);
        result
    }
}

pub(crate) fn render_preview(mons: &[layouts::Mon]) -> Option<HBITMAP> {
    if mons.is_empty() {
        return None;
    }
    let (ox, oy) = layouts::virtual_origin(mons);
    let vw = mons.iter().map(|m| m.rect.right).max()? - ox;
    let vh = mons.iter().map(|m| m.rect.bottom).max()? - oy;
    // Full resolution: the preview shows the desktop exactly as it was.
    let scale = 1.0f32;
    let (pw, ph) = (((vw as f32) * scale) as i32, ((vh as f32) * scale) as i32);
    // Best: ask Windows for the desktop exactly as shown (wallpaper, icons with their names, and
    // the bounds), at full resolution.
    if let Some(bmp) = capture_desktop(ox, oy, pw, ph) {
        return Some(bmp);
    }
    let loose = native::visible_positions();
    let hwnds = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, pw, ph);
        let old = SelectObject(dc, bmp.into());
        fill(dc, &RECT { left: 0, top: 0, right: pw, bottom: ph }, rgb(0x0f, 0x10, 0x13));
        for m in mons {
            let r = RECT { left: ((m.rect.left - ox) as f32 * scale) as i32, top: ((m.rect.top - oy) as f32 * scale) as i32, right: ((m.rect.right - ox) as f32 * scale) as i32, bottom: ((m.rect.bottom - oy) as f32 * scale) as i32 };
            if let Some(wp) = layouts::wallpaper(screen, r.right - r.left, r.bottom - r.top) {
                let tmp = CreateCompatibleDC(Some(screen));
                let o = SelectObject(tmp, wp.into());
                let _ = BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(tmp), 0, 0, SRCCOPY);
                SelectObject(tmp, o);
                let _ = DeleteDC(tmp);
                let _ = DeleteObject(wp.into());
            }
            let b = CreateSolidBrush(rgb(0x3a, 0x3f, 0x4a));
            FrameRect(dc, &r, b);
            let _ = DeleteObject(b.into());
        }
        // Loose icons.
        app(|a| {
            let isz = ((a.icon_px as f32 * scale) as i32).max(8);
            for (name, x, y) in &loose {
                if let Some(it) = a.desk.iter().find(|i| &i.name == name) {
                    let _ = DrawIconEx(dc, (*x as f32 * scale) as i32, (*y as f32 * scale) as i32, it.icon, isz, isz, 0, None, DI_NORMAL);
                }
            }
        });
        // The bounds, drawn exactly as on the desktop.
        let mut o = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
        SetStretchBltMode(dc, HALFTONE);
        for h in hwnds {
            let r = rect_in_parent(h);
            let (w_, h_) = (r.right - r.left, r.bottom - r.top);
            if w_ < 4 || h_ < 4 {
                continue;
            }
            let (dx, dy) = (((r.left + o.x - ox) as f32 * scale) as i32, ((r.top + o.y - oy) as f32 * scale) as i32);
            if let Some((pdc, pbmp, _)) = compose(h, &RECT { left: 0, top: 0, right: w_, bottom: h_ }) {
                let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
                let _ = AlphaBlend(dc, dx, dy, ((w_ as f32) * scale) as i32, ((h_ as f32) * scale) as i32, pdc, 0, 0, w_, h_, bf);
                let _ = DeleteDC(pdc);
                let _ = DeleteObject(pbmp.into());
            }
        }
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        Some(bmp)
    }
}

/// Save the current arrangement as a layout. Returns its id.
pub(crate) fn save_layout(kind: layouts::Kind, name: Option<String>) -> Option<String> {
    save_all();
    let data = app(|a| a.data.clone())?;
    let boundd = app(|a| boundd_display_names(a)).unwrap_or_default();
    let icons: Vec<(String, i32, i32)> = native::visible_positions().into_iter().filter(|(n, _, _)| !boundd.contains(n)).collect();
    let mons = layouts::monitors();
    let now = unix_now();
    let kind_s = if kind == layouts::Kind::Auto { "auto" } else { "manual" };
    let meta = layouts::Meta {
        id: format!("{now}-{kind_s}"),
        name: name.unwrap_or_else(|| if kind == layouts::Kind::Auto { format!("Auto {}", local_stamp(false)) } else { format!("Layout {}", local_stamp(true)) }),
        kind,
        created: now,
        signature: layouts::signature(&mons),
        origin: layouts::virtual_origin(&mons),
        bounds: data.iter().filter(|d| d.tab == 0).count(),
        mons: mons.clone(),
    };
    let preview = render_preview(&mons);
    let ok = layouts::write(&meta, &data, &icons, preview);
    if let Some(b) = preview {
        unsafe {
            let _ = DeleteObject(b.into());
        }
    }
    log(&format!("layout saved {} ok={ok} bounds={}", meta.id, meta.bounds));
    ok.then_some(meta.id)
}

/// Swap the whole bound set for another (layout restore, monitor change).
pub(crate) fn replace_bounds(new: Vec<BoundData>) {
    let old = app(|a| {
        let hs: Vec<HWND> = a.wins.iter().map(|w| w.hwnd).collect();
        for w in a.wins.drain(..) {
            for it in w.items {
                it.free();
            }
        }
        a.next_id = new.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        a.data = new;
        hs
    })
    .unwrap_or_default();
    for h in old {
        unsafe {
            let _ = RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
    }
    let leaders: Vec<u32> = app(|a| a.data.iter().filter(|d| d.tab == 0).map(|d| d.id).collect()).unwrap_or_default();
    app(|a| {
        for g in leaders {
            ensure_window(a, g);
        }
    });
    reload_all();
    save_all();
}

pub(crate) fn restore_layout(id: &str) -> bool {
    let Some(mut l) = layouts::read(id) else { return false };
    let mons = layouts::monitors();
    let same = l.meta.mons.is_empty() && l.meta.signature == layouts::signature(&mons) || layouts::same_geometry(&l.meta.mons, &mons);
    layouts::remap(&mut l.bounds, &l.meta, &mons, RES_UNIFORM.load(Ordering::Relaxed), &deco_of());
    adapt_to_icon_cell(&mut l.bounds, &mons);
    replace_bounds(l.bounds);
    if same {
        native::place_many(&l.icons); // loose icons only line up when the monitors are the same
    }
    log(&format!("layout restored {id} same_monitors={same}"));
    true
}

/// Once a day: save an automatic layout, then keep only the newest few.
pub(crate) fn autosave_if_due() {
    let now = unix_now();
    if !AUTOSAVE.load(Ordering::Relaxed) {
        layouts::prune(MAX_AUTOSAVES.load(Ordering::Relaxed).max(1) as usize);
        return;
    }
    let due = layouts::list().into_iter().find(|m| m.kind == layouts::Kind::Auto).map(|m| now.saturating_sub(m.created) >= DAY_SECS).unwrap_or(true);
    if due {
        save_layout(layouts::Kind::Auto, None);
    }
    layouts::prune(MAX_AUTOSAVES.load(Ordering::Relaxed).max(1) as usize);
}

/// Monitors were plugged, unplugged or rearranged: switch to the layout remembered for this set.
/// While set, nothing is saved: the monitors are changing and what Windows does on the way must not
/// overwrite the layout that belongs to the old (or the new) set-up.
pub(crate) static SAVE_PAUSED: AtomicBool = AtomicBool::new(false);

/// Bounds that no longer touch any monitor are put on the primary one; the rest are left alone.
pub(crate) fn keep_on_monitors(data: &mut [BoundData], mons: &[layouts::Mon]) {
    let (ox, oy) = layouts::virtual_origin(mons);
    let Some(primary) = mons.iter().find(|m| m.primary).or(mons.first()).cloned() else { return };
    let mut n = 0;
    for d in data.iter_mut() {
        let (cx, cy) = (d.x + ox + d.w / 2, d.y + oy + 20);
        let on = mons.iter().any(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom);
        if !on {
            d.x = primary.rect.left + 60 + n * 30 - ox;
            d.y = primary.rect.top + 60 + n * 30 - oy;
            n += 1;
        }
    }
}

thread_local! {
    /// Where every bound was when the layout was worked out from another monitor set-up (until the person changes one).
    pub(crate) static DERIVED_BASE: RefCell<Option<Vec<(u32, i32, i32, i32, i32, bool)>>> = const { RefCell::new(None) };
}

pub(crate) fn layout_fingerprint(data: &[BoundData]) -> Vec<(u32, i32, i32, i32, i32, bool)> {
    data.iter().map(|d| (d.id, d.x, d.y, d.w, d.h, d.rolled)).collect()
}

/// The same layout, give or take the pixel or two a window gets rounded by.
pub(crate) fn same_fingerprint(a: &[(u32, i32, i32, i32, i32, bool)], b: &[(u32, i32, i32, i32, i32, bool)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.0 == q.0 && p.5 == q.5 && (p.1 - q.1).abs() <= 3 && (p.2 - q.2).abs() <= 3 && (p.3 - q.3).abs() <= 3 && (p.4 - q.4).abs() <= 3)
}

/// What each bound needs beyond its window, in pixels: (decoration each side, decoration above, title bar height).
/// One that never shows its title bar needs less above: the strip there is empty.
pub(crate) fn deco_of() -> impl Fn(&BoundData) -> (i32, i32, i32) {
    let themes = theme::load_all();
    move |d: &BoundData| {
        let dpi = if d.dpi > 0 { d.dpi } else { 96 };
        let empty = |bar: i32| if bar_mode(d) == 2 && !d.rolled { bar } else { 0 };
        match themes.iter().find(|t| t.id == d.theme) {
            Some(t) => {
                let bar = t.header_h * dpi / 96;
                let [left, over, right, _] = t.border().map(|b| b.overhang(dpi)).unwrap_or_default();
                (left.max(right), over - empty(bar), bar)
            }
            None => {
                let bar = theme::DEFAULT_HEADER_H * dpi / 96;
                (0, -empty(bar), bar)
            }
        }
    }
}

/// The bounds `current` on a monitor set-up: in the places remembered for exactly it; else in those of the most
/// similar set-up, carried over. `from`: the monitors they are placed for now (empty if nobody knows).
pub(crate) fn layout_for(mons: &[layouts::Mon], from: &[layouts::Mon], current: Vec<BoundData>) -> (Vec<BoundData>, &'static str) {
    let (mut d, how) = layout_for_raw(mons, from, current);
    let older = layouts::list().into_iter().filter_map(|m| layouts::read(&m.id)).map(|mut l| {
        layouts::remap(&mut l.bounds, &l.meta, mons, RES_UNIFORM.load(Ordering::Relaxed), &deco_of());
        l.bounds
    });
    let (ox, oy) = layouts::virtual_origin(mons);
    let corner = mons.iter().find(|m| m.primary).or(mons.first()).map(|m| (m.rect.left + 60 - ox, m.rect.top + 60 - oy)).unwrap_or((60, 60));
    let mended = layouts::mend(&mut d, older, corner);
    if mended > 0 {
        log(&format!("{mended} bounds had been saved without a place: put back from an older layout"));
    }
    adapt_to_icon_cell(&mut d, mons);
    (d, how)
}

/// Bounds saved at another desktop icon size: the same number of icons across and down at this one, and
/// the arrangement tidied if that made them overlap.
pub(crate) fn adapt_to_icon_cell(data: &mut [BoundData], mons: &[layouts::Mon]) {
    let cell = cell96();
    let themes = theme::load_all();
    let mut any = false;
    for d in data.iter_mut() {
        if d.cell_w > 0 && d.cell_h > 0 && (d.cell_w, d.cell_h) != cell {
            let dpi = if d.dpi > 0 { d.dpi } else { 96 };
            let (fw, fh) = (cell.0 as f32 / d.cell_w as f32, cell.1 as f32 / d.cell_h as f32);
            // (Explorer's icon spacing differs by a pixel or two from one resolution to another: that is not a new icon size.)
            if (fw - 1.0).abs() > 0.03 || (fh - 1.0).abs() > 0.03 {
                let (pad, th) = (6 * dpi / 96, themes.iter().find(|t| t.id == d.theme).map(|t| t.header_h).unwrap_or(theme::DEFAULT_HEADER_H) * dpi / 96);
                d.w = scale_cells(d.w, 2 * pad, fw);
                d.h = scale_cells(d.h, th + 2 * pad, fh);
                any = true;
            }
            d.cell_w = cell.0;
            d.cell_h = cell.1;
        }
    }
    if any && !RES_UNIFORM.load(Ordering::Relaxed) {
        layouts::tidy(data, mons, &deco_of());
    }
}

fn layout_for_raw(mons: &[layouts::Mon], from: &[layouts::Mon], mut current: Vec<BoundData>) -> (Vec<BoundData>, &'static str) {
    let uniform = RES_UNIFORM.load(Ordering::Relaxed);
    let deco = deco_of();
    layouts::at_own_scale(&mut current, from);
    // (A layout that was only ever worked out from another set-up stays marked so until the person changes it.)
    let done = |d: Vec<BoundData>, derived: bool, how| {
        DERIVED_BASE.with(|b| *b.borrow_mut() = derived.then(|| layout_fingerprint(&d)));
        (d, how)
    };
    let carried = |bounds: &[BoundData], to: &[layouts::Mon]| {
        let mut d = bounds.to_vec();
        layouts::fit(&mut d, from, layouts::virtual_origin(from), to, uniform, &deco);
        d
    };
    // No bounds file, or one that was damaged: then a remembered layout is all there is to go by.
    let nothing = current.is_empty() && from.is_empty();
    let remembered = layouts::config_for(mons);
    if layouts::same_geometry(from, mons) && !layouts::degenerate(&current) {
        let derived = remembered.is_some_and(|c| c.derived);
        return done(current, derived, "as saved for these monitors");
    }
    if let Some(mut c) = remembered {
        if nothing {
            return done(c.bounds, c.derived, "remembered for these monitors (there was no bounds file)");
        }
        if !c.shared {
            layouts::bring_along(&mut current, &mut c.bounds);
        }
        return done(layouts::at_places(&carried(&current, mons), &c.bounds, mons, &deco), c.derived, "remembered for these monitors");
    }
    let also = (!from.is_empty()).then(|| {
        let text = model::load_text().unwrap_or_default();
        layouts::Config { mons: from.to_vec(), bounds: current.clone(), derived: text.lines().take_while(|l| !l.starts_with("[bound ")).any(|l| l.trim() == "derived=1"), shared: true }
    });
    if let Some((om, od)) = layouts::closest_config(mons, also) {
        let mut d = if nothing { od } else { layouts::at_places(&carried(&current, &om), &od, &om, &deco) };
        layouts::fit(&mut d, &om, layouts::virtual_origin(&om), mons, uniform, &deco);
        keep_on_monitors(&mut d, mons);
        return done(d, true, "carried over from a similar set-up");
    }
    done(current, false, "as saved")
}

pub(crate) fn on_display_change() {
    SAVE_PAUSED.store(true, Ordering::Relaxed);
    on_display_change_inner();
    SAVE_PAUSED.store(false, Ordering::Relaxed);
    save_all();
}

pub(crate) fn on_display_change_inner() {
    let snap = DISPLAY_SNAP.lock().ok().and_then(|mut s| s.take());
    let mons = layouts::monitors();
    let key = layouts::geom_key(&mons);
    let old_key = CUR_SIG.with(|c| c.borrow().clone());
    let old_mons = PREV_MONS.with(|p| p.borrow().clone());
    // The bounds as the person left them, before Windows touched anything.
    if let Some(mut before) = snap {
        layouts::at_own_scale(&mut before, &old_mons);
        app(|a| a.data = before.clone());
        if key != old_key && !old_mons.is_empty() {
            // Keep the layout of the old set-up exactly, so coming back puts every bound back where it was.
            let derived = DERIVED_BASE.with(|d| d.borrow().as_ref().is_some_and(|b| same_fingerprint(b, &layout_fingerprint(&before))));
            layouts::write_config(&old_mons, &before, derived);
        }
    }
    let changed = key != old_key;
    let before = app(|a| a.data.clone()).unwrap_or_default();
    if changed {
        CUR_SIG.with(|c| *c.borrow_mut() = key.clone());
        PREV_MONS.with(|p| *p.borrow_mut() = mons.clone());
    }
    // (`layout_for` goes by the new cell: it is not a change of the icon size to follow later. On the same screens it
    // is one, and `guard_tick` sees to it.)
    if changed && note_spacing().is_none() {
        LAST_ND.store(native::dpi_fresh(), Ordering::Relaxed);
    }
    refresh_display_metrics();
    if !changed {
        return;
    }
    // (The rescaling above may have changed the data: go on from what it was.)
    app(|a| a.data = before.clone());
    let (mut data, how) = layout_for(&mons, &old_mons, before);
    keep_on_monitors(&mut data, &mons);
    log(&format!("display change -> {key}: {how}"));
    // (A layout worked out from another set-up stays "derived" only if it is left as it was: note it as it is now.)
    DERIVED_BASE.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_some() {
            *d = Some(layout_fingerprint(&data));
        }
    });
    replace_bounds(data);
    schedule_icon_restore();
}

pub(crate) fn open_path(p: &std::path::Path) {
    let wp = wide(&bounds_core::integration::path_for_others(p).to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wp.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

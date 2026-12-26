//! What is under the pointer, and what a click or a drag does with it.
use super::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};

// ---------------------------------------------------------------- hit testing and input

pub(crate) fn lo(l: LPARAM) -> i32 {
    (l.0 & 0xFFFF) as i16 as i32
}
pub(crate) fn hi(l: LPARAM) -> i32 {
    ((l.0 >> 16) & 0xFFFF) as i16 as i32
}

pub(crate) struct Snap {
    pub(crate) cr: RECT,
    pub(crate) l: Lay,
    pub(crate) hit: Hit,
    pub(crate) portal: bool,
    pub(crate) locked: bool,
    pub(crate) zone: u8,
    pub(crate) sb: Option<(RECT, RECT, i32)>,
}

pub(crate) fn snapshot(hwnd: HWND, x: i32, y: i32) -> Option<Snap> {
    let cr = client(hwnd);
    let cell = native::spacing();
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        let portal = !d.portal.is_empty();
        let explore = portal && d.explore;
        let l = lay(hwnd, &cr, explore, cell, a.icon_px);
        let ntabs = members(a, w.group).len();
        let sbar = scrollbar(&l, &cr, w.scroll, w.items.len());
        // A rolled-up bound that is open (under the pointer) can be resized taller or shorter; only
        // its bar, folded up, has no height to change.
        // (The edges are where they are shown: for a drop-down with its label at the bottom, the pointer's
        // height is turned back from the layout's to the window's own.)
        let mut zone = if leader.locked { 0 } else { resize_zone(&l, &cr, leader.rolled && cr.bottom <= l.title_h + 4, x, disp_y(hwnd, y)) };
        // (Without a title bar the upper edge is that of the body. It is a slim one: right under it is the strip
        // that moves the bound, which is wanted more often.)
        let bare = bare_top(a, hwnd);
        let edge = if bare > 0 { l.grip / 2 } else { 0 };
        if !leader.locked && (bare..bare + edge).contains(&y) {
            zone |= 4;
        }
        let header_on = header_shown(leader, w, leader.rolled || cr.bottom <= l.title_h + 2 || is_flipped(hwnd));
        let buttons = style_of(a, &leader.theme).buttons && header_on;
        // A widget has nothing to select, so it can be moved by any part of it. (A click on a note writes in it.)
        let drag_anywhere = !d.widget.is_empty() && d.widget_kind() != "notes";
        let hit = if zone != 0 {
            Hit::None
        } else if buttons && pt_in(&l.ham, x, y) {
            Hit::Ham
        } else if buttons && pt_in(&l.close, x, y) {
            Hit::Close
        } else if explore && pt_in(&l.up, x, y) {
            Hit::Up
        } else if y < l.title_h && !header_on {
            Hit::None // a hidden title bar is still a place to grab the bound
        } else if !header_on && y >= l.title_h && y < l.title_h + edge + grab_h(&l) {
            Hit::Grab
        } else if y < l.title_h && w.find.is_some() {
            Hit::None // the search box is there now
        } else if y < l.title_h {
            if ntabs > 1 && tab_strip() {
                (0..ntabs).find(|&i| pt_in(&tab_rect(&l, ntabs, i), x, y)).map(Hit::Tab).unwrap_or(Hit::None)
            } else if explore && !w.nav.is_empty() {
                w.seg_rects.borrow().iter().position(|r| pt_in(r, x, y)).map(Hit::Seg).unwrap_or(Hit::None)
            } else if pt_in(&w.title_rect.get(), x, y) {
                Hit::Title
            } else {
                Hit::None
            }
        } else if cr.bottom <= l.title_h + 2 {
            Hit::None
        } else if sbar.as_ref().is_some_and(|(t, _, _)| pt_in(t, x, y)) {
            Hit::Scroll
        } else {
            (0..w.items.len()).find(|&i| pt_in(&item_rect(&l, &cr, w.scroll, i), x, y)).map(Hit::Item).unwrap_or(if drag_anywhere { Hit::Grab } else { Hit::Body })
        };
        Some(Snap { cr, l, hit, portal, locked: leader.locked, zone, sb: sbar })
    })
    .flatten()
}

/// Demo recording (BOUNDS_DEMO): a virtual pointer that the recorder moves with WM_DEMO_CURSOR,
/// so demonstrations can be recorded without touching the real mouse.
pub(crate) static DEMO_CURSOR: Mutex<Option<POINT>> = Mutex::new(None);
pub(crate) const WM_DEMO_CURSOR: u32 = WM_APP + 50;
/// Test copy (BOUNDS_MULTI): behave as if the graphics device had been taken away.
pub(crate) const WM_TEST_LOSE_GRAPHICS: u32 = WM_APP + 61;

pub(crate) fn cursor_pos() -> POINT {
    if let Ok(d) = DEMO_CURSOR.lock() {
        if let Some(p) = *d {
            return p;
        }
    }
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
    }
    c
}

/// The gap to leave between neighbouring bounds: the most common gap already between your bounds
/// (so new layouts match the spacing you use), else a default.
pub(crate) fn detect_gap(others: &[RECT], default: i32) -> i32 {
    let mut gaps: Vec<i32> = vec![];
    let overlap = |a0: i32, a1: i32, b0: i32, b1: i32| a0 < b1 && b0 < a1;
    for (i, a) in others.iter().enumerate() {
        for b in others.iter().skip(i + 1) {
            if overlap(a.top, a.bottom, b.top, b.bottom) {
                let g = if b.left >= a.right { b.left - a.right } else if a.left >= b.right { a.left - b.right } else { -1 };
                if (2..=80).contains(&g) {
                    gaps.push(g);
                }
            }
            if overlap(a.left, a.right, b.left, b.right) {
                let g = if b.top >= a.bottom { b.top - a.bottom } else if a.top >= b.bottom { a.top - b.bottom } else { -1 };
                if (2..=80).contains(&g) {
                    gaps.push(g);
                }
            }
        }
    }
    gaps.sort_unstable();
    let (mut best, mut best_n, mut i) = (default, 0, 0);
    while i < gaps.len() {
        let mut j = i;
        while j < gaps.len() && (gaps[j] - gaps[i]).abs() <= 1 {
            j += 1;
        }
        if j - i > best_n {
            best_n = j - i;
            best = gaps[i];
        }
        i = j.max(i + 1);
    }
    best
}

/// Closest of `targets` to `value`, if within `thr`: returns the correction to add.
pub(crate) fn nearest(value: i32, targets: &[i32], thr: i32) -> Option<i32> {
    targets.iter().map(|t| t - value).filter(|d| d.abs() <= thr).min_by_key(|d| d.abs())
}

/// Snap a bound rectangle (screen coordinates) to the screen edges and to other bounds. (What counts is what
/// can be seen: the empty strip of one that never shows its title bar is left out.)
/// `mode` 0 = moving the whole bound, otherwise the resize edges being dragged (L=1 R=2 T=4 B=8).
/// Holding Alt turns snapping off.
pub(crate) fn snap_rect(hwnd: HWND, mut r: RECT, mode: u8) -> RECT {
    if !SNAP.load(Ordering::Relaxed) || unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
        return r;
    }
    let dpi = dpi_of(hwnd);
    let thr = 12 * dpi / 96;
    let work = unsafe {
        let mon = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() { mi.rcWork } else { return r }
    };
    let others: Vec<RECT> = app(|a| {
        // (Those that move along are no edges to stop at.)
        a.wins.iter().filter(|w| w.hwnd != hwnd && !(mode == 0 && together::has(hwnd) && together::has(w.hwnd))).map(|w| unsafe {
            let mut o = RECT::default();
            let _ = GetWindowRect(w.hwnd, &mut o);
            o.top += bare_top(a, w.hwnd);
            o
        }).collect()
    })
    .unwrap_or_default();
    let bare = app(|a| bare_top(a, hwnd)).unwrap_or(0);
    r.top += bare;
    let gap = detect_gap(&others, 10 * dpi / 96);

    // Candidate x positions for the bound's left edge and right edge (and y for top/bottom).
    let mut lefts = vec![work.left];
    let mut rights = vec![work.right];
    let mut tops = vec![work.top];
    let mut bottoms = vec![work.bottom];
    for o in &others {
        let v_near = r.top < o.bottom + thr && o.top < r.bottom + thr;
        let h_near = r.left < o.right + thr && o.left < r.right + thr;
        lefts.push(o.left); // line up
        rights.push(o.right);
        tops.push(o.top);
        bottoms.push(o.bottom);
        if v_near {
            lefts.push(o.right + gap); // sit beside, leaving the usual gap
            rights.push(o.left - gap);
        }
        if h_near {
            tops.push(o.bottom + gap);
            bottoms.push(o.top - gap);
        }
    }
    if mode == 0 {
        // Centres: the middle of the screen, and the middle of any other bound.
        let mut cxs = vec![(work.left + work.right) / 2];
        let mut cys = vec![(work.top + work.bottom) / 2];
        for o in &others {
            cxs.push((o.left + o.right) / 2);
            cys.push((o.top + o.bottom) / 2);
        }
        let (mx, my) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let dx = [nearest(r.left, &lefts, thr), nearest(r.right, &rights, thr), nearest(mx, &cxs, thr)].into_iter().flatten().min_by_key(|d| d.abs());
        let dy = [nearest(r.top, &tops, thr), nearest(r.bottom, &bottoms, thr), nearest(my, &cys, thr)].into_iter().flatten().min_by_key(|d| d.abs());
        if let Some(d) = dx { r.left += d; r.right += d; }
        if let Some(d) = dy { r.top += d; r.bottom += d; }
    } else {
        if mode & 1 != 0 { if let Some(d) = nearest(r.left, &lefts, thr) { r.left += d; } }
        if mode & 2 != 0 { if let Some(d) = nearest(r.right, &rights, thr) { r.right += d; } }
        if mode & 4 != 0 { if let Some(d) = nearest(r.top, &tops, thr) { r.top += d; } }
        if mode & 8 != 0 { if let Some(d) = nearest(r.bottom, &bottoms, thr) { r.bottom += d; } }
    }
    r.top -= bare;
    r
}

pub(crate) fn apply_drag(hwnd: HWND, d: Drag) {
    let l = lay(hwnd, &client(hwnd), false, native::spacing(), 48);
    let c = cursor_pos();
    let (dx, dy) = (c.x - d.c0.x, c.y - d.c0.y);
    let mut r = d.r0;
    if d.mode == 0 {
        r.left += dx;
        r.right += dx;
        r.top += dy;
        r.bottom += dy;
    } else {
        let (min_w, min_h) = (l.cw + l.pad * 2, l.title_h + 2 * l.pad + l.ch * 3 / 4); // at least 0.75 of an item high
        if d.mode & 1 != 0 { r.left = (r.left + dx).min(r.right - min_w); }
        if d.mode & 2 != 0 { r.right = (r.right + dx).max(r.left + min_w); }
        if d.mode & 4 != 0 { r.top = (r.top + dy).min(r.bottom - min_h); }
        if d.mode & 8 != 0 { r.bottom = (r.bottom + dy).max(r.top + min_h); }
    }
    // A bound can be any size (in icon cells, with decimals, and no shorter than 0.75 of an icon),
    // but it snaps to whole cells when it comes close to one. Holding Alt resizes without snapping.
    if d.mode != 0 && SNAP_CELLS.load(Ordering::Relaxed) && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0 {
        // One decimal place at most, and a whole number when it comes close to one.
        let near_whole = |v: f32| {
            let w = v.round();
            if w >= 1.0 && (v - w).abs() < 0.12 { w } else { (v * 10.0).round() / 10.0 }
        };
        if d.mode & 3 != 0 {
            let cols = near_whole((r.right - r.left - 2 * l.pad) as f32 / l.cw as f32).max(1.0);
            let target = 2 * l.pad + (cols * l.cw as f32).round() as i32;
            if d.mode & 2 != 0 {
                r.right = r.left + target;
            } else {
                r.left = r.right - target;
            }
        }
        if d.mode & 12 != 0 {
            let rows = near_whole((r.bottom - r.top - l.title_h - 2 * l.pad) as f32 / l.ch as f32).max(0.75);
            let target = l.title_h + 2 * l.pad + (rows * l.ch as f32).round() as i32;
            if d.mode & 8 != 0 {
                r.bottom = r.top + target;
            } else {
                r.top = r.bottom - target;
            }
        }
    }
    // A rolled-up bound snaps by its rolled height, not the height it opens to.
    let full_bottom = r.bottom;
    let rolled = app(|a| {
        let wi = win_index(a, hwnd)?;
        a.data.iter().find(|x| x.id == a.wins[wi].group).map(|x| x.rolled)
    })
    .flatten()
    .unwrap_or(false);
    let open_h = r.bottom - r.top;
    if rolled && d.mode == 0 {
        r.bottom = r.top + l.title_h;
    }
    let _ = full_bottom;
    // Snap in screen coordinates, then convert back to the desktop's own.
    let mut o = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
    }
    let sr = snap_rect(hwnd, RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y }, d.mode);
    let mut r = RECT { left: sr.left - o.x, top: sr.top - o.y, right: sr.right - o.x, bottom: sr.bottom - o.y };
    if d.mode == 0 {
        r = together::keep_in(hwnd, r);
    }
    if rolled && d.mode == 0 {
        // A rolled-up bound that is open (under the pointer) has a snap point of its own: the bottom
        // of the whole bound against the bottom of the screen. It then rests on the bottom, as the
        // bar, and opens upwards from there.
        let mut rest_top = r.top;
        if SNAP.load(Ordering::Relaxed) && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0 && open_h > l.title_h + 4 {
            let thr = 12 * l.s / 96;
            let probe = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.top + o.y + open_h };
            let work = unsafe {
                let mon = MonitorFromRect(&probe, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                GetMonitorInfoW(mon, &mut mi).as_bool().then_some(mi.rcWork)
            };
            if let Some(work) = work {
                let delta = work.bottom - probe.bottom;
                let bar_bottom = probe.top + l.title_h;
                if delta.abs() <= thr && bar_bottom < work.bottom - thr {
                    r.top += delta;
                    rest_top = r.top + open_h - l.title_h;
                }
            }
        }
        // Remember where it rests, so closing it again does not send it back to the old spot.
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                a.wins[wi].rest = RECT { left: r.left, top: rest_top, right: r.right, bottom: rest_top + l.title_h };
            }
        });
        r.bottom = r.top + open_h;
    } else if rolled {
        // Resizing a rolled-up bound: remember the new width (and, while it is open, the new
        // height) so rolling back up does not restore the old size.
        let th = l.title_h;
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                let w = &mut a.wins[wi];
                w.rest.left = r.left;
                w.rest.right = r.right;
                if d.mode & 4 != 0 && w.reveal == 0.0 {
                    w.rest.top = r.top;
                }
                if d.mode & 12 != 0 && r.bottom - r.top > th + 4 {
                    w.full_h = r.bottom - r.top;
                }
            }
        });
    }
    unsafe {
        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    if d.mode == 0 {
        together::along(hwnd);
    }
    if d.mode != 0 {
        // The size in icon cells, next to the pointer: "w x h" from a corner, one number from a side.
        let cells = |v: f32| -> String {
            // One decimal ("2", "2.5"), except the shortest height, 0.75.
            let t = if (v - 0.75).abs() < 0.03 { format!("{v:.2}") } else { format!("{v:.1}") };
            t.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        let cols = (r.right - r.left - 2 * l.pad) as f32 / l.cw.max(1) as f32;
        let rows = (r.bottom - r.top - l.title_h - 2 * l.pad) as f32 / l.ch.max(1) as f32;
        let text = match (d.mode & 3 != 0, d.mode & 12 != 0) {
            (true, true) => format!("{} x {}", cells(cols), cells(rows)),
            (true, false) => cells(cols),
            (false, true) => cells(rows),
            _ => String::new(),
        };
        tip_show(&text, c);
    }
    if d.mode != 0 {
        round_corners(hwnd);
        present(hwnd);
    }
}

thread_local! {
    pub(crate) static TIP: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    pub(crate) static TIP_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(crate) unsafe extern "system" fn tip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let cr = client(hwnd);
                fill(dc, &cr, rgb(78, 84, 96));
                fill(dc, &RECT { left: 1, top: 1, right: cr.right - 1, bottom: cr.bottom - 1 }, rgb(30, 33, 40));
                let font = app(|a| fonts_for(a, dpi_of(hwnd)).1).unwrap_or_default();
                SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                let text = TIP_TEXT.with(|t| t.borrow().clone());
                let mut tr = cr;
                text_at(dc, &text, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX, rgb(240, 242, 246), false);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// A small readout beside the pointer (the size while resizing).
pub(crate) fn tip_show(text: &str, at: POINT) {
    if text.is_empty() {
        tip_hide();
        return;
    }
    TIP_TEXT.with(|t| *t.borrow_mut() = text.to_string());
    unsafe {
        let dpi = dpi_at(at);
        let font = app(|a| fonts_for(a, dpi).1).unwrap_or_default();
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        let tw = text_w(dc, text);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        let (w, h) = (tw + 18 * dpi / 96, 24 * dpi / 96);
        let area = work_area_at(at);
        let x = (at.x + 18 * dpi / 96).min(area.right - w).max(area.left);
        let y = (at.y + 22 * dpi / 96).min(area.bottom - h).max(area.top);
        let cur = TIP.with(|t| t.get());
        if cur.is_invalid() {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let nh = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("BoundsTip"), w!(""), WS_POPUP, x, y, w, h, None, None, Some(hinst), None).unwrap_or_default();
            if nh.is_invalid() {
                return;
            }
            let _ = SetLayeredWindowAttributes(nh, COLORREF(0), 240, LWA_ALPHA);
            TIP.with(|t| t.set(nh));
            let _ = ShowWindow(nh, SW_SHOWNOACTIVATE);
        } else {
            let _ = SetWindowPos(cur, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(cur), None, false);
        }
    }
}

pub(crate) fn tip_hide() {
    let h = TIP.with(|t| t.replace(HWND::default()));
    if !h.is_invalid() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

thread_local! { pub(crate) static COMBO_CURSOR: Cell<Option<HCURSOR>> = const { Cell::new(None) }; }

/// The cursor for moving a bound by its title text: the four-way move arrows, a slash, and a text
/// reticle (the I-beam), drawn here because Windows has no cursor for the two together.
pub(crate) fn combo_cursor() -> HCURSOR {
    if let Some(c) = COMBO_CURSOR.with(|c| c.get()) {
        return c;
    }
    const N: usize = 32;
    let mut ink = [false; N * N];
    let mut put = |x: i32, y: i32| {
        if (0..N as i32).contains(&x) && (0..N as i32).contains(&y) {
            ink[y as usize * N + x as usize] = true;
        }
    };
    // Move arrows: a cross with an arrowhead at each end, centred at (9, 11).
    let (cx, cy) = (9, 11);
    for k in -6..=6 {
        put(cx + k, cy);
        put(cx, cy + k);
    }
    for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
        for step in 0..4 {
            for w in -step..=step {
                let (x, y) = if dx == 0 { (cx + w, cy + dy * (8 - step)) } else { (cx + dx * (8 - step), cy + w) };
                put(x, y);
            }
        }
    }
    // The slash between them.
    for k in 0..=15 {
        put(19 + k / 3, 19 - k);
    }
    // The text reticle: a vertical bar with a short bar at each end.
    for y in 4..=19 {
        put(27, y);
    }
    for x in 24..=30 {
        put(x, 4);
        put(x, 19);
    }
    // Black ink with a white edge, so it shows on any background.
    let mut px = [0u32; N * N];
    for y in 0..N as i32 {
        for x in 0..N as i32 {
            let on = |xx: i32, yy: i32| (0..N as i32).contains(&xx) && (0..N as i32).contains(&yy) && ink[yy as usize * N + xx as usize];
            if on(x, y) {
                px[y as usize * N + x as usize] = 0xFF00_0000;
            } else if (-1..=1).any(|dy| (-1..=1).any(|dx| on(x + dx, y + dy))) {
                px[y as usize * N + x as usize] = 0xFFFF_FFFF;
            }
        }
    }
    unsafe {
        let screen = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: N as i32, biHeight: -(N as i32), biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
        ReleaseDC(None, screen);
        if color.is_invalid() || bits.is_null() {
            return LoadCursorW(None, IDC_SIZEALL).unwrap_or_default();
        }
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, N * N);
        let mask = CreateBitmap(N as i32, N as i32, 1, 1, None);
        let info = ICONINFO { fIcon: false.into(), xHotspot: 9, yHotspot: 11, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        let cur = HCURSOR(icon.0);
        COMBO_CURSOR.with(|c| c.set(Some(cur)));
        cur
    }
}

/// The cursor a bound wants at a point in its window; None = the ordinary pointer. The resize
/// arrows at the edges, a hand on the buttons, the move arrows on the title bar, and move arrows
/// with a text reticle over the title text (click to rename). While a menu is open: the plain pointer.
pub(crate) fn cursor_for(hwnd: HWND, x: i32, y: i32) -> Option<HCURSOR> {
    if MODAL.with(|m| m.get()) > 0 {
        return None;
    }
    let s = snapshot(hwnd, x, y)?;
    let load = |id| unsafe { LoadCursorW(None, id).ok() };
    match s.zone {
        1 | 2 => return load(IDC_SIZEWE),
        4 | 8 => return load(IDC_SIZENS),
        5 | 10 => return load(IDC_SIZENWSE),
        6 | 9 => return load(IDC_SIZENESW),
        _ => {}
    }
    match s.hit {
        Hit::Ham | Hit::Close | Hit::Up | Hit::Seg(_) => load(IDC_HAND),
        Hit::Title if !s.locked => Some(combo_cursor()),
        Hit::None if y < s.l.title_h && !s.locked => load(IDC_SIZEALL),
        Hit::Grab if !s.locked && y < s.l.title_h + s.l.grip / 2 + grab_h(&s.l) && shape_top(hwnd) > 0 => load(IDC_SIZEALL),
        _ => None,
    }
}

pub(crate) fn set_hover(hwnd: HWND, in_win: bool, hit: Hit) {
    let changed = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &mut a.wins[wi];
        let hv = if matches!(hit, Hit::Item(_) | Hit::Body | Hit::None) { Hit::None } else { hit };
        let hi = if let (true, Hit::Item(i)) = (in_win, hit) { Some(i) } else { None };
        let ch = w.hover_win != in_win || w.hover != hv || w.hover_item != hi;
        w.hover_win = in_win;
        w.hover = hv;
        w.hover_item = hi;
        Some(ch)
    })
    .flatten()
    .unwrap_or(false);
    if changed {
        invalidate(hwnd);
    }
}

/// Is `p` (screen) over another bound window? Returns that window.
pub(crate) fn bound_under(p: POINT, except: HWND) -> Option<HWND> {
    app(|a| a.wins.iter().map(|w| w.hwnd).filter(|h| *h != except).find(|h| unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(*h, &mut r);
        r.top += bare_top(a, *h);
        p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
    }))
    .flatten()
}

pub(crate) const T_TWEEN: usize = 16;
pub(crate) const T_GUARD: usize = 17;
pub(crate) static LAST_SPACING: AtomicU64 = AtomicU64::new(0);
pub(crate) static LAST_ND: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The desktop's icon cell at 96 dpi: what a bound's size is counted in.
pub(crate) fn cell96() -> (i32, i32) {
    let (cx, cy) = native::spacing();
    let nd = native::dpi().max(1);
    (cx * 96 / nd, cy * 96 / nd)
}

fn spacing_key() -> u64 {
    let (cx, cy) = native::spacing_fresh();
    ((cx as u64) << 32) | cy as u64
}

/// The scaling is another one, but Explorer has not laid its icons out for it yet: a cell cannot be measured.
pub(crate) fn spacing_lags() -> bool {
    let (seen, nd) = (LAST_SPACING.load(Ordering::Relaxed), LAST_ND.load(Ordering::Relaxed));
    seen != 0 && nd > 0 && native::dpi_fresh() != nd && spacing_key() == seen
}

/// Take note of the desktop's icon spacing. `Some`: it is another one, and a cell is this many times as wide and as
/// high as before. (Measured at 96 dpi: a change of the scaling alone gives 1 and 1.)
pub(crate) fn note_spacing() -> Option<(f32, f32)> {
    let key = spacing_key();
    if LAST_SPACING.load(Ordering::Relaxed) == key {
        return None;
    }
    // (Asking Explorer lets waiting messages in, which may bring this here again: it comes first.)
    let px = desktop_icon_px();
    let prev = LAST_SPACING.swap(key, Ordering::Relaxed);
    if prev == key {
        return None;
    }
    let nd = native::dpi_fresh().max(1);
    let prev_nd = LAST_ND.swap(nd, Ordering::Relaxed);
    if prev == 0 {
        return None;
    }
    let at96 = |k: u64, dpi: i32| ((k >> 32) as f32 * 96.0 / dpi as f32, (k & 0xFFFF_FFFF) as f32 * 96.0 / dpi as f32);
    let ((cx, cy), (old_cx, old_cy)) = (at96(key, nd), at96(prev, if prev_nd > 0 { prev_nd } else { nd }));
    let (fw, fh) = (cx / old_cx.max(1.0), cy / old_cy.max(1.0));
    app(|a| {
        // The saved setting may lag behind; follow the spacing's change if it did not move.
        if px != a.icon_px {
            a.icon_px = px;
        } else if (fh - 1.0).abs() > 0.025 {
            a.icon_px = ((a.icon_px as f32 * fh).round() as i32).clamp(16, 256);
        }
    });
    Some((fw, fh))
}

/// A size made of `n` icon cells and a fixed part (padding, title bar) when a cell changes by `f`.
pub(crate) fn scale_cells(len: i32, fixed: i32, f: f32) -> i32 {
    (fixed as f32 + (len - fixed).max(0) as f32 * f).round() as i32
}

/// The desktop's icon size changed: every bound keeps showing the same number of icons across and
/// down, and a bound that grew pushes the ones beside and below it along, keeping the gaps between them.
pub(crate) fn rescale_windows(fw: f32, fh: f32) {
    let hs = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    if hs.iter().any(|h| !alive(*h)) {
        return;
    }
    // (window, rectangle before, rectangle after, rolled up, the height it opens to)
    let mut items: Vec<(HWND, RECT, RECT, bool, i32)> = vec![];
    for h in hs {
        let r = rect_in_parent(h);
        let (pad, th) = (6 * dpi_of(h) / 96, head_px(h));
        let open = r.bottom - r.top > th + 2;
        let rolled = app(|a| win_index(a, h).and_then(|wi| a.data.iter().find(|d| d.id == a.wins[wi].group).map(|d| d.rolled))).flatten().unwrap_or(false);
        let nw = scale_cells(r.right - r.left, 2 * pad, fw);
        let full = app(|a| win_index(a, h).map(|wi| a.wins[wi].full_h)).flatten().unwrap_or(r.bottom - r.top);
        let nfull = scale_cells(full, th + 2 * pad, fh);
        let nh = if rolled && !open { r.bottom - r.top } else { scale_cells(r.bottom - r.top, th + 2 * pad, fh) };
        items.push((h, r, RECT { left: r.left, top: r.top, right: r.left + nw, bottom: r.top + nh }, rolled && !open, nfull));
    }
    // Push along: a bound that was beside or below another keeps its gap to it.
    let overlap = |a0: i32, a1: i32, b0: i32, b1: i32| a0 < b1 && b0 < a1;
    for _ in 0..items.len().max(1) {
        let mut moved = false;
        for i in 0..items.len() {
            for j in 0..items.len() {
                if i == j || items[j].3 {
                    continue;
                }
                let (oi, oj) = (items[i].1, items[j].1);
                let ni = items[i].2;
                // j below i
                if oj.top >= oi.bottom - 2 && overlap(oi.left, oi.right, oj.left, oj.right) {
                    let need = ni.bottom + (oj.top - oi.bottom).clamp(0, 24);
                    if items[j].2.top < need {
                        let d = need - items[j].2.top;
                        items[j].2.top += d;
                        items[j].2.bottom += d;
                        moved = true;
                    }
                }
                // j to the right of i
                if oj.left >= oi.right - 2 && overlap(oi.top, oi.bottom, oj.top, oj.bottom) {
                    let need = ni.right + (oj.left - oi.right).clamp(0, 24);
                    if items[j].2.left < need {
                        let d = need - items[j].2.left;
                        items[j].2.left += d;
                        items[j].2.right += d;
                        moved = true;
                    }
                }
            }
        }
        if !moved {
            break;
        }
    }
    for (h, _, n, _, nfull) in items {
        app(|a| {
            if let Some(wi) = win_index(a, h) {
                a.wins[wi].full_h = nfull;
                let rest = a.wins[wi].rest;
                if rest.right > rest.left {
                    a.wins[wi].rest = RECT { left: n.left, top: n.top, right: n.right, bottom: n.top + (rest.bottom - rest.top) };
                }
            }
        });
        unsafe {
            let _ = SetWindowPos(h, None, n.left, n.top, n.right - n.left, n.bottom - n.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        round_corners(h);
        invalidate(h);
    }
}
/// Until when changes are Bounds' own doing (a rename from a bound), so they are mended, not restarted.
pub(crate) static OWN_CHANGE_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Twice a second: keep the icon size in step with the desktop, and keep hidden icons hidden.
/// When Explorer brings every hidden icon back at once (a desktop refresh), Bounds restarts.
/// If the window that holds the icons is not the one the bounds live in (Windows moved the icon
/// layer), rebuild the bounds in the right one: otherwise they would be hidden.
pub(crate) fn rehost_if_needed() {
    if std::env::var_os("BOUNDS_TEST_PARENT").is_some() {
        return;
    }
    if native::desktop_host().is_none() {
        return;
    }
    ask_for_wallpaper_layer(unsafe { FindWindowW(w!("Progman"), None) }.unwrap_or_default());
    // (On some versions of Windows the icons move to another window with that.)
    let Some(host) = native::desktop_host() else { return };
    let cur = PARENT.with(|p| p.get());
    if host == cur {
        return;
    }
    log(&format!("desktop: the icons moved to {} ({:?}); moving the bounds there", class_of(host), host.0));
    PARENT.with(|p| p.set(host));
    decide_renderer(host);
    let data = app(|a| a.data.clone()).unwrap_or_default();
    replace_bounds(data);
}

pub(crate) const T_REHIDE: usize = 18;
pub(crate) const T_GLIDE: usize = 19;

/// Icons that Bounds moved a good way slide there; this runs the frames.
pub(crate) fn start_glide_timer() {
    if native::glides_active() {
        frame_clock::start(CTL.with(|c| c.get()), T_GLIDE);
    }
}
pub(crate) static REHIDE_STEP: AtomicU32 = AtomicU32::new(0);

// A desktop refresh (F5, a theme or icon change, a file renamed) makes Explorer lay its icons out
// again, the hidden ones included. Explorer says so as it happens, so they are sent back at once
// instead of being left on show until the next look.
pub(crate) const WM_ICONS_MOVED: u32 = WM_APP + 41;
static ICONS_MOVED_PENDING: AtomicBool = AtomicBool::new(false);
thread_local! { static ICON_HOOK: Cell<(isize, isize)> = const { Cell::new((0, 0)) }; }

unsafe extern "system" fn icon_events(_hook: HWINEVENTHOOK, _event: u32, _hwnd: HWND, _object: i32, _child: i32, _thread: u32, _time: u32) {
    // Many events arrive together: one message stands for all of them.
    if !ICONS_MOVED_PENDING.swap(true, Ordering::Relaxed) {
        post_ctl(WM_ICONS_MOVED, 0, LPARAM(0));
    }
}

/// Listen to the desktop's own thread (and again if Explorer has made a new desktop).
pub(crate) fn watch_icons() {
    let Some(lv) = native::listview() else { return };
    let mut pid = 0u32;
    let thread = unsafe { GetWindowThreadProcessId(lv, Some(&mut pid)) };
    let (old_thread, old_hook) = ICON_HOOK.with(|h| h.get());
    if old_thread == thread as isize && old_hook != 0 {
        return;
    }
    unsafe {
        if old_hook != 0 {
            let _ = UnhookWinEvent(HWINEVENTHOOK(old_hook as *mut c_void));
        }
        // Created, destroyed, shown, hidden, reordered and moved items.
        let hook = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(icon_events), pid, thread, WINEVENT_OUTOFCONTEXT);
        ICON_HOOK.with(|h| h.set((thread as isize, hook.0 as isize)));
    }
    folders::watch(); // (a new Explorer has not been asked for word of changes yet)
}

/// The names of the icons that should be out of sight.
fn hidden_names() -> HashSet<String> {
    LAST_ASSIGN.with(|l| l.borrow().iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k.clone()).collect())
}

fn desktop_busy() -> bool {
    MODAL.with(|m| m.get()) > 0 || QH_HIDDEN.load(Ordering::Relaxed) || app(|a| a.wins.iter().any(|w| w.drag.is_some() || w.edit.is_some() || w.marquee.is_some())).unwrap_or(true)
}

pub(crate) fn icons_moved(ctl: HWND) {
    ICONS_MOVED_PENDING.store(false, Ordering::Relaxed);
    if desktop_busy() {
        return;
    }
    let names = hidden_names();
    if names.is_empty() || native::hidden_back(&names).0 == 0 {
        return;
    }
    log("desktop refreshed: hiding the icons again");
    OWN_CHANGE_UNTIL.store(now_ms() + 1500, Ordering::Relaxed);
    native_layout(true);
    raise_bounds();
    // Explorer can have more to do after its first pass: look again a few times.
    REHIDE_STEP.store(0, Ordering::Relaxed);
    unsafe { SetTimer(Some(ctl), T_REHIDE, 60, None) };
}

/// A few quick looks, right after a mouse button comes up on the desktop, at whether Explorer put
/// hidden icons back in view; if it did they go straight out again (waiting for the twice-a-second
/// guard would show them for as long as half a second, or restart Bounds if they all came back).
pub(crate) fn rehide_tick(ctl: HWND) {
    let step = REHIDE_STEP.fetch_add(1, Ordering::Relaxed);
    unsafe {
        let _ = KillTimer(Some(ctl), T_REHIDE);
    }
    if MODAL.with(|m| m.get()) == 0 && !QH_HIDDEN.load(Ordering::Relaxed) && !app(|a| a.wins.iter().any(|w| w.drag.is_some() || w.edit.is_some() || w.marquee.is_some())).unwrap_or(true) {
        // An icon the person just moved snaps to the grid (Bounds keeps Explorer's own grid off so
        // it can put icons off-screen); then whatever of Bounds' icons moved goes back to its place.
        let managed: HashSet<String> = LAST_ASSIGN.with(|l| l.borrow().keys().cloned().collect());
        native::snap_loose(&managed);
        start_glide_timer();
        if !managed.is_empty() {
            OWN_CHANGE_UNTIL.store(now_ms() + 1500, Ordering::Relaxed);
            native_layout(true);
        }
    }
    if let Some(next) = [100u32, 200, 400, 700].get(step as usize) {
        unsafe {
            SetTimer(Some(ctl), T_REHIDE, *next, None);
        }
    }
}

/// A driver update or crash takes the graphics device away, and every picture drawn with it: a new
/// device is made and the bounds are drawn again.
pub(crate) fn redraw_if_graphics_lost() {
    if !use_comp() || !comp::lost() {
        return;
    }
    border::deco_redraw_all();
    if !comp::reset() {
        return; // no device to be had yet: the next look tries again
    }
    log("graphics: the device was lost; drawing the bounds again");
    let hs: Vec<HWND> = app(|a| a.wins.iter().map(|w| w.hwnd).collect()).unwrap_or_default();
    for h in hs {
        present(h);
        // A drop-down that stands open keeps its title bar as a second picture, which needs the
        // first one in place.
        if full_picture_height(h).is_some() {
            present(h);
        }
    }
}

/// A bound whose title bar is out of reach (rolled off the edge of the screen, or left there by a
/// change of resolution) is moved back, as little as it takes, so it can be grabbed again.
pub(crate) fn rescue_offscreen(hwnd: HWND) {
    let r = rect_in_parent(hwnd);
    unsafe {
        let mut o = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
        let sr = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y };
        let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return;
        }
        // The work area: the bar must not hide behind the taskbar either.
        let m = mi.rcWork;
        let (w, h) = (sr.right - sr.left, sr.bottom - sr.top);
        let th = head_px(hwnd).min(h);
        // The bar is at the top, or at the bottom for a drop-down that rests on the top of the screen.
        // (One that never shows it is grabbed by the top of its body.)
        let top = sr.top + app(|a| bare_top(a, hwnd)).unwrap_or(0);
        let (bar_top, bar_bottom) = if is_flipped(hwnd) { (sr.bottom - th, sr.bottom) } else { (top, top + th) };
        let mut dy = 0;
        if bar_top < m.top {
            dy = m.top - bar_top;
        } else if bar_bottom > m.bottom {
            dy = m.bottom - bar_bottom;
        }
        let grab = (60 * dpi_of(hwnd) / 96).min(w);
        let mut dx = 0;
        if sr.right < m.left + grab {
            dx = m.left + grab - sr.right;
        } else if sr.left > m.right - grab {
            dx = m.right - grab - sr.left;
        }
        if dx == 0 && dy == 0 {
            return;
        }
        log(&format!("bound {:?} was out of reach at {},{}: moving it back by {dx},{dy}", hwnd.0, sr.left, sr.top));
        let _ = SetWindowPos(hwnd, None, r.left + dx, r.top + dy, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
    }
    app(|a| {
        if let Some(wi) = win_index(a, hwnd) {
            let r = rect_in_parent(hwnd);
            a.wins[wi].rest = RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        }
    });
    save_all();
}

// Loose icons as they were last seen for the current monitor set-up (what is written to its file).
thread_local! { pub(crate) static LAST_ICONS: RefCell<Vec<(String, i32, i32)>> = const { RefCell::new(Vec::new()) }; }
/// No remembering of icon places before this time (right after a start or a display change Explorer is still moving them).
pub(crate) static ICONS_QUIET_UNTIL: AtomicU64 = AtomicU64::new(0);
pub(crate) static ICON_TICK: AtomicU32 = AtomicU32::new(0);

/// Every few seconds, while all is calm, remember where the loose icons are for these monitors.
pub(crate) fn snapshot_loose_icons() {
    if !ICON_TICK.fetch_add(1, Ordering::Relaxed).is_multiple_of(10) || now_ms() < ICONS_QUIET_UNTIL.load(Ordering::Relaxed) || SAVE_PAUSED.load(Ordering::Relaxed) {
        return;
    }
    if std::env::var_os("BOUNDS_TEST").is_some() || std::env::var_os("BOUNDS_MULTI").is_some() {
        return;
    }
    let mons = PREV_MONS.with(|p| p.borrow().clone());
    if mons.is_empty() || !layouts::same_geometry(&mons, &layouts::monitors()) {
        return;
    }
    let mut now = native::visible_positions();
    now.sort();
    if now.is_empty() {
        return;
    }
    if LAST_ICONS.with(|l| *l.borrow() != now) {
        layouts::write_icons(&mons, &now);
        LAST_ICONS.with(|l| *l.borrow_mut() = now);
    }
}

/// Put the loose icons back where they were for the monitors that are here now (Windows moves them
/// about when monitors come and go). Tried again a little later, as Explorer takes a while to settle.
pub(crate) fn restore_loose_icons() {
    let mons = PREV_MONS.with(|p| p.borrow().clone());
    if mons.is_empty() || std::env::var_os("BOUNDS_TEST").is_some() || std::env::var_os("BOUNDS_MULTI").is_some() {
        return;
    }
    let saved = layouts::read_icons(&mons);
    if saved.is_empty() {
        return;
    }
    let managed: HashSet<String> = LAST_ASSIGN.with(|l| l.borrow().keys().cloned().collect());
    let n = native::restore_positions(&saved, &managed);
    if n > 0 {
        log(&format!("loose icons: {n} put back where they were for these monitors"));
        OWN_CHANGE_UNTIL.store(now_ms() + 1500, Ordering::Relaxed);
    }
    // What is there now is what to remember (and wait a moment before remembering anything else).
    LAST_ICONS.with(|l| *l.borrow_mut() = saved);
    ICONS_QUIET_UNTIL.store(now_ms() + 8000, Ordering::Relaxed);
}

pub(crate) const T_ICONS: usize = 20;
pub(crate) static ICONS_STEP: AtomicU32 = AtomicU32::new(0);

/// Schedule putting the loose icons back: soon, and again once Explorer has finished.
pub(crate) fn schedule_icon_restore() {
    ICONS_QUIET_UNTIL.store(now_ms() + 10_000, Ordering::Relaxed);
    ICONS_STEP.store(0, Ordering::Relaxed);
    unsafe {
        SetTimer(Some(CTL.with(|c| c.get())), T_ICONS, 2500, None);
    }
}

pub(crate) fn guard_tick() {
    rehost_if_needed();
    if !alive(PARENT.with(|p| p.get())) {
        return; // Explorer is away: there is no desktop to look after until it is back.
    }
    redraw_if_graphics_lost();
    watch_icons();
    if MODAL.with(|m| m.get()) > 0 || QH_HIDDEN.load(Ordering::Relaxed) {
        return;
    }
    if app(|a| a.wins.iter().any(|w| w.drag.is_some() || w.edit.is_some() || w.marquee.is_some())).unwrap_or(true) {
        return;
    }
    snapshot_loose_icons();
    // Bounds that rolled (or were left) out of reach.
    let settled: Vec<HWND> = app(|a| a.wins.iter().filter(|w| w.reveal == 0.0 && w.reveal_to == 0.0).map(|w| w.hwnd).collect()).unwrap_or_default();
    for h in settled {
        if DISPLAY_SNAP.lock().map(|s| s.is_none()).unwrap_or(true) {
            rescue_offscreen(h);
        }
    }
    // Icon size: the desktop's icon spacing changes with it. It does so with the scaling too: then the screens are
    // about to be gone through as a whole, and sizes changed here before that would be changed twice.
    if display_changing() {
        return;
    }
    if spacing_key() != LAST_SPACING.load(Ordering::Relaxed) && LAST_SPACING.load(Ordering::Relaxed) != 0 && other_screens() {
        display_change_begins();
        return;
    }
    if let Some((fw, fh)) = note_spacing() {
        // A bound is a number of icon cells: it grows and shrinks with the cell.
        if (fw - 1.0).abs() > 0.025 || (fh - 1.0).abs() > 0.025 {
            log(&format!("icon size changed: bounds scale by {fw:.2} x {fh:.2}"));
            rescale_windows(fw, fh);
        }
        refresh_display_metrics();
        save_all();
        return;
    }
    // Icons that should be out of sight (normally seen to as it happens; this is the safety net).
    let names = hidden_names();
    if names.is_empty() {
        return;
    }
    let (back, total) = native::hidden_back(&names);
    if back == 0 {
        BACK_TICKS.store(0, Ordering::Relaxed);
        return;
    }
    // Hiding them in place is tried first: restarting makes every bound and icon flash. It is kept for
    // the case where they will not stay away (three seconds of trying).
    let stuck = BACK_TICKS.fetch_add(1, Ordering::Relaxed) >= 6;
    if stuck && back == total && total >= 2 && now_ms() > OWN_CHANGE_UNTIL.load(Ordering::Relaxed) && std::env::var_os("BOUNDS_MULTI").is_none() {
        log("icons will not stay hidden: restarting");
        restart_self();
    } else {
        native_layout(true);
    }
}
static BACK_TICKS: AtomicU32 = AtomicU32::new(0);

/// Start a fresh copy (it waits for this one to finish) and close this one cleanly.
pub(crate) fn restart_self() {
    if let Ok(exe) = std::env::current_exe() {
        if std::process::Command::new(exe).arg("--restart").spawn().is_ok() {
            unsafe {
                let _ = PostMessageW(Some(CTL.with(|c| c.get())), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}
pub(crate) const TWEEN_MS: f32 = 220.0;
thread_local! {
    /// A bound gliding into the one it was dropped on: (it, target, from, to, start).
    pub(crate) static MERGE: Cell<Option<(HWND, HWND, RECT, RECT, u64)>> = const { Cell::new(None) };
    /// Bounds fading in after being taken out of a tab group: (window, start).
    pub(crate) static FADE_IN: RefCell<Vec<(HWND, u64)>> = const { RefCell::new(Vec::new()) };
}

/// After dragging a bound by its title, drop onto another bound to make a tab group. The bound
/// first glides into place and fades, then becomes a tab.
pub(crate) fn try_merge_tabs(hwnd: HWND) {
    let c = cursor_pos();
    let Some(target) = bound_under(c, hwnd) else { return };
    // The dragged bound lands exactly on the other one, taking its size: it is what the tabbed bound will
    // look like (with the dragged one's contents), so nothing has to fade or jump.
    let (from, to) = (rect_in_parent(hwnd), rect_in_parent(target));
    MERGE.with(|m| m.set(Some((hwnd, target, from, to, now_ms()))));
    frame_clock::start(CTL.with(|c| c.get()), T_TWEEN);
}

/// One frame of the tab animations.
pub(crate) fn tween_tick() {
    let now = now_ms();
    if let Some((src, target, from, to, t0)) = MERGE.with(|m| m.get()) {
        let f = smooth(now.saturating_sub(t0) as f32 / TWEEN_MS);
        let lerp = |a: i32, b: i32| a + ((b - a) as f32 * f) as i32;
        unsafe {
            let _ = SetWindowPos(src, None, lerp(from.left, to.left), lerp(from.top, to.top), lerp(from.right - from.left, to.right - to.left), lerp(from.bottom - from.top, to.bottom - to.top), SWP_NOZORDER | SWP_NOACTIVATE);
        }
        present(src);
        if f >= 1.0 {
            MERGE.with(|m| m.set(None));
            WIN_OP.with(|m| m.borrow_mut().remove(&(src.0 as isize)));
            merge_into(src, target);
        }
    }
    let fades: Vec<(HWND, u64)> = FADE_IN.with(|f| f.borrow().clone());
    let mut left = vec![];
    for (h, t0) in fades {
        let f = smooth(now.saturating_sub(t0) as f32 / TWEEN_MS);
        set_window_opacity(h, f);
        if f < 1.0 {
            left.push((h, t0));
        }
    }
    FADE_IN.with(|f| *f.borrow_mut() = left.clone());
    if left.is_empty() && MERGE.with(|m| m.get()).is_none() {
        frame_clock::stop(T_TWEEN);
    }
}

pub(crate) fn merge_into(hwnd: HWND, target: HWND) {
    let mut gone = None;
    let mut was_lit = None;
    app(|a| {
        let (Some(si), Some(ti)) = (win_index(a, hwnd), win_index(a, target)) else { return };
        let (sg, tg) = (a.wins[si].group, a.wins[ti].group);
        let src_members = members(a, sg);
        for m in src_members {
            a.data[m].tab = tg;
        }
        was_lit = Some(a.wins[ti].active);
        a.wins[ti].active = a.wins[si].active;
        gone = Some(a.wins.remove(si).hwnd);
        if let Some(ti) = win_index(a, target) {
            a.wins[ti].scroll = 0;
            rebuild_win_items(a, ti);
        }
    });
    if let Some(h) = gone {
        // The tabbed bound is drawn while the landed one still covers it, so it is already there when that
        // one goes. Its highlight slides across from the tab that was showing.
        if let Some(old) = was_lit {
            slide_highlight_from(target, old);
        }
        present(target);
        unsafe {
            let _ = RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
        reload_all();
        save_all();
        invalidate(target);
    }
}

/// Start the lit tab of `hwnd` at the tab `from`, so the next picture slides it to the one now showing.
fn slide_highlight_from(hwnd: HWND, from: u32) {
    let cr = client(hwnd);
    let cell = native::spacing();
    let at = app(|a| {
        let wi = win_index(a, hwnd)?;
        let group = a.wins[wi].group;
        let ids: Vec<u32> = members(a, group).iter().map(|&m| a.data[m].id).collect();
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        let r = tab_rect(&l, ids.len(), ids.iter().position(|&id| id == from)?);
        Some((r.left, r.right))
    })
    .flatten();
    if let Some(span) = at {
        TAB_ANIM.with(|m| m.borrow_mut().insert(hwnd.0 as isize, (from, span, span, 0)));
    }
}

/// Add an empty tab to this bound and switch to it.
pub(crate) fn new_tab(hwnd: HWND) {
    app(|a| {
        let Some(wi) = win_index(a, hwnd) else { return };
        let group = a.wins[wi].group;
        let Some(leader) = a.data.iter().find(|d| d.id == group).cloned() else { return };
        let id = a.next_id;
        a.next_id += 1;
        for m in members(a, group) {
            // (The first bound of a group has no group number: that is how it is found again at the next start.)
            a.data[m].tab = if a.data[m].id == group { 0 } else { group };
        }
        let mut d = BoundData::new(id, "New tab", leader.x, leader.y);
        d.w = leader.w;
        d.h = leader.h;
        d.theme = leader.theme.clone();
        d.bar = leader.bar;
        d.dpi = leader.dpi;
        d.tab = group;
        a.data.push(d);
        a.wins[wi].active = id;
        a.wins[wi].scroll = 0;
    });
    reload_all();
    save_all();
    invalidate(hwnd);
}

/// Shift-drag a tab out of its group into its own bound.
pub(crate) fn tear_off(hwnd: HWND, tab: usize) {
    let c = cursor_pos();
    let mut p = c;
    unsafe {
        let _ = ScreenToClient(PARENT.with(|x| x.get()), &mut p);
    }
    let new_id = app(|a| {
        let wi = win_index(a, hwnd)?;
        let group = a.wins[wi].group;
        let mem = members(a, group);
        if mem.len() < 2 || tab >= mem.len() {
            return None;
        }
        let id = a.data[mem[tab]].id;
        let rest: Vec<usize> = mem.iter().cloned().filter(|m| a.data[*m].id != id).collect();
        let new_leader = a.data[rest[0]].id;
        for m in &rest {
            a.data[*m].tab = if a.data[*m].id == new_leader { 0 } else { new_leader };
        }
        a.wins[wi].group = new_leader;
        if a.wins[wi].active == id {
            a.wins[wi].active = new_leader;
        }
        let d = a.data.iter_mut().find(|d| d.id == id)?;
        d.tab = 0;
        d.x = p.x - 40;
        d.y = p.y - 10;
        Some(id)
    })
    .flatten();
    if let Some(id) = new_id {
        let made = app(|a| {
            ensure_window(a, id);
            a.wins.iter().find(|w| w.group == id).map(|w| w.hwnd)
        })
        .flatten();
        // The separated bound fades in.
        if let Some(h) = made {
            set_window_opacity(h, 0.0);
            FADE_IN.with(|f| f.borrow_mut().push((h, now_ms())));
            frame_clock::start(CTL.with(|c| c.get()), T_TWEEN);
        }
        reload_all();
        save_all();
        invalidate(hwnd);
    }
}

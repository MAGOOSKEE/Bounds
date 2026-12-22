//! The small Create menu that follows a drag.
use super::*;

// ---------------------------------------------------------------- creation popup

// A small window (not a Windows menu): it needs no focus, so it works even though the drag
// started inside Explorer. It disappears when the pointer moves away.
thread_local! {
    pub(crate) static POP: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    pub(crate) static POP_HOVER: Cell<i32> = const { Cell::new(-1) };
    pub(crate) static POP_RECT: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
    pub(crate) static POP_BORN: Cell<u64> = const { Cell::new(0) };
    pub(crate) static POP_FADE: Cell<u64> = const { Cell::new(0) };
    // 0 none, 1 showing, 2 fading out, 3 faded away (it comes back if you return), 4 fading back in
    pub(crate) static POP_STATE: Cell<u8> = const { Cell::new(0) };
    pub(crate) static POP_RETURNABLE: Cell<bool> = const { Cell::new(false) };
    pub(crate) static POP_DORMANT: Cell<u64> = const { Cell::new(0) };
    pub(crate) static POP_LEFT: Cell<u64> = const { Cell::new(0) };
}
pub(crate) const T_POP: usize = 2;
pub(crate) const T_FADE: usize = 4;
pub(crate) const FADE_MS: u64 = 160;
pub(crate) const T_EVAL: usize = 3;

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

thread_local! {
    /// Icons the drag selected: the popup then offers only a bound made of them.
    pub(crate) static POP_SEL: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The drag began on an icon (it was moving icons, not selecting).
    pub(crate) static BAND_ON_ICON: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn pop_rows() -> Vec<&'static str> {
    if POP_SEL.with(|p| !p.borrow().is_empty()) {
        vec!["Create Bound with Selected Items"]
    } else {
        vec!["Create Bound Here", "Create Folder Link Here"]
    }
}

/// Size of the Create menu's parts at a given dpi: (border + padding, row height).
pub(crate) fn pop_metrics(dpi: i32) -> (i32, i32) {
    (1 + 2 * dpi / 96, 24 * dpi / 96)
}

pub(crate) fn pop_row_at(hwnd: HWND, y: i32) -> i32 {
    let (top, rh) = pop_metrics(unsafe { GetDpiForWindow(hwnd) } as i32);
    let n = pop_rows().len() as i32;
    ((y - top) / rh.max(1)).clamp(0, n - 1)
}

pub(crate) unsafe extern "system" fn pop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let cr = client(hwnd);
                let dpi = GetDpiForWindow(hwnd) as i32;
                let sc = |v: i32| v * dpi / 96;
                // A plain menu, like the ones Windows draws: light, or dark when Windows (or the setting) says so.
                let dark = menus_dark();
                let (edge, face, hot, ink) = if dark { (rgb(84, 84, 84), rgb(43, 43, 43), rgb(72, 72, 76), rgb(255, 255, 255)) } else { (rgb(160, 160, 160), rgb(255, 255, 255), rgb(145, 201, 247), rgb(0, 0, 0)) };
                fill(dc, &cr, edge);
                fill(dc, &RECT { left: 1, top: 1, right: cr.right - 1, bottom: cr.bottom - 1 }, face);
                let (font, _) = app(|a| (a.label_font, 0)).unwrap_or((HFONT::default(), 0));
                SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                let (top, rh) = pop_metrics(dpi);
                let folder_row = |i: usize| i == 1 || POP_SEL.with(|p| p.borrow().is_empty()) && i == 1;
                for (i, t) in pop_rows().iter().enumerate() {
                    let r = RECT { left: top, top: top + i as i32 * rh, right: cr.right - top, bottom: top + (i as i32 + 1) * rh };
                    if POP_HOVER.with(|h| h.get()) == i as i32 {
                        fill(dc, &r, hot);
                    }
                    // The row's picture: a small bound, or a yellow folder.
                    let ic = sc(16);
                    let ir = RECT { left: r.left + sc(6), top: r.top + (rh - ic) / 2, right: r.left + sc(6) + ic, bottom: r.top + (rh - ic) / 2 + ic };
                    if folder_row(i) {
                        // A small filled yellow folder.
                        let tab = RECT { left: ir.left, top: ir.top + sc(2), right: ir.left + sc(7), bottom: ir.top + sc(5) };
                        round_fill(dc, &tab, rgb(222, 168, 40), None, sc(1));
                        let body = RECT { left: ir.left, top: ir.top + sc(4), right: ir.right, bottom: ir.bottom - sc(1) };
                        round_fill(dc, &body, rgb(248, 206, 88), Some(rgb(214, 160, 36)), sc(2));
                    } else {
                        round_fill(dc, &ir, if dark { rgb(196, 198, 206) } else { rgb(70, 70, 76) }, None, sc(3));
                        fill(dc, &RECT { left: ir.left + sc(1), top: ir.top + sc(1), right: ir.right - sc(1), bottom: ir.top + sc(4) }, if dark { rgb(110, 112, 122) } else { rgb(130, 130, 138) });
                    }
                    let mut tr = RECT { left: ir.right + sc(8), right: r.right - sc(8), ..r };
                    text_at(dc, t, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX, ink, false);
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let row = pop_row_at(hwnd, hi(lp));
            if POP_HOVER.with(|h| h.replace(row)) != row {
                // (A plain repaint: `invalidate` is for the bounds, which this window is not.)
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                }
            }
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE: no button is lit once the pointer is off the menu.
            if POP_HOVER.with(|h| h.replace(-1)) != -1 {
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let row = pop_row_at(hwnd, hi(lp));
            let target = POP_RECT.with(|r| r.get());
            log(&format!("popup click row {row} target {},{} {}x{}", target.left, target.top, target.right - target.left, target.bottom - target.top));
            let sel: Vec<String> = POP_SEL.with(|p| std::mem::take(&mut *p.borrow_mut()));
            pop_close();
            if sel.is_empty() {
                create_from_rect(target, row == 1);
            } else {
                create_from_selection(target, sel);
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Where the Create menu is on the screen (None when it is not up): for the mouse watcher.
pub(crate) static POP_SCREEN: Mutex<Option<RECT>> = Mutex::new(None);

pub(crate) fn pop_close() {
    if let Ok(mut g) = POP_SCREEN.lock() {
        *g = None;
    }
    let ctl = CTL.with(|c| c.get());
    POP_FADE.with(|f| f.set(0));
    POP_STATE.with(|s| s.set(0));
    unsafe {
        let _ = KillTimer(Some(ctl), T_FADE);
        let _ = KillTimer(Some(ctl), T_POP);
        let _ = KillTimer(Some(ctl), T_EVAL);
        let p = POP.with(|p| p.replace(HWND::default()));
        if !p.is_invalid() {
            let _ = DestroyWindow(p);
        }
        let b = BAND.with(|b| b.replace(HWND::default()));
        if !b.is_invalid() {
            let _ = DestroyWindow(b);
        }
    }
    POP_HOVER.with(|h| h.set(-1));
}

pub(crate) fn pop_show(target: RECT) {
    // Replace an old popup, but keep the drag rectangle: it stays until the pointer moves away.
    let old = POP.with(|p| p.replace(HWND::default()));
    if !old.is_invalid() {
        unsafe {
            let _ = DestroyWindow(old);
        }
    }
    POP_FADE.with(|f| f.set(0));
    POP_STATE.with(|s| s.set(1));
    let c = cursor_pos();
    let dpi = unsafe { GetDpiForSystem() } as i32;
    let rows = pop_rows().len() as i32;
    let (pad, rh) = pop_metrics(dpi);
    let (w_, h_) = (250 * dpi / 96, 2 * pad + rows * rh);
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    // Beside the pointer, its lower corner at the pointer (on the other side if it would run off).
    let x = if c.x + 2 + w_ <= vx + vw { c.x + 2 } else { c.x - w_ - 2 }.max(vx);
    let y = (c.y - h_ + 2).min(vy + vh - h_).max(vy);
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("BoundsPop"), w!(""), WS_POPUP, x, y, w_, h_, None, None, Some(hinst), None).unwrap_or_default();
        if h.is_invalid() {
            return;
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        POP.with(|p| p.set(h));
        if let Ok(mut g) = POP_SCREEN.lock() {
            *g = Some(RECT { left: x, top: y, right: x + w_, bottom: y + h_ });
        }
        POP_RECT.with(|r| r.set(target));
        POP_BORN.with(|b| b.set(now_ms()));
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let ctl = CTL.with(|c| c.get());
        SetTimer(Some(ctl), T_POP, 40, None);
    }
}

/// The opacity of the rectangle that stays under the Create menu.
pub(crate) const BAND_ALPHA: u8 = 122;
/// The Create menu and its rectangle stay fully shown within about a centimetre of them, fade out
/// as the pointer moves away, and are gone at two inches (measured at 96 dpi, scaled with the screen).
pub(crate) const STABLE_PX: f64 = 38.0;
pub(crate) const GONE_PX: f64 = 192.0;

pub(crate) fn set_pop_alpha(f: f32) {
    unsafe {
        let p = POP.with(|p| p.get());
        if !p.is_invalid() {
            let _ = SetLayeredWindowAttributes(p, COLORREF(0), (255.0 * f) as u8, LWA_ALPHA);
        }
        let b = BAND.with(|b| b.get());
        if !b.is_invalid() {
            let _ = SetLayeredWindowAttributes(b, COLORREF(0), (BAND_ALPHA as f32 * f) as u8, LWA_ALPHA);
        }
    }
}

pub(crate) fn show_pop_windows(show: bool) {
    unsafe {
        for h in [POP.with(|p| p.get()), BAND.with(|b| b.get())] {
            if !h.is_invalid() {
                let _ = ShowWindow(h, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }
}

/// Fade the rectangle and popup away. If `returnable`, they come back when the pointer returns
/// near where the drag ended (within a few seconds); otherwise they close for good.
pub(crate) fn start_fade(returnable: bool) {
    if !matches!(POP_STATE.with(|s| s.get()), 1 | 4) {
        return;
    }
    POP_STATE.with(|s| s.set(2));
    POP_LEFT.with(|l| l.set(now_ms()));
    POP_RETURNABLE.with(|r| r.set(returnable));
    POP_FADE.with(|f| f.set(now_ms()));
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = KillTimer(Some(ctl), T_POP);
        SetTimer(Some(ctl), T_FADE, 16, None);
    }
}

pub(crate) fn fade_tick() {
    let (state, t0) = (POP_STATE.with(|s| s.get()), POP_FADE.with(|f| f.get()));
    if t0 == 0 || !matches!(state, 2 | 4) {
        return;
    }
    let ctl = CTL.with(|c| c.get());
    let el = now_ms().saturating_sub(t0);
    if el >= FADE_MS {
        unsafe {
            let _ = KillTimer(Some(ctl), T_FADE);
        }
        if state == 2 {
            if POP_RETURNABLE.with(|r| r.get()) {
                set_pop_alpha(0.0);
                show_pop_windows(false);
                POP_STATE.with(|s| s.set(3));
                POP_DORMANT.with(|d| d.set(now_ms()));
                unsafe {
                    SetTimer(Some(ctl), T_POP, 40, None);
                }
            } else {
                pop_close();
            }
        } else {
            set_pop_alpha(1.0);
            POP_STATE.with(|s| s.set(1));
            unsafe {
                SetTimer(Some(ctl), T_POP, 40, None);
            }
        }
        return;
    }
    let k = el as f32 / FADE_MS as f32;
    set_pop_alpha(if state == 2 { 1.0 - k } else { k });
}

/// How far a point is from a rectangle (0 inside it).
pub(crate) fn dist_to_rect(p: POINT, r: &RECT) -> f64 {
    let dx = (r.left - p.x).max(0).max(p.x - r.right) as f64;
    let dy = (r.top - p.y).max(0).max(p.y - r.bottom) as f64;
    dx.hypot(dy)
}

/// The rectangle that stays under the menu together with the menu itself: what the pointer is measured from.
pub(crate) fn pop_box() -> RECT {
    let mut b = POP_RECT.with(|r| r.get());
    let p = POP.with(|p| p.get());
    if !p.is_invalid() {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(p, &mut r);
        }
        b = RECT { left: b.left.min(r.left), top: b.top.min(r.top), right: b.right.max(r.right), bottom: b.bottom.max(r.bottom) };
    }
    b
}

/// Every 40 ms while the popup is up or faded away. The menu and its rectangle stay solid near
/// them, fade as the pointer moves away and are gone far away; coming back brings them back.
pub(crate) fn pop_tick() {
    let state = POP_STATE.with(|s| s.get());
    let c = cursor_pos();
    let dpi = unsafe { GetDpiForSystem() } as f64;
    let (stable, gone) = (STABLE_PX * dpi / 96.0, GONE_PX * dpi / 96.0);
    match state {
        1 | 3 => {
            let d = dist_to_rect(c, &pop_box());
            let f = (1.0 - (d - stable) / (gone - stable).max(1.0)).clamp(0.0, 1.0) as f32;
            let old = now_ms().saturating_sub(POP_BORN.with(|b| b.get())) > 30_000;
            if old {
                start_fade(false);
            } else if POP.with(|p| p.get()).is_invalid() || f <= 0.0 {
                // Once it has faded away completely it does not come back.
                pop_close();
            } else {
                set_pop_alpha(f);
            }
        }
        _ => {
            if POP.with(|p| p.get()).is_invalid() && BAND.with(|b| b.get()).is_invalid() {
                pop_close();
            }
        }
    }
}

/// The marquee ended: show the popup only if it looks like a bound drag (big enough, selected nothing).
pub(crate) fn band_evaluate() {
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = KillTimer(Some(ctl), T_EVAL);
    }
    let start = BAND_START.with(|b| b.get());
    let end = BAND_END_PT.with(|b| b.get());
    let r = band_rect(start, end);
    let big = r.right - r.left > 50 && r.bottom - r.top > 40;
    // Whichever button drew it: a drag that selected icons, or swept over any, is a selection.
    // A test or demo copy (BOUNDS_MULTI) never looks at the real desktop's selection or icons.
    let real_desktop = std::env::var_os("BOUNDS_MULTI").is_none();
    let selected = real_desktop && (native::selected_count() > 0 || native::icon_in_rect(&r));
    if !big || BAND_ON_ICON.with(|b| b.get()) {
        start_fade(false);
    } else if selected {
        // Icons were selected: offer a bound made of them (no folder link here).
        let names = native::selected_names();
        if names.is_empty() {
            start_fade(false);
        } else {
            POP_SEL.with(|p| *p.borrow_mut() = names);
            band_window(r);
            pop_show(r);
        }
    } else {
        POP_SEL.with(|p| p.borrow_mut().clear());
        band_window(r);
        pop_show(r);
    }
}

/// A bound over the selection rectangle, holding the icons that were selected.
pub(crate) fn create_from_selection(r: RECT, names: Vec<String>) {
    let mut p = POINT { x: r.left, y: r.top };
    unsafe {
        let _ = ScreenToClient(PARENT.with(|x| x.get()), &mut p);
    }
    let created = app(|a| {
        let parses: Vec<String> = names.iter().filter_map(|n| a.desk.iter().find(|i| &i.name == n).map(|i| i.parse.clone())).collect();
        // An icon belongs to one bound only.
        for d in a.data.iter_mut() {
            d.items.retain(|x| !parses.iter().any(|p| p.eq_ignore_ascii_case(x)));
        }
        let id = a.next_id;
        a.next_id += 1;
        let mut d = BoundData::new(id, "New bound", p.x, p.y);
        d.w = (r.right - r.left).max(200);
        d.h = (r.bottom - r.top).max(120);
        d.items = parses;
        a.data.push(d);
        ensure_window(a, id);
        id
    });
    if created.is_some() {
        raise_bounds();
        reload_all();
        save_all();
    }
}

/// The standard Windows folder picker.
pub(crate) fn pick_folder(title: &str) -> Option<String> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let o = dlg.GetOptions().ok()?;
        dlg.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        let t = wide(title);
        let _ = dlg.SetTitle(PCWSTR(t.as_ptr()));
        MODAL.with(|m| m.set(m.get() + 1));
        let shown = dlg.Show(Some(CTL.with(|c| c.get())));
        MODAL.with(|m| m.set(m.get().saturating_sub(1)));
        shown.ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

pub(crate) fn create_from_rect(r: RECT, portal: bool) {
    let mut p = POINT { x: r.left, y: r.top };
    unsafe {
        let _ = ScreenToClient(PARENT.with(|x| x.get()), &mut p);
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if !portal {
        add_bound(p.x, p.y, w, h, None);
        return;
    }
    if let Some(folder) = pick_folder("Choose the folder to show") {
        add_bound(p.x, p.y, w, h, Some(folder));
    }
}

/// Menu fallback (hamburger / tray): a default-size bound at the pointer.
pub(crate) fn create_default(portal: bool) {
    let c = cursor_pos();
    create_from_rect(RECT { left: c.x, top: c.y, right: c.x + 420, bottom: c.y + 300 }, portal);
}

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
    /// The list of widgets beside the menu, while it is open, and the row lit in it.
    static POP_LIST: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static POP_LIST_HOVER: Cell<i32> = const { Cell::new(-1) };
    /// Which of Esc and the mouse buttons were down when `dismissed` last looked.
    static POP_KEYS: Cell<[bool; 4]> = const { Cell::new([false; 4]) };
    static POP_LIST_ROWS: RefCell<Vec<widgets::Row>> = const { RefCell::new(Vec::new()) };
}
pub(crate) const T_POP: usize = 2;
pub(crate) const T_FADE: usize = 4;
pub(crate) const FADE_MS: u64 = 160;
pub(crate) const T_EVAL: usize = 3;
/// How many custom widgets the list shows. (The tray icon's menu has more.)
const MOST_SCRIPTS: usize = 12;
/// (A timer of the menu's own window.)
const T_LIST: usize = 1;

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
        vec!["Create Bound Here", "Create Folder Link Here", "Create Widget Here"]
    }
}

/// The row of the Create menu that opens the list of widgets.
fn opens_list(row: i32) -> bool {
    row == 2 && POP_SEL.with(|p| p.borrow().is_empty())
}

/// Is this the list of widgets (not the Create menu itself)?
fn is_list(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && POP_LIST.with(|p| p.get()) == hwnd
}

/// The words in each row, and the picture before them (None: the bound and the folder have their own).
fn rows_of(hwnd: HWND) -> Vec<(String, Option<&'static [u8]>)> {
    if is_list(hwnd) {
        POP_LIST_ROWS.with(|r| r.borrow().iter().map(|r| (r.name.clone(), Some(r.icon))).collect())
    } else {
        pop_rows().into_iter().enumerate().map(|(i, t)| (t.to_string(), (i == 2).then_some(icons::WIDGET))).collect()
    }
}

/// The row that is lit in one of the two (-1: none).
fn pop_hover(hwnd: HWND, row: i32) -> i32 {
    if is_list(hwnd) { POP_LIST_HOVER.with(|h| h.replace(row)) } else { POP_HOVER.with(|h| h.replace(row)) }
}

/// Light a row, and draw the menu again if it was another one.
fn pop_light(hwnd: HWND, row: i32) -> bool {
    let changed = pop_hover(hwnd, row) != row;
    if changed {
        // (A plain repaint: `invalidate` is for the bounds, which this window is not.)
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
        }
    }
    changed
}

/// One of the two little windows, shown without taking the focus.
fn pop_window(r: &RECT) -> HWND {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let style = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let h = CreateWindowExW(style, w!("BoundsPop"), w!(""), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(hinst), None).unwrap_or_default();
        if !h.is_invalid() {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        }
        h
    }
}

/// Where a list goes that opens from row `row` (its top and bottom) of a menu: to the right of the menu, on the
/// other side if there is no room, its first row level with that one unless it would run off the screen.
fn list_place(menu: &RECT, row: (i32, i32), size: (i32, i32), pad: i32, screen: &RECT) -> RECT {
    let (w, h) = size;
    let x = if menu.right - pad + w <= screen.right { menu.right - pad } else { menu.left + pad - w };
    let x = x.min(screen.right - w).max(screen.left);
    let y = (row.0 - pad).min(screen.bottom - h).max(screen.top);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// Open the list of widgets beside the Create menu.
fn list_show(menu: HWND) {
    if !POP_LIST.with(|p| p.get()).is_invalid() {
        return;
    }
    let rows = widgets::rows(MOST_SCRIPTS);
    let mut r = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (dpi, words) = unsafe {
        let _ = GetWindowRect(menu, &mut r);
        let _ = GetMonitorInfoW(MonitorFromWindow(menu, MONITOR_DEFAULTTONEAREST), &mut mi);
        // As wide as its longest name needs.
        let dc = GetDC(None);
        let old = SelectObject(dc, app(|a| a.label_font).unwrap_or_default().into());
        let words = rows.iter().map(|k| text_w(dc, &k.name)).max().unwrap_or(0);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        (GetDpiForWindow(menu) as i32, words)
    };
    let (pad, rh) = pop_metrics(dpi);
    let size = (2 * pad + words + (6 + 16 + 8 + 36) * dpi / 96, 2 * pad + rows.len() as i32 * rh);
    let row = r.top + pad + 2 * rh;
    let h = pop_window(&list_place(&r, (row, row + rh), size, pad, &mi.rcWork));
    if h.is_invalid() {
        return;
    }
    POP_LIST_ROWS.with(|p| *p.borrow_mut() = rows);
    POP_LIST_HOVER.with(|p| p.set(-1));
    POP_LIST.with(|p| p.set(h));
    POP_BORN.with(|b| b.set(now_ms()));
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}

fn list_close() {
    let h = POP_LIST.with(|p| p.replace(HWND::default()));
    if !h.is_invalid() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// How long the pointer rests on a row before its list opens (or closes again): as in Windows' own menus.
fn list_delay() -> u32 {
    let mut ms = 400u32;
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETMENUSHOWDELAY, 0, Some(&mut ms as *mut u32 as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    ms.clamp(10, 1000)
}

/// Size of the Create menu's parts at a given dpi: (border + padding, row height).
pub(crate) fn pop_metrics(dpi: i32) -> (i32, i32) {
    (1 + 2 * dpi / 96, 24 * dpi / 96)
}

pub(crate) fn pop_row_at(hwnd: HWND, y: i32) -> i32 {
    let (top, rh) = pop_metrics(unsafe { GetDpiForWindow(hwnd) } as i32);
    let n = rows_of(hwnd).len() as i32;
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
                let kinds = is_list(hwnd);
                let lit = if kinds { POP_LIST_HOVER.with(|h| h.get()) } else { POP_HOVER.with(|h| h.get()) };
                let folder_row = |i: usize| i == 1 && !kinds;
                for (i, (t, picture)) in rows_of(hwnd).iter().enumerate() {
                    let r = RECT { left: top, top: top + i as i32 * rh, right: cr.right - top, bottom: top + (i as i32 + 1) * rh };
                    if lit == i as i32 {
                        fill(dc, &r, hot);
                    }
                    // The row's picture: a small bound, or a yellow folder.
                    let ic = sc(16);
                    let ir = RECT { left: r.left + sc(6), top: r.top + (rh - ic) / 2, right: r.left + sc(6) + ic, bottom: r.top + (rh - ic) / 2 + ic };
                    if let Some(mask) = *picture {
                        icons::draw(dc, mask, &ir, if dark { rgb(196, 198, 206) } else { rgb(70, 70, 76) }, 100);
                    } else if folder_row(i) {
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
                    if !kinds && i == 2 {
                        // More to choose from.
                        icons::draw(dc, icons::CHEVRON, &RECT { left: r.right - sc(20), right: r.right - sc(4), ..ir }, ink, 100);
                    }
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let row = pop_row_at(hwnd, hi(lp));
            let changed = pop_light(hwnd, row);
            unsafe {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                if is_list(hwnd) {
                    // On the way here the pointer may have crossed other rows of the menu: the list stays.
                    let menu = POP.with(|p| p.get());
                    let _ = KillTimer(Some(menu), T_LIST);
                    pop_light(menu, 2);
                } else if changed {
                    SetTimer(Some(hwnd), T_LIST, list_delay(), None);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_LIST => {
            unsafe {
                let _ = KillTimer(Some(hwnd), T_LIST);
            }
            // The pointer rested on a row: that of the list opens it, any other closes it.
            let row = POP_HOVER.with(|h| h.get());
            if opens_list(row) {
                list_show(hwnd);
            } else if row >= 0 {
                list_close();
            }
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE: no row is lit once the pointer is off the menu, but the one whose list is open.
            let open = !is_list(hwnd) && !POP_LIST.with(|p| p.get()).is_invalid();
            pop_light(hwnd, if open { 2 } else { -1 });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let row = pop_row_at(hwnd, hi(lp));
            let kinds = is_list(hwnd);
            if !kinds && opens_list(row) {
                // (A click need not wait.)
                list_show(hwnd);
                return LRESULT(0);
            }
            let target = POP_RECT.with(|r| r.get());
            log(&format!("popup click row {row} target {},{} {}x{}", target.left, target.top, target.right - target.left, target.bottom - target.top));
            let sel: Vec<String> = POP_SEL.with(|p| std::mem::take(&mut *p.borrow_mut()));
            pop_close();
            if sel.is_empty() {
                if kinds {
                    let rows = POP_LIST_ROWS.with(|r| std::mem::take(&mut *r.borrow_mut()));
                    if let Some(row) = rows.get(row as usize) {
                        widgets::place_row(target, row, true);
                    }
                } else {
                    create_from_rect(target, row == 1);
                }
            } else {
                create_from_selection(target, sel);
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub(crate) fn pop_close() {
    let ctl = CTL.with(|c| c.get());
    POP_FADE.with(|f| f.set(0));
    POP_STATE.with(|s| s.set(0));
    unsafe {
        frame_clock::stop(T_FADE);
        let _ = KillTimer(Some(ctl), T_POP);
        let _ = KillTimer(Some(ctl), T_EVAL);
        list_close();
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
    list_close();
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
        let h = pop_window(&RECT { left: x, top: y, right: x + w_, bottom: y + h_ });
        if h.is_invalid() {
            return;
        }
        POP.with(|p| p.set(h));
        POP_RECT.with(|r| r.set(target));
        POP_BORN.with(|b| b.set(now_ms()));
        // (The presses of the drag itself do not count.)
        dismissed();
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
        for p in [POP.with(|p| p.get()), POP_LIST.with(|p| p.get())].into_iter().filter(|p| !p.is_invalid()) {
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
        for h in [POP.with(|p| p.get()), POP_LIST.with(|p| p.get()), BAND.with(|b| b.get())] {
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
        frame_clock::start(ctl, T_FADE);
    }
}

pub(crate) fn fade_tick() {
    let (state, t0) = (POP_STATE.with(|s| s.get()), POP_FADE.with(|f| f.get()));
    if t0 == 0 || !matches!(state, 2 | 4) {
        frame_clock::stop(T_FADE);
        return;
    }
    let ctl = CTL.with(|c| c.get());
    let el = now_ms().saturating_sub(t0);
    if el >= FADE_MS {
        frame_clock::stop(T_FADE);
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

/// The rectangle that stays under the menu together with the menu itself (and the list beside it): what the pointer is measured from.
pub(crate) fn pop_box() -> RECT {
    let mut b = POP_RECT.with(|r| r.get());
    for p in [POP.with(|p| p.get()), POP_LIST.with(|p| p.get())].into_iter().filter(|p| !p.is_invalid()) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(p, &mut r);
        }
        b = RECT { left: b.left.min(r.left), top: b.top.min(r.top), right: b.right.max(r.right), bottom: b.bottom.max(r.bottom) };
    }
    b
}

/// Has Esc been pressed, or a mouse button outside the menu, since this was last asked? The menu never has the
/// focus, so nothing else tells it.
fn dismissed() -> bool {
    // (All of them are asked, so that none is left over for the next time. One that has been held down since the
    // drag is no press.)
    let keys = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].map(|k| unsafe { GetAsyncKeyState(k.0 as i32) });
    let before = POP_KEYS.with(|k| k.replace(keys.map(|k| k < 0)));
    let pressed = |i: usize| keys[i] & 1 != 0 || (keys[i] < 0 && !before[i]);
    let (esc, click) = (pressed(0), (1..4).any(pressed));
    let over = unsafe { WindowFromPoint(cursor_pos()) };
    let on_menu = !over.is_invalid() && [POP.with(|p| p.get()), POP_LIST.with(|p| p.get())].contains(&over);
    esc || (click && !on_menu)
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
            if old || dismissed() {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The list of widgets opens beside the menu, level with its row, and never off the screen.
    #[test]
    fn the_list_opens_beside_its_row() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 920 };
        let place = |x: i32, y: i32| {
            let menu = RECT { left: x, top: y, right: x + 250, bottom: y + 78 };
            let r = list_place(&menu, (y + 51, y + 75), (120, 102), 3, &screen);
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        };
        assert_eq!(place(500, 300), (747, 348, 120, 102));
        // No room on the right: on the left. No room below: moved up.
        assert_eq!(place(1600, 300), (1483, 348, 120, 102));
        assert_eq!(place(500, 830), (747, 818, 120, 102));
    }
}

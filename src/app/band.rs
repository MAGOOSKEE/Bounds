//! Dragging on the bare desktop to draw a new bound.
use super::*;

// ---------------------------------------------------------------- desktop drag to create a bound

pub(crate) const WM_BAND_START: u32 = WM_APP + 5;
pub(crate) const WM_BAND_END: u32 = WM_APP + 7;
pub(crate) const WM_RAISE: u32 = WM_APP + 8;
pub(crate) const WM_QUICKHIDE: u32 = WM_APP + 9;
pub(crate) const WM_BAND_CANCEL: u32 = WM_APP + 12;
pub(crate) const WM_DESKTOP_DBLCLICK: u32 = WM_APP + 13;
/// Marks mouse input Bounds itself sends, so its own watcher never reacts to it.
pub(crate) const MAGIC: usize = 0xB0B0_0001;
pub(crate) const T_RAISE: usize = 5;

/// Buttons that must be held to draw a bound: 1 = left, 2 = right, 3 = both.
pub(crate) static BAND_MODE: AtomicU32 = AtomicU32::new(1);
pub(crate) static CTL_RAW: AtomicIsize = AtomicIsize::new(0);

pub(crate) struct HookState {
    pub(crate) down: u32,
    pub(crate) armed: bool,
    pub(crate) active: bool,
    pub(crate) start: POINT,
    /// A drag just ended with the right button still down: swallow its release as well.
    pub(crate) suppress_rup: bool,
    pub(crate) last_down_ms: u64,
    pub(crate) last_down_pt: POINT,
    pub(crate) last_moved: bool,
    pub(crate) last_valid: bool,
    /// Right-button drawing: the right button was taken from Windows and is replayed as a left drag.
    pub(crate) right_pending: bool,
    pub(crate) synth: bool,
}
pub(crate) static HOOK: Mutex<HookState> = Mutex::new(HookState { down: 0, armed: false, active: false, start: POINT { x: 0, y: 0 }, suppress_rup: false, last_down_ms: 0, last_down_pt: POINT { x: 0, y: 0 }, last_moved: false, last_valid: false, right_pending: false, synth: false });
pub(crate) static DBLHIDE: AtomicBool = AtomicBool::new(true);
pub(crate) static TEST_INPUT: AtomicBool = AtomicBool::new(false);
pub(crate) static QH_HIDDEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn pack(p: POINT) -> LPARAM {
    LPARAM(((p.y as i16 as u16 as isize) << 16) | (p.x as i16 as u16 as isize))
}
pub(crate) fn unpack(l: LPARAM) -> POINT {
    POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: ((l.0 >> 16) & 0xFFFF) as i16 as i32 }
}

pub(crate) fn over_desktop(p: POINT) -> bool {
    unsafe {
        let h = WindowFromPoint(p);
        if h.is_invalid() {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls) as usize;
        matches!(String::from_utf16_lossy(&cls[..n]).as_str(), "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW")
    }
}

pub(crate) fn post_ctl(msg: u32, wp: usize, lp: LPARAM) {
    let h = HWND(CTL_RAW.load(Ordering::Relaxed) as *mut c_void);
    if !h.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(h), msg, WPARAM(wp), lp);
        }
    }
}

/// Send mouse input to Windows (marked as ours).
pub(crate) fn inject(flags: MOUSE_EVENT_FLAGS, p: POINT) {
    unsafe {
        let (vx, vy, vw, vh) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let ax = ((p.x - vx) as i64 * 65535 / (vw.max(2) - 1) as i64) as i32;
        let ay = ((p.y - vy) as i64 * 65535 / (vh.max(2) - 1) as i64) as i32;
        let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: ax, dy: ay, mouseData: 0, dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: MAGIC } } };
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

/// Returns true to swallow the event. Everything here is quick and local: the watcher never calls
/// into Explorer, so it cannot slow down or disturb the desktop's own mouse handling.
pub(crate) fn on_mouse(msg: u32, pt: POINT, _data: u32) -> bool {
    let req = BAND_MODE.load(Ordering::Relaxed);
    let Ok(mut s) = HOOK.try_lock() else { return false };
    if DIAG.load(Ordering::Relaxed) && matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP) {
        let name = match msg {
            WM_LBUTTONDOWN => "left-down",
            WM_LBUTTONUP => "left-up",
            WM_RBUTTONDOWN => "right-down",
            _ => "right-up",
        };
        diag_event(format!("{} EVENT {name} at ({},{}) armed={} active={} right_pending={}", now_ms(), pt.x, pt.y, s.armed, s.active, s.right_pending));
    }
    if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN {
        post_ctl(WM_OUTSIDE_CLICK, 0, pack(pt));
        let (l, r) = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0, GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0) };
        s.down = (if msg == WM_LBUTTONDOWN || l { 1 } else { 0 }) | (if msg == WM_RBUTTONDOWN || r { 2 } else { 0 });
        let desktop = over_desktop(pt);
        if desktop {
            // Clicking the desktop cancels a creation popup that is still showing.
            post_ctl(WM_BAND_CANCEL, 0, LPARAM(0));
        }
        // Double-click on an empty part of the desktop: hide or show everything. Bounds checks
        // that no icon is under the pointer (not here, to keep this callback free of Explorer calls).
        if msg == WM_LBUTTONDOWN && desktop && DBLHIDE.load(Ordering::Relaxed) {
            let now = now_ms();
            let (dc_ms, dx) = unsafe { (GetDoubleClickTime() as u64, GetSystemMetrics(SM_CXDOUBLECLK) / 2) };
            let near = (pt.x - s.last_down_pt.x).abs() <= dx.max(2) && (pt.y - s.last_down_pt.y).abs() <= dx.max(2);
            if s.last_valid && !s.last_moved && now.saturating_sub(s.last_down_ms) <= dc_ms && near {
                s.last_valid = false;
                post_ctl(WM_DESKTOP_DBLCLICK, 0, pack(pt));
            } else {
                s.last_valid = true;
                s.last_down_ms = now;
                s.last_down_pt = pt;
                s.last_moved = false;
            }
        }
        // Right button only: Windows draws no selection rectangle for it and would open its menu, so
        // Bounds takes the button and, once it moves, replays it as a left drag. The shell then draws
        // its own selection rectangle.
        if req == 2 && msg == WM_RBUTTONDOWN && desktop && !s.armed {
            if QH_HIDDEN.load(Ordering::Relaxed) || !native::hit_icon(pt) {
                s.armed = true;
                s.active = false;
                s.synth = false;
                s.right_pending = true;
                s.start = pt;
                return true;
            }
            return false;
        }
        if msg == WM_RBUTTONDOWN && !l {
            s.suppress_rup = false;
        }
        if req != 2 && s.down == req && !s.armed && desktop {
            s.armed = true;
            s.active = false;
            s.start = pt;
        }
        // Both buttons: Windows must never see the right button, or it opens its menu.
        if req == 3 && desktop && s.down == 3 {
            s.suppress_rup = true;
            if msg == WM_RBUTTONDOWN {
                return true;
            }
        }
        return false;
    }
    if msg == WM_MOUSEMOVE {
        if s.last_valid && ((pt.x - s.last_down_pt.x).abs() > 4 || (pt.y - s.last_down_pt.y).abs() > 4) {
            s.last_moved = true;
        }
        if s.armed && !s.active && ((pt.x - s.start.x).abs() > 6 || (pt.y - s.start.y).abs() > 6) {
            s.active = true;
            if s.right_pending {
                s.synth = true;
                let start = s.start;
                inject(MOUSEEVENTF_MOVE, start);
                inject(MOUSEEVENTF_LEFTDOWN, start);
                inject(MOUSEEVENTF_MOVE, pt);
            }
            post_ctl(WM_BAND_START, 0, pack(s.start));
        }
        return false;
    }
    if msg == WM_LBUTTONUP || msg == WM_RBUTTONUP {
        let bit = if msg == WM_LBUTTONUP { 1 } else { 2 };
        s.down &= !bit;
        if over_desktop(pt) {
            post_ctl(WM_RAISE, 0, LPARAM(0));
        }
        // The release that ends a right-button drag must not reach Explorer, or it opens its own menu.
        if bit == 2 && s.suppress_rup {
            s.suppress_rup = false;
            return true;
        }
        if req == 2 && msg == WM_RBUTTONUP && s.right_pending {
            let synth = s.synth;
            s.right_pending = false;
            s.armed = false;
            s.active = false;
            s.synth = false;
            if synth {
                inject(MOUSEEVENTF_LEFTUP, pt);
                post_ctl(WM_BAND_END, 1, pack(pt));
            } else {
                // A plain right-click: give it back to Windows.
                inject(MOUSEEVENTF_RIGHTDOWN, pt);
                inject(MOUSEEVENTF_RIGHTUP, pt);
            }
            return true;
        }
        if s.armed && (s.down & req) != req {
            let was_active = s.active;
            s.armed = false;
            s.active = false;
            if was_active {
                post_ctl(WM_BAND_END, 1, pack(pt));
                if req & 2 != 0 {
                    if bit == 2 {
                        return true;
                    }
                    s.suppress_rup = true; // left released first; swallow the right release that follows
                }
            }
        }
    }
    false
}

pub(crate) unsafe extern "system" fn ll_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let ms = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        // Simulated input is ignored, except in a test copy (BOUNDS_TEST) so the watcher can be exercised.
        if ms.dwExtraInfo != MAGIC && (ms.flags & 1 == 0 || TEST_INPUT.load(Ordering::Relaxed)) && on_mouse(wp.0 as u32, ms.pt, ms.mouseData) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The hook lives on its own thread so a busy UI thread can never make the mouse lag.
pub(crate) fn start_mouse_watcher() {
    std::thread::spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let Ok(_hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse), Some(hinst), 0) else { return };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

thread_local! { pub(crate) static BAND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) }; pub(crate) static BAND_START: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) }; }

pub(crate) fn band_rect(a: POINT, b: POINT) -> RECT {
    RECT { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x), bottom: a.y.max(b.y) }
}

pub(crate) unsafe extern "system" fn band_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let cr = client(hwnd);
            // The rectangle that stays under the Create menu: translucent violet, darker at the edge.
            fill(dc, &cr, rgb(70, 18, 150));
            fill(dc, &RECT { left: 1, top: 1, right: (cr.right - 1).max(1), bottom: (cr.bottom - 1).max(1) }, rgb(82, 34, 152));
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub(crate) fn band_start(start: POINT) {
    pop_close(); // never leave an old rectangle or popup behind
    BAND_START.with(|b| b.set(start));
    // A drag that starts on an icon moves icons; it is never a selection to make a bound from.
    BAND_ON_ICON.with(|b| b.set(native::hit_icon(start)));
}

thread_local! { pub(crate) static BAND_END_PT: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) }; }

/// The drag ended. Windows drew the selection rectangle while it lasted; now Bounds draws the same
/// rectangle itself and keeps it while the popup is up. Evaluate shortly after release so Explorer
/// has finished its own selection (a bound is only offered if the drag selected nothing).
/// The rectangle that stays where a bound-drawing drag ended, under the Create popup.
pub(crate) fn band_window(r: RECT) {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("BoundsBand"), w!(""), WS_POPUP | WS_VISIBLE, r.left, r.top, (r.right - r.left).max(1), (r.bottom - r.top).max(1), None, None, Some(hinst), None).unwrap_or_default();
        if !h.is_invalid() {
            let rgn = CreateRoundRectRgn(0, 0, (r.right - r.left).max(1) + 1, (r.bottom - r.top).max(1) + 1, 6, 6);
            SetWindowRgn(h, Some(rgn), true);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), BAND_ALPHA, LWA_ALPHA);
            BAND.with(|b| b.set(h));
        }
    }
}

pub(crate) fn band_end(to: POINT) {
    pop_close();
    // Nothing is drawn yet: only once the drag turns out to be on empty desktop (not a selection
    // or icons being moved) does the rectangle appear, with the popup.
    POP_STATE.with(|s| s.set(1));
    POP_BORN.with(|b| b.set(now_ms()));
    BAND_END_PT.with(|b| b.set(to));
    let ctl = CTL.with(|c| c.get());
    unsafe {
        SetTimer(Some(ctl), T_EVAL, 90, None);
    }
}

pub(crate) static SNAP: AtomicBool = AtomicBool::new(true);
/// When a rolled-up bound opens (`Settings::open_on`).
pub(crate) static OPEN_ON: AtomicU32 = AtomicU32::new(0);
/// How long the pointer stays on a title bar before the bound opens, where it is to wait for a moment.
const PAUSE_MS: u64 = 350;
/// The bound that something is being dragged over (0: none).
pub(crate) static DRAG_OVER: AtomicIsize = AtomicIsize::new(0);
pub(crate) static DIAG: AtomicBool = AtomicBool::new(false);
pub(crate) static HIDE_MODE: AtomicU32 = AtomicU32::new(0);
/// How tabs look: 0 menu only, 1 flat, 2 segmented, 3 rounded.
pub(crate) static TAB_STYLE: AtomicU32 = AtomicU32::new(3);
/// When a bound shows its title bar: 0 always, 1 only while the pointer is over it, 2 never.
pub(crate) static TITLEBAR: AtomicU32 = AtomicU32::new(0);

/// When a bound shows its title bar (the numbers of `TITLEBAR`): its own choice, else the one for all.
/// `leader` is the first bound of its tab group.
pub(crate) fn bar_mode(leader: &BoundData) -> u32 {
    if leader.bar == 0 { TITLEBAR.load(Ordering::Relaxed) } else { leader.bar - 1 }
}

/// Does a bound show its title bar right now? A rolled-up bound and one being renamed always do
/// (otherwise there would be nothing to roll down, or nowhere to type).
pub(crate) fn header_shown(leader: &BoundData, w: &Win, rolled: bool) -> bool {
    rolled
        || match bar_mode(leader) {
            1 => w.hover_win || w.edit.is_some() || w.find.is_some(),
            2 => matches!(w.edit, Some((_, EditKind::Title(_)))) || w.find.is_some(),
            _ => true,
        }
}

/// Where a bound's body rectangle starts inside its window. Normally 0 (the title bar is the top
/// of the same shape). With the title bar hidden, the strip it would use above the body is empty
/// and see-through: the body is its own rounded rectangle, and the title bar pops up in that strip,
/// tucked behind the body's top edge, when the pointer comes.
pub(crate) fn body_top_a(a: &App, hwnd: HWND, cr: &RECT) -> i32 {
    let Some(w) = win_index_ro(a, hwnd).map(|wi| &a.wins[wi]) else { return 0 };
    let Some(leader) = a.data.iter().find(|d| d.id == w.group).filter(|d| bar_mode(d) != 0) else { return 0 };
    let l = lay(hwnd, cr, false, native::spacing(), a.icon_px);
    // (A drop-down at the top of the screen always has its label.)
    let rolled = leader.rolled || cr.bottom <= l.title_h + 2 || is_flipped(hwnd);
    if header_shown(leader, w, rolled) { 0 } else { l.title_h }
}

/// The rows at the top of a bound's window that stay empty, because it never shows its title bar.
/// Bounds line up by what can be seen of them, so these do not count.
pub(crate) fn bare_top(a: &App, hwnd: HWND) -> i32 {
    let never = win_index_ro(a, hwnd).and_then(|wi| a.data.iter().find(|d| d.id == a.wins[wi].group)).is_some_and(|d| bar_mode(d) == 2);
    if never { body_top_a(a, hwnd, &client(hwnd)) } else { 0 }
}

/// Give a bound (and its tabs) its own choice for the title bar; the numbers are those of `BoundData::bar`.
pub(crate) fn set_bar(hwnd: HWND, bar: u32) {
    app(|a| {
        if let Some(wi) = win_index(a, hwnd) {
            for m in members(a, a.wins[wi].group) {
                a.data[m].bar = bar.min(3);
            }
        }
    });
    present(hwnd);
    // (A title bar that comes back must not be above the screen.)
    rescue_offscreen(hwnd);
    save_all();
}

thread_local! {
    /// The body offset each window was last shaped with (its region follows it).
    pub(crate) static SHAPE_TOP: RefCell<std::collections::HashMap<isize, i32>> = RefCell::new(std::collections::HashMap::new());
}

/// Keep a window's shape (its region, its mouse area) in step with whether its title bar shows.
/// The rows at the top of a bound's window that are empty now (its title bar is hidden).
pub(crate) fn shape_top(hwnd: HWND) -> i32 {
    SHAPE_TOP.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()).unwrap_or(0)
}

pub(crate) fn sync_shape(hwnd: HWND) {
    let cr = client(hwnd);
    let bt = app(|a| body_top_a(a, hwnd, &cr)).unwrap_or(0);
    let old = SHAPE_TOP.with(|m| m.borrow_mut().insert(hwnd.0 as isize, bt));
    // (A new window is given its size before Bounds knows its theme, so the first picture shapes it.)
    if old != Some(bt) {
        round_corners(hwnd);
    }
}

/// Are tabs drawn as a strip (any style but "menu only")?
pub(crate) fn tab_strip() -> bool {
    TAB_STYLE.load(Ordering::Relaxed) != 0
}
pub(crate) static DBL_ROLL: AtomicBool = AtomicBool::new(true);
pub(crate) static TAB_HOVER: AtomicBool = AtomicBool::new(false);
pub(crate) static SNAP_CELLS: AtomicBool = AtomicBool::new(true);
pub(crate) static DIAG_EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(crate) static DIAG_SHOT_NOW: AtomicBool = AtomicBool::new(false);
pub(crate) const T_DIAG: usize = 13;
pub(crate) const T_HOVER: usize = 14;
pub(crate) static AUTOSAVE: AtomicBool = AtomicBool::new(true);
pub(crate) static MENU_LOOK_SET: AtomicBool = AtomicBool::new(false);

/// Read settings.ini into the live switches (at start, and when the settings window changes it).
/// How the right-click menus and the Create menu look: 0 follow Windows, 1 light, 2 dark.
pub(crate) static MENU_MODE: AtomicU32 = AtomicU32::new(0);
/// A new resolution: false = best fit (sizes kept in icon cells, edges kept, no overlaps); true = scale
/// the whole arrangement with the resolution.
pub(crate) static RES_UNIFORM: AtomicBool = AtomicBool::new(false);

pub(crate) fn menus_dark() -> bool {
    bounds_core::look::dark(MENU_MODE.load(Ordering::Relaxed))
}

/// Tell Windows how this program's own menus should look. (Windows has no documented switch for
/// it; this is the same pair of calls other programs with a dark mode use.)
pub(crate) fn apply_menu_look() {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    unsafe {
        let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        let set = GetProcAddress(ux, PCSTR(135 as *const u8));
        let flush = GetProcAddress(ux, PCSTR(136 as *const u8));
        if let Some(set) = set {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            // 1 = follow the system's dark setting, 2 = always dark, 3 = always light.
            set(match MENU_MODE.load(Ordering::Relaxed) { 1 => 3, 2 => 2, _ => 1 });
        }
        if let Some(flush) = flush {
            let flush: extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

pub(crate) fn apply_settings() {
    let st = settings::load();
    if MENU_MODE.swap(st.menu_mode, Ordering::Relaxed) != st.menu_mode || !MENU_LOOK_SET.swap(true, Ordering::Relaxed) {
        apply_menu_look();
    }
    BAND_MODE.store(st.create_buttons, Ordering::Relaxed);
    RES_UNIFORM.store(st.resolution_scale == 1, Ordering::Relaxed);
    MAX_AUTOSAVES.store(st.max_autosaves, Ordering::Relaxed);
    AUTO_UPDATE.store(st.auto_update && !update::store_managed(), Ordering::Relaxed);
    AUTOSAVE.store(st.autosave, Ordering::Relaxed);
    DBLHIDE.store(st.dblclick_hide, Ordering::Relaxed);
    SNAP.store(st.snap, Ordering::Relaxed);
    OPEN_ON.store(st.open_on, Ordering::Relaxed);
    ROLL_MS.store(st.roll_ms, Ordering::Relaxed);
    DIAG.store(st.diagnostics, Ordering::Relaxed);
    HIDE_MODE.store(st.hide_mode, Ordering::Relaxed);
    // (Both are stored, always: joined with || the second would be left out whenever the first had changed.)
    let tabs_changed = TAB_STYLE.swap(st.tab_style, Ordering::Relaxed) != st.tab_style;
    let bars_changed = TITLEBAR.swap(st.titlebar, Ordering::Relaxed) != st.titlebar;
    let looks_changed = tabs_changed || bars_changed;
    DBL_ROLL.store(st.dblclick_roll, Ordering::Relaxed);
    TAB_HOVER.store(st.tab_hover, Ordering::Relaxed);
    SNAP_CELLS.store(st.snap_cells, Ordering::Relaxed);
    if looks_changed && !CTL.with(|c| c.get()).is_invalid() {
        let hs = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
        for h in hs {
            invalidate(h);
        }
    }
    let ctl = CTL.with(|c| c.get());
    if !ctl.is_invalid() {
        unsafe {
            if st.diagnostics {
                SetTimer(Some(ctl), T_DIAG, 500, None);
            } else {
                let _ = KillTimer(Some(ctl), T_DIAG);
            }
        }
    }
    if let Ok(mut r) = UPDATE_REPO.lock() {
        *r = st.update_repo;
    }
}

/// A rolled-up bound opens while the pointer is over its title bar. This poll does not depend on
/// the window receiving mouse messages, so it still works when the desktop swallows them.
/// A bound that still thinks the pointer is over it when it is not (on some systems the leave
/// notification never arrives for these windows) lets go of its hover buttons and title bar.
pub(crate) fn hover_clear_poll() {
    if MODAL.with(|m| m.get()) > 0 {
        return;
    }
    let hov = app(|a| a.wins.iter().filter(|w| w.hover_win && w.edit.is_none() && w.drag.is_none() && w.marquee.is_none() && w.sb_drag.is_none()).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    if hov.is_empty() {
        return;
    }
    let c = cursor_pos();
    // (A demo or test pointer is virtual, so what Windows says is under it means nothing.)
    let virtual_pointer = DEMO_CURSOR.lock().map(|d| d.is_some()).unwrap_or(false);
    let under = unsafe { WindowFromPoint(c) };
    for h in hov {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(h, &mut r);
        }
        let inside = c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom;
        let over = virtual_pointer || under == h || unsafe { IsChild(h, under).as_bool() };
        if !inside || !over {
            set_hover(h, false, Hit::None);
        }
    }
}

static HOVER_ON: AtomicBool = AtomicBool::new(false);

/// Look at where the pointer is, several times a second, for as long as a bound is pointed at or stands open.
pub(crate) fn hover_watch() {
    if !HOVER_ON.swap(true, Ordering::Relaxed) {
        unsafe { SetTimer(Some(CTL.with(|c| c.get())), T_HOVER, 70, None) };
    }
}

pub(crate) fn hover_tick() {
    hover_poll();
    // With nothing to look after it stops, so that Bounds does not wake the processor all day. The next
    // movement of the mouse over a bound starts it again.
    let busy = MODAL.with(|m| m.get()) > 0
        || DEMO_CURSOR.lock().map(|d| d.is_some()).unwrap_or(false)
        || DRAG_OVER.load(Ordering::Relaxed) != 0
        || app(|a| a.wins.iter().any(|w| w.hover_win || w.no_reveal || w.reveal != 0.0 || w.reveal_to != 0.0 || w.drag.is_some())).unwrap_or(true);
    if !busy {
        HOVER_ON.store(false, Ordering::Relaxed);
        unsafe {
            let _ = KillTimer(Some(CTL.with(|c| c.get())), T_HOVER);
        }
    }
}

pub(crate) fn hover_poll() {
    hover_clear_poll();
    if QH_HIDDEN.load(Ordering::Relaxed) || MODAL.with(|m| m.get()) > 0 {
        return;
    }
    let items = app(|a| {
        a.wins
            .iter()
            .filter(|w| a.data.iter().any(|d| d.id == w.group && d.rolled))
            .map(|w| (w.hwnd, w.reveal_to, w.no_reveal, w.over_since, w.edit.is_some() || w.find.is_some() || w.drag.is_some() || keys::on(w.hwnd)))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if items.is_empty() {
        return;
    }
    let c = cursor_pos();
    let under = unsafe { WindowFromPoint(c) };
    for (h, to, no_reveal, since, busy) in items {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(h, &mut r);
        }
        let inside = c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom;
        if to == 0.0 {
            if !inside && no_reveal {
                app(|a| {
                    if let Some(wi) = win_index(a, h) {
                        a.wins[wi].no_reveal = false;
                    }
                });
            }
            let strip = header96(h) * dpi_of(h) / 96;
            let on_bar = inside && c.y < r.top + strip && !no_reveal && (under == h || unsafe { IsChild(h, under).as_bool() });
            // (With a file in hand there is no clicking: then it opens after a moment.)
            let wait = match OPEN_ON.load(Ordering::Relaxed) {
                0 => Some(0),
                1 => Some(PAUSE_MS),
                2 if DRAG_OVER.load(Ordering::Relaxed) == h.0 as isize => Some(PAUSE_MS),
                _ => None,
            };
            let now = now_ms();
            let since = if !on_bar { 0 } else if since == 0 { now.max(1) } else { since };
            app(|a| {
                if let Some(wi) = win_index(a, h) {
                    a.wins[wi].over_since = since;
                }
            });
            if on_bar && wait.is_some_and(|w| now.saturating_sub(since) >= w) {
                reveal_set(h, 1.0);
            }
        } else if !inside && !busy {
            reveal_set(h, 0.0);
        }
    }
}

pub(crate) fn diag_dir() -> std::path::PathBuf {
    data_dir().join("diagnostics")
}

pub(crate) fn class_of(h: HWND) -> String {
    if h.is_invalid() {
        return "-".into();
    }
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut cls) } as usize;
    String::from_utf16_lossy(&cls[..n])
}

pub(crate) fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}

/// Who is who in the log: this program, Explorer (owner of the desktop list) or another program.
pub(crate) fn who(h: HWND, lv_pid: u32) -> String {
    if h.is_invalid() {
        return "none".into();
    }
    let pid = pid_of(h);
    let tag = if pid == std::process::id() { "bounds" } else if pid == lv_pid { "explorer" } else { "other" };
    format!("{}({tag} pid {pid})", class_of(h))
}

/// Record one line about the desktop's state, and now and then a screenshot (turn this on in
/// General > Troubleshooting; the files stay on this computer in %APPDATA%\Bounds\diagnostics).
pub(crate) fn diag_tick() {
    use std::io::Write;
    let dir = diag_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = now_ms();
    let lv = native::listview();
    let lv_pid = lv.map(pid_of).unwrap_or(0);
    let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetGUIThreadInfo(0, &mut gi);
    }
    let fg = unsafe { GetForegroundWindow() };
    let (mut lat, mut lvinfo) = (-1i64, String::from("no list"));
    if let Some(l) = lv {
        let t0 = std::time::Instant::now();
        let mut res = 0usize;
        let ok = unsafe { SendMessageTimeoutW(l, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 400, Some(&mut res)) };
        lat = if ok.0 != 0 { t0.elapsed().as_millis() as i64 } else { -2 };
        let ex = unsafe { GetWindowLongW(l, GWL_EXSTYLE) };
        lvinfo = format!("visible={} enabled={} layered={} sel={}", unsafe { IsWindowVisible(l).as_bool() }, unsafe { IsWindowEnabled(l).as_bool() }, ex & WS_EX_LAYERED.0 as i32 != 0, native::selected_count());
    }
    let c = cursor_pos();
    let under = unsafe { WindowFromPoint(c) };
    let (lb, rb) = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0, GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0) };
    let hook = HOOK.try_lock().map(|s| format!("down={} armed={} active={} rpend={}", s.down, s.armed, s.active, s.right_pending)).unwrap_or_else(|_| "busy".into());
    let pop = POP_STATE.with(|s| s.get());
    let mut lines: Vec<String> = DIAG_EVENTS.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    lines.push(format!(
        "{t} STATE fg={} active={} focus={} capture={} | list[{lvinfo} reply_ms={lat}] | cursor=({},{}) L={} R={} under={} | hook[{hook}] popup={pop}",
        who(fg, lv_pid), who(gi.hwndActive, lv_pid), who(gi.hwndFocus, lv_pid), who(gi.hwndCapture, lv_pid), c.x, c.y, lb as i32, rb as i32, who(under, lv_pid)
    ));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("track.log")) {
        for l in lines {
            let _ = writeln!(f, "{l}");
        }
    }
    // A picture every second, and straight after any click.
    let due = DIAG_SHOT_NOW.swap(false, Ordering::Relaxed) || (t / 500).is_multiple_of(2);
    if due {
        diag_shot(&dir, t);
    }
}

pub(crate) fn diag_shot(dir: &std::path::Path, t: u64) {
    unsafe {
        let (vx, vy, vw, vh) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if vw <= 0 || vh <= 0 {
            return;
        }
        let sdc = GetDC(None);
        let full_dc = CreateCompatibleDC(Some(sdc));
        let full = CreateCompatibleBitmap(sdc, vw, vh);
        let o1 = SelectObject(full_dc, full.into());
        let _ = BitBlt(full_dc, 0, 0, vw, vh, Some(sdc), vx, vy, SRCCOPY | CAPTUREBLT);
        // Half size is plenty to see what happened and keeps each file small.
        let (sw, sh) = (vw / 2, vh / 2);
        let small_dc = CreateCompatibleDC(Some(sdc));
        let small = CreateCompatibleBitmap(sdc, sw, sh);
        let o2 = SelectObject(small_dc, small.into());
        SetStretchBltMode(small_dc, HALFTONE);
        let _ = StretchBlt(small_dc, 0, 0, sw, sh, Some(full_dc), 0, 0, vw, vh, SRCCOPY);
        // Mark where the pointer is, since screenshots do not include it.
        let c = cursor_pos();
        let (px, py) = ((c.x - vx) / 2, (c.y - vy) / 2);
        let pen = CreatePen(PS_SOLID, 2, rgb(255, 0, 80));
        let (op, ob) = (SelectObject(small_dc, pen.into()), SelectObject(small_dc, GetStockObject(NULL_BRUSH)));
        let _ = Ellipse(small_dc, px - 9, py - 9, px + 9, py + 9);
        SelectObject(small_dc, op);
        SelectObject(small_dc, ob);
        let _ = DeleteObject(pen.into());
        SelectObject(small_dc, o2);
        SelectObject(full_dc, o1);
        let _ = DeleteDC(small_dc);
        let _ = DeleteDC(full_dc);
        let _ = DeleteObject(full.into());
        ReleaseDC(None, sdc);
        let shots = dir.join("shots");
        let _ = std::fs::create_dir_all(&shots);
        layouts::save_image(small, &shots.join(format!("{t}.jpg")), true);
        let _ = DeleteObject(small.into());
        // Keep the newest 200 pictures.
        if (t / 500).is_multiple_of(40) {
            if let Ok(rd) = std::fs::read_dir(&shots) {
                let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
                v.sort();
                if v.len() > 200 {
                    for p in &v[..v.len() - 200] {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
        }
    }
}

pub(crate) fn diag_event(text: String) {
    if DIAG.load(Ordering::Relaxed) {
        if let Ok(mut v) = DIAG_EVENTS.try_lock() {
            if v.len() < 500 {
                v.push(text);
            }
        }
        DIAG_SHOT_NOW.store(true, Ordering::Relaxed);
    }
}

pub(crate) fn save_band_mode() {
    let m = BAND_MODE.load(Ordering::Relaxed);
    settings::update(|s| s.create_buttons = m);
}

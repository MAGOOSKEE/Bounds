//! Explorer's own desktop icon list: read item names/positions, move boundd items off-screen,
//! and put everything back. Loose (unboundd) icons are never touched.
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::LVITEMW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::model::data_dir;

const LVM_GETITEMCOUNT: u32 = 0x1004;
const LVM_SETITEMPOSITION: u32 = 0x100F;
const LVM_GETITEMPOSITION: u32 = 0x1010;
const LVM_GETITEMSPACING: u32 = 0x1033;
const LVM_GETITEMTEXTW: u32 = 0x1073;
const LVIF_TEXT: u32 = 1;
const LVS_AUTOARRANGE: i32 = 0x0100;
/// Hidden icons sit far to the right: Explorer clamps negative positions back onto the desktop.
pub const OFFSCREEN: i32 = 30000;

fn is_off(p: &POINT) -> bool {
    p.x >= 20000 || p.x <= -5000
}

unsafe extern "system" fn find_defview_cb(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
    let found = unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), PCWSTR::null()) };
    if let Ok(dv) = found {
        unsafe { *(lp.0 as *mut HWND) = dv };
        return false.into();
    }
    true.into()
}

/// The shell's icon list view. Win11 24H2 keeps DefView under Progman; older builds use a WorkerW.
pub fn listview() -> Option<HWND> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok()?;
        let mut dv = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()).unwrap_or_default();
        if dv.is_invalid() {
            let _ = EnumWindows(Some(find_defview_cb), LPARAM(&mut dv as *mut HWND as isize));
        }
        if dv.is_invalid() {
            return None;
        }
        FindWindowExW(Some(dv), None, w!("SysListView32"), PCWSTR::null()).ok()
    }
}

/// A small buffer inside Explorer's process, used to pass structures to list view messages.
struct Remote {
    proc: HANDLE,
    base: *mut c_void,
}
const BUF: usize = 1024;
const OFF_POINT: usize = 128;
const OFF_TEXT: usize = 256;

impl Remote {
    fn open(lv: HWND) -> Option<Remote> {
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(lv, Some(&mut pid));
            let proc = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE, false, pid).ok()?;
            let base = VirtualAllocEx(proc, None, BUF, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            if base.is_null() {
                let _ = CloseHandle(proc);
                return None;
            }
            Some(Remote { proc, base })
        }
    }
    fn at(&self, off: usize) -> *mut c_void {
        (self.base as usize + off) as *mut c_void
    }
}
impl Drop for Remote {
    fn drop(&mut self) {
        unsafe {
            let _ = VirtualFreeEx(self.proc, self.base, 0, MEM_RELEASE);
            let _ = CloseHandle(self.proc);
        }
    }
}

fn send(lv: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    let mut res = 0usize;
    unsafe {
        let _ = SendMessageTimeoutW(lv, msg, WPARAM(wp), LPARAM(lp), SMTO_ABORTIFHUNG, 2000, Some(&mut res));
    }
    res as isize
}

/// Every native icon as (display name, position), in list order.
pub fn list() -> Vec<(String, POINT)> {
    let mut out = vec![];
    let Some(lv) = listview() else { return out };
    let Some(r) = Remote::open(lv) else { return out };
    let count = send(lv, LVM_GETITEMCOUNT, 0, 0).max(0) as usize;
    for i in 0..count {
        unsafe {
            let item = LVITEMW { mask: windows::Win32::UI::Controls::LVIF_TEXT, iItem: i as i32, pszText: windows::core::PWSTR(r.at(OFF_TEXT) as *mut u16), cchTextMax: 260, ..Default::default() };
            let _ = LVIF_TEXT;
            let _ = WriteProcessMemory(r.proc, r.base, &item as *const _ as *const c_void, std::mem::size_of::<LVITEMW>(), None);
            send(lv, LVM_GETITEMTEXTW, i, r.base as isize);
            let mut text = [0u16; 260];
            let _ = ReadProcessMemory(r.proc, r.at(OFF_TEXT), text.as_mut_ptr() as *mut c_void, 520, None);
            let n = text.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&text[..n]);
            send(lv, LVM_GETITEMPOSITION, i, r.at(OFF_POINT) as isize);
            let mut p = POINT::default();
            let _ = ReadProcessMemory(r.proc, r.at(OFF_POINT), &mut p as *mut _ as *mut c_void, std::mem::size_of::<POINT>(), None);
            out.push((name, p));
        }
    }
    out
}

pub fn set_pos(lv: HWND, index: usize, x: i32, y: i32) {
    let lp = ((y as i16 as u16 as u32) << 16 | (x as i16 as u16 as u32)) as isize;
    send(lv, LVM_SETITEMPOSITION, index, lp);
}

use std::sync::atomic::{AtomicI64, Ordering};

static SPACING_CACHE: AtomicI64 = AtomicI64::new(0); // packed (cx, cy)
static SPACING_AT: AtomicI64 = AtomicI64::new(0);
static DPI_CACHE: AtomicI64 = AtomicI64::new(0);
static DPI_AT: AtomicI64 = AtomicI64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Cell size the desktop uses for large icons (pixels). Cached for a few seconds, so painting and
/// mouse handling do not keep asking Explorer.
pub fn spacing() -> (i32, i32) {
    let now = now_ms();
    let cached = SPACING_CACHE.load(Ordering::Relaxed);
    if cached != 0 && now - SPACING_AT.load(Ordering::Relaxed) < 4000 {
        return ((cached >> 32) as i32, (cached & 0xFFFF_FFFF) as i32);
    }
    let fresh = match listview() {
        Some(lv) => {
            let r = send(lv, LVM_GETITEMSPACING, 0, 0) as u32;
            let (cx, cy) = ((r & 0xFFFF) as i32, (r >> 16) as i32);
            if cx > 20 && cy > 20 { (cx, cy) } else { (100, 100) }
        }
        None => (100, 100),
    };
    SPACING_CACHE.store(((fresh.0 as i64) << 32) | fresh.1 as i64, Ordering::Relaxed);
    SPACING_AT.store(now, Ordering::Relaxed);
    fresh
}

/// The icon spacing as Explorer has it right now (not cached): it changes with the icon size.
pub fn spacing_fresh() -> (i32, i32) {
    SPACING_AT.store(0, Ordering::Relaxed);
    spacing()
}

/// Where each icon in a bound should land when Bounds lets go of it (on exit, after a crash, at
/// sign-out): its spot inside its bound, so the desktop looks about right even without Bounds.
pub fn set_return_positions(targets: &HashMap<String, (i32, i32)>) {
    if test_copy() {
        return;
    }
    let (mut saved, flags) = load_saved();
    let mut changed = false;
    for (name, pos) in targets {
        if saved.get(name) != Some(pos) {
            saved.insert(name.clone(), *pos);
            changed = true;
        }
    }
    if changed {
        write_saved(&saved, flags);
    }
}

/// How many of the icons that should be hidden are back on the desktop (Explorer re-laid them
/// out, e.g. after a refresh or a rename), out of how many there are.
pub fn hidden_back(boundd: &HashSet<String>) -> (usize, usize) {
    let mut back = 0;
    let mut total = 0;
    for (name, pos) in list() {
        if boundd.contains(&name) {
            total += 1;
            if !is_off(&pos) {
                back += 1;
            }
        }
    }
    (back, total)
}

/// A second, throwaway copy (BOUNDS_MULTI: tests, demo recordings) must never move, hide or show
/// the desktop's real icons: those belong to the Bounds the user is running.
fn test_copy() -> bool {
    std::env::var_os("BOUNDS_MULTI").is_some()
}

fn pos_file() -> std::path::PathBuf {
    data_dir().join("positions.txt")
}

const LVM_GETEXTENDEDLISTVIEWSTYLE: u32 = 0x1037;
const LVM_SETEXTENDEDLISTVIEWSTYLE: u32 = 0x1036;
const LVS_EX_SNAPTOGRID: usize = 0x0008_0000;

#[derive(Default, Clone, Copy)]
pub struct Flags {
    auto: bool,
    snap: bool,
}

fn load_saved() -> (HashMap<String, (i32, i32)>, Flags) {
    let mut m = HashMap::new();
    let mut auto = Flags::default();
    if let Ok(t) = std::fs::read_to_string(pos_file()) {
        for l in t.lines() {
            if l == "#autoarrange" {
                auto.auto = true;
                continue;
            }
            if l == "#snap" {
                auto.snap = true;
                continue;
            }
            let mut p = l.split('\t');
            if let (Some(n), Some(x), Some(y)) = (p.next(), p.next(), p.next()) {
                if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                    m.insert(n.to_string(), (x, y));
                }
            }
        }
    }
    (m, auto)
}

fn write_saved(m: &HashMap<String, (i32, i32)>, f: Flags) {
    if m.is_empty() && !f.auto && !f.snap {
        let _ = std::fs::remove_file(pos_file());
        return;
    }
    let mut s = String::new();
    if f.auto {
        s.push_str("#autoarrange\n");
    }
    if f.snap {
        s.push_str("#snap\n");
    }
    for (n, (x, y)) in m {
        s.push_str(&format!("{n}\t{x}\t{y}\n"));
    }
    let _ = std::fs::write(pos_file(), s);
}

/// Make the desktop match the bounds, icon by icon: `Some(spot)` puts an icon at that spot (Explorer
/// then draws it inside its bound), `None` takes it off-screen; icons not named are loose and are
/// brought back if they were off-screen.
pub fn arrange(assign: &HashMap<String, Option<(i32, i32)>>) {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    let (mut saved, mut flags) = load_saved();
    if !assign.is_empty() {
        unsafe {
            let style = GetWindowLongW(lv, GWL_STYLE);
            if style & LVS_AUTOARRANGE != 0 {
                SetWindowLongW(lv, GWL_STYLE, style & !LVS_AUTOARRANGE);
                flags.auto = true;
            }
        }
        if send(lv, LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0) as usize & LVS_EX_SNAPTOGRID != 0 {
            send(lv, LVM_SETEXTENDEDLISTVIEWSTYLE, LVS_EX_SNAPTOGRID, 0);
            flags.snap = true;
        }
    }
    for (i, (name, pos)) in list().into_iter().enumerate() {
        let off = is_off(&pos);
        match assign.get(&name) {
            Some(Some((x, y))) => {
                if !off {
                    saved.entry(name).or_insert((pos.x, pos.y));
                }
                if (pos.x - x).abs() > 1 || (pos.y - y).abs() > 1 {
                    set_pos(lv, i, *x, *y);
                }
            }
            Some(None) => {
                if !off {
                    saved.entry(name).or_insert((pos.x, pos.y));
                    set_pos(lv, i, OFFSCREEN, OFFSCREEN);
                }
            }
            None => {
                if off {
                    let (x, y) = saved.remove(&name).unwrap_or((24, 24));
                    set_pos(lv, i, x, y);
                } else {
                    // A loose icon on the desktop: nothing of Bounds' to put back later.
                    saved.remove(&name);
                }
            }
        }
    }
    write_saved(&saved, flags);
}

/// How Explorer draws an icon relative to the position it is given: (left, top) of the item's
/// box minus its position, and the box's width. Measured on any icon that is on the desktop.
pub fn box_offset() -> Option<(i32, i32, i32)> {
    let lv = listview()?;
    let r = Remote::open(lv)?;
    for (i, (_, p)) in list().into_iter().enumerate() {
        if is_off(&p) {
            continue;
        }
        unsafe {
            // LVM_GETITEMRECT with LVIR_BOUNDS (0) in .left on the way in.
            let rc = RECT::default();
            let _ = WriteProcessMemory(r.proc, r.at(OFF_POINT), &rc as *const _ as *const c_void, std::mem::size_of::<RECT>(), None);
            if send(lv, 0x100E, i, r.at(OFF_POINT) as isize) == 0 {
                continue;
            }
            let mut b = RECT::default();
            let _ = ReadProcessMemory(r.proc, r.at(OFF_POINT), &mut b as *mut _ as *mut c_void, std::mem::size_of::<RECT>(), None);
            if b.right > b.left {
                return Some((b.left - p.x, b.top - p.y, b.right - b.left));
            }
        }
    }
    None
}

/// The window that holds the icon list: Program Manager, or on older Windows (after the desktop is
/// asked for a wallpaper layer) a WorkerW. Bounds must live in this one to be seen above the icons.
pub fn desktop_host() -> Option<HWND> {
    unsafe {
        let lv = listview()?;
        let dv = GetParent(lv).ok()?;
        GetParent(dv).ok().filter(|h| !h.is_invalid())
    }
}

/// Can bounds sit under Explorer's icon layer and still show? Only where that layer is a layered
/// window (Windows 11's newer desktops); on Windows 10 and older Windows 11 it covers them completely.
pub fn defview_layered() -> bool {
    unsafe {
        let Some(lv) = listview() else { return false };
        let Ok(dv) = GetParent(lv) else { return false };
        (GetWindowLongPtrW(dv, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize) != 0
    }
}

/// Every desktop icon's name and position (for noticing icons the user dragged).
pub fn positions() -> Vec<(String, i32, i32)> {
    list().into_iter().map(|(n, p)| (n, p.x, p.y)).collect()
}

pub fn offscreen(x: i32) -> bool {
    x >= 20000 || x <= -5000
}

/// Undo everything: every off-screen icon returns, auto-arrange and visibility are restored.
pub fn restore_all() {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    let (mut saved, flags) = load_saved();
    for (i, (name, pos)) in list().into_iter().enumerate() {
        // Every icon Bounds looked after goes to its spot, even if Explorer has already pulled it
        // back into view (a refresh or rename piles them up in a corner of the desktop).
        if let Some((x, y)) = saved.remove(&name) {
            set_pos(lv, i, x, y);
        } else if is_off(&pos) {
            set_pos(lv, i, 24, 24);
        }
    }
    clear_alpha();
    unsafe {
        let _ = ShowWindow(lv, SW_SHOWNA);
        if flags.auto {
            let style = GetWindowLongW(lv, GWL_STYLE);
            SetWindowLongW(lv, GWL_STYLE, style | LVS_AUTOARRANGE);
        }
        if flags.snap {
            send(lv, LVM_SETEXTENDEDLISTVIEWSTYLE, LVS_EX_SNAPTOGRID, LVS_EX_SNAPTOGRID as isize);
        }
    }
    let _ = std::fs::remove_file(pos_file());
}

pub fn set_visible(visible: bool) {
    if test_copy() {
        return;
    }
    if let Some(lv) = listview() {
        unsafe {
            let _ = ShowWindow(lv, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

/// Diagnostics: (extended style bits, auto-arrange on).
pub fn view_flags() -> (u32, bool) {
    match listview() {
        Some(lv) => unsafe { (send(lv, LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0) as u32, GetWindowLongW(lv, GWL_STYLE) & LVS_AUTOARRANGE != 0) },
        None => (0, false),
    }
}

/// Is this screen point on a desktop icon or its label? (Used to tell a drag on empty desktop apart.)
pub fn hit_icon(screen: POINT) -> bool {
    let Some(lv) = listview() else { return false };
    let Some(r) = Remote::open(lv) else { return false };
    let mut c = screen;
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(lv, &mut c);
        let info = windows::Win32::UI::Controls::LVHITTESTINFO { pt: c, ..Default::default() };
        let _ = WriteProcessMemory(r.proc, r.base, &info as *const _ as *const c_void, std::mem::size_of_val(&info), None);
        let mut res = 0usize;
        // 0x1012 = LVM_HITTEST; short timeout so a stuck Explorer cannot stall the mouse.
        let ok = SendMessageTimeoutW(lv, 0x1012, WPARAM(0), LPARAM(r.base as isize), SMTO_ABORTIFHUNG, 150, Some(&mut res));
        ok.0 != 0 && (res as i32) >= 0
    }
}

/// The names of the desktop icons that are selected right now.
pub fn selected_names() -> Vec<String> {
    let Some(lv) = listview() else { return vec![] };
    list()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| send(lv, 0x102C, *i, 2) & 2 != 0) // LVM_GETITEMSTATE, LVIS_SELECTED
        .map(|(_, (n, _))| n)
        .collect()
}

/// How many desktop icons are currently selected.
pub fn selected_count() -> i32 {
    match listview() {
        Some(lv) => send(lv, 0x1032, 0, 0) as i32, // LVM_GETSELECTEDCOUNT
        None => 0,
    }
}

/// Positions of every icon that is currently on the desktop surface (not held in a bound).
pub fn visible_positions() -> Vec<(String, i32, i32)> {
    list().into_iter().filter(|(_, p)| !is_off(p)).map(|(n, p)| (n, p.x, p.y)).collect()
}

/// Put several icons (by display name) at desktop positions in one pass.
pub fn place_many(items: &[(String, i32, i32)]) {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    for (i, (n, _)) in list().into_iter().enumerate() {
        if let Some((_, x, y)) = items.iter().find(|(m, _, _)| *m == n) {
            set_pos(lv, i, *x, *y);
        }
    }
}

/// Fade the whole icon list (0 = invisible, 255 = normal) by making it a layered window.
pub fn set_alpha(a: u8) {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    unsafe {
        let ex = GetWindowLongW(lv, GWL_EXSTYLE);
        if ex & WS_EX_LAYERED.0 as i32 == 0 {
            SetWindowLongW(lv, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
        }
        let _ = SetLayeredWindowAttributes(lv, COLORREF(0), a, LWA_ALPHA);
    }
}

/// Back to an ordinary window.
pub fn clear_alpha() {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    unsafe {
        let ex = GetWindowLongW(lv, GWL_EXSTYLE);
        if ex & WS_EX_LAYERED.0 as i32 != 0 {
            SetWindowLongW(lv, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as i32));
        }
    }
}

/// The display scaling the desktop's icon list is laid out at (cached for a few seconds).
pub fn dpi() -> i32 {
    let now = now_ms();
    let c = DPI_CACHE.load(Ordering::Relaxed);
    if c != 0 && now - DPI_AT.load(Ordering::Relaxed) < 4000 {
        return c as i32;
    }
    let d = match listview() {
        Some(lv) => (unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(lv) } as i32).max(96),
        None => 96,
    };
    DPI_CACHE.store(d as i64, Ordering::Relaxed);
    DPI_AT.store(now, Ordering::Relaxed);
    d
}

/// Does a loose desktop icon sit inside this screen rectangle? Used so that a drag that swept over
/// icons never offers to make a bound, whatever the list says about its selection.
pub fn icon_in_rect(r: &RECT) -> bool {
    let Some(lv) = listview() else { return false };
    let mut o = POINT { x: 0, y: 0 };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(lv, &mut o);
    }
    let (cx, cy) = spacing();
    let (iw, ih) = (cx * 2 / 3, cy * 2 / 3);
    visible_positions().iter().any(|(_, x, y)| {
        let l = o.x + x + (cx - iw) / 2;
        let t = o.y + y + (cy - ih) / 3;
        l < r.right && r.left < l + iw && t < r.bottom && r.top < t + ih
    })
}

/// Give the desktop's icon list the keyboard focus and repaint it, so a fresh selection shows.
pub fn focus_and_repaint() {
    let Some(lv) = listview() else { return };
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
        if GetFocus() != lv {
            let _ = SetFocus(Some(lv));
        }
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(lv), None, false);
    }
}

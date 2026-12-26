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
const FWF_AUTOARRANGE: u32 = 0x1;
const FWF_SNAPTOGRID: u32 = 0x4;

/// The desktop's own folder view. Auto-arrange and align-to-grid are Explorer's settings, kept by
/// the view itself: switching only the list's window style off leaves Explorer's copy on and it
/// puts the style back. So auto-arrange is changed here, the way Explorer's own View menu does it.
fn folder_view() -> Option<windows::Win32::UI::Shell::IFolderView2> {
    use windows::core::Interface;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let loc = VARIANT::from(0i32); // CSIDL_DESKTOP
        let root = VARIANT::default();
        let mut hwnd = 0i32;
        let disp = sw.FindWindowSW(&loc, &root, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok()?;
        let sp: IServiceProvider = disp.cast().ok()?;
        let sb: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
        let view = sb.QueryActiveShellView().ok()?;
        view.cast().ok()
    }
}

/// The desktop's icon size as Explorer has it right now, in pixels at 100% scaling.
pub fn icon_size() -> Option<i32> {
    let (mut mode, mut px) = (Default::default(), 0);
    unsafe { folder_view()?.GetViewModeAndIconSize(&mut mode, &mut px).ok()? };
    (16..=256).contains(&px).then_some(px)
}

pub fn folder_flags() -> Option<u32> {
    unsafe { folder_view()?.GetCurrentFolderFlags().ok() }
}

fn set_folder_flags(mask: u32, value: u32) -> bool {
    unsafe { folder_view().map(|v| v.SetCurrentFolderFlags(mask, value).is_ok()).unwrap_or(false) }
}
/// Whether a name is being typed on the desktop (a new folder, or a rename).
pub fn renaming() -> bool {
    const LVM_GETEDITCONTROL: u32 = 0x1018;
    let Some(lv) = listview() else { return false };
    let mut edit = 0usize;
    unsafe { SendMessageTimeoutW(lv, LVM_GETEDITCONTROL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut edit)) };
    edit != 0
}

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
/// How many icons the desktop's list has right now (0 when there is no list yet).
pub fn item_count() -> i32 {
    match listview() {
        Some(lv) => send(lv, LVM_GETITEMCOUNT, 0, 0).max(0) as i32,
        None => 0,
    }
}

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

/// The scaling the desktop's icons are laid out at right now.
pub fn dpi_fresh() -> i32 {
    DPI_AT.store(0, Ordering::Relaxed);
    dpi()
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
    // (Written in order, and only when it says something new: this is called often.)
    let mut s = String::new();
    if f.auto {
        s.push_str("#autoarrange\n");
    }
    if f.snap {
        s.push_str("#snap\n");
    }
    for (n, (x, y)) in m.iter().collect::<std::collections::BTreeMap<_, _>>() {
        s.push_str(&format!("{n}\t{x}\t{y}\n"));
    }
    if std::fs::read_to_string(pos_file()).ok().as_ref() != Some(&s) {
        let _ = std::fs::write(pos_file(), s);
    }
}

/// Make the desktop match the bounds, icon by icon: `Some(spot)` puts an icon at that spot (Explorer
/// then draws it inside its bound), `None` takes it off-screen; icons not named are loose and are
/// brought back if they were off-screen. With a list of the names that are `known`, others stay where
/// they are off-screen, and it returns whether there are any.
pub fn arrange(assign: &HashMap<String, Option<(i32, i32)>>, known: Option<&HashSet<String>>) -> bool {
    if test_copy() {
        return false;
    }
    let Some(lv) = listview() else { return false };
    let (mut saved, mut flags) = load_saved();
    if !assign.is_empty() {
        if let Some(f) = folder_flags() {
            if f & FWF_AUTOARRANGE != 0 && set_folder_flags(FWF_AUTOARRANGE, 0) {
                flags.auto = true;
            }
        }
        unsafe {
            let style = GetWindowLongW(lv, GWL_STYLE);
            if style & LVS_AUTOARRANGE != 0 {
                SetWindowLongW(lv, GWL_STYLE, style & !LVS_AUTOARRANGE);
                flags.auto = true;
            }
        }
    }
    // With align-to-grid on, Explorer pulls an icon put far off-screen back onto the desktop (and
    // switching it back on re-snaps every icon), so it stays off while Bounds runs; the icons the
    // person moves are snapped by `snap_loose` instead.
    if !assign.is_empty() {
        remember_grid();
        if send(lv, LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0) as usize & LVS_EX_SNAPTOGRID != 0 {
            send(lv, LVM_SETEXTENDEDLISTVIEWSTYLE, LVS_EX_SNAPTOGRID, 0);
            flags.snap = true;
        }
    }
    let cell_w = spacing().0.max(1);
    // The desktop's icon list stops painting while the icons are put where Bounds wants them (and
    // for a moment after, in case Explorer pulls any back into view), then paints the finished result.
    let mut frozen = false;
    let mut freeze = |lv: HWND| {
        if !frozen {
            frozen = true;
            send(lv, WM_SETREDRAW, 0, 0);
        }
    };
    let all = list();
    let mut on_view: Vec<(i32, i32)> = all.iter().filter(|(n, p)| !is_off(p) && !assign.contains_key(n)).map(|(_, p)| (p.x, p.y)).collect();
    let mut unknown = false;
    for (i, (name, pos)) in all.into_iter().enumerate() {
        let off = is_off(&pos);
        match assign.get(&name) {
            Some(Some((x, y))) => {
                if !off {
                    saved.entry(name.clone()).or_insert((pos.x, pos.y));
                }
                if (pos.x - x).abs() > 1 || (pos.y - y).abs() > 1 {
                    if gliding_to(&name, (*x, *y)) {
                        // already on its way
                    } else if !off && (pos.x - x).abs().max((pos.y - y).abs()) > cell_w * 6 / 5 {
                        // A real jump (not the small steps of following a bound being dragged): glide.
                        start_glide(i, &name, (pos.x, pos.y), (*x, *y));
                    } else {
                        freeze(lv);
                        set_pos(lv, i, *x, *y);
                    }
                }
            }
            Some(None) => {
                if !off {
                    saved.entry(name).or_insert((pos.x, pos.y));
                    freeze(lv);
                    set_pos(lv, i, OFFSCREEN, OFFSCREEN);
                }
            }
            None => {
                if off && known.is_some_and(|k| !k.contains(&name)) {
                    unknown = true;
                } else if off {
                    let (x, y) = saved.remove(&name).unwrap_or_else(|| {
                        // (The places kept for icons that are in a bound are not free either.)
                        let taken: Vec<_> = on_view.iter().chain(saved.values()).copied().collect();
                        free_place(lv, &taken)
                    });
                    on_view.push((x, y));
                    freeze(lv);
                    set_pos(lv, i, x, y);
                } else {
                    // A loose icon on the desktop: nothing of Bounds' to put back later.
                    saved.remove(&name);
                }
            }
        }
    }
    if frozen {
        // Explorer sometimes answers a move by putting the icon back in view: look a few times and
        // send back anything that came back before the list is allowed to paint again.
        let want_off: Vec<&String> = assign.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k).collect();
        for _ in 0..4 {
            std::thread::sleep(std::time::Duration::from_millis(12));
            let mut again = false;
            for (i, (name, pos)) in list().into_iter().enumerate() {
                if want_off.iter().any(|n| **n == name) && !is_off(&pos) {
                    set_pos(lv, i, OFFSCREEN, OFFSCREEN);
                    again = true;
                }
            }
            if !again {
                break;
            }
        }
        send(lv, WM_SETREDRAW, 1, 0);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(lv), None, false);
        }
    }
    write_saved(&saved, flags);
    unknown
}

/// Icons have other names (the old one and the new one of each): their places on the desktop stay theirs.
pub fn renamed(names: &[(String, String)]) {
    if names.is_empty() || test_copy() {
        return;
    }
    let (mut saved, flags) = load_saved();
    // (All are taken out first: they can have taken each other's names.)
    let places: Vec<_> = names.iter().filter_map(|(old, new)| Some((new.clone(), saved.remove(old)?))).collect();
    saved.extend(places);
    write_saved(&saved, flags);
}

/// Where to put an icon whose place is not known: on the main screen, where no other icon is.
fn free_place(lv: HWND, taken: &[(i32, i32)]) -> (i32, i32) {
    remember_grid();
    let cell = spacing();
    let mut area = RECT::default();
    let mut corner = POINT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut RECT as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        // (Icons count from the top left of all screens together, the area from that of the main one.)
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(lv, &mut corner);
    }
    let grid = GRID_ORIGIN.lock().ok().and_then(|g| *g).unwrap_or((24, 24));
    free_cell(taken, grid, cell, (area.left + corner.x, area.top + corner.y, area.right + corner.x, area.bottom + corner.y))
}

/// The first cell of the grid that is free, from the top left down and then to the right. All taken: the first one.
fn free_cell(taken: &[(i32, i32)], grid: (i32, i32), (cx, cy): (i32, i32), (l, t, r, b): (i32, i32, i32, i32)) -> (i32, i32) {
    let (cx, cy) = (cx.max(1), cy.max(1));
    let (x0, y0) = (l + (grid.0 - l).rem_euclid(cx), t + (grid.1 - t).rem_euclid(cy));
    let (cols, rows) = (((r - x0) / cx).max(1), ((b - y0) / cy).max(1));
    let free = |x: i32, y: i32| taken.iter().all(|p| (p.0 - x).abs() * 10 >= cx * 9 || (p.1 - y).abs() * 10 >= cy * 9);
    (0..cols * rows).map(|n| (x0 + n / rows * cx, y0 + n % rows * cy)).find(|(x, y)| free(*x, *y)).unwrap_or((x0, y0))
}

/// Icons gliding to a new spot instead of jumping: (index in the list, name, from, to, start).
struct Glide {
    index: usize,
    name: String,
    from: (i32, i32),
    to: (i32, i32),
    t0: i64,
}
static GLIDES: std::sync::Mutex<Vec<Glide>> = std::sync::Mutex::new(Vec::new());
const GLIDE_MS: i64 = 160;

fn start_glide(index: usize, name: &str, from: (i32, i32), to: (i32, i32)) {
    if let Ok(mut g) = GLIDES.lock() {
        g.retain(|x| x.name != name);
        g.push(Glide { index, name: name.to_string(), from, to, t0: now_ms() });
    }
}

/// Is this icon already on its way to this spot?
fn gliding_to(name: &str, to: (i32, i32)) -> bool {
    GLIDES.lock().map(|g| g.iter().any(|x| x.name == name && x.to == to)).unwrap_or(false)
}

pub fn glides_active() -> bool {
    GLIDES.lock().map(|g| !g.is_empty()).unwrap_or(false)
}

/// One frame of every glide; false when there is nothing left to move.
pub fn glide_step() -> bool {
    let Some(lv) = listview() else {
        if let Ok(mut g) = GLIDES.lock() {
            g.clear();
        }
        return false;
    };
    let now = now_ms();
    let Ok(mut g) = GLIDES.lock() else { return false };
    g.retain(|gl| {
        let f = ((now - gl.t0) as f32 / GLIDE_MS as f32).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - f) * (1.0 - f) * (1.0 - f);
        let x = gl.from.0 + ((gl.to.0 - gl.from.0) as f32 * e).round() as i32;
        let y = gl.from.1 + ((gl.to.1 - gl.from.1) as f32 * e).round() as i32;
        set_pos(lv, gl.index, x, y);
        f < 1.0
    });
    !g.is_empty()
}

/// Where Explorer's grid starts, as the remainder of an icon's position after the spacing: the most
/// common one among the icons on the desktop (they were snapped by Explorer before Bounds moved any).
static GRID_ORIGIN: std::sync::Mutex<Option<(i32, i32)>> = std::sync::Mutex::new(None);

fn remember_grid() {
    let mut g = match GRID_ORIGIN.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if g.is_some() {
        return;
    }
    let (cx, cy) = spacing();
    if cx <= 0 || cy <= 0 {
        return;
    }
    let mut counts: HashMap<(i32, i32), usize> = HashMap::new();
    for (_, p) in list() {
        if !is_off(&p) {
            *counts.entry((p.x.rem_euclid(cx), p.y.rem_euclid(cy))).or_insert(0) += 1;
        }
    }
    if let Some((k, _)) = counts.into_iter().max_by_key(|(k, n)| (*n, std::cmp::Reverse(*k))) {
        *g = Some(k);
    }
}

/// The person has "Align icons to grid" on: an icon they just moved (not one of Bounds') that is not
/// on a grid cell goes to the nearest free one, as Explorer would have done.
pub fn snap_loose(managed: &HashSet<String>) {
    if test_copy() {
        return;
    }
    let wants = folder_flags().map(|f| f & FWF_SNAPTOGRID != 0).unwrap_or_else(|| load_saved().1.snap);
    if !wants {
        return;
    }
    if listview().is_none() {
        return;
    }
    remember_grid();
    let Some((ox, oy)) = GRID_ORIGIN.lock().ok().and_then(|g| *g) else { return };
    let (cx, cy) = spacing();
    if cx <= 0 || cy <= 0 {
        return;
    }
    let all = list();
    let cell = |p: &POINT| (((p.x - ox) as f32 / cx as f32).round() as i32, ((p.y - oy) as f32 / cy as f32).round() as i32);
    let aligned = |p: &POINT| (p.x - ox).rem_euclid(cx) == 0 && (p.y - oy).rem_euclid(cy) == 0;
    let mut taken: HashSet<(i32, i32)> = all.iter().filter(|(_, p)| !is_off(p) && aligned(p)).map(|(_, p)| cell(p)).collect();
    for (i, (name, p)) in all.iter().enumerate() {
        if is_off(p) || managed.contains(name) || aligned(p) {
            continue;
        }
        let (c0x, c0y) = cell(p);
        // The nearest free cell, looking outwards.
        let mut best = None;
        'search: for r in 0..6_i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dy.abs()) != r {
                        continue;
                    }
                    let c = (c0x + dx, c0y + dy);
                    if c.0 < 0 || c.1 < 0 || taken.contains(&c) {
                        continue;
                    }
                    best = Some(c);
                    break 'search;
                }
            }
        }
        if let Some(c) = best {
            taken.insert(c);
            start_glide(i, name, (p.x, p.y), (ox + c.0 * cx, oy + c.1 * cy));
        }
    }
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
        GetWindowLongW(dv, GWL_EXSTYLE) & WS_EX_LAYERED.0 as i32 != 0
    }
}

/// Undo everything: every off-screen icon returns, auto-arrange and visibility are restored.
pub fn restore_all() -> usize {
    if test_copy() {
        return 0;
    }
    let Some(lv) = listview() else { return 0 };
    let (mut saved, flags) = load_saved();
    let mut moved = 0;
    // Icons that were taken away but have no saved spot (the file was lost) go where nothing else is.
    let all = list();
    let mut taken: Vec<(i32, i32)> = all.iter().filter_map(|(n, p)| saved.get(n).copied().or((!is_off(p)).then_some((p.x, p.y)))).collect();
    for (i, (name, pos)) in all.into_iter().enumerate() {
        // Every icon Bounds looked after goes to its spot, even if Explorer has already pulled it
        // back into view (a refresh or rename piles them up in a corner of the desktop).
        if let Some((x, y)) = saved.remove(&name) {
            set_pos(lv, i, x, y);
            moved += 1;
        } else if is_off(&pos) {
            let (x, y) = free_place(lv, &taken);
            set_pos(lv, i, x, y);
            taken.push((x, y));
            moved += 1;
        }
    }
    clear_alpha();
    unsafe {
        let _ = ShowWindow(lv, SW_SHOWNA);
        // Back the way the person had them (through Explorer's folder view, or the list itself if that fails).
        if flags.auto && !set_folder_flags(FWF_AUTOARRANGE, FWF_AUTOARRANGE) {
            let style = GetWindowLongW(lv, GWL_STYLE);
            SetWindowLongW(lv, GWL_STYLE, style | LVS_AUTOARRANGE);
        }
        if flags.snap {
            send(lv, LVM_SETEXTENDEDLISTVIEWSTYLE, LVS_EX_SNAPTOGRID, LVS_EX_SNAPTOGRID as isize);
        }
    }
    let _ = std::fs::remove_file(pos_file());
    moved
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

/// Put the loose icons back where they were for this monitor set-up: only icons that are on the
/// desktop now (not ones Bounds keeps off-screen, `managed`) and not already in place. Returns how many moved.
pub fn restore_positions(items: &[(String, i32, i32)], managed: &HashSet<String>) -> usize {
    if test_copy() {
        return 0;
    }
    let Some(lv) = listview() else { return 0 };
    let mut moved = 0;
    for (i, (n, p)) in list().into_iter().enumerate() {
        if managed.contains(&n) || is_off(&p) {
            continue;
        }
        if let Some((_, x, y)) = items.iter().find(|(m, _, _)| *m == n) {
            if (p.x - x).abs() > 1 || (p.y - y).abs() > 1 {
                set_pos(lv, i, *x, *y);
                moved += 1;
            }
        }
    }
    moved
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

/// The desktop's folder view, if Windows itself blends it over the wallpaper (Windows 11 24H2 and later).
/// There the icon list cannot be faded on its own: as a layered window it covers the wallpaper with black.
fn blended_view(lv: HWND) -> Option<HWND> {
    unsafe {
        let view = GetParent(lv).ok()?;
        if GetWindowLongW(view, GWL_EXSTYLE) & WS_EX_LAYERED.0 as i32 == 0 {
            return None;
        }
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        GetLayeredWindowAttributes(view, None, None, Some(&mut flags)).ok()?;
        (flags.0 & LWA_ALPHA.0 != 0).then_some(view)
    }
}

/// Fade all the desktop's icons (0 = invisible, 255 = normal).
pub fn set_alpha(a: u8) {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    unsafe {
        if let Some(view) = blended_view(lv) {
            let _ = SetLayeredWindowAttributes(view, COLORREF(0), a, LWA_ALPHA);
            return;
        }
        let ex = GetWindowLongW(lv, GWL_EXSTYLE);
        if ex & WS_EX_LAYERED.0 as i32 == 0 {
            SetWindowLongW(lv, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
        }
        let _ = SetLayeredWindowAttributes(lv, COLORREF(0), a, LWA_ALPHA);
    }
}

/// Back to the usual, solid icons.
pub fn clear_alpha() {
    if test_copy() {
        return;
    }
    let Some(lv) = listview() else { return };
    unsafe {
        if let Some(view) = blended_view(lv) {
            let _ = SetLayeredWindowAttributes(view, COLORREF(0), 255, LWA_ALPHA);
        }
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

/// Repaint the desktop's icon list, so a fresh selection shows. (Not `SetFocus` on it: that is a
/// window of another thread, it cannot work, and on Windows 11 it closes Explorer's own right-click menu.)
pub fn focus_and_repaint() {
    let Some(lv) = listview() else { return };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(lv), None, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_without_a_place_gets_a_free_one() {
        // A grid of 75 x 98 that starts at 13, 2, on a screen with room for 3 rows.
        let place = |taken: &[(i32, i32)]| free_cell(taken, (13, 2), (75, 98), (0, 0, 400, 300));
        assert_eq!(place(&[]), (13, 2));
        assert_eq!(place(&[(13, 2)]), (13, 100));
        // One that lies a little off the grid takes up its cell too.
        assert_eq!(place(&[(20, 5), (13, 100), (10, 190)]), (88, 2));
        let all: Vec<_> = (0..5).flat_map(|c| (0..3).map(move |r| (13 + c * 75, 2 + r * 98))).collect();
        assert_eq!(place(&all), (13, 2));
        // With a screen to the left of the main one, and higher.
        assert_eq!(free_cell(&[(13, 2)], (13, 2), (75, 98), (1920, 200, 3840, 1200)), (1963, 296));
    }
}

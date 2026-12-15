//! Bounds: free desktop fences. Fenced items leave the desktop (their native icon is moved
//! off-screen); every other icon stays a normal desktop icon. Everything is put back on exit.
#![windows_subsystem = "windows"]

mod icons;
mod native;

use bounds_core::{ipc, layouts, model, settings, update};

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{implement, w, Interface, BOOL, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{IImageList, EM_SETSEL, ILD_TRANSPARENT};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use model::{data_dir, FenceData};

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

// ---------------------------------------------------------------- styles

struct Style {
    name: &'static str,
    body: COLORREF,
    band: COLORREF,
    rule: COLORREF,
    text: COLORREF,
    dim: COLORREF,
    sel: COLORREF,
    sel_edge: COLORREF,
    tab: COLORREF,
    alpha: u8,
    shadow: bool,
    band_on_hover: bool,
    radius: i32,
    outline: Option<COLORREF>,
}

const STYLES: [Style; 11] = [
    Style { name: "Dark", body: rgb(0x15, 0x17, 0x1b), band: rgb(0x1f, 0x22, 0x29), rule: rgb(0x2f, 0x34, 0x3d), text: rgb(0xec, 0xee, 0xf1), dim: rgb(0x8a, 0x90, 0x9b), sel: rgb(0x1f, 0x3a, 0x63), sel_edge: rgb(0x3b, 0x8c, 0xff), tab: rgb(0x2f, 0x35, 0x40), alpha: 228, shadow: true, band_on_hover: false, radius: 12, outline: None },
    Style { name: "Light", body: rgb(0xee, 0xf1, 0xf6), band: rgb(0xdc, 0xe2, 0xec), rule: rgb(0xc4, 0xcc, 0xda), text: rgb(0x18, 0x1c, 0x24), dim: rgb(0x6a, 0x72, 0x80), sel: rgb(0xb4, 0xd0, 0xfa), sel_edge: rgb(0x3b, 0x8c, 0xff), tab: rgb(0xf8, 0xfa, 0xfd), alpha: 228, shadow: false, band_on_hover: false, radius: 12, outline: None },
    Style { name: "Solid", body: rgb(0x15, 0x17, 0x1b), band: rgb(0x24, 0x38, 0x5c), rule: rgb(0x3b, 0x8c, 0xff), text: rgb(0xec, 0xee, 0xf1), dim: rgb(0x9a, 0xa7, 0xbd), sel: rgb(0x1f, 0x3a, 0x63), sel_edge: rgb(0x3b, 0x8c, 0xff), tab: rgb(0x3b, 0x5f, 0x99), alpha: 255, shadow: true, band_on_hover: false, radius: 12, outline: None },
    Style { name: "Glass", body: rgb(0x0e, 0x10, 0x14), band: rgb(0x1a, 0x1d, 0x23), rule: rgb(0x2a, 0x2e, 0x36), text: rgb(0xff, 0xff, 0xff), dim: rgb(0xb0, 0xb6, 0xc0), sel: rgb(0x2a, 0x4a, 0x7a), sel_edge: rgb(0x6a, 0xa8, 0xff), tab: rgb(0x2c, 0x31, 0x3b), alpha: 175, shadow: true, band_on_hover: true, radius: 12, outline: None },
    Style { name: "Blue", body: rgb(0x12, 0x1e, 0x34), band: rgb(0x1e, 0x38, 0x64), rule: rgb(0x2c, 0x4e, 0x86), text: rgb(0xee, 0xf3, 0xfc), dim: rgb(0x8f, 0xa6, 0xc8), sel: rgb(0x2a, 0x4a, 0x7a), sel_edge: rgb(0x6a, 0xa8, 0xff), tab: rgb(0x2c, 0x4e, 0x86), alpha: 228, shadow: true, band_on_hover: false, radius: 12, outline: None },
    Style { name: "Midnight", body: rgb(0x0a, 0x0c, 0x18), band: rgb(0x14, 0x1a, 0x34), rule: rgb(0x24, 0x30, 0x5c), text: rgb(0xe6, 0xea, 0xff), dim: rgb(0x7c, 0x88, 0xb8), sel: rgb(0x22, 0x30, 0x66), sel_edge: rgb(0x7a, 0x8c, 0xff), tab: rgb(0x24, 0x30, 0x5c), alpha: 232, shadow: true, band_on_hover: false, radius: 10, outline: Some(rgb(0x2a, 0x38, 0x70)) },
    Style { name: "Forest", body: rgb(0x10, 0x1e, 0x18), band: rgb(0x18, 0x34, 0x26), rule: rgb(0x28, 0x50, 0x3c), text: rgb(0xe6, 0xf4, 0xec), dim: rgb(0x86, 0xa8, 0x96), sel: rgb(0x22, 0x56, 0x3a), sel_edge: rgb(0x3d, 0xdc, 0x84), tab: rgb(0x28, 0x50, 0x3c), alpha: 232, shadow: true, band_on_hover: false, radius: 12, outline: None },
    Style { name: "Sunset", body: rgb(0x22, 0x14, 0x1c), band: rgb(0x4a, 0x22, 0x2c), rule: rgb(0x70, 0x34, 0x3c), text: rgb(0xff, 0xec, 0xe2), dim: rgb(0xc8, 0x9c, 0x94), sel: rgb(0x78, 0x34, 0x38), sel_edge: rgb(0xfb, 0xb0, 0x3b), tab: rgb(0x70, 0x34, 0x3c), alpha: 232, shadow: true, band_on_hover: false, radius: 14, outline: None },
    Style { name: "Paper", body: rgb(0xfa, 0xf7, 0xf0), band: rgb(0xec, 0xe6, 0xd8), rule: rgb(0xd6, 0xcc, 0xb4), text: rgb(0x28, 0x24, 0x1e), dim: rgb(0x80, 0x76, 0x64), sel: rgb(0xe0, 0xd6, 0xbc), sel_edge: rgb(0xb4, 0x96, 0x5a), tab: rgb(0xf4, 0xee, 0xe0), alpha: 240, shadow: false, band_on_hover: false, radius: 6, outline: Some(rgb(0xd6, 0xcc, 0xb4)) },
    Style { name: "Outline", body: rgb(0x0c, 0x0e, 0x12), band: rgb(0x16, 0x19, 0x1f), rule: rgb(0x78, 0x80, 0x8c), text: rgb(0xff, 0xff, 0xff), dim: rgb(0xb0, 0xb6, 0xc0), sel: rgb(0x2a, 0x32, 0x44), sel_edge: rgb(0xcc, 0xd4, 0xe0), tab: rgb(0x24, 0x28, 0x32), alpha: 150, shadow: true, band_on_hover: true, radius: 14, outline: Some(rgb(0x78, 0x80, 0x8c)) },
    Style { name: "Mono", body: rgb(0x1c, 0x1c, 0x1c), band: rgb(0x2c, 0x2c, 0x2c), rule: rgb(0x40, 0x40, 0x40), text: rgb(0xea, 0xea, 0xea), dim: rgb(0x90, 0x90, 0x90), sel: rgb(0x44, 0x44, 0x44), sel_edge: rgb(0xcc, 0xcc, 0xcc), tab: rgb(0x3c, 0x3c, 0x3c), alpha: 238, shadow: true, band_on_hover: false, radius: 4, outline: None },
];

// ---------------------------------------------------------------- items

struct Item {
    name: String,
    parse: String,
    pidl: *mut ITEMIDLIST, // absolute
    icon: HICON,
    folder: bool,
}

impl Item {
    fn duplicate(&self) -> Item {
        unsafe {
            Item { name: self.name.clone(), parse: self.parse.clone(), pidl: ILClone(self.pidl), icon: CopyIcon(self.icon).unwrap_or_default(), folder: self.folder }
        }
    }
    fn free(self) {
        unsafe {
            let _ = DestroyIcon(self.icon);
            ILFree(Some(self.pidl));
        }
    }
}

/// Debug log, only written when a file named `debug` exists in %APPDATA%\Bounds.
fn log(msg: &str) {
    let d = data_dir();
    if d.join("debug").exists() {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(d.join("log.txt")) {
            let _ = writeln!(f, "{msg}");
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.map(PathBuf::from)
    }
}

fn desktop_dirs() -> Vec<PathBuf> {
    [&FOLDERID_Desktop, &FOLDERID_PublicDesktop].iter().filter_map(|id| known_folder(id)).collect()
}

fn hide_icon_setting(guid: &str) -> Option<bool> {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel");
    let name = wide(guid);
    let (mut data, mut size) = (0u32, 4u32);
    let r = unsafe { SHRegGetValueW(HKEY_CURRENT_USER, key, PCWSTR(name.as_ptr()), SRRF_RT_REG_DWORD as i32, None, Some(&mut data as *mut u32 as *mut c_void), Some(&mut size)) };
    (r == ERROR_SUCCESS).then_some(data != 0)
}

const G_RECYCLE: &str = "{645FF040-5081-101B-9F08-00AA002F954E}";
const G_USER_FILES: &str = "{59031A47-3F72-44A7-89C5-5595FE6B30EE}";
const HIDDEN_BY_DEFAULT: [&str; 4] = ["{20D04FE0-3AEA-1069-A2D8-08002B30309D}", G_USER_FILES, "{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", "{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}"];

fn parsing_name(pidl: *const ITEMIDLIST) -> String {
    unsafe {
        match SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING) {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                s
            }
            Err(_) => String::new(),
        }
    }
}

/// Whether the desktop's own icon view would show this namespace item.
fn shown_on_desktop(parsed: &str, dirs: &[PathBuf]) -> bool {
    if let Some(g) = parsed.strip_prefix("::") {
        let g = g.to_uppercase();
        if g == G_RECYCLE {
            return hide_icon_setting(&g) != Some(true);
        }
        return HIDDEN_BY_DEFAULT.contains(&g.as_str()) && hide_icon_setting(&g) == Some(false);
    }
    let path = PathBuf::from(parsed);
    if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        if path == profile {
            return hide_icon_setting(G_USER_FILES) == Some(false);
        }
    }
    path.parent().is_some_and(|p| dirs.iter().any(|d| d == p))
}

/// Desktop icon size in pixels (Explorer's view setting; medium = 48).
fn desktop_icon_px() -> i32 {
    let key = w!("Software\\Microsoft\\Windows\\Shell\\Bags\\1\\Desktop");
    let (mut data, mut size) = (0u32, 4u32);
    let r = unsafe { SHRegGetValueW(HKEY_CURRENT_USER, key, w!("IconSize"), SRRF_RT_REG_DWORD as i32, None, Some(&mut data as *mut u32 as *mut c_void), Some(&mut size)) };
    if r == ERROR_SUCCESS && (16..=256).contains(&data) { data as i32 } else { 48 }
}

/// The icon the shell would draw for this item, at the desktop's icon size (with shortcut overlay).
fn shell_icon(pidl: *const ITEMIDLIST, px: i32) -> HICON {
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX | SHGFI_OVERLAYINDEX,
        );
        let idx = sfi.iIcon & 0x00FF_FFFF;
        let overlay = ((sfi.iIcon >> 24) & 0xFF) as u32;
        let which = if px <= 32 { SHIL_LARGE } else if px <= 48 { SHIL_EXTRALARGE } else { SHIL_JUMBO };
        if let Ok(il) = SHGetImageList::<IImageList>(which as i32) {
            if let Ok(h) = il.GetIcon(idx, ILD_TRANSPARENT.0 | (overlay << 8)) {
                return h;
            }
        }
        let mut sfi = SHFILEINFOW::default();
        SHGetFileInfoW(PCWSTR(pidl as *const u16), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_PIDL | SHGFI_ICON | SHGFI_LARGEICON);
        sfi.hIcon
    }
}

fn make_item(abs: *mut ITEMIDLIST, px: i32) -> Item {
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        SHGetFileInfoW(
            PCWSTR(abs as *const u16),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_DISPLAYNAME | SHGFI_ATTRIBUTES,
        );
        let n = sfi.szDisplayName.iter().position(|&c| c == 0).unwrap_or(0);
        Item { name: String::from_utf16_lossy(&sfi.szDisplayName[..n]), parse: parsing_name(abs), pidl: abs, icon: shell_icon(abs, px), folder: sfi.dwAttributes & 0x2000_0000 != 0 }
    }
}

/// Children of a folder (None = the desktop). Returned pidls are absolute.
fn enum_children(folder_abs: Option<*mut ITEMIDLIST>, px: i32) -> Vec<Item> {
    let mut items = Vec::new();
    unsafe {
        let folder: IShellFolder = match folder_abs {
            None => match SHGetDesktopFolder() { Ok(f) => f, Err(_) => return items },
            Some(p) => {
                let r: windows::core::Result<IShellFolder> = SHBindToObject(None::<&IShellFolder>, p, None::<&IBindCtx>);
                match r { Ok(f) => f, Err(_) => return items }
            }
        };
        let mut en: Option<IEnumIDList> = None;
        if folder.EnumObjects(HWND::default(), (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32, &mut en).is_err() {
            return items;
        }
        let Some(en) = en else { return items };
        loop {
            let mut ids = [std::ptr::null_mut::<ITEMIDLIST>(); 1];
            if en.Next(&mut ids, None) != S_OK {
                break;
            }
            let abs = match folder_abs {
                None => ids[0],
                Some(p) => {
                    let c = ILCombine(Some(p), Some(ids[0]));
                    ILFree(Some(ids[0]));
                    c
                }
            };
            items.push(make_item(abs, px));
        }
    }
    items
}

fn parse_path(path: &str) -> Option<*mut ITEMIDLIST> {
    let w = wide(path);
    let mut pidl = std::ptr::null_mut::<ITEMIDLIST>();
    unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None).ok()?; }
    (!pidl.is_null()).then_some(pidl)
}

fn sort_items(items: &mut [Item]) {
    items.sort_by_key(|i| (!i.folder, i.name.to_lowercase()));
}

// ---------------------------------------------------------------- runtime state

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    None,
    Ham,
    Close,
    Up,
    Title,
    Tab(usize),
    Seg(usize),
    Scroll,
    Item(usize),
    Body,
}

#[derive(Clone, Copy)]
struct Drag {
    mode: u8, // 0 move, else resize edges (L=1 R=2 T=4 B=8)
    c0: POINT,
    r0: RECT,
    moved: bool,
    on_text: bool,
    tab: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum EditKind {
    Title(u32),
    Item(usize),
}

struct Win {
    hwnd: HWND,
    group: u32,
    active: u32,
    sel: Vec<usize>, // selected item indexes, ascending
    anchor: Option<usize>,
    marquee: Option<(POINT, POINT)>,
    marquee_base: Vec<usize>,
    click_collapse: Option<usize>,
    scroll: i32,
    items: Vec<Item>,
    nav: Vec<PathBuf>,
    hover_win: bool,
    hover: Hit,
    drag: Option<Drag>,
    pending_item: Option<(POINT, usize)>,
    edit: Option<(HWND, EditKind)>,
    full_h: i32,
    title_rect: Cell<RECT>,
    reveal: f32,
    reveal_to: f32,
    tick: u64,
    rest: RECT,
    no_reveal: bool,
    seg_rects: RefCell<Vec<RECT>>,
    sb_drag: Option<(i32, i32)>,
    dpi: i32,
}

struct App {
    data: Vec<FenceData>,
    wins: Vec<Win>,
    desk: Vec<Item>,
    title_font: HFONT,
    label_font: HFONT,
    fonts: Vec<(i32, HFONT, HFONT)>,
    max_dpi: i32,
    icon_px: i32,
    quick_hidden: bool,
    next_id: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static CTL: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static PARENT: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static NOTIFY: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static TASKBAR_MSG: Cell<u32> = const { Cell::new(0) };
    static CTXMENU: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
    static DRAG_NORMAL: Cell<bool> = const { Cell::new(false) };
    static DESK_DROP: Cell<bool> = const { Cell::new(false) };
    static MODAL: Cell<u32> = const { Cell::new(0) };
    static DRAW: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

const WM_TRAY: u32 = WM_APP + 1;
const WM_SHELLCHG: u32 = WM_APP + 2;
const WM_CONFIG: u32 = WM_APP + 3;
const WM_EDIT_COMMIT: u32 = WM_APP + 10;
const WM_EDIT_CANCEL: u32 = WM_APP + 11;
const T_RELOAD: usize = 1;
const T_ANIM: usize = 77;
const REVEAL_MS: f32 = 170.0;
const HK_QUICKHIDE: i32 = 1;

fn app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn win_index(a: &App, hwnd: HWND) -> Option<usize> {
    a.wins.iter().position(|w| w.hwnd == hwnd)
}

fn members(a: &App, group: u32) -> Vec<usize> {
    a.data.iter().enumerate().filter(|(_, d)| (if d.tab == 0 { d.id } else { d.tab }) == group).map(|(i, _)| i).collect()
}

/// The display scaling (96 = 100%) of the monitor a window is on.
fn dpi_of(hwnd: HWND) -> i32 {
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (mut x, mut y) = (96u32, 96u32);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() && x >= 96 {
            return x as i32;
        }
        (GetDpiForWindow(hwnd).max(96)) as i32
    }
}

fn dpi_at(screen: POINT) -> i32 {
    unsafe {
        let mon = MonitorFromPoint(screen, MONITOR_DEFAULTTONEAREST);
        let (mut x, mut y) = (96u32, 96u32);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() && x >= 96 {
            return x as i32;
        }
    }
    96
}

fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    r
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn rect_in_parent(hwnd: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        let mut p = POINT { x: r.left, y: r.top };
        let _ = ScreenToClient(PARENT.with(|c| c.get()), &mut p);
        RECT { left: p.x, top: p.y, right: p.x + (r.right - r.left), bottom: p.y + (r.bottom - r.top) }
    }
}

// ---------------------------------------------------------------- layout

struct Lay {
    s: i32,
    title_h: i32,
    pad: i32,
    ham: RECT,
    close: RECT,
    up: RECT,
    strip: RECT,
    cw: i32,
    ch: i32,
    icon: i32,
    grip: i32,
    sb: i32,
}

fn lay(hwnd: HWND, cr: &RECT, portal: bool, cell: (i32, i32), icon_px: i32) -> Lay {
    let dpi = dpi_of(hwnd);
    let s = |v: i32| v * dpi / 96;
    let title_h = s(28);
    let b = s(4);
    // The desktop's icon cell is in its own scaling; follow this monitor's.
    let nd = native::dpi().max(1);
    let cell = (cell.0 * dpi / nd, cell.1 * dpi / nd);
    let ham = RECT { left: b, top: b, right: b + s(22), bottom: title_h - b };
    let close = RECT { left: cr.right - b - s(22), top: b, right: cr.right - b, bottom: title_h - b };
    let up = if portal { RECT { left: ham.right + s(2), top: b, right: ham.right + s(2) + s(22), bottom: title_h - b } } else { RECT::default() };
    let left = if portal { up.right } else { ham.right } + s(6);
    let strip = RECT { left, top: 0, right: close.left - s(6), bottom: title_h };
    Lay { s: dpi, title_h, pad: s(6), ham, close, up, strip, cw: cell.0, ch: cell.1, icon: icon_px * dpi / 96, grip: s(6), sb: s(10) }
}

fn pt_in(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn cols_of(l: &Lay, cr: &RECT) -> i32 {
    ((cr.right - 2 * l.pad - l.sb) / l.cw).max(1)
}

fn item_rect(l: &Lay, cr: &RECT, scroll: i32, i: usize) -> RECT {
    let cols = cols_of(l, cr);
    let (col, row) = (i as i32 % cols, i as i32 / cols - scroll);
    let x = l.pad + col * l.cw;
    let y = l.title_h + l.pad + row * l.ch;
    RECT { left: x, top: y, right: x + l.cw, bottom: y + l.ch }
}

fn max_scroll(l: &Lay, cr: &RECT, n: usize) -> i32 {
    let rows = n.div_ceil(cols_of(l, cr) as usize) as i32;
    let visible = ((cr.bottom - l.title_h - l.pad) / l.ch).max(1);
    (rows - visible).max(0)
}

/// The scrollbar (track, thumb, max scroll) when the items do not all fit.
fn scrollbar(l: &Lay, cr: &RECT, scroll: i32, n: usize) -> Option<(RECT, RECT, i32)> {
    let max = max_scroll(l, cr, n);
    if max <= 0 {
        return None;
    }
    let track = RECT { left: cr.right - l.sb - l.pad / 2, top: l.title_h + l.pad, right: cr.right - l.pad / 2, bottom: cr.bottom - l.pad };
    let rows = n.div_ceil(cols_of(l, cr) as usize) as i32;
    let visible = (rows - max).max(1);
    let th = (track.bottom - track.top).max(1);
    let thumb_h = (th * visible / rows.max(1)).max(l.s * 28 / 96).min(th);
    let ty = track.top + (th - thumb_h) * scroll.clamp(0, max) / max;
    Some((track, RECT { left: track.left, top: ty, right: track.right, bottom: ty + thumb_h }, max))
}

fn text_w(dc: HDC, t: &str) -> i32 {
    let wv: Vec<u16> = t.encode_utf16().collect();
    let mut sz = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(dc, &wv, &mut sz);
    }
    sz.cx
}

fn tab_rect(l: &Lay, n: usize, i: usize) -> RECT {
    let avail = l.strip.right - l.strip.left;
    let w = (avail / n as i32).min(l.s * 150 / 96);
    RECT { left: l.strip.left + w * i as i32, top: l.s * 3 / 96, right: l.strip.left + w * (i as i32 + 1) - 2, bottom: l.title_h }
}

fn resize_zone(l: &Lay, cr: &RECT, rolled: bool, x: i32, y: i32) -> u8 {
    let mut z = 0;
    if x < l.grip { z |= 1; }
    if x >= cr.right - l.grip { z |= 2; }
    if !rolled {
        if y < l.grip { z |= 4; }
        if y >= cr.bottom - l.grip { z |= 8; }
    }
    z
}

// ---------------------------------------------------------------- app logic

fn fenced_display_names(a: &App) -> HashSet<String> {
    let mut set = HashSet::new();
    for d in a.data.iter().filter(|d| d.portal.is_empty()) {
        for p in &d.items {
            if let Some(it) = a.desk.iter().find(|i| i.parse.eq_ignore_ascii_case(p)) {
                set.insert(it.name.clone());
            }
        }
    }
    set
}

fn portal_folder(d: &FenceData, nav: &[PathBuf]) -> PathBuf {
    nav.last().cloned().unwrap_or_else(|| PathBuf::from(&d.portal))
}

fn rebuild_win_items(a: &mut App, wi: usize) {
    let (active, nav) = (a.wins[wi].active, a.wins[wi].nav.clone());
    let Some(di) = a.data.iter().position(|d| d.id == active) else { return };
    let mut items: Vec<Item> = if a.data[di].portal.is_empty() {
        let names = a.data[di].items.clone();
        names.iter().filter_map(|p| a.desk.iter().find(|i| i.parse.eq_ignore_ascii_case(p)).map(|i| i.duplicate())).collect()
    } else {
        let folder = portal_folder(&a.data[di], &nav);
        match parse_path(&folder.to_string_lossy()) {
            Some(p) => {
                let v = enum_children(Some(p), a.icon_px * a.max_dpi / 96);
                unsafe { ILFree(Some(p)) };
                v
            }
            None => vec![],
        }
    };
    if !a.data[di].portal.is_empty() {
        sort_items(&mut items);
    }
    let kept: Vec<String> = a.wins[wi].sel.iter().filter_map(|&i| a.wins[wi].items.get(i).map(|it| it.parse.to_lowercase())).collect();
    let old = std::mem::replace(&mut a.wins[wi].items, items);
    for it in old {
        it.free();
    }
    let w = &mut a.wins[wi];
    w.sel = (0..w.items.len()).filter(|&i| kept.contains(&w.items[i].parse.to_lowercase())).collect();
    w.anchor = w.anchor.filter(|&i| i < w.items.len());
}

/// Re-read the desktop and every fence, then make the native icons match.
fn reload_all() {
    let hwnds = app(|a| {
        let new_desk = {
            let mut v = enum_children(None, a.icon_px * a.max_dpi / 96);
            let dirs = desktop_dirs();
            let mut keep = vec![];
            for it in v.drain(..) {
                if shown_on_desktop(&it.parse, &dirs) { keep.push(it) } else { it.free() }
            }
            keep
        };
        let old = std::mem::replace(&mut a.desk, new_desk);
        for it in old {
            it.free();
        }
        // Forget fenced items that no longer exist on the desktop.
        if !a.desk.is_empty() {
            let desk: Vec<String> = a.desk.iter().map(|i| i.parse.to_lowercase()).collect();
            for d in a.data.iter_mut().filter(|d| d.portal.is_empty()) {
                d.items.retain(|p| desk.contains(&p.to_lowercase()));
            }
        }
        for wi in 0..a.wins.len() {
            rebuild_win_items(a, wi);
        }
        a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()
    });
    if let Some(hwnds) = hwnds {
        let names = app(|a| fenced_display_names(a)).unwrap_or_default();
        native::sync(&names);
        // Items just moved onto the desktop get placed once Explorer has shown them.
        let todo: Vec<(String, i32, i32, u8)> = PENDING_PLACE.with(|p| p.borrow_mut().drain(..).collect());
        if !todo.is_empty() {
            let here: Vec<String> = native::list().into_iter().map(|(n, _)| n).collect();
            let (ready, later): (Vec<_>, Vec<_>) = todo.into_iter().partition(|(n, ..)| here.contains(n));
            native::place_many(&ready.iter().map(|(n, x, y, _)| (n.clone(), *x, *y)).collect::<Vec<_>>());
            PENDING_PLACE.with(|p| p.borrow_mut().extend(later.into_iter().filter(|t| t.3 < 8).map(|(n, x, y, k)| (n, x, y, k + 1))));
        }
        raise_fences();
        for h in hwnds {
            invalidate(h);
        }
        register_notify();
    }
}

fn save_all() {
    app(|a| {
        for wi in 0..a.wins.len() {
            let r = rect_in_parent(a.wins[wi].hwnd);
            let rolled = a.data.iter().find(|d| d.id == a.wins[wi].group).map(|d| d.rolled).unwrap_or(false);
            let h = if rolled { a.wins[wi].full_h } else { r.bottom - r.top };
            for mi in members(a, a.wins[wi].group) {
                let d = &mut a.data[mi];
                d.x = r.left;
                d.y = r.top;
                d.w = r.right - r.left;
                d.h = h;
                d.dpi = a.wins[wi].dpi;
            }
        }
        model::save(&a.data);
        let sig = CUR_SIG.with(|c| c.borrow().clone());
        if !sig.is_empty() {
            layouts::write_config(&sig, &a.data);
        }
    });
}

fn create_window(d: &FenceData) -> HWND {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let parent = PARENT.with(|p| p.get());
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            w!("BoundsFence"),
            w!("Bounds"),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            d.x,
            d.y,
            d.w.max(200),
            if d.rolled { 40 } else { d.h.max(120) },
            Some(parent),
            None,
            Some(hinst),
            None,
        )
        .unwrap_or_default();
        if !hwnd.is_invalid() {
            let style = style_of(d.style);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), style.alpha, LWA_ALPHA);
            if d.rolled {
                let h = 28 * dpi_of(hwnd) / 96;
                let _ = SetWindowPos(hwnd, None, 0, 0, d.w.max(200), h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let target: IDropTarget = FenceDrop { hwnd }.into();
            let _ = RegisterDragDrop(hwnd, &target);
        }
        hwnd
    }
}

/// Explorer keeps its icon layer above sibling windows, so fences are brought back to the top.
fn raise_fences() {
    let hwnds = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hwnds {
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

fn style_of(i: usize) -> &'static Style {
    &STYLES[i.min(STYLES.len() - 1)]
}

/// Create the runtime window for the group led by `leader` (a fence id) if it has none.
fn ensure_window(a: &mut App, leader: u32) {
    if a.wins.iter().any(|w| w.group == leader) {
        return;
    }
    let Some(mut d) = a.data.iter().find(|d| d.id == leader).cloned() else { return };
    // A fence saved at another display scaling keeps its proportions on this one.
    let mut o = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
    }
    let cur_dpi = dpi_at(POINT { x: d.x + o.x + d.w / 2, y: d.y + o.y + 20 });
    if d.dpi > 0 && d.dpi != cur_dpi {
        d.w = d.w * cur_dpi / d.dpi;
        d.h = d.h * cur_dpi / d.dpi;
    }
    let hwnd = create_window(&d);
    if hwnd.is_invalid() {
        log(&format!("create_window FAILED for fence {leader}: {:?}", windows::core::Error::from_thread()));
        return;
    }
    {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
            log(&format!("fence window {:?} parent={:?} vis={} rect={},{} {}x{} dpi={}", hwnd.0, GetParent(hwnd).map(|p| p.0).unwrap_or(std::ptr::null_mut()), IsWindowVisible(hwnd).as_bool(), r.left, r.top, r.right - r.left, r.bottom - r.top, dpi_of(hwnd)));
        }
    }
    a.wins.push(Win { hwnd, group: leader, active: leader, sel: vec![], anchor: None, marquee: None, marquee_base: vec![], click_collapse: None, scroll: 0, items: vec![], nav: vec![], hover_win: false, hover: Hit::None, drag: None, pending_item: None, edit: None, full_h: d.h.max(120), title_rect: Cell::new(RECT::default()), reveal: 0.0, reveal_to: 0.0, tick: 0, rest: RECT::default(), no_reveal: false, seg_rects: RefCell::new(vec![]), sb_drag: None, dpi: cur_dpi });
}

fn add_fence(x: i32, y: i32, w: i32, h: i32, portal: Option<String>) {
    log(&format!("add_fence at {x},{y} size {w}x{h} portal={portal:?}"));
    let mut created = None;
    app(|a| {
        let id = a.next_id;
        a.next_id += 1;
        let mut d = FenceData::new(id, if portal.is_some() { "Folder portal" } else { "New fence" }, x, y);
        d.w = w.max(200);
        d.h = h.max(120);
        if let Some(p) = &portal {
            d.title = PathBuf::from(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Folder portal".into());
            d.portal = p.clone();
        }
        a.data.push(d);
        created = Some(id);
    });
    log(&format!("add_fence created={created:?}"));
    if let Some(id) = created {
        app(|a| ensure_window(a, id));
        let n = app(|a| a.wins.len());
        log(&format!("windows now {n:?}"));
        raise_fences();
        reload_all();
        save_all();
    }
}

/// Move items into a fence (or portal folder). Paths come from a drop.
fn add_paths(fence_id: u32, paths: Vec<String>) {
    let (portal, dest) = app(|a| {
        let d = a.data.iter().find(|d| d.id == fence_id).cloned();
        match d {
            Some(d) if !d.portal.is_empty() => {
                let wi = a.wins.iter().position(|w| w.active == fence_id);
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
                if let Some(d) = a.data.iter_mut().find(|d| d.id == fence_id) {
                    d.items.push(p.clone());
                }
            }
        });
    }
    reload_all();
    save_all();
}

/// Take items out of every fence and put their native icons at a desktop point.
fn release_items(items: &[(String, String)], screen: POINT) {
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

fn delete_fence(id: u32) {
    let hwnd_to_kill = app(|a| {
        let Some(wi) = a.wins.iter().position(|w| w.active == id || w.group == id) else { return None };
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
    reload_all();
    save_all();
}

/// A fence moved to a monitor with different scaling (or the scaling changed): keep it in proportion.
fn check_dpi(hwnd: HWND) {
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
fn refresh_display_metrics() {
    app(|a| rebuild_fonts(a));
    let hs = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        check_dpi(h);
        round_corners(h);
        invalidate(h);
    }
    reload_all();
}

fn set_alpha(hwnd: HWND, style: usize) {
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), style_of(style).alpha, LWA_ALPHA);
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t) // ease-out cubic
}

/// A rolled-up fence slides open while the pointer is on its title bar and closes when it leaves.
fn reveal_set(hwnd: HWND, target: f32) {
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
            SetTimer(Some(CTL.with(|c| c.get())), T_ANIM, 15, None);
        }
    }
}

/// One animation frame for every fence that is still opening or closing.
fn anim_tick() {
    let hs = app(|a| a.wins.iter().filter(|w| w.reveal != w.reveal_to).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    if hs.is_empty() {
        unsafe {
            let _ = KillTimer(Some(CTL.with(|c| c.get())), T_ANIM);
        }
        return;
    }
    for h in hs {
        reveal_step(h);
    }
}

fn reveal_step(hwnd: HWND) {
    let cell = native::spacing();
    let now = now_ms();
    let step = app(|a| {
        let wi = win_index(a, hwnd)?;
        let dpi = dpi_of(hwnd);
        let title_h = lay(hwnd, &client(hwnd), false, cell, a.icon_px).title_h;
        let w = &mut a.wins[wi];
        let dt = now.saturating_sub(w.tick) as f32 / REVEAL_MS;
        w.tick = now;
        w.reveal = if w.reveal_to > w.reveal { (w.reveal + dt).min(w.reveal_to) } else { (w.reveal - dt).max(w.reveal_to) };
        let full = w.full_h.max(title_h + 10);
        let h = title_h + ((full - title_h) as f32 * smooth(w.reveal)) as i32;
        // Open downwards; if that would run off the screen, open upwards instead.
        let mut top = w.rest.top;
        let mut o = POINT { x: 0, y: 0 };
        unsafe {
            let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
            let mut sr = RECT { left: w.rest.left + o.x, top: w.rest.top + o.y, right: w.rest.right + o.x, bottom: w.rest.top + o.y + full };
            let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() && sr.bottom > mi.rcWork.bottom {
                top = w.rest.top + title_h - h;
            }
            sr.top = 0;
        }
        let done = w.reveal == w.reveal_to;
        let _ = dpi;
        Some((w.rest.left, top, w.rest.right - w.rest.left, h, done))
    })
    .flatten();
    let Some((x, y, w_, h, _done)) = step else { return };
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w_, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    invalidate(hwnd);
}

fn cursor_in_window(hwnd: HWND) -> bool {
    let c = cursor_pos();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom
}

/// After a menu or drag ends, close any revealed fence the pointer is no longer over.
fn settle_reveals() {
    let hs = app(|a| a.wins.iter().filter(|w| w.reveal_to > 0.0).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        if !cursor_in_window(h) {
            reveal_set(h, 0.0);
        }
    }
}

fn toggle_rollup(hwnd: HWND) {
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
        a.wins[wi].reveal = 0.0;
        a.wins[wi].reveal_to = 0.0;
        for m in &mem {
            a.data[*m].rolled = !rolled;
        }
        Some(if rolled { a.wins[wi].full_h } else { l.title_h })
    })
    .flatten();
    if let Some(h) = target {
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, cr.right, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        invalidate(hwnd);
        save_all();
    }
}

// ---------------------------------------------------------------- painting

fn fill(dc: HDC, r: &RECT, c: COLORREF) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        let _ = DeleteObject(b.into());
    }
}

fn round_fill(dc: HDC, r: &RECT, fillc: COLORREF, edge: Option<COLORREF>, radius: i32) {
    unsafe {
        let b = CreateSolidBrush(fillc);
        let pen = match edge {
            Some(e) => CreatePen(PS_SOLID, 1, e),
            None => HPEN(GetStockObject(NULL_PEN).0),
        };
        let (ob, op) = (SelectObject(dc, b.into()), SelectObject(dc, pen.into()));
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        let _ = DeleteObject(b.into());
        if edge.is_some() {
            let _ = DeleteObject(pen.into());
        }
    }
}

fn text_at(dc: HDC, s: &str, r: &mut RECT, fmt: DRAW_TEXT_FORMAT, color: COLORREF, shadow: bool) {
    let mut wv: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        if shadow {
            SetTextColor(dc, rgb(0, 0, 0));
            let mut sr = RECT { left: r.left + 1, top: r.top + 1, right: r.right + 1, bottom: r.bottom + 1 };
            DrawTextW(dc, &mut wv, &mut sr, fmt);
        }
        SetTextColor(dc, color);
        DrawTextW(dc, &mut wv, r, fmt);
    }
}

fn glyph_ham(dc: HDC, r: &RECT, c: COLORREF, _s: i32) {
    icons::draw(dc, icons::MENU, r, c, 82);
}

fn glyph_x(dc: HDC, r: &RECT, c: COLORREF, _s: i32) {
    icons::draw(dc, icons::CLOSE, r, c, 78);
}

fn glyph_up(dc: HDC, r: &RECT, c: COLORREF, _s: i32) {
    icons::draw(dc, icons::UP, r, c, 82);
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let cr = client(hwnd);
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, cr.right.max(1), cr.bottom.max(1));
        let old = SelectObject(mem, bmp.into());
        SetBkMode(mem, TRANSPARENT);
        render(hwnd, mem, &cr);
        let _ = BitBlt(hdc, 0, 0, cr.right, cr.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// Draw one fence into any device context (used for painting and for layout previews).
unsafe fn render(hwnd: HWND, mem: HDC, cr_in: &RECT) {
    unsafe {
        SetBkMode(mem, TRANSPARENT);
    }
    let cell = native::spacing();
    let cr = *cr_in;
    let _ = APP.with(|a| {
        let a = a.try_borrow().ok()?;
        let a = a.as_ref()?;
        let wi = win_index_ro(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        let st = style_of(leader.style);
        let portal = !d.portal.is_empty();
        let explore = portal && d.explore;
        let l = lay(hwnd, &cr, explore, cell, a.icon_px);
        let rolled = cr.bottom <= l.title_h + 2;
        let (title_font, label_font) = fonts_for(a, l.s);
        let mem_ids = members_ro(a, w.group);

        fill(mem, &cr, st.body);
        // Title band, visually separate from the body.
        let show_band = !st.band_on_hover || w.hover_win;
        if show_band {
            fill(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: l.title_h }, st.band);
            if !rolled {
                fill(mem, &RECT { left: 0, top: l.title_h - 1, right: cr.right, bottom: l.title_h }, st.rule);
            }
        }
        SelectObject(mem, title_font.into());
        let ctl_c = if w.hover_win { st.text } else { st.dim };
        if w.hover_win {
            if w.hover == Hit::Ham {
                round_fill(mem, &l.ham, st.tab, None, 6);
            }
            glyph_ham(mem, &l.ham, ctl_c, l.s);
            if explore {
                if w.hover == Hit::Up {
                    round_fill(mem, &l.up, st.tab, None, 6);
                }
                glyph_up(mem, &l.up, if w.nav.is_empty() { st.dim } else { st.text }, l.s);
            }
            if leader.locked {
                let lr = RECT { left: l.close.left - (l.close.right - l.close.left), right: l.close.left, ..l.close };
                icons::draw(mem, icons::LOCK, &lr, st.dim, 70);
            }
            if w.hover == Hit::Close {
                round_fill(mem, &l.close, rgb(0xc0, 0x3a, 0x34), None, 6);
                glyph_x(mem, &l.close, rgb(255, 255, 255), l.s);
            } else {
                glyph_x(mem, &l.close, ctl_c, l.s);
            }
        }
        if mem_ids.len() > 1 {
            for (i, mi) in mem_ids.iter().enumerate() {
                let td = &a.data[*mi];
                let tr = tab_rect(&l, mem_ids.len(), i);
                let active = td.id == w.active;
                if active {
                    round_fill(mem, &tr, st.tab, None, 8);
                } else if w.hover == Hit::Tab(i) {
                    round_fill(mem, &tr, st.rule, None, 8);
                }
                let mut t = RECT { left: tr.left + 8, right: tr.right - 8, ..tr };
                text_at(mem, &td.title, &mut t, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX, if active { st.text } else { st.dim }, false);
            }
        } else {
            // Title: [folder icon for portals] name [> subfolder > subfolder]. It uses all the room
            // it has, centred, so a name is only shortened when it truly cannot fit.
            let mut segs: Vec<String> = vec![d.title.clone()];
            if explore {
                for p in &w.nav {
                    segs.push(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                }
            }
            let ico = l.s * 18 / 96;
            let gap = l.s * 6 / 96;
            let chev = l.s * 16 / 96;
            let seg_pad = l.s * 8 / 96;
            let icon_part = if portal { ico + gap } else { 0 };
            let mut widths: Vec<i32> = segs.iter().map(|t| text_w(mem, t) + 2 * seg_pad).collect();
            let chev_total = chev * (segs.len() as i32 - 1);
            let avail = (l.strip.right - l.strip.left - 8).max(20);
            let natural = icon_part + widths.iter().sum::<i32>() + chev_total;
            if natural > avail {
                let room = (avail - icon_part - chev_total).max(20) as f32;
                let f = room / widths.iter().sum::<i32>().max(1) as f32;
                for x in widths.iter_mut() {
                    *x = ((*x as f32) * f) as i32;
                }
            }
            let total = icon_part + widths.iter().sum::<i32>() + chev_total;
            let mid = (l.strip.left + l.strip.right) / 2;
            let mut x = (mid - total / 2).max(l.strip.left + 4);
            let (ty0, ty1) = (l.title_h / 2 - l.s * 11 / 96, l.title_h / 2 + l.s * 11 / 96);
            if portal {
                let ir = RECT { left: x, top: l.title_h / 2 - ico / 2, right: x + ico, bottom: l.title_h / 2 + ico / 2 };
                icons::draw(mem, icons::FOLDER, &ir, st.dim, 100);
                x += ico + gap;
            }
            let mut rects: Vec<RECT> = vec![];
            for (i, t) in segs.iter().enumerate() {
                let sr = RECT { left: x, top: ty0, right: x + widths[i], bottom: ty1 };
                let hovered = (w.hover == Hit::Title && i == 0) || w.hover == Hit::Seg(i);
                if hovered && w.edit.is_none() {
                    round_fill(mem, &sr, st.tab, None, 8);
                }
                let editing = i == 0 && w.edit.is_some();
                if !editing {
                    let mut tr = RECT { left: sr.left + seg_pad, right: sr.right - seg_pad, ..sr };
                    let last = i + 1 == segs.len();
                    text_at(mem, t, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX, if last { st.text } else { st.dim }, false);
                }
                rects.push(sr);
                x += widths[i];
                if i + 1 < segs.len() {
                    let cr_ = RECT { left: x, top: l.title_h / 2 - chev / 2, right: x + chev, bottom: l.title_h / 2 + chev / 2 };
                    icons::draw(mem, icons::CHEVRON, &cr_, st.dim, 100);
                    x += chev;
                }
            }
            w.title_rect.set(rects[0]);
            *w.seg_rects.borrow_mut() = rects;
        }

        if !rolled {
            let clip = CreateRectRgn(0, l.title_h, cr.right, cr.bottom);
            SelectClipRgn(mem, Some(clip));
            SelectObject(mem, label_font.into());
            let line_h = {
                let mut tm = TEXTMETRICW::default();
                let _ = GetTextMetricsW(mem, &mut tm);
                tm.tmHeight
            };
            for (i, it) in w.items.iter().enumerate() {
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                if w.sel.contains(&i) {
                    round_fill(mem, &RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 }, st.sel, Some(st.sel_edge), 8);
                }
                let ix = r.left + (l.cw - l.icon) / 2;
                let iy = r.top + (l.s * 4 / 96);
                let _ = DrawIconEx(mem, ix, iy, it.icon, l.icon, l.icon, 0, None, DI_NORMAL);
                let editing = matches!(w.edit, Some((_, EditKind::Item(k))) if k == i);
                if !editing {
                    let mut lr = RECT { left: r.left + 2, top: iy + l.icon + 2, right: r.right - 2, bottom: (iy + l.icon + 2 + line_h * 2 + 2).min(r.bottom - 1) };
                    text_at(mem, &it.name, &mut lr, DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX, st.text, st.shadow);
                }
            }
            if let Some((a0, b0)) = w.marquee {
                let mr = RECT { left: a0.x.min(b0.x), top: a0.y.min(b0.y), right: a0.x.max(b0.x), bottom: a0.y.max(b0.y) };
                icons::fill_alpha(mem, &mr, st.sel_edge, 50);
                let edge = CreateSolidBrush(st.sel_edge);
                FrameRect(mem, &mr, edge);
                let _ = DeleteObject(edge.into());
            }
            SelectClipRgn(mem, None);
            let _ = DeleteObject(clip.into());
            // The scrollbar appears while the pointer is over the fence (or being dragged).
            if w.hover_win || w.sb_drag.is_some() {
                if let Some((_, thumb, _)) = scrollbar(&l, &cr, w.scroll, w.items.len()) {
                    let grip = l.s * 6 / 96;
                    let left = thumb.left + (thumb.right - thumb.left - grip) / 2;
                    let pr = RECT { left, top: thumb.top, right: left + grip, bottom: thumb.bottom };
                    let hot = w.hover == Hit::Scroll || w.sb_drag.is_some();
                    icons::pill(mem, &pr, if hot { st.text } else { st.dim }, if hot { 230 } else { 150 });
                }
            }
            if w.items.is_empty() {
                let mut r = RECT { top: l.title_h, ..cr };
                let msg = if portal { "This folder is empty" } else { "Drag icons here" };
                text_at(mem, msg, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE, st.dim, false);
            }
        }
        if let Some(c) = st.outline {
            let pen = CreatePen(PS_SOLID, 1, c);
            let (op, ob) = (SelectObject(mem, pen.into()), SelectObject(mem, GetStockObject(NULL_BRUSH)));
            let rr = st.radius * l.s / 96;
            let _ = RoundRect(mem, 0, 0, cr.right, cr.bottom, rr, rr);
            SelectObject(mem, op);
            SelectObject(mem, ob);
            let _ = DeleteObject(pen.into());
        }
        Some(())
    });
}

fn win_index_ro(a: &App, hwnd: HWND) -> Option<usize> {
    a.wins.iter().position(|w| w.hwnd == hwnd)
}
fn members_ro(a: &App, group: u32) -> Vec<usize> {
    members(a, group)
}

fn round_corners(hwnd: HWND) {
    let radius = app(|a| {
        let wi = win_index(a, hwnd)?;
        let g = a.wins[wi].group;
        a.data.iter().find(|d| d.id == g).map(|d| style_of(d.style).radius)
    })
    .flatten()
    .unwrap_or(12);
    unsafe {
        let cr = client(hwnd);
        let r = radius * dpi_of(hwnd) / 96;
        let rgn = CreateRoundRectRgn(0, 0, cr.right + 1, cr.bottom + 1, r, r);
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

// ---------------------------------------------------------------- hit testing and input

fn lo(l: LPARAM) -> i32 {
    (l.0 & 0xFFFF) as i16 as i32
}
fn hi(l: LPARAM) -> i32 {
    ((l.0 >> 16) & 0xFFFF) as i16 as i32
}

struct Snap {
    cr: RECT,
    l: Lay,
    hit: Hit,
    portal: bool,
    rolled: bool,
    locked: bool,
    ntabs: usize,
    zone: u8,
    sb: Option<(RECT, RECT, i32)>,
}

fn snapshot(hwnd: HWND, x: i32, y: i32) -> Option<Snap> {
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
        let zone = if leader.locked { 0 } else { resize_zone(&l, &cr, leader.rolled, x, y) };
        let hit = if zone != 0 {
            Hit::None
        } else if pt_in(&l.ham, x, y) {
            Hit::Ham
        } else if pt_in(&l.close, x, y) {
            Hit::Close
        } else if explore && pt_in(&l.up, x, y) {
            Hit::Up
        } else if y < l.title_h {
            if ntabs > 1 {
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
            (0..w.items.len()).find(|&i| pt_in(&item_rect(&l, &cr, w.scroll, i), x, y)).map(Hit::Item).unwrap_or(Hit::Body)
        };
        Some(Snap { cr, l, hit, portal, rolled: leader.rolled, locked: leader.locked, ntabs, zone, sb: sbar })
    })
    .flatten()
}

fn cursor_pos() -> POINT {
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
    }
    c
}

/// The gap to leave between neighbouring fences: the most common gap already between your fences
/// (so new layouts match the spacing you use), else a default.
fn detect_gap(others: &[RECT], default: i32) -> i32 {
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
fn nearest(value: i32, targets: &[i32], thr: i32) -> Option<i32> {
    targets.iter().map(|t| t - value).filter(|d| d.abs() <= thr).min_by_key(|d| d.abs())
}

/// Snap a fence rectangle (screen coordinates) to the screen edges and to other fences.
/// `mode` 0 = moving the whole fence, otherwise the resize edges being dragged (L=1 R=2 T=4 B=8).
/// Holding Alt turns snapping off.
fn snap_rect(hwnd: HWND, mut r: RECT, mode: u8) -> RECT {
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
        a.wins.iter().filter(|w| w.hwnd != hwnd).map(|w| unsafe {
            let mut o = RECT::default();
            let _ = GetWindowRect(w.hwnd, &mut o);
            o
        }).collect()
    })
    .unwrap_or_default();
    let gap = detect_gap(&others, 10 * dpi / 96);

    // Candidate x positions for the fence's left edge and right edge (and y for top/bottom).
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
        let dx = [nearest(r.left, &lefts, thr), nearest(r.right, &rights, thr)].into_iter().flatten().min_by_key(|d| d.abs());
        let dy = [nearest(r.top, &tops, thr), nearest(r.bottom, &bottoms, thr)].into_iter().flatten().min_by_key(|d| d.abs());
        if let Some(d) = dx { r.left += d; r.right += d; }
        if let Some(d) = dy { r.top += d; r.bottom += d; }
    } else {
        if mode & 1 != 0 { if let Some(d) = nearest(r.left, &lefts, thr) { r.left += d; } }
        if mode & 2 != 0 { if let Some(d) = nearest(r.right, &rights, thr) { r.right += d; } }
        if mode & 4 != 0 { if let Some(d) = nearest(r.top, &tops, thr) { r.top += d; } }
        if mode & 8 != 0 { if let Some(d) = nearest(r.bottom, &bottoms, thr) { r.bottom += d; } }
    }
    r
}

fn apply_drag(hwnd: HWND, d: Drag) {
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
        let (min_w, min_h) = (l.cw * 2 + l.pad * 2, l.title_h + l.ch);
        if d.mode & 1 != 0 { r.left = (r.left + dx).min(r.right - min_w); }
        if d.mode & 2 != 0 { r.right = (r.right + dx).max(r.left + min_w); }
        if d.mode & 4 != 0 { r.top = (r.top + dy).min(r.bottom - min_h); }
        if d.mode & 8 != 0 { r.bottom = (r.bottom + dy).max(r.top + min_h); }
    }
    // Snap in screen coordinates, then convert back to the desktop's own.
    let mut o = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
    }
    let sr = snap_rect(hwnd, RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y }, d.mode);
    let r = RECT { left: sr.left - o.x, top: sr.top - o.y, right: sr.right - o.x, bottom: sr.bottom - o.y };
    unsafe {
        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn set_hover(hwnd: HWND, in_win: bool, hit: Hit) {
    let changed = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &mut a.wins[wi];
        let hv = if matches!(hit, Hit::Item(_) | Hit::Body | Hit::None) { Hit::None } else { hit };
        let ch = w.hover_win != in_win || w.hover != hv;
        w.hover_win = in_win;
        w.hover = hv;
        Some(ch)
    })
    .flatten()
    .unwrap_or(false);
    if changed {
        invalidate(hwnd);
    }
}

/// Is `p` (screen) over another fence window? Returns that window.
fn fence_under(p: POINT, except: HWND) -> Option<HWND> {
    app(|a| a.wins.iter().map(|w| w.hwnd).filter(|h| *h != except).find(|h| unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(*h, &mut r);
        p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
    }))
    .flatten()
}

/// After dragging a fence by its title, drop onto another fence to make a tab group.
fn try_merge_tabs(hwnd: HWND) {
    let c = cursor_pos();
    let Some(target) = fence_under(c, hwnd) else { return };
    let mut gone = None;
    app(|a| {
        let (Some(si), Some(ti)) = (win_index(a, hwnd), win_index(a, target)) else { return };
        let (sg, tg) = (a.wins[si].group, a.wins[ti].group);
        let src_members = members(a, sg);
        for m in src_members {
            a.data[m].tab = tg;
        }
        a.wins[ti].active = a.wins[si].active;
        let w = a.wins.remove(si);
        for it in w.items {
            it.free();
        }
        gone = Some(w.hwnd);
    });
    if let Some(h) = gone {
        unsafe {
            let _ = RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
        reload_all();
        save_all();
        invalidate(target);
    }
}

/// Shift-drag a tab out of its group into its own fence.
fn tear_off(hwnd: HWND, tab: usize) {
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
            a.data[*m].tab = if rest.len() == 1 { 0 } else { new_leader };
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
        app(|a| ensure_window(a, id));
        reload_all();
        save_all();
        invalidate(hwnd);
    }
}

// ---------------------------------------------------------------- rename editor

unsafe extern "system" fn edit_sub(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, parent: usize) -> LRESULT {
    let parent = HWND(parent as *mut c_void);
    match msg {
        WM_KEYDOWN if wp.0 as u16 == VK_RETURN.0 => {
            unsafe { let _ = PostMessageW(Some(parent), WM_EDIT_COMMIT, WPARAM(0), LPARAM(0)); }
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            unsafe { let _ = PostMessageW(Some(parent), WM_EDIT_CANCEL, WPARAM(0), LPARAM(0)); }
            return LRESULT(0);
        }
        WM_CHAR if wp.0 as u16 == VK_RETURN.0 || wp.0 as u16 == VK_ESCAPE.0 => return LRESULT(0),
        WM_KILLFOCUS => unsafe {
            let _ = PostMessageW(Some(parent), WM_EDIT_COMMIT, WPARAM(0), LPARAM(0));
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

fn begin_edit(hwnd: HWND, kind: EditKind) {
    finish_edit(hwnd, true);
    let info = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let cr = client(hwnd);
        let portal = !d.portal.is_empty();
        let l = lay(hwnd, &cr, portal, native::spacing(), a.icon_px);
        match kind {
            EditKind::Title(_) => {
                let mut r = w.title_rect.get();
                let min_w = l.s * 140 / 96;
                if r.right - r.left < min_w {
                    let mid = (r.left + r.right) / 2;
                    r.left = mid - min_w / 2;
                    r.right = mid + min_w / 2;
                }
                Some((r, d.title.clone(), fonts_for(a, l.s).0, false))
            }
            EditKind::Item(i) => {
                let ir = item_rect(&l, &cr, w.scroll, i);
                let top = ir.top + l.s * 4 / 96 + l.icon;
                let r = RECT { left: ir.left, top, right: ir.right, bottom: (top + l.s * 40 / 96).min(cr.bottom) };
                Some((r, w.items.get(i)?.name.clone(), fonts_for(a, l.s).1, true))
            }
        }
    })
    .flatten();
    let Some((r, text, font, multi)) = info else { return };
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let mut style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_CENTER as u32) | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        if multi {
            style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_CENTER as u32) | WINDOW_STYLE(ES_MULTILINE as u32) | WINDOW_STYLE(ES_AUTOVSCROLL as u32);
        }
        let tw = wide(&text);
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR(tw.as_ptr()), style, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(hwnd), None, Some(hinst), None).unwrap_or_default();
        if edit.is_invalid() {
            return;
        }
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        let _ = SetWindowSubclass(edit, Some(edit_sub), 1, hwnd.0 as usize);
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                a.wins[wi].edit = Some((edit, kind));
            }
        });
        let _ = SetFocus(Some(edit));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

fn finish_edit(hwnd: HWND, commit: bool) {
    let taken = app(|a| {
        let wi = win_index(a, hwnd)?;
        a.wins[wi].edit.take()
    })
    .flatten();
    let Some((edit, kind)) = taken else { return };
    let mut text = String::new();
    unsafe {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(edit, &mut buf);
        text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let _ = RemoveWindowSubclass(edit, Some(edit_sub), 1);
        let _ = DestroyWindow(edit);
    }
    invalidate(hwnd);
    let text = text.trim().to_string();
    if !commit || text.is_empty() {
        return;
    }
    match kind {
        EditKind::Title(id) => {
            app(|a| {
                if let Some(d) = a.data.iter_mut().find(|d| d.id == id) {
                    d.title = text;
                }
            });
            save_all();
        }
        EditKind::Item(i) => rename_item(hwnd, i, &text),
    }
}

fn rename_item(hwnd: HWND, index: usize, new_name: &str) {
    let pidl = app(|a| {
        let wi = win_index(a, hwnd)?;
        a.wins[wi].items.get(index).map(|it| unsafe { ILClone(it.pidl) })
    })
    .flatten();
    let Some(abs) = pidl else { return };
    unsafe {
        let mut child = std::ptr::null_mut::<ITEMIDLIST>();
        let parent: windows::core::Result<IShellFolder> = SHBindToParent(abs, Some(&mut child));
        if let Ok(parent) = parent {
            let old_parse = parsing_name(abs);
            let nw = wide(new_name);
            let mut out = std::ptr::null_mut::<ITEMIDLIST>();
            let ctl = CTL.with(|c| c.get());
            if parent.SetNameOf(Some(ctl), child, PCWSTR(nw.as_ptr()), SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FOREDITING.0), Some(&mut out)).is_ok() && !out.is_null() {
                let parent_abs = ILClone(abs);
                ILRemoveLastID(Some(parent_abs));
                let new_abs = ILCombine(Some(parent_abs), Some(out));
                let new_parse = parsing_name(new_abs);
                ILFree(Some(new_abs));
                ILFree(Some(parent_abs));
                ILFree(Some(out));
                app(|a| {
                    for d in a.data.iter_mut() {
                        for p in d.items.iter_mut() {
                            if p.eq_ignore_ascii_case(&old_parse) {
                                *p = new_parse.clone();
                            }
                        }
                    }
                });
                save_all();
            }
        }
        ILFree(Some(abs));
    }
    reload_all();
}

// ---------------------------------------------------------------- layouts

static MAX_AUTOSAVES: AtomicU32 = AtomicU32::new(14);
const WM_LAYOUT_SAVE: u32 = WM_APP + 20;
const WM_LAYOUT_RESTORE: u32 = WM_APP + 21;
const T_AUTOSAVE: usize = 6;
const T_AUTOSAVE_FIRST: usize = 7;
const T_DISPLAY: usize = 8;
const DAY_SECS: u64 = 86_400;

thread_local! { static CUR_SIG: RefCell<String> = const { RefCell::new(String::new()) }; }

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn local_stamp(with_time: bool) -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    if with_time {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
    } else {
        format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
    }
}

/// A small picture of the desktop: wallpaper, loose icons and every fence, over all monitors.
fn render_preview(mons: &[layouts::Mon]) -> Option<HBITMAP> {
    if mons.is_empty() {
        return None;
    }
    let (ox, oy) = layouts::virtual_origin(mons);
    let vw = mons.iter().map(|m| m.rect.right).max()? - ox;
    let vh = mons.iter().map(|m| m.rect.bottom).max()? - oy;
    let scale = (960.0 / vw.max(1) as f32).min(1.0);
    let (pw, ph) = (((vw as f32) * scale) as i32, ((vh as f32) * scale) as i32);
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
        // The fences, drawn exactly as on the desktop.
        let mut o = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
        SetStretchBltMode(dc, HALFTONE);
        for h in hwnds {
            let r = rect_in_parent(h);
            let (w_, h_) = (r.right - r.left, r.bottom - r.top);
            if w_ < 4 || h_ < 4 {
                continue;
            }
            let tmp = CreateCompatibleDC(Some(screen));
            let tb = CreateCompatibleBitmap(screen, w_, h_);
            let to = SelectObject(tmp, tb.into());
            render(h, tmp, &RECT { left: 0, top: 0, right: w_, bottom: h_ });
            let (dx, dy) = (((r.left + o.x - ox) as f32 * scale) as i32, ((r.top + o.y - oy) as f32 * scale) as i32);
            let _ = StretchBlt(dc, dx, dy, ((w_ as f32) * scale) as i32, ((h_ as f32) * scale) as i32, Some(tmp), 0, 0, w_, h_, SRCCOPY);
            SelectObject(tmp, to);
            let _ = DeleteObject(tb.into());
            let _ = DeleteDC(tmp);
        }
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        Some(bmp)
    }
}

/// Save the current arrangement as a layout. Returns its id.
fn save_layout(kind: layouts::Kind, name: Option<String>) -> Option<String> {
    save_all();
    let data = app(|a| a.data.clone())?;
    let fenced = app(|a| fenced_display_names(a)).unwrap_or_default();
    let icons: Vec<(String, i32, i32)> = native::visible_positions().into_iter().filter(|(n, _, _)| !fenced.contains(n)).collect();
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
        fences: data.iter().filter(|d| d.tab == 0).count(),
        mons: mons.clone(),
    };
    let preview = render_preview(&mons);
    let ok = layouts::write(&meta, &data, &icons, preview);
    if let Some(b) = preview {
        unsafe {
            let _ = DeleteObject(b.into());
        }
    }
    log(&format!("layout saved {} ok={ok} fences={}", meta.id, meta.fences));
    ok.then_some(meta.id)
}

/// Swap the whole fence set for another (layout restore, monitor change).
fn replace_fences(new: Vec<FenceData>) {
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

fn restore_layout(id: &str) -> bool {
    let Some(mut l) = layouts::read(id) else { return false };
    let mons = layouts::monitors();
    let same = l.meta.signature == layouts::signature(&mons);
    layouts::remap(&mut l.fences, &l.meta, &mons);
    replace_fences(l.fences);
    if same {
        native::place_many(&l.icons); // loose icons only line up when the monitors are the same
    }
    log(&format!("layout restored {id} same_monitors={same}"));
    true
}

/// Once a day: save an automatic layout, then keep only the newest few.
fn autosave_if_due() {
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
fn on_display_change() {
    refresh_display_metrics();
    let mons = layouts::monitors();
    let sig = layouts::signature(&mons);
    let changed = CUR_SIG.with(|c| {
        let mut c = c.borrow_mut();
        if *c == sig {
            false
        } else {
            *c = sig.clone();
            true
        }
    });
    if !changed {
        return;
    }
    log(&format!("display change -> {sig}"));
    if let Some(fences) = layouts::read_config(&sig) {
        replace_fences(fences);
    } else {
        // Never seen this set-up: keep the fences but make sure they are on a monitor.
        let (ox, oy) = layouts::virtual_origin(&mons);
        let primary = mons.iter().find(|m| m.primary).cloned();
        app(|a| {
            for d in a.data.iter_mut() {
                let (cx, cy) = (d.x + ox + d.w / 2, d.y + oy + 20);
                let on = mons.iter().any(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom);
                if !on {
                    if let Some(p) = &primary {
                        d.x = p.rect.left + 60 - ox;
                        d.y = p.rect.top + 60 - oy;
                    }
                }
            }
        });
        replace_fences(app(|a| a.data.clone()).unwrap_or_default());
    }
}

fn open_path(p: &std::path::Path) {
    let wp = wide(&p.to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wp.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}


// ---------------------------------------------------------------- updates

const WM_UPDATE_RESULT: u32 = WM_APP + 30;
const WM_UPDATE_READY: u32 = WM_APP + 31;
const WM_UPDATE_STAGED: u32 = WM_APP + 32;
const T_UPDATE_FIRST: usize = 9;
const T_UPDATE: usize = 10;

static AUTO_UPDATE: AtomicBool = AtomicBool::new(true);
static UPDATE_REPO: Mutex<String> = Mutex::new(String::new());
static UPDATE_RESULT: Mutex<Option<(bool, Result<Option<update::Release>, String>)>> = Mutex::new(None);
static PENDING_UPDATE: Mutex<Option<update::Release>> = Mutex::new(None);
static STAGED: Mutex<Option<Result<PathBuf, String>>> = Mutex::new(None);

fn update_repo() -> String {
    let r = UPDATE_REPO.lock().map(|r| r.clone()).unwrap_or_default();
    if r.is_empty() { update::DEFAULT_REPO.to_string() } else { r }
}

fn message_box(text: &str, title: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let (t, c) = (wide(text), wide(title));
    unsafe { MessageBoxW(Some(CTL.with(|c| c.get())), PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), flags | MB_SETFOREGROUND | MB_TOPMOST) }
}

/// Look for a newer release in the background. `manual` = the user asked, so always report back.
fn check_updates(manual: bool) {
    let repo = update_repo();
    std::thread::spawn(move || {
        let r = update::check(&repo);
        if let Ok(mut slot) = UPDATE_RESULT.lock() {
            *slot = Some((manual, r));
        }
        post_ctl(WM_UPDATE_RESULT, 0, LPARAM(0));
    });
}

fn start_install(rel: update::Release) {
    std::thread::spawn(move || {
        let r = update::download(&rel);
        if let Ok(mut slot) = STAGED.lock() {
            *slot = Some(r);
        }
        post_ctl(WM_UPDATE_READY, 0, LPARAM(0));
    });
}

/// Download a newer release in the background and keep it for the next start.
fn auto_stage(rel: update::Release) {
    std::thread::spawn(move || {
        let have = update::staged_tag().as_deref() == Some(rel.tag.as_str()) && update::staged_path().exists();
        if have || update::download(&rel).is_ok() {
            update::write_staged_tag(&rel.tag);
            post_ctl(WM_UPDATE_STAGED, 0, LPARAM(0));
        }
    });
}

fn balloon(title: &str, text: &str) {
    let ctl = CTL.with(|c| c.get());
    let mut nid = tray_data(ctl);
    nid.uFlags = NIF_INFO;
    for (i, c) in title.encode_utf16().take(63).enumerate() {
        nid.szInfoTitle[i] = c;
    }
    for (i, c) in text.encode_utf16().take(255).enumerate() {
        nid.szInfo[i] = c;
    }
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn on_update_result() {
    let Some((manual, r)) = UPDATE_RESULT.lock().ok().and_then(|mut s| s.take()) else { return };
    match r {
        Err(e) => {
            if manual {
                message_box(&format!("Could not check for updates.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
            }
        }
        Ok(None) => {
            if manual {
                message_box(&format!("You are up to date (version {}).", update::current_version()), "Bounds", MB_OK | MB_ICONINFORMATION);
            }
        }
        Ok(Some(rel)) => {
            if let Ok(mut p) = PENDING_UPDATE.lock() {
                *p = Some(rel.clone());
            }
            if manual {
                let notes: String = rel.notes.chars().take(400).collect();
                let ans = message_box(&format!("Bounds {} is available (you have {}).\n\n{}\n\nInstall it now? Bounds will restart.", rel.tag, update::current_version(), notes), "Bounds update", MB_YESNO | MB_ICONQUESTION);
                if ans == IDYES {
                    start_install(rel);
                }
            } else if AUTO_UPDATE.load(Ordering::Relaxed) {
                auto_stage(rel);
            }
        }
    }
}

fn on_update_ready() {
    let Some(r) = STAGED.lock().ok().and_then(|mut s| s.take()) else { return };
    match r {
        Err(e) => {
            message_box(&format!("The update could not be downloaded.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
        }
        Ok(path) => match update::install_and_restart(&path) {
            Ok(()) => unsafe {
                // Quit cleanly (icons go back); the new copy waits for us to release the instance lock.
                let _ = PostMessageW(Some(CTL.with(|c| c.get())), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Err(e) => {
                message_box(&format!("The update could not be installed.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
            }
        },
    }
}


// ---------------------------------------------------------------- settings window and commands

fn open_settings() {
    if let Ok(exe) = std::env::current_exe() {
        let sp = exe.with_file_name("bounds-settings.exe");
        if sp.exists() {
            let _ = std::process::Command::new(sp).spawn();
            return;
        }
    }
    message_box("The settings program (bounds-settings.exe) was not found next to Bounds.", "Bounds", MB_OK | MB_ICONWARNING);
}

/// Check, download and install in one go (the settings window's "Install update").
fn check_and_install() {
    let repo = update_repo();
    std::thread::spawn(move || {
        match update::check(&repo) {
            Ok(Some(rel)) => {
                let r = update::download(&rel);
                if let Ok(mut slot) = STAGED.lock() {
                    *slot = Some(r);
                }
                post_ctl(WM_UPDATE_READY, 0, LPARAM(0));
            }
            Ok(None) => {}
            Err(e) => {
                if let Ok(mut slot) = STAGED.lock() {
                    *slot = Some(Err(e));
                }
                post_ctl(WM_UPDATE_READY, 0, LPARAM(0));
            }
        }
    });
}

fn fence_command(id: u32, rest: &[&str]) {
    match rest {
        ["delete"] => delete_fence(id),
        ["set", key, value] => {
            let leader = app(|a| {
                let d = a.data.iter_mut().find(|d| d.id == id)?;
                match *key {
                    "title" => d.title = value.trim().to_string(),
                    "style" => d.style = value.parse::<usize>().unwrap_or(0).min(STYLES.len() - 1),
                    "locked" => d.locked = *value == "1",
                    "explore" => d.explore = *value == "1",
                    _ => {}
                }
                let group = if d.tab == 0 { d.id } else { d.tab };
                let (style, locked) = (d.style, d.locked);
                // Style and lock belong to the whole tab group.
                if *key == "style" || *key == "locked" {
                    for m in a.data.iter_mut().filter(|m| (if m.tab == 0 { m.id } else { m.tab }) == group) {
                        m.style = style;
                        m.locked = locked;
                    }
                }
                if *key == "explore" {
                    if let Some(w) = a.wins.iter_mut().find(|w| w.active == id) {
                        w.nav.clear();
                        w.scroll = 0;
                    }
                }
                a.wins.iter().find(|w| w.group == group).map(|w| (w.hwnd, style))
            })
            .flatten();
            if let Some((h, style)) = leader {
                set_alpha(h, style);
                round_corners(h);
                invalidate(h);
            }
            reload_all();
            save_all();
        }
        _ => {}
    }
}

/// Run what the settings window asked for.
fn run_commands() {
    for line in ipc::take() {
        let p: Vec<&str> = line.split('\t').collect();
        match p.as_slice() {
            ["reload-settings"] => apply_settings(),
            ["save-layout", name] => {
                save_layout(layouts::Kind::Manual, if name.trim().is_empty() { None } else { Some(name.trim().to_string()) });
            }
            ["restore-layout", id] => confirm_restore(id),
            ["preview-layout", id] => show_preview(id),
            ["new-fence"] => add_fence(120, 120, 420, 300, None),
            ["install-update"] => check_and_install(),
            ["check-update"] => check_updates(true),
            ["fence", id, rest @ ..] => {
                if let Ok(id) = id.parse::<u32>() {
                    fence_command(id, rest);
                }
            }
            _ => log(&format!("unknown command: {line}")),
        }
    }
}


// ---------------------------------------------------------------- layout preview (all displays)

thread_local! { static PREVIEW: RefCell<Option<(HWND, HBITMAP, i32, i32)>> = const { RefCell::new(None) }; static PREVIEW_T0: Cell<u64> = const { Cell::new(0) }; }
const T_PREVIEW: usize = 12;

unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let cr = client(hwnd);
                fill(dc, &cr, rgb(0, 0, 0));
                PREVIEW.with(|p| {
                    if let Some((_, bmp, bw, bh)) = *p.borrow() {
                        // The picture is the whole desktop, so stretching it over the whole
                        // virtual screen puts each monitor's part on that monitor.
                        let mem = CreateCompatibleDC(Some(dc));
                        let old = SelectObject(mem, bmp.into());
                        SetStretchBltMode(dc, HALFTONE);
                        let _ = StretchBlt(dc, 0, 0, cr.right, cr.bottom, Some(mem), 0, 0, bw, bh, SRCCOPY);
                        SelectObject(mem, old);
                        let _ = DeleteDC(mem);
                    }
                });
                // A small hint on the primary monitor.
                let mons = layouts::monitors();
                if let Some(pm) = mons.iter().find(|m| m.primary).or(mons.first()) {
                    let (ox, oy) = layouts::virtual_origin(&mons);
                    let dpi = pm.dpi as i32;
                    let (w_, h_) = (300 * dpi / 96, 38 * dpi / 96);
                    let x = pm.rect.left - ox + ((pm.rect.right - pm.rect.left) - w_) / 2;
                    let y = pm.rect.bottom - oy - h_ - 40 * dpi / 96;
                    let hr = RECT { left: x, top: y, right: x + w_, bottom: y + h_ };
                    icons::fill_alpha(dc, &hr, rgb(0, 0, 0), 170);
                    SetBkMode(dc, TRANSPARENT);
                    let (tf, _) = app(|a| fonts_for(a, dpi)).unwrap_or((HFONT::default(), HFONT::default()));
                    SelectObject(dc, tf.into());
                    let mut tr = hr;
                    text_at(dc, "Click or press Esc to close", &mut tr, DT_SINGLELINE | DT_VCENTER | DT_CENTER, rgb(255, 255, 255), false);
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_KEYDOWN => {
            close_preview();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn close_preview() {
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = KillTimer(Some(ctl), T_PREVIEW);
    }
    if let Some((h, bmp, ..)) = PREVIEW.with(|p| p.borrow_mut().take()) {
        unsafe {
            let _ = DestroyWindow(h);
            let _ = DeleteObject(bmp.into());
        }
    }
}

/// Show a layout's picture full screen on every display.
fn show_preview(id: &str) {
    close_preview();
    let path = layouts::preview_path(id);
    let Some((bmp, bw, bh)) = layouts::load_bitmap(&path) else {
        message_box("This layout has no preview picture.", "Bounds", MB_OK | MB_ICONINFORMATION);
        return;
    };
    let mons = layouts::monitors();
    let (ox, oy) = layouts::virtual_origin(&mons);
    let (vw, vh) = (mons.iter().map(|m| m.rect.right).max().unwrap_or(0) - ox, mons.iter().map(|m| m.rect.bottom).max().unwrap_or(0) - oy);
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW, w!("BoundsPreview"), w!("Layout preview"), WS_POPUP | WS_VISIBLE, ox, oy, vw, vh, None, None, Some(hinst), None).unwrap_or_default();
        if h.is_invalid() {
            let _ = DeleteObject(bmp.into());
            return;
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        PREVIEW.with(|p| *p.borrow_mut() = Some((h, bmp, bw, bh)));
        PREVIEW_T0.with(|t| t.set(now_ms()));
        let _ = SetForegroundWindow(h);
        SetTimer(Some(CTL.with(|c| c.get())), T_PREVIEW, 16, None);
    }
}

fn preview_tick() {
    let el = now_ms().saturating_sub(PREVIEW_T0.with(|t| t.get()));
    let Some(h) = PREVIEW.with(|p| p.borrow().as_ref().map(|x| x.0)) else {
        unsafe { let _ = KillTimer(Some(CTL.with(|c| c.get())), T_PREVIEW); }
        return;
    };
    if el > 25_000 {
        close_preview();
        return;
    }
    let a = ((el as f32 / 180.0).min(1.0) * 255.0) as u8;
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), a, LWA_ALPHA);
    }
}

/// Ask before replacing the current fences with a saved layout.
fn confirm_restore(id: &str) {
    let name = layouts::list().into_iter().find(|m| m.id == id).map(|m| m.name).unwrap_or_default();
    let text = format!("Restore “{name}”?\n\nYour current fences will be replaced with the ones saved in this layout.\n\nTip: save the current layout first if you want to be able to come back to it.");
    if message_box(&text, "Restore layout", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        restore_layout(id);
    }
}


// ---------------------------------------------------------------- menus

fn menu_owner() -> HWND {
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = SetForegroundWindow(ctl);
    }
    ctl
}

fn track(menu: HMENU) -> i32 {
    let ctl = menu_owner();
    let c = cursor_pos();
    MODAL.with(|m| m.set(m.get() + 1));
    let r = unsafe {
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, c.x, c.y, Some(0), ctl, None);
        let _ = PostMessageW(Some(ctl), WM_NULL, WPARAM(0), LPARAM(0));
        cmd.0
    };
    MODAL.with(|m| m.set(m.get().saturating_sub(1)));
    settle_reveals();
    r
}

fn add(menu: HMENU, id: usize, text: PCWSTR, checked: bool) {
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED }, id, text);
    }
}

/// The hamburger / title-bar menu for the active fence of a window.
fn fence_menu(hwnd: HWND) {
    let info = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        Some((d.id, leader.rolled, leader.locked, leader.style, !d.portal.is_empty(), d.explore))
    })
    .flatten();
    let Some((id, rolled, locked, style, portal, explore)) = info else { return };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Ok(styles) = CreatePopupMenu() else { return };
        for (i, s) in STYLES.iter().enumerate() {
            let n = wide(s.name);
            add(styles, 200 + i, PCWSTR(n.as_ptr()), i == style);
        }
        add(menu, 1, w!("Rename fence"), false);
        let _ = AppendMenuW(menu, MF_POPUP, styles.0 as usize, w!("Style"));
        add(menu, 2, if rolled { w!("Roll down") } else { w!("Roll up") }, false);
        add(menu, 3, w!("Lock fence"), locked);
        if portal {
            add(menu, 4, w!("Open folder in Explorer"), false);
            add(menu, 8, w!("Explore folders in this fence"), explore);
        } else {
            add(menu, 5, w!("Sort icons by name"), false);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 6, w!("New fence here"), false);
        add(menu, 7, w!("Delete fence"), false);
        let cmd = track(menu);
        let _ = DestroyMenu(menu);
        match cmd {
            1 => begin_edit(hwnd, EditKind::Title(id)),
            2 => toggle_rollup(hwnd),
            3 => {
                app(|a| {
                    if let Some(wi) = win_index(a, hwnd) {
                        let g = a.wins[wi].group;
                        for m in members(a, g) {
                            a.data[m].locked = !locked;
                        }
                    }
                });
                save_all();
            }
            4 => open_portal_folder(hwnd),
            8 => {
                app(|a| {
                    if let Some(d) = a.data.iter_mut().find(|d| d.id == id) {
                        d.explore = !explore;
                    }
                    if let Some(wi) = win_index(a, hwnd) {
                        a.wins[wi].nav.clear();
                        a.wins[wi].scroll = 0;
                    }
                });
                reload_all();
                save_all();
            }
            5 => {
                app(|a| {
                    let names: Vec<(String, String)> = a.desk.iter().map(|i| (i.parse.clone(), i.name.to_lowercase())).collect();
                    if let Some(d) = a.data.iter_mut().find(|d| d.id == id) {
                        d.items.sort_by_key(|p| names.iter().find(|(q, _)| q.eq_ignore_ascii_case(p)).map(|(_, n)| n.clone()).unwrap_or_default());
                    }
                });
                reload_all();
                save_all();
            }
            6 => create_default(false),
            7 => delete_fence(id),
            c if c >= 200 => {
                let new_style = (c - 200) as usize;
                let h = app(|a| {
                    let wi = win_index(a, hwnd)?;
                    let g = a.wins[wi].group;
                    for m in members(a, g) {
                        a.data[m].style = new_style;
                    }
                    Some(())
                });
                if h.is_some() {
                    set_alpha(hwnd, new_style);
                    round_corners(hwnd);
                    invalidate(hwnd);
                    save_all();
                }
            }
            _ => {}
        }
    }
}

fn open_portal_folder(hwnd: HWND) {
    let path = app(|a| {
        let wi = win_index(a, hwnd)?;
        let d = a.data.iter().find(|d| d.id == a.wins[wi].active)?;
        Some(portal_folder(d, &a.wins[wi].nav))
    })
    .flatten();
    if let Some(p) = path {
        let wp = wide(&p.to_string_lossy());
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(wp.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

/// The selected items of a window: (absolute pidl clone, parse name, display name, index).
fn selected_items(hwnd: HWND) -> Vec<(*mut ITEMIDLIST, String, String, usize)> {
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        Some(w.sel.iter().filter_map(|&i| w.items.get(i).map(|it| (unsafe { ILClone(it.pidl) }, it.parse.clone(), it.name.clone(), i))).collect::<Vec<_>>())
    })
    .flatten()
    .unwrap_or_default()
}

fn free_items(items: Vec<(*mut ITEMIDLIST, String, String, usize)>) {
    for (p, ..) in items {
        unsafe { ILFree(Some(p)) };
    }
}

/// The real Explorer context menu for the selected items. "Rename" is handled in place.
fn item_menu(hwnd: HWND) {
    let items = selected_items(hwnd);
    if items.is_empty() {
        return;
    }
    let ctl = menu_owner();
    unsafe {
        let mut children: Vec<*const ITEMIDLIST> = vec![];
        let mut parent: Option<IShellFolder> = None;
        for (abs, ..) in &items {
            let mut child = std::ptr::null_mut::<ITEMIDLIST>();
            if let Ok(p) = SHBindToParent::<IShellFolder>(*abs, Some(&mut child)) {
                if parent.is_none() {
                    parent = Some(p);
                }
                children.push(child as *const ITEMIDLIST);
            }
        }
        let Some(parent) = parent else { return free_items(items) };
        let cm: IContextMenu = match parent.GetUIObjectOf(ctl, &children, None) {
            Ok(c) => c,
            Err(_) => return free_items(items),
        };
        let Ok(menu) = CreatePopupMenu() else { return free_items(items) };
        let _ = cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_CANRENAME);
        CTXMENU.with(|c| *c.borrow_mut() = cm.cast::<IContextMenu3>().ok());
        MODAL.with(|m| m.set(m.get() + 1));
        let c = cursor_pos();
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, c.x, c.y, Some(0), ctl, None);
        MODAL.with(|m| m.set(m.get().saturating_sub(1)));
        CTXMENU.with(|c| *c.borrow_mut() = None);
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(ctl), WM_NULL, WPARAM(0), LPARAM(0));
        if cmd.0 > 0 {
            let mut verb = [0u8; 64];
            let verb_is = |name: &[u8], verb: &[u8; 64]| {
                let n = verb.iter().position(|&b| b == 0).unwrap_or(0);
                &verb[..n] == name
            };
            let got = cm.GetCommandString((cmd.0 - 1) as usize, GCS_VERBA, None, windows::core::PSTR(verb.as_mut_ptr()), verb.len() as u32).is_ok();
            if got && verb_is(b"rename", &verb) && items.len() == 1 {
                begin_edit(hwnd, EditKind::Item(items[0].3));
            } else if got && verb_is(b"delete", &verb) {
                // Our own confirmation, so the wording is the same everywhere.
                delete_selected(hwnd);
            } else {
                let info = CMINVOKECOMMANDINFO { cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: ctl, lpVerb: PCSTR((cmd.0 - 1) as usize as *const u8), nShow: SW_SHOWNORMAL.0, ..Default::default() };
                let _ = cm.InvokeCommand(&info);
            }
        }
        free_items(items);
    }
    settle_reveals();
}

fn path_list(paths: &[String]) -> Vec<u16> {
    let mut v: Vec<u16> = vec![];
    for p in paths {
        v.extend(p.encode_utf16());
        v.push(0);
    }
    v.push(0);
    v
}

/// Delete the selected files (to the Recycle Bin) after asking.
fn delete_selected(hwnd: HWND) {
    let items = selected_items(hwnd);
    let files: Vec<(String, String)> = items.iter().filter(|(_, parse, ..)| !parse.starts_with("::") && std::path::Path::new(parse).exists()).map(|(_, p, n, _)| (p.clone(), n.clone())).collect();
    free_items(items);
    if files.is_empty() {
        return;
    }
    let text = if files.len() == 1 {
        format!("Delete “{}”?\n\nIt will be moved to the Recycle Bin.", files[0].1)
    } else {
        let list: Vec<String> = files.iter().take(6).map(|(_, n)| format!("  •  {n}")).collect();
        format!("Delete these {} items?\n\n{}{}\n\nThey will be moved to the Recycle Bin.", files.len(), list.join("\n"), if files.len() > 6 { "\n  …" } else { "" })
    };
    if message_box(&text, "Delete", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) != IDYES {
        return;
    }
    let from = path_list(&files.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>());
    let mut op = SHFILEOPSTRUCTW { hwnd: CTL.with(|c| c.get()), wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0) as u16, ..Default::default() };
    unsafe {
        let _ = SHFileOperationW(&mut op);
    }
    app(|a| {
        if let Some(wi) = win_index(a, hwnd) {
            a.wins[wi].sel.clear();
        }
    });
    reload_all();
}

thread_local! { static PENDING_PLACE: RefCell<Vec<(String, i32, i32, u8)>> = const { RefCell::new(Vec::new()) }; }

/// Dragged out of a folder portal onto the bare desktop: ask, then move (Ctrl = copy) the real
/// files onto the desktop and put their icons where they were dropped.
fn portal_to_desktop(files: Vec<(String, String)>, screen: POINT) {
    if files.is_empty() {
        return;
    }
    let copy = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let verb = if copy { "Copy" } else { "Move" };
    let what = if files.len() == 1 { format!("“{}”", files[0].1) } else { format!("these {} items", files.len()) };
    let note = if copy { "A copy will be placed on your desktop; the original stays in the folder." } else { "They will be moved out of the folder and onto your desktop." };
    let text = format!("{verb} {what} to the desktop?\n\n{note}");
    if message_box(&text, &format!("{verb} to desktop"), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    let Some(dest) = desktop_dirs().into_iter().next() else { return };
    let from = path_list(&files.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>());
    let to = path_list(&[dest.to_string_lossy().into_owned()]);
    let mut op = SHFILEOPSTRUCTW { hwnd: CTL.with(|c| c.get()), wFunc: if copy { FO_COPY } else { FO_MOVE }, pFrom: PCWSTR(from.as_ptr()), pTo: PCWSTR(to.as_ptr()), fFlags: (FOF_ALLOWUNDO.0 | FOF_RENAMEONCOLLISION.0) as u16, ..Default::default() };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || op.fAnyOperationsAborted.as_bool() {
        return;
    }
    if let Some(lv) = native::listview() {
        let mut p = screen;
        unsafe {
            let _ = ScreenToClient(lv, &mut p);
        }
        let px = desktop_icon_px();
        PENDING_PLACE.with(|pp| {
            for (i, (_, name)) in files.iter().enumerate() {
                pp.borrow_mut().push((name.clone(), (p.x - px / 2).max(0) + (i as i32 % 4) * 14, (p.y - px / 2).max(0) + (i as i32 / 4) * 14, 0));
            }
        });
    }
    reload_all();
}

fn start_item_drag(hwnd: HWND, index: usize) {
    // Drag the whole selection if the grabbed item is part of it, otherwise just that item.
    app(|a| {
        if let Some(wi) = win_index(a, hwnd) {
            a.wins[wi].click_collapse = None;
            if !a.wins[wi].sel.contains(&index) {
                a.wins[wi].sel = vec![index];
                a.wins[wi].anchor = Some(index);
            }
        }
    });
    let items = selected_items(hwnd);
    let normal = app(|a| {
        let wi = win_index(a, hwnd)?;
        a.data.iter().find(|d| d.id == a.wins[wi].active).map(|d| d.portal.is_empty())
    })
    .flatten()
    .unwrap_or(true);
    if items.is_empty() {
        return;
    }
    let names: Vec<(String, String)> = items.iter().map(|(_, p, n, _)| (p.clone(), n.clone())).collect();
    unsafe {
        let mut children: Vec<*const ITEMIDLIST> = vec![];
        let mut parent: Option<IShellFolder> = None;
        for (abs, ..) in &items {
            let mut child = std::ptr::null_mut::<ITEMIDLIST>();
            if let Ok(p) = SHBindToParent::<IShellFolder>(*abs, Some(&mut child)) {
                if parent.is_none() {
                    parent = Some(p);
                }
                children.push(child as *const ITEMIDLIST);
            }
        }
        if let Some(parent) = parent {
            if let Ok(data) = parent.GetUIObjectOf::<IDataObject>(hwnd, &children, None) {
                let source: IDropSource = DragSource.into();
                let mut effect = DROPEFFECT_NONE;
                DRAG_NORMAL.with(|d| d.set(true)); // cancel the drop over the bare desktop; we place the items ourselves
                DESK_DROP.with(|d| d.set(false));
                MODAL.with(|m| m.set(m.get() + 1));
                let _ = DoDragDrop(&data, &source, DROPEFFECT_MOVE | DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect);
                MODAL.with(|m| m.set(m.get().saturating_sub(1)));
                DRAG_NORMAL.with(|d| d.set(false));
                let end = cursor_pos();
                if DESK_DROP.with(|d| d.replace(false)) {
                    if normal {
                        release_items(&names, end);
                    } else {
                        portal_to_desktop(names, end);
                    }
                }
                settle_reveals();
            }
        }
    }
    free_items(items);
}

fn desktop_entry_installed() -> bool {
    bounds_core::integration::desktop_entry()
}

fn set_desktop_entry(on: bool) {
    if let Ok(exe) = std::env::current_exe() {
        bounds_core::integration::set_desktop_entry(on, &exe);
    }
}

/// Bounds' own menu: tray icon, desktop right-click entry, empty fence area.
fn app_menu() {
    let hidden = app(|a| a.quick_hidden).unwrap_or(false);
    let entry = desktop_entry_installed();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        add(menu, 50, w!("Settings…"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 1, w!("New fence here"), false);
        add(menu, 5, w!("New folder portal here…"), false);
        let Ok(btn) = CreatePopupMenu() else { return };
        let mode = BAND_MODE.load(Ordering::Relaxed);
        add(btn, 20, w!("Right mouse button"), mode == 2);
        add(btn, 21, w!("Left and right buttons together"), mode == 3);
        add(btn, 22, w!("Left mouse button"), mode == 1);
        let _ = AppendMenuW(menu, MF_POPUP, btn.0 as usize, w!("Draw fences on the desktop with"));
        add(menu, 2, if hidden { w!("Show fences\tCtrl+Alt+H") } else { w!("Hide fences\tCtrl+Alt+H") }, false);
        add(menu, 3, w!("Refresh"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        // Layouts: save, restore, preview.
        let saved = layouts::list();
        let Ok(lay_menu) = CreatePopupMenu() else { return };
        let Ok(restore_menu) = CreatePopupMenu() else { return };
        let Ok(preview_menu) = CreatePopupMenu() else { return };
        add(lay_menu, 30, w!("Save layout now"), false);
        for (i, m) in saved.iter().take(20).enumerate() {
            let label = wide(&format!("{}{}", if m.kind == layouts::Kind::Auto { "(auto) " } else { "" }, m.name));
            add(restore_menu, 1000 + i, PCWSTR(label.as_ptr()), false);
            add(preview_menu, 2000 + i, PCWSTR(label.as_ptr()), false);
        }
        if saved.is_empty() {
            let _ = AppendMenuW(restore_menu, MF_STRING | MF_GRAYED, 0, w!("No saved layouts yet"));
            let _ = AppendMenuW(preview_menu, MF_STRING | MF_GRAYED, 0, w!("No saved layouts yet"));
        }
        let _ = AppendMenuW(lay_menu, MF_POPUP, restore_menu.0 as usize, w!("Restore"));
        let _ = AppendMenuW(lay_menu, MF_POPUP, preview_menu.0 as usize, w!("Preview"));
        add(lay_menu, 31, w!("Open layouts folder"), false);
        let _ = AppendMenuW(menu, MF_POPUP, lay_menu.0 as usize, w!("Layouts"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let staged = update::staged_tag().filter(|t| update::is_newer(t, update::current_version()) && update::staged_path().exists());
        if let Some(t) = &staged {
            let label = wide(&format!("Restart to update to {t}"));
            add(menu, 42, PCWSTR(label.as_ptr()), false);
        }
        let pending = PENDING_UPDATE.lock().ok().and_then(|p| p.clone());
        if let Some(p) = &pending {
            let label = wide(&format!("Install update {}…", p.tag));
            add(menu, 41, PCWSTR(label.as_ptr()), false);
        }
        add(menu, 40, w!("Check for updates…"), false);
        add(menu, 4, w!("Add “Configure Bounds” to desktop menu"), entry);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 9, w!("Exit Bounds"), false);
        let cmd = track(menu);
        let _ = DestroyMenu(menu);
        match cmd {
            1 => create_default(false),
            5 => create_default(true),
            2 => toggle_quick_hide(),
            3 => reload_all(),
            30 => {
                save_layout(layouts::Kind::Manual, None);
            }
            31 => open_path(&layouts::root()),
            c if (1000..1000 + 20).contains(&c) => {
                if let Some(m) = saved.get((c - 1000) as usize) {
                    confirm_restore(&m.id);
                }
            }
            c if (2000..2000 + 20).contains(&c) => {
                if let Some(m) = saved.get((c - 2000) as usize) {
                    show_preview(&m.id);
                }
            }
            50 => open_settings(),
            42 => {
                if update::install_and_restart(&update::staged_path()).is_ok() {
                    update::clear_staged();
                    let _ = PostMessageW(Some(CTL.with(|c| c.get())), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            40 => check_updates(true),
            41 => {
                if let Some(p) = pending {
                    start_install(p);
                }
            }
            4 => set_desktop_entry(!entry),
            20 | 21 | 22 => {
                BAND_MODE.store(match cmd { 20 => 2, 21 => 3, _ => 1 }, Ordering::Relaxed);
                save_band_mode();
            }
            9 => {
                let ctl = CTL.with(|c| c.get());
                let _ = PostMessageW(Some(ctl), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            _ => {}
        }
    }
}

const T_QH: usize = 11;
const QH_MS: u64 = 230;
thread_local! { static QH_ANIM: Cell<(u64, bool)> = const { Cell::new((0, false)) }; }

/// Hide or show every fence and icon with a quick fade.
fn toggle_quick_hide() {
    let hiding = app(|a| {
        a.quick_hidden = !a.quick_hidden;
        a.quick_hidden
    })
    .unwrap_or(false);
    QH_HIDDEN.store(hiding, Ordering::Relaxed);
    if !hiding {
        // Make everything visible at zero strength, then fade up.
        for (h, _) in fence_styles() {
            unsafe {
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
                let _ = ShowWindow(h, SW_SHOWNA);
            }
        }
        native::set_alpha(0);
        native::set_visible(true);
    }
    QH_ANIM.with(|q| q.set((now_ms(), hiding)));
    unsafe {
        SetTimer(Some(CTL.with(|c| c.get())), T_QH, 15, None);
    }
}

/// (window, its style's opacity) for every fence.
fn fence_styles() -> Vec<(HWND, u8)> {
    app(|a| {
        a.wins
            .iter()
            .map(|w| {
                let st = a.data.iter().find(|d| d.id == w.group).map(|d| d.style).unwrap_or(0);
                (w.hwnd, style_of(st).alpha)
            })
            .collect()
    })
    .unwrap_or_default()
}

fn qh_tick() {
    let (t0, hiding) = QH_ANIM.with(|q| q.get());
    let f = (now_ms().saturating_sub(t0) as f32 / QH_MS as f32).min(1.0);
    let p = smooth(if hiding { 1.0 - f } else { f });
    for (h, alpha) in fence_styles() {
        unsafe {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), (alpha as f32 * p) as u8, LWA_ALPHA);
        }
    }
    native::set_alpha((255.0 * p) as u8);
    if f >= 1.0 {
        unsafe {
            let _ = KillTimer(Some(CTL.with(|c| c.get())), T_QH);
        }
        if hiding {
            for (h, _) in fence_styles() {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
            native::set_visible(false);
        }
        native::clear_alpha();
        for (h, alpha) in fence_styles() {
            unsafe {
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
            }
        }
        if hiding && !settings::load().intro_shown {
            settings::update(|s| s.intro_shown = true);
            message_box(
                "You double-clicked an empty part of your desktop. That hides every fence and icon so you can see your wallpaper.\n\nDouble-click an empty spot again to bring them back. You can also press Ctrl+Alt+H, or use the Bounds icon in the tray.\n\nThis note only appears once. You can turn the double-click off in Settings.",
                "Where did your Bounds go?",
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
}

// ---------------------------------------------------------------- desktop drag to create a fence

const WM_BAND_START: u32 = WM_APP + 5;
const WM_BAND_MOVE: u32 = WM_APP + 6;
const WM_BAND_END: u32 = WM_APP + 7;
const WM_RAISE: u32 = WM_APP + 8;
const WM_QUICKHIDE: u32 = WM_APP + 9;
const WM_BAND_CANCEL: u32 = WM_APP + 12;
const T_RAISE: usize = 5;

/// Buttons that must be held to draw a fence: 1 = left, 2 = right, 3 = both.
static BAND_MODE: AtomicU32 = AtomicU32::new(1);
static CTL_RAW: AtomicIsize = AtomicIsize::new(0);

struct HookState {
    down: u32,
    armed: bool,
    active: bool,
    start: POINT,
    /// A drag just ended with the right button still down: swallow its release as well.
    suppress_rup: bool,
    last_down_ms: u64,
    last_down_pt: POINT,
    last_moved: bool,
    last_valid: bool,
}
static HOOK: Mutex<HookState> = Mutex::new(HookState { down: 0, armed: false, active: false, start: POINT { x: 0, y: 0 }, suppress_rup: false, last_down_ms: 0, last_down_pt: POINT { x: 0, y: 0 }, last_moved: false, last_valid: false });
static DBLHIDE: AtomicBool = AtomicBool::new(true);
static QH_HIDDEN: AtomicBool = AtomicBool::new(false);

fn pack(p: POINT) -> LPARAM {
    LPARAM(((p.y as i16 as u16 as isize) << 16) | (p.x as i16 as u16 as isize))
}
fn unpack(l: LPARAM) -> POINT {
    POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: ((l.0 >> 16) & 0xFFFF) as i16 as i32 }
}

fn over_desktop(p: POINT) -> bool {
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

fn post_ctl(msg: u32, wp: usize, lp: LPARAM) {
    let h = HWND(CTL_RAW.load(Ordering::Relaxed) as *mut c_void);
    if !h.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(h), msg, WPARAM(wp), lp);
        }
    }
}

/// Returns true to swallow the event.
fn on_mouse(msg: u32, pt: POINT) -> bool {
    let req = BAND_MODE.load(Ordering::Relaxed);
    let Ok(mut s) = HOOK.try_lock() else { return false };
    if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN {
        let (l, r) = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0, GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0) };
        s.down = (if msg == WM_LBUTTONDOWN || l { 1 } else { 0 }) | (if msg == WM_RBUTTONDOWN || r { 2 } else { 0 });
        let desktop = over_desktop(pt);
        if desktop {
            // Clicking the desktop cancels a creation popup that is still showing.
            post_ctl(WM_BAND_CANCEL, 0, LPARAM(0));
        }
        // Double-click on an empty part of the desktop: hide or show everything.
        if msg == WM_LBUTTONDOWN && desktop && DBLHIDE.load(Ordering::Relaxed) {
            let now = now_ms();
            let (dc_ms, dx) = unsafe { (GetDoubleClickTime() as u64, GetSystemMetrics(SM_CXDOUBLECLK) / 2) };
            let near = (pt.x - s.last_down_pt.x).abs() <= dx.max(2) && (pt.y - s.last_down_pt.y).abs() <= dx.max(2);
            // While hidden the icons are invisible, so only look for an icon under the pointer when they are shown.
            if s.last_valid && !s.last_moved && now.saturating_sub(s.last_down_ms) <= dc_ms && near && (QH_HIDDEN.load(Ordering::Relaxed) || !native::hit_icon(pt)) {
                s.last_valid = false;
                post_ctl(WM_QUICKHIDE, 0, LPARAM(0));
            } else {
                s.last_valid = true;
                s.last_down_ms = now;
                s.last_down_pt = pt;
                s.last_moved = false;
            }
        }
        // Arm a possible fence drag. Whether it started on an icon is checked only once it moves.
        if s.down == req && !s.armed && desktop {
            s.armed = true;
            s.active = false;
            s.start = pt;
        }
        return false;
    }
    if msg == WM_MOUSEMOVE {
        if s.last_valid && ((pt.x - s.last_down_pt.x).abs() > 4 || (pt.y - s.last_down_pt.y).abs() > 4) {
            s.last_moved = true;
        }
        if s.armed {
            if !s.active && ((pt.x - s.start.x).abs() > 6 || (pt.y - s.start.y).abs() > 6) {
                if !QH_HIDDEN.load(Ordering::Relaxed) && native::hit_icon(s.start) {
                    s.armed = false; // the drag began on an icon: an ordinary icon drag, not a new fence
                    return false;
                }
                s.active = true;
                post_ctl(WM_BAND_START, 0, pack(s.start));
            }
            if s.active {
                post_ctl(WM_BAND_MOVE, 0, pack(pt));
            }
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

unsafe extern "system" fn ll_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let ms = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        if ms.flags & 1 == 0 && on_mouse(wp.0 as u32, ms.pt) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The hook lives on its own thread so a busy UI thread can never make the mouse lag.
fn start_mouse_watcher() {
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

thread_local! { static BAND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) }; static BAND_START: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) }; }

fn band_rect(a: POINT, b: POINT) -> RECT {
    RECT { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x), bottom: a.y.max(b.y) }
}

unsafe extern "system" fn band_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let cr = client(hwnd);
            fill(dc, &cr, rgb(59, 140, 255));
            fill(dc, &RECT { left: 2, top: 2, right: (cr.right - 2).max(2), bottom: (cr.bottom - 2).max(2) }, rgb(28, 64, 120));
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn band_start(start: POINT) {
    pop_close(); // never leave an old rectangle or popup behind
    BAND_START.with(|b| b.set(start));
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("BoundsBand"), w!(""), WS_POPUP | WS_VISIBLE, start.x, start.y, 1, 1, None, None, Some(hinst), None).unwrap_or_default();
        if !h.is_invalid() {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 110, LWA_ALPHA);
            BAND.with(|b| b.set(h));
        }
    }
}

fn band_move(to: POINT) {
    let h = BAND.with(|b| b.get());
    if h.is_invalid() {
        return;
    }
    let r = band_rect(BAND_START.with(|b| b.get()), to);
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, (r.right - r.left).max(1), (r.bottom - r.top).max(1), SWP_NOACTIVATE);
        let _ = InvalidateRect(Some(h), None, false);
    }
}

thread_local! { static BAND_END_PT: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) }; }

/// The rectangle stays while the popup is up. Evaluate shortly after release so Explorer has
/// finished its own selection (we only offer a fence if the drag selected nothing).
fn band_end(to: POINT) {
    band_move(to);
    POP_STATE.with(|s| s.set(1));
    POP_BORN.with(|b| b.set(now_ms()));
    BAND_END_PT.with(|b| b.set(to));
    let ctl = CTL.with(|c| c.get());
    unsafe {
        SetTimer(Some(ctl), T_EVAL, 90, None);
    }
}

static SNAP: AtomicBool = AtomicBool::new(true);
static REVEAL_HOVER: AtomicBool = AtomicBool::new(true);
static AUTOSAVE: AtomicBool = AtomicBool::new(true);

/// Read settings.ini into the live switches (at start, and when the settings window changes it).
fn apply_settings() {
    let st = settings::load();
    BAND_MODE.store(st.create_buttons, Ordering::Relaxed);
    MAX_AUTOSAVES.store(st.max_autosaves, Ordering::Relaxed);
    AUTO_UPDATE.store(st.auto_update, Ordering::Relaxed);
    AUTOSAVE.store(st.autosave, Ordering::Relaxed);
    DBLHIDE.store(st.dblclick_hide, Ordering::Relaxed);
    SNAP.store(st.snap, Ordering::Relaxed);
    REVEAL_HOVER.store(st.reveal_hover, Ordering::Relaxed);
    if let Ok(mut r) = UPDATE_REPO.lock() {
        *r = st.update_repo;
    }
}

fn save_band_mode() {
    let m = BAND_MODE.load(Ordering::Relaxed);
    settings::update(|s| s.create_buttons = m);
}


// ---------------------------------------------------------------- creation popup

// A small window (not a Windows menu): it needs no focus, so it works even though the drag
// started inside Explorer. It disappears when the pointer moves away.
thread_local! {
    static POP: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static POP_HOVER: Cell<i32> = const { Cell::new(-1) };
    static POP_RECT: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
    static POP_BORN: Cell<u64> = const { Cell::new(0) };
    static POP_FADE: Cell<u64> = const { Cell::new(0) };
    // 0 none, 1 showing, 2 fading out, 3 faded away (it comes back if you return), 4 fading back in
    static POP_STATE: Cell<u8> = const { Cell::new(0) };
    static POP_RETURNABLE: Cell<bool> = const { Cell::new(false) };
    static POP_DORMANT: Cell<u64> = const { Cell::new(0) };
}
const T_POP: usize = 2;
const T_FADE: usize = 4;
const FADE_MS: u64 = 160;
const T_EVAL: usize = 3;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn pop_rows() -> [&'static str; 2] {
    ["Create a Fence", "Create a Folder Portal"]
}

unsafe extern "system" fn pop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let cr = client(hwnd);
                let st = &STYLES[0];
                fill(dc, &cr, st.rule);
                fill(dc, &RECT { left: 1, top: 1, right: cr.right - 1, bottom: cr.bottom - 1 }, st.body);
                let (title, _) = app(|a| (a.title_font, 0)).unwrap_or((HFONT::default(), 0));
                SelectObject(dc, title.into());
                SetBkMode(dc, TRANSPARENT);
                let rh = (cr.bottom - 2) / 2;
                for (i, t) in pop_rows().iter().enumerate() {
                    let r = RECT { left: 4, top: 1 + i as i32 * rh + 2, right: cr.right - 4, bottom: 1 + (i as i32 + 1) * rh - 2 };
                    if POP_HOVER.with(|h| h.get()) == i as i32 {
                        round_fill(dc, &r, st.sel, Some(st.sel_edge), 8);
                    }
                    let mut tr = RECT { left: r.left + 12, ..r };
                    text_at(dc, t, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX, st.text, false);
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let cr = client(hwnd);
            let rh = (cr.bottom - 2) / 2;
            let row = if rh > 0 { ((hi(lp) - 1) / rh).clamp(0, 1) } else { -1 };
            if POP_HOVER.with(|h| h.replace(row)) != row {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let cr = client(hwnd);
            let rh = (cr.bottom - 2) / 2;
            let row = ((hi(lp) - 1) / rh.max(1)).clamp(0, 1);
            let target = POP_RECT.with(|r| r.get());
            log(&format!("popup click row {row} target {},{} {}x{}", target.left, target.top, target.right - target.left, target.bottom - target.top));
            pop_close();
            create_from_rect(target, row == 1);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn pop_close() {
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

fn pop_show(target: RECT) {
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
    let (w_, h_) = (230 * dpi / 96, 76 * dpi / 96);
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    let x = (c.x + 6).min(vx + vw - w_).max(vx);
    let y = (c.y + 6).min(vy + vh - h_).max(vy);
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("BoundsPop"), w!(""), WS_POPUP, x, y, w_, h_, None, None, Some(hinst), None).unwrap_or_default();
        if h.is_invalid() {
            return;
        }
        let r = RECT { left: 0, top: 0, right: w_, bottom: h_ };
        let rgn = CreateRoundRectRgn(0, 0, r.right + 1, r.bottom + 1, 14, 14);
        SetWindowRgn(h, Some(rgn), true);
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        POP.with(|p| p.set(h));
        POP_RECT.with(|r| r.set(target));
        POP_BORN.with(|b| b.set(now_ms()));
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let ctl = CTL.with(|c| c.get());
        SetTimer(Some(ctl), T_POP, 40, None);
    }
}

const FAR_PX: i32 = 260;
const NEAR_PX: i32 = 140;
const DORMANT_MS: u64 = 6000;

fn set_pop_alpha(f: f32) {
    unsafe {
        let p = POP.with(|p| p.get());
        if !p.is_invalid() {
            let _ = SetLayeredWindowAttributes(p, COLORREF(0), (255.0 * f) as u8, LWA_ALPHA);
        }
        let b = BAND.with(|b| b.get());
        if !b.is_invalid() {
            let _ = SetLayeredWindowAttributes(b, COLORREF(0), (110.0 * f) as u8, LWA_ALPHA);
        }
    }
}

fn show_pop_windows(show: bool) {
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
fn start_fade(returnable: bool) {
    if !matches!(POP_STATE.with(|s| s.get()), 1 | 4) {
        return;
    }
    POP_STATE.with(|s| s.set(2));
    POP_RETURNABLE.with(|r| r.set(returnable));
    POP_FADE.with(|f| f.set(now_ms()));
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = KillTimer(Some(ctl), T_POP);
        SetTimer(Some(ctl), T_FADE, 16, None);
    }
}

fn fade_tick() {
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

/// Every 40 ms while the popup is up or faded away.
fn pop_tick() {
    let state = POP_STATE.with(|s| s.get());
    let c = cursor_pos();
    let e = BAND_END_PT.with(|b| b.get());
    let dpi = unsafe { GetDpiForSystem() } as i32;
    let dist2 = ((c.x - e.x) as i64).pow(2) + ((c.y - e.y) as i64).pow(2);
    match state {
        1 => {
            let far = (FAR_PX * dpi / 96) as i64;
            let old = now_ms().saturating_sub(POP_BORN.with(|b| b.get())) > 30_000;
            if dist2 > far * far {
                start_fade(true);
            } else if old {
                start_fade(false);
            }
        }
        3 => {
            let near = (NEAR_PX * dpi / 96) as i64;
            if now_ms().saturating_sub(POP_DORMANT.with(|d| d.get())) > DORMANT_MS || POP.with(|p| p.get()).is_invalid() {
                pop_close();
            } else if dist2 < near * near {
                // Back near the end point: the rectangle and dialog fade back in.
                set_pop_alpha(0.0);
                show_pop_windows(true);
                POP_STATE.with(|s| s.set(4));
                POP_FADE.with(|f| f.set(now_ms()));
                let ctl = CTL.with(|c| c.get());
                unsafe {
                    let _ = KillTimer(Some(ctl), T_POP);
                    SetTimer(Some(ctl), T_FADE, 16, None);
                }
            }
        }
        _ => {
            if POP.with(|p| p.get()).is_invalid() && BAND.with(|b| b.get()).is_invalid() {
                pop_close();
            }
        }
    }
}

/// The marquee ended: show the popup only if it looks like a fence drag (big enough, selected nothing).
fn band_evaluate() {
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = KillTimer(Some(ctl), T_EVAL);
    }
    let start = BAND_START.with(|b| b.get());
    let end = BAND_END_PT.with(|b| b.get());
    let r = band_rect(start, end);
    let big = r.right - r.left > 50 && r.bottom - r.top > 40;
    let selected = BAND_MODE.load(Ordering::Relaxed) & 1 != 0 && native::selected_count() > 0;
    if big && !selected {
        pop_show(r);
    } else {
        start_fade(false);
    }
}

fn create_from_rect(r: RECT, portal: bool) {
    let mut p = POINT { x: r.left, y: r.top };
    unsafe {
        let _ = ScreenToClient(PARENT.with(|x| x.get()), &mut p);
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if !portal {
        add_fence(p.x, p.y, w, h, None);
        return;
    }
    unsafe {
        let mut name = [0u16; 260];
        let bi = BROWSEINFOW { lpszTitle: w!("Choose the folder to show"), ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE, ..Default::default() };
        let pidl = SHBrowseForFolderW(&bi);
        if !pidl.is_null() {
            if SHGetPathFromIDListW(pidl, &mut name).as_bool() {
                let n = name.iter().position(|&c| c == 0).unwrap_or(0);
                add_fence(p.x, p.y, w, h, Some(String::from_utf16_lossy(&name[..n])));
            }
            CoTaskMemFree(Some(pidl as *const c_void));
        }
    }
}

/// Menu fallback (hamburger / tray): a default-size fence at the pointer.
fn create_default(portal: bool) {
    let c = cursor_pos();
    create_from_rect(RECT { left: c.x, top: c.y, right: c.x + 420, bottom: c.y + 300 }, portal);
}

// ---------------------------------------------------------------- drag and drop

#[implement(IDropTarget)]
struct FenceDrop {
    hwnd: HWND,
}

fn drop_paths(data: &IDataObject) -> Vec<String> {
    let fmt = FORMATETC { cfFormat: 15, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0 as u32, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let mut out = vec![];
    unsafe {
        if let Ok(mut med) = data.GetData(&fmt) {
            let hdrop = HDROP(med.u.hGlobal.0);
            let n = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for i in 0..n {
                let mut buf = [0u16; 520];
                let len = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                out.push(String::from_utf16_lossy(&buf[..len]));
            }
            ReleaseStgMedium(&mut med);
        }
    }
    out
}

fn target_fence(hwnd: HWND, pt: &POINTL) -> Option<u32> {
    // Dropping on a tab targets that tab's fence; otherwise the active fence.
    let mut p = POINT { x: pt.x, y: pt.y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    let cr = client(hwnd);
    let cell = native::spacing();
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let mem = members(a, w.group);
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        if mem.len() > 1 && p.y < l.title_h {
            if let Some(i) = (0..mem.len()).find(|&i| pt_in(&tab_rect(&l, mem.len(), i), p.x, p.y)) {
                return Some(a.data[mem[i]].id);
            }
        }
        Some(w.active)
    })
    .flatten()
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for FenceDrop_Impl {
    fn DragEnter(&self, _data: windows::core::Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = DROPEFFECT_MOVE };
        Ok(())
    }
    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = DROPEFFECT_MOVE };
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn Drop(&self, data: windows::core::Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let paths = data.as_ref().map(drop_paths).unwrap_or_default();
        let target = target_fence(self.hwnd, pt);
        unsafe { *effect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_MOVE } };
        if let (Some(id), false) = (target, paths.is_empty()) {
            // Handle after the drag loop returns, so the source's own cleanup runs first.
            let ctl = CTL.with(|c| c.get());
            PENDING_DROP.with(|p| p.borrow_mut().push((id, paths)));
            unsafe {
                let _ = PostMessageW(Some(ctl), WM_APP + 4, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }
}

thread_local! { static PENDING_DROP: RefCell<Vec<(u32, Vec<String>)>> = const { RefCell::new(Vec::new()) }; }

#[implement(IDropSource)]
struct DragSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & 1 == 0 {
            // An icon from a normal fence released on the bare desktop is already a desktop file.
            // Let Explorer see a cancelled drag (otherwise it offers "same file name" copy/skip)
            // and place the icon ourselves.
            if DRAG_NORMAL.with(|d| d.get()) && over_desktop(cursor_pos()) {
                DESK_DROP.with(|d| d.set(true));
                DRAGDROP_S_CANCEL
            } else {
                DRAGDROP_S_DROP
            }
        } else {
            windows::Win32::Foundation::S_OK
        }
    }
    fn GiveFeedback(&self, _effect: DROPEFFECT) -> windows::core::HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

// ---------------------------------------------------------------- fence window procedure

unsafe extern "system" fn fence_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            round_corners(hwnd);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let mut p = cursor_pos();
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            let id = match snapshot(hwnd, p.x, p.y).map(|s| s.zone) {
                Some(1) | Some(2) => IDC_SIZEWE,
                Some(4) | Some(8) => IDC_SIZENS,
                Some(5) | Some(10) => IDC_SIZENWSE,
                Some(6) | Some(9) => IDC_SIZENESW,
                _ => IDC_ARROW,
            };
            unsafe { SetCursor(LoadCursorW(None, id).ok()) };
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let (x, y) = (lo(lp), hi(lp));
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            // Track leave so hover controls hide again.
            let tracking = app(|a| {
                let wi = win_index(a, hwnd)?;
                Some(a.wins[wi].hover_win)
            })
            .flatten()
            .unwrap_or(false);
            if !tracking && std::env::var_os("BOUNDS_TEST").is_none() {
                unsafe {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                }
            }
            // Rubber-band selection.
            let mq = app(|a| {
                let wi = win_index(a, hwnd)?;
                a.wins[wi].marquee.map(|_| ())
            })
            .flatten();
            if mq.is_some() {
                let (cr, cell) = (client(hwnd), native::spacing());
                app(|a| {
                    let wi = win_index(a, hwnd)?;
                    let l = lay(hwnd, &cr, false, cell, a.icon_px);
                    let w = &mut a.wins[wi];
                    let (st0, _) = w.marquee?;
                    w.marquee = Some((st0, POINT { x, y }));
                    let mr = RECT { left: st0.x.min(x), top: st0.y.min(y), right: st0.x.max(x), bottom: st0.y.max(y) };
                    let mut v = w.marquee_base.clone();
                    for i in 0..w.items.len() {
                        let r = item_rect(&l, &cr, w.scroll, i);
                        if r.left < mr.right && mr.left < r.right && r.top < mr.bottom && mr.top < r.bottom && r.bottom > l.title_h {
                            v.push(i);
                        }
                    }
                    v.sort_unstable();
                    v.dedup();
                    w.sel = v;
                    Some(())
                });
                invalidate(hwnd);
                return LRESULT(0);
            }
            // Dragging the scrollbar thumb.
            let sbd = app(|a| {
                let wi = win_index(a, hwnd)?;
                a.wins[wi].sb_drag
            })
            .flatten();
            if let Some((y0, s0)) = sbd {
                if let Some(sn) = snapshot(hwnd, x, y) {
                    if let Some((track, thumb, max)) = sn.sb {
                        let span = ((track.bottom - track.top) - (thumb.bottom - thumb.top)).max(1);
                        let ns = (s0 + (y - y0) * max / span).clamp(0, max);
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].scroll = ns;
                            }
                        });
                        invalidate(hwnd);
                    }
                }
                return LRESULT(0);
            }
            let drag = app(|a| {
                let wi = win_index(a, hwnd)?;
                a.wins[wi].drag
            })
            .flatten();
            if let Some(mut d) = drag {
                let c = cursor_pos();
                if !d.moved && ((c.x - d.c0.x).abs() > 4 || (c.y - d.c0.y).abs() > 4) {
                    d.moved = true;
                    if let (Some(tab), true) = (d.tab, shift) {
                        // Shift-drag on a tab tears it off.
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].drag = None;
                            }
                        });
                        unsafe { let _ = ReleaseCapture(); }
                        tear_off(hwnd, tab);
                        return LRESULT(0);
                    }
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            a.wins[wi].drag = Some(d);
                        }
                    });
                }
                if d.moved && !(d.tab.is_some() && d.mode == 0 && false) {
                    apply_drag(hwnd, d);
                }
                return LRESULT(0);
            }
            // Pending item drag: start OLE drag once the pointer leaves the click point.
            let pend = app(|a| {
                let wi = win_index(a, hwnd)?;
                a.wins[wi].pending_item
            })
            .flatten();
            if let Some((p0, idx)) = pend {
                if wp.0 & 1 != 0 && ((x - p0.x).abs() > 5 || (y - p0.y).abs() > 5) {
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            a.wins[wi].pending_item = None;
                        }
                    });
                    start_item_drag(hwnd, idx);
                    return LRESULT(0);
                }
            }
            let snap = snapshot(hwnd, x, y);
            let hit = snap.as_ref().map(|s| s.hit).unwrap_or(Hit::None);
            if let Some(s) = &snap {
                let rolled_now = app(|a| {
                    let wi = win_index(a, hwnd)?;
                    let g = a.wins[wi].group;
                    let r = a.data.iter().find(|d| d.id == g).map(|d| d.rolled).unwrap_or(false);
                    Some((r, a.wins[wi].no_reveal, a.wins[wi].edit.is_some()))
                })
                .flatten();
                if let Some((true, no_reveal, _)) = rolled_now {
                    if y < s.l.title_h && !no_reveal && REVEAL_HOVER.load(Ordering::Relaxed) {
                        reveal_set(hwnd, 1.0);
                    }
                }
            }
            set_hover(hwnd, true, hit);
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            set_hover(hwnd, false, Hit::None);
            // Moving onto the rename box (a child window) also counts as leaving; ignore that.
            let busy = MODAL.with(|m| m.get()) > 0 || app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].edit.is_some() || a.wins[wi].drag.is_some())).flatten().unwrap_or(false);
            app(|a| {
                if let Some(wi) = win_index(a, hwnd) {
                    a.wins[wi].no_reveal = false;
                }
            });
            if !busy && !cursor_in_window(hwnd) {
                reveal_set(hwnd, 0.0);
            }
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let (x, y) = (lo(lp), hi(lp));
            unsafe { let _ = SetFocus(Some(hwnd)); }
            finish_edit(hwnd, true);
            let Some(s) = snapshot(hwnd, x, y) else { return LRESULT(0) };
            match s.hit {
                Hit::Ham => fence_menu(hwnd),
                Hit::Close => {
                    let id = app(|a| a.wins.iter().find(|w| w.hwnd == hwnd).map(|w| w.active)).flatten();
                    if let Some(id) = id {
                        delete_fence(id);
                    }
                }
                Hit::Up => {
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            if shift { a.wins[wi].nav.clear() } else { a.wins[wi].nav.pop(); }
                            a.wins[wi].scroll = 0;
                        }
                    });
                    reload_all();
                }
                Hit::Seg(i) => {
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            a.wins[wi].nav.truncate(i);
                            a.wins[wi].scroll = 0;
                            a.wins[wi].sel.clear();
                        }
                    });
                    reload_all();
                }
                Hit::Scroll => {
                    if let Some((track, thumb, max)) = s.sb {
                        let visible = ((s.cr.bottom - s.l.title_h - s.l.pad) / s.l.ch).max(1);
                        if pt_in(&thumb, x, y) {
                            let s0 = app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].scroll)).flatten().unwrap_or(0);
                            app(|a| {
                                if let Some(wi) = win_index(a, hwnd) {
                                    a.wins[wi].sb_drag = Some((y, s0));
                                }
                            });
                            unsafe { SetCapture(hwnd); }
                        } else {
                            let dir = if y < thumb.top { -visible } else { visible };
                            app(|a| {
                                if let Some(wi) = win_index(a, hwnd) {
                                    a.wins[wi].scroll = (a.wins[wi].scroll + dir).clamp(0, max);
                                }
                            });
                        }
                        let _ = track;
                        invalidate(hwnd);
                    }
                }
                Hit::Tab(i) => {
                    let c = cursor_pos();
                    app(|a| {
                        let wi = win_index(a, hwnd)?;
                        let mem = members(a, a.wins[wi].group);
                        a.wins[wi].active = a.data[*mem.get(i)?].id;
                        a.wins[wi].sel.clear();
                        a.wins[wi].scroll = 0;
                        a.wins[wi].nav.clear();
                        a.wins[wi].drag = Some(Drag { mode: 0, c0: c, r0: rect_in_parent(hwnd), moved: false, on_text: false, tab: Some(i) });
                        Some(())
                    });
                    unsafe { SetCapture(hwnd); }
                    reload_all();
                }
                Hit::Item(i) => {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    app(|a| {
                        let wi = win_index(a, hwnd)?;
                        let w = &mut a.wins[wi];
                        w.click_collapse = None;
                        if shift && w.anchor.is_some() {
                            let anchor = w.anchor.unwrap_or(i);
                            let mut v: Vec<usize> = if ctrl { w.sel.clone() } else { vec![] };
                            v.extend(anchor.min(i)..=anchor.max(i));
                            v.sort_unstable();
                            v.dedup();
                            w.sel = v;
                        } else if ctrl {
                            if let Some(pos) = w.sel.iter().position(|&x| x == i) {
                                w.sel.remove(pos);
                            } else {
                                w.sel.push(i);
                                w.sel.sort_unstable();
                            }
                            w.anchor = Some(i);
                        } else if w.sel.contains(&i) {
                            // Keep the group so it can be dragged; a plain click narrows it on release.
                            w.click_collapse = Some(i);
                        } else {
                            w.sel = vec![i];
                            w.anchor = Some(i);
                        }
                        if !shift && !ctrl {
                            w.pending_item = Some((POINT { x, y }, i));
                        }
                        Some(())
                    });
                    invalidate(hwnd);
                }
                Hit::Body => {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            let w = &mut a.wins[wi];
                            w.marquee_base = if ctrl { w.sel.clone() } else { vec![] };
                            if !ctrl {
                                w.sel.clear();
                            }
                            w.marquee = Some((POINT { x, y }, POINT { x, y }));
                        }
                    });
                    unsafe { SetCapture(hwnd); }
                    invalidate(hwnd);
                }
                Hit::Title | Hit::None => {
                    if s.locked && s.zone == 0 && y >= s.l.title_h {
                        return LRESULT(0);
                    }
                    if y < s.l.title_h || s.zone != 0 {
                        if s.locked {
                            return LRESULT(0);
                        }
                        let c = cursor_pos();
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].drag = Some(Drag { mode: s.zone, c0: c, r0: rect_in_parent(hwnd), moved: false, on_text: s.hit == Hit::Title, tab: None });
                            }
                        });
                        unsafe { SetCapture(hwnd); }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let was_mq = app(|a| {
                let wi = win_index(a, hwnd)?;
                let w = &mut a.wins[wi];
                if let Some(i) = w.click_collapse.take() {
                    w.sel = vec![i];
                    w.anchor = Some(i);
                }
                w.marquee.take()
            })
            .flatten();
            if was_mq.is_some() {
                if msg == WM_LBUTTONUP {
                    unsafe { let _ = ReleaseCapture(); }
                }
                invalidate(hwnd);
                return LRESULT(0);
            }
            let was_sb = app(|a| {
                let wi = win_index(a, hwnd)?;
                a.wins[wi].pending_item = None;
                a.wins[wi].sb_drag.take()
            })
            .flatten();
            if was_sb.is_some() {
                if msg == WM_LBUTTONUP {
                    unsafe { let _ = ReleaseCapture(); }
                }
                invalidate(hwnd);
                return LRESULT(0);
            }
            let d = app(|a| {
                let wi = win_index(a, hwnd)?;
                a.wins[wi].drag.take()
            })
            .flatten();
            if let Some(d) = d {
                if msg == WM_LBUTTONUP {
                    unsafe { let _ = ReleaseCapture(); }
                }
                if d.moved {
                    if d.mode == 0 && d.tab.is_none() {
                        try_merge_tabs(hwnd);
                    }
                    check_dpi(hwnd);
                    save_all();
                } else if d.on_text && msg == WM_LBUTTONUP {
                    let id = app(|a| a.wins.iter().find(|w| w.hwnd == hwnd).map(|w| w.active)).flatten();
                    if let Some(id) = id {
                        begin_edit(hwnd, EditKind::Title(id));
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = (lo(lp), hi(lp));
            let Some(s) = snapshot(hwnd, x, y) else { return LRESULT(0) };
            match s.hit {
                Hit::Item(i) => open_item(hwnd, i),
                Hit::Body if s.portal => open_portal_folder(hwnd),
                Hit::Title | Hit::None if y < s.l.title_h && s.zone == 0 => {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    if ctrl && s.portal {
                        open_portal_folder(hwnd);
                    } else {
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].drag = None;
                            }
                        });
                        finish_edit(hwnd, false);
                        toggle_rollup(hwnd);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let cr = client(hwnd);
            let cell = native::spacing();
            app(|a| {
                let wi = win_index(a, hwnd)?;
                let l = lay(hwnd, &cr, false, cell, a.icon_px);
                let n = a.wins[wi].items.len();
                a.wins[wi].scroll = (a.wins[wi].scroll - delta.signum()).clamp(0, max_scroll(&l, &cr, n));
                Some(())
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let sel: Vec<usize> = app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].sel.clone())).flatten().unwrap_or_default();
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            let k = wp.0 as u16;
            if ctrl && k == 'A' as u16 {
                app(|a| {
                    if let Some(wi) = win_index(a, hwnd) {
                        let n = a.wins[wi].items.len();
                        a.wins[wi].sel = (0..n).collect();
                    }
                });
                invalidate(hwnd);
            } else if k == VK_ESCAPE.0 {
                app(|a| {
                    if let Some(wi) = win_index(a, hwnd) {
                        a.wins[wi].sel.clear();
                    }
                });
                invalidate(hwnd);
            } else if k == VK_DELETE.0 && !sel.is_empty() {
                delete_selected(hwnd);
            } else if k == VK_F2.0 && sel.len() == 1 {
                begin_edit(hwnd, EditKind::Item(sel[0]));
            } else if k == VK_RETURN.0 && !sel.is_empty() {
                for i in sel.iter().take(10) {
                    open_item(hwnd, *i);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = (lo(lp), hi(lp));
            let Some(s) = snapshot(hwnd, x, y) else { return LRESULT(0) };
            match s.hit {
                Hit::Item(i) => {
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            if !a.wins[wi].sel.contains(&i) {
                                a.wins[wi].sel = vec![i];
                                a.wins[wi].anchor = Some(i);
                            }
                        }
                    });
                    invalidate(hwnd);
                    item_menu(hwnd);
                }
                Hit::Body | Hit::Title | Hit::None | Hit::Tab(_) => fence_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let (st_i, _) = app(|a| {
                let wi = win_index(a, hwnd)?;
                let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
                Some((leader.style, 0))
            })
            .flatten()
            .unwrap_or((0, 0));
            let st = style_of(st_i);
            unsafe {
                let dc = HDC(wp.0 as *mut c_void);
                SetTextColor(dc, st.text);
                SetBkColor(dc, st.tab);
                static_brush(st.tab)
            }
        }
        m if m == WM_EDIT_COMMIT => {
            finish_edit(hwnd, true);
            LRESULT(0)
        }
        m if m == WM_EDIT_CANCEL => {
            finish_edit(hwnd, false);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn static_brush(c: COLORREF) -> LRESULT {
    thread_local! { static BR: RefCell<Vec<(u32, HBRUSH)>> = const { RefCell::new(Vec::new()) }; }
    BR.with(|b| {
        let mut b = b.borrow_mut();
        if let Some((_, h)) = b.iter().find(|(k, _)| *k == c.0) {
            return LRESULT(h.0 as isize);
        }
        let h = unsafe { CreateSolidBrush(c) };
        b.push((c.0, h));
        LRESULT(h.0 as isize)
    })
}

fn open_item(hwnd: HWND, i: usize) {
    // A folder inside a portal navigates in place; everything else opens like on the desktop.
    let act = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let it = w.items.get(i)?;
        Some((!d.portal.is_empty() && d.explore && it.folder && std::path::Path::new(&it.parse).is_dir(), it.parse.clone(), unsafe { ILClone(it.pidl) }))
    })
    .flatten();
    let Some((navigate, parse, pidl)) = act else { return };
    if navigate {
        unsafe { ILFree(Some(pidl)) };
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                a.wins[wi].nav.push(PathBuf::from(&parse));
                a.wins[wi].scroll = 0;
                a.wins[wi].sel.clear();
            }
        });
        reload_all();
        return;
    }
    unsafe {
        let mut sei = SHELLEXECUTEINFOW { cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_IDLIST, hwnd, nShow: SW_SHOWNORMAL.0, lpIDList: pidl as *mut c_void, ..Default::default() };
        let _ = ShellExecuteExW(&mut sei);
        ILFree(Some(pidl));
    }
}

// ---------------------------------------------------------------- control window

/// The Bounds logo (the program icon) at the tray size.
fn logo_icon() -> HICON {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        match LoadImageW(Some(hinst), PCWSTR(1usize as *const u16), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
            Ok(h) => HICON(h.0),
            Err(_) => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        }
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: WM_TRAY, hIcon: logo_icon(), ..Default::default() };
    for (i, c) in "Bounds".encode_utf16().enumerate() {
        nid.szTip[i] = c;
    }
    nid
}

fn register_notify() {
    let ctl = CTL.with(|c| c.get());
    if ctl.is_invalid() {
        return;
    }
    unsafe {
        for id in NOTIFY.with(|n| n.borrow_mut().drain(..).collect::<Vec<_>>()) {
            let _ = SHChangeNotifyDeregister(id);
        }
        let mut pidls: Vec<*mut ITEMIDLIST> = vec![];
        if let Ok(d) = SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None) {
            pidls.push(d);
        }
        if let Ok(d) = SHGetKnownFolderIDList(&FOLDERID_PublicDesktop, 0, None) {
            pidls.push(d);
        }
        let portals = app(|a| a.data.iter().filter(|d| !d.portal.is_empty()).map(|d| d.portal.clone()).collect::<Vec<_>>()).unwrap_or_default();
        for p in portals {
            if let Some(pi) = parse_path(&p) {
                pidls.push(pi);
            }
        }
        let entries: Vec<SHChangeNotifyEntry> = pidls.iter().map(|p| SHChangeNotifyEntry { pidl: *p, fRecursive: BOOL(1) }).collect();
        let id = SHChangeNotifyRegister(ctl, SHCNRF_SOURCE(0x0003), 0x7FFF_FFFF, WM_SHELLCHG, entries.len() as i32, entries.as_ptr());
        NOTIFY.with(|n| n.borrow_mut().push(id));
        for p in pidls {
            ILFree(Some(p));
        }
    }
}

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                app_menu();
            } else if ev == WM_LBUTTONUP {
                open_settings();
            }
            LRESULT(0)
        }
        WM_CONFIG => {
            open_settings();
            LRESULT(0)
        }
        m if m == ipc::WM_COMMANDS => {
            run_commands();
            LRESULT(0)
        }
        WM_UPDATE_RESULT => {
            on_update_result();
            LRESULT(0)
        }
        WM_UPDATE_READY => {
            on_update_ready();
            LRESULT(0)
        }
        WM_UPDATE_STAGED => {
            if let Some(tag) = update::staged_tag() {
                balloon("Bounds update ready", &format!("Version {tag} has been downloaded. It installs the next time Bounds starts, or choose Restart to update in the tray menu."));
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_UPDATE_FIRST => {
            unsafe { let _ = KillTimer(Some(hwnd), T_UPDATE_FIRST); }
            if AUTO_UPDATE.load(Ordering::Relaxed) {
                check_updates(false);
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_UPDATE => {
            if AUTO_UPDATE.load(Ordering::Relaxed) {
                check_updates(false);
            }
            LRESULT(0)
        }
        WM_LAYOUT_SAVE => {
            save_layout(layouts::Kind::Manual, None);
            LRESULT(0)
        }
        WM_LAYOUT_RESTORE => {
            if let Some(m) = layouts::list().get(lp.0 as usize) {
                restore_layout(&m.id);
            }
            LRESULT(0)
        }
        0x02E0 | 0x001A => {
            // WM_DPICHANGED / WM_SETTINGCHANGE: display scaling may have changed.
            unsafe { SetTimer(Some(hwnd), T_DISPLAY, 1500, None) };
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            unsafe { SetTimer(Some(hwnd), T_DISPLAY, 1500, None) };
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_DISPLAY => {
            unsafe { let _ = KillTimer(Some(hwnd), T_DISPLAY); }
            on_display_change();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_AUTOSAVE_FIRST => {
            unsafe { let _ = KillTimer(Some(hwnd), T_AUTOSAVE_FIRST); }
            autosave_if_due();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_AUTOSAVE => {
            autosave_if_due();
            LRESULT(0)
        }
        WM_BAND_CANCEL => {
            match POP_STATE.with(|s| s.get()) {
                3 => pop_close(),
                1 | 4 => start_fade(false),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_PREVIEW => {
            preview_tick();
            LRESULT(0)
        }
        WM_QUICKHIDE => {
            if DBLHIDE.load(Ordering::Relaxed) {
                toggle_quick_hide();
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_QH => {
            qh_tick();
            LRESULT(0)
        }
        WM_RAISE => {
            // Let Explorer finish re-ordering itself first, then sit on top again.
            unsafe { SetTimer(Some(hwnd), T_RAISE, 40, None) };
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_RAISE => {
            unsafe { let _ = KillTimer(Some(hwnd), T_RAISE); }
            raise_fences();
            // A click on the bare desktop should select icons there, so give the icon list the keyboard focus back.
            unsafe {
                let f = GetFocus();
                if !f.is_invalid() && app(|a| a.wins.iter().any(|w| w.hwnd == f)).unwrap_or(false) {
                    if let Some(lv) = native::listview() {
                        let _ = SetFocus(Some(lv));
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_FADE => {
            fade_tick();
            LRESULT(0)
        }
        WM_BAND_START => {
            band_start(unpack(lp));
            LRESULT(0)
        }
        WM_BAND_MOVE => {
            band_move(unpack(lp));
            LRESULT(0)
        }
        WM_BAND_END => {
            band_end(unpack(lp));
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wp.0 as i32 == HK_QUICKHIDE {
                toggle_quick_hide();
            }
            LRESULT(0)
        }
        WM_SHELLCHG => {
            unsafe { SetTimer(Some(hwnd), T_RELOAD, 250, None) };
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_ANIM => {
            anim_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_POP => {
            pop_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_EVAL => {
            band_evaluate();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_RELOAD => {
            unsafe { let _ = KillTimer(Some(hwnd), T_RELOAD); }
            reload_all();
            LRESULT(0)
        }
        m if m == WM_APP + 4 => {
            let drops: Vec<_> = PENDING_DROP.with(|p| p.borrow_mut().drain(..).collect());
            for (id, paths) in drops {
                add_paths(id, paths);
            }
            LRESULT(0)
        }
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
            let cm = CTXMENU.with(|c| c.borrow().clone());
            if let Some(cm) = cm {
                let mut res = LRESULT(0);
                unsafe {
                    if cm.HandleMenuMsg2(msg, wp, lp, Some(&mut res)).is_ok() {
                        return if msg == WM_INITMENUPOPUP { LRESULT(0) } else { res };
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            native::restore_all();
            LRESULT(0)
        }
        m if m == TASKBAR_MSG.with(|t| t.get()) && m != 0 => {
            unsafe { let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd)); }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// ---------------------------------------------------------------- entry

fn args_value(flag: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1).cloned())
}

/// The fonts for a display scaling: an exact match, else the nearest one built.
fn fonts_for(a: &App, dpi: i32) -> (HFONT, HFONT) {
    a.fonts.iter().min_by_key(|(d, ..)| (d - dpi).abs()).map(|(_, t, l)| (*t, *l)).unwrap_or((a.title_font, a.label_font))
}

/// Rebuild the fonts for every connected monitor's scaling.
fn rebuild_fonts(a: &mut App) {
    let mut dpis: Vec<i32> = layouts::monitors().iter().map(|m| m.dpi as i32).collect();
    if dpis.is_empty() {
        dpis.push(96);
    }
    dpis.sort_unstable();
    dpis.dedup();
    for (_, t, l) in a.fonts.drain(..) {
        unsafe {
            let _ = DeleteObject(t.into());
            let _ = DeleteObject(l.into());
        }
    }
    for d in &dpis {
        let (t, l) = system_fonts(*d as u32);
        a.fonts.push((*d, t, l));
    }
    a.max_dpi = *dpis.last().unwrap_or(&96);
}

fn system_fonts(dpi: u32) -> (HFONT, HFONT) {
    unsafe {
        let mut ncm = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let ok = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as *mut c_void), 0, dpi).is_ok();
        if !ok {
            return (HFONT::default(), HFONT::default());
        }
        let mut icon = LOGFONTW::default();
        let got = SystemParametersInfoForDpi(SPI_GETICONTITLELOGFONT.0, std::mem::size_of::<LOGFONTW>() as u32, Some(&mut icon as *mut _ as *mut c_void), 0, dpi).is_ok();
        let label = if got { icon } else { ncm.lfMessageFont };
        let mut title = ncm.lfCaptionFont;
        title.lfWeight = 600;
        (CreateFontIndirectW(&title), CreateFontIndirectW(&label))
    }
}

fn main() {
    if std::env::args().any(|a| a == "--quit" || a == "--config") {
        unsafe {
            if let Ok(h) = FindWindowW(w!("BoundsCtl"), PCWSTR::null()) {
                let m = if std::env::args().any(|a| a == "--quit") { WM_CLOSE } else { WM_CONFIG };
                let _ = PostMessageW(Some(h), m, WPARAM(0), LPARAM(0));
            } else if std::env::args().any(|a| a == "--config") {
                // Not running: just open the settings window.
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe.with_file_name("bounds-settings.exe")).spawn();
                }
            }
        }
        return;
    }
    // Diagnostics: check GitHub for a newer release and write the answer to a file.
    if std::env::args().any(|a| a == "--check-update") {
        let r = update::check(&update_repo());
        let text = match r {
            Ok(Some(rel)) => format!("update available: {} (you have {})\n", rel.tag, update::current_version()),
            Ok(None) => format!("up to date (version {})\n", update::current_version()),
            Err(e) => format!("error: {e}\n"),
        };
        let _ = std::fs::write(data_dir().join("update-check.txt"), text);
        return;
    }
    // Used by the installer.
    if let Some(flag) = std::env::args().find(|a| matches!(a.as_str(), "--enable-startup" | "--add-desktop-menu" | "--uninstall-cleanup")) {
        if let Ok(exe) = std::env::current_exe() {
            match flag.as_str() {
                "--enable-startup" => bounds_core::integration::set_start_with_windows(true, &exe),
                "--add-desktop-menu" => bounds_core::integration::set_desktop_entry(true, &exe),
                _ => {
                    native::restore_all();
                    bounds_core::integration::set_start_with_windows(false, &exe);
                    bounds_core::integration::set_desktop_entry(false, &exe);
                }
            }
        }
        return;
    }
    if std::env::args().any(|a| a == "--restore") {
        native::restore_all();
        return;
    }
    if std::env::args().any(|a| a == "--list") {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let items = native::list();
            let (ext, auto) = native::view_flags();
            let mut out = format!("native icon count: {}\next style: {ext:#x} (snap to grid: {}) auto-arrange: {auto}\n", items.len(), ext & 0x80000 != 0);
            for (n, p) in items {
                out.push_str(&format!("  {n} @ {},{}\n", p.x, p.y));
            }
            let _ = std::fs::write(data_dir().join("list.txt"), out);
        }
        return;
    }
    // Watchdog: waits for the main process to die, then puts every icon back.
    if let Some(pid) = args_value("--watchdog").and_then(|p| p.parse::<u32>().ok()) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(h, INFINITE);
                native::restore_all();
            }
        }
        return;
    }

    unsafe {
        let mut _mx = CreateMutexW(None, true, w!("Local\\Bounds.SingleInstance")).ok();
        // After an update the old copy is still shutting down; give it a few seconds to let go.
        if std::env::args().any(|a| a == "--after-update") {
            for _ in 0..30 {
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
                _mx = CreateMutexW(None, true, w!("Local\\Bounds.SingleInstance")).ok();
            }
        }
        // BOUNDS_TEST lets a throwaway test copy run next to the real one.
        if GetLastError() == ERROR_ALREADY_EXISTS && std::env::var_os("BOUNDS_TEST").is_none() {
            return;
        }
        update::cleanup_old();
        if let Some(tag) = update::staged_tag() {
            if update::is_newer(&tag, update::current_version()) && update::staged_path().exists() {
                if update::install_and_restart(&update::staged_path()).is_ok() {
                    update::clear_staged();
                    return; // the new version takes over
                }
            } else {
                update::clear_staged();
            }
        }
        let _ = OleInitialize(None);
        // Above-normal priority keeps the fences and the mouse watcher responsive; the app is idle almost all the time.
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);

        // Anything a previous run left off-screen comes back first.
        native::restore_all();
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            native::restore_all();
            default_hook(i);
        }));
        let mut watchdog = std::env::current_exe().ok().and_then(|exe| std::process::Command::new(exe).args(["--watchdog", &std::process::id().to_string()]).creation_flags(0x0800_0008).spawn().ok());

        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
        PARENT.with(|p| p.set(progman));

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(fence_proc), hInstance: hinst, hCursor: cursor, lpszClassName: w!("BoundsFence"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ctl_proc), hInstance: hinst, lpszClassName: w!("BoundsCtl"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(pop_proc), hInstance: hinst, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("BoundsPop"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(preview_proc), hInstance: hinst, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("BoundsPreview"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(band_proc), hInstance: hinst, lpszClassName: w!("BoundsBand"), ..Default::default() });
        TASKBAR_MSG.with(|t| t.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

        let ctl = CreateWindowExW(WS_EX_TOOLWINDOW, w!("BoundsCtl"), w!("Bounds"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None).unwrap_or_default();
        CTL.with(|c| c.set(ctl));
        CTL_RAW.store(ctl.0 as isize, Ordering::Relaxed);
        apply_settings();
        start_mouse_watcher();

        let (title_font, label_font) = system_fonts(dpi_of(ctl).max(96) as u32);
        let mons = layouts::monitors();
        let sig = layouts::signature(&mons);
        CUR_SIG.with(|c| *c.borrow_mut() = sig.clone());
        let mut data = layouts::read_config(&sig).unwrap_or_else(model::load);
        let next_id = data.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        // Keep saved positions on the desktop surface.
        let mut pr = RECT::default();
        let _ = GetClientRect(progman, &mut pr);
        for d in data.iter_mut() {
            if d.x > pr.right - 80 || d.x < -d.w + 80 || d.y < 0 || d.y > pr.bottom - 40 {
                d.x = 60;
                d.y = 60;
            }
        }
        let leaders: Vec<u32> = data.iter().filter(|d| d.tab == 0 || !data.iter().any(|o| o.id == d.tab)).map(|d| d.id).collect();
        let mut data2 = data;
        for d in data2.iter_mut() {
            if d.tab != 0 && !leaders.contains(&d.tab) && !leaders.contains(&d.id) {
                d.tab = 0;
            }
        }
        APP.with(|a| {
            *a.borrow_mut() = Some(App { data: data2, wins: vec![], desk: vec![], title_font, label_font, fonts: vec![], max_dpi: 96, icon_px: desktop_icon_px(), quick_hidden: false, next_id });
        });
        app(|a| rebuild_fonts(a));
        let group_ids: Vec<u32> = app(|a| a.data.iter().filter(|d| d.tab == 0).map(|d| d.id).collect()).unwrap_or_default();
        app(|a| {
            for g in group_ids {
                ensure_window(a, g);
            }
        });
        reload_all();

        // Daily autosave: a first check shortly after start, then every hour.
        SetTimer(Some(ctl), T_AUTOSAVE_FIRST, 20_000, None);
        SetTimer(Some(ctl), T_AUTOSAVE, 3_600_000, None);
        SetTimer(Some(ctl), T_UPDATE_FIRST, 90_000, None);
        SetTimer(Some(ctl), T_UPDATE, 86_400_000, None);
        let _ = RegisterHotKey(Some(ctl), HK_QUICKHIDE, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'H' as u32);
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(ctl));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Shutdown: save, then give every icon back before anything else can fail.
        save_all();
        native::restore_all();
        if let Some(w) = watchdog.as_mut() {
            let _ = w.kill();
        }
        for id in NOTIFY.with(|n| n.borrow_mut().drain(..).collect::<Vec<_>>()) {
            let _ = SHChangeNotifyDeregister(id);
        }
        let _ = UnregisterHotKey(Some(ctl), HK_QUICKHIDE);
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(ctl));
        OleUninitialize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }

    #[test]
    fn style_names_match_the_settings_window() {
        assert_eq!(STYLES.len(), model::STYLE_NAMES.len());
        for (st, name) in STYLES.iter().zip(model::STYLE_NAMES.iter()) {
            assert_eq!(&st.name, name);
        }
    }

    #[test]
    fn gap_is_the_most_common_spacing() {
        // Three fences in a row with 12 px between them, plus one stray 40 px gap.
        let f = [r(0, 0, 100, 100), r(112, 0, 212, 100), r(224, 0, 324, 100), r(364, 0, 464, 100)];
        assert_eq!(detect_gap(&f, 10), 12);
    }

    #[test]
    fn gap_falls_back_to_default() {
        assert_eq!(detect_gap(&[], 10), 10);
        assert_eq!(detect_gap(&[r(0, 0, 100, 100), r(500, 500, 600, 600)], 10), 10);
    }

    #[test]
    fn vertical_gaps_count_too() {
        let f = [r(0, 0, 100, 100), r(0, 108, 100, 200)];
        assert_eq!(detect_gap(&f, 10), 8);
    }

    #[test]
    fn nearest_snaps_only_within_threshold() {
        assert_eq!(nearest(105, &[100, 300], 12), Some(-5));
        assert_eq!(nearest(150, &[100, 300], 12), None);
        assert_eq!(nearest(98, &[100, 99], 12), Some(1));
    }
}

//! Bounds: free desktop bounds. Boundd items leave the desktop (their native icon is moved
//! off-screen); every other icon stays a normal desktop icon. Everything is put back on exit.
#![windows_subsystem = "windows"]
#![allow(clippy::type_complexity, clippy::too_many_arguments, clippy::manual_checked_ops)]

mod comp;
mod icons;
mod native;
#[path = "app/desk_icons.rs"]
mod desk_icons;
#[path = "app/border.rs"]
mod border;
#[path = "app/paint.rs"]
mod paint;
#[path = "app/input.rs"]
mod input;
#[path = "app/rename.rs"]
mod rename;
#[path = "app/saved_layouts.rs"]
mod saved_layouts;
#[path = "app/thumbs.rs"]
mod thumbs;
#[path = "app/search.rs"]
mod search;
#[path = "app/together.rs"]
mod together;
#[path = "app/updating.rs"]
mod updating;
#[path = "app/commands.rs"]
mod commands;
#[path = "app/preview.rs"]
mod preview;
#[path = "app/sorting.rs"]
mod sorting;
#[path = "app/menus.rs"]
mod menus;
#[path = "app/band.rs"]
mod band;
#[path = "app/popup.rs"]
mod popup;
#[path = "app/drag_drop.rs"]
mod drag_drop;
#[path = "app/bound_window.rs"]
mod bound_window;
#[path = "app/access.rs"]
mod access;
#[path = "app/control_window.rs"]
mod control_window;
#[path = "app/widgets.rs"]
mod widgets;
#[path = "app/notes.rs"]
mod notes;
#[path = "app/playing.rs"]
mod playing;
#[path = "app/custom.rs"]
mod custom;
#[path = "app/widget_pictures.rs"]
mod widget_pictures;
#[path = "app/keys.rs"]
mod keys;
#[path = "app/links.rs"]
mod links;
#[path = "app/frame_clock.rs"]
mod frame_clock;

use bounds_core::theme::{self, Theme};
use bounds_core::{ipc, layouts, model, seek, settings, update};

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{implement, w, Interface, BOOL, PCSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Power::RegisterSuspendResumeNotification;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{IImageList, TaskDialogIndirect, EM_SETSEL, ILD_TRANSPARENT, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TASKDIALOG_NOTIFICATIONS, TDCBF_CANCEL_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_COMMAND_LINKS, TDN_CREATED};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use bounds_core::order::{arrange, Entry};
use model::{data_dir, BoundData};

use border::{deco_destroy, deco_follow, deco_update, deco_window};
use desk_icons::*;
use paint::*;
use input::*;
use rename::*;
use saved_layouts::*;
use updating::*;
use commands::*;
use preview::*;
use menus::*;
use band::*;
use popup::*;
use drag_drop::*;
use bound_window::*;
use control_window::*;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

// ---------------------------------------------------------------- styles

/// What a bound looks like right now: a theme turned into drawing colours and options.
struct Style {
    body: COLORREF,
    band: COLORREF,
    rule: COLORREF,
    text: COLORREF,
    dim: COLORREF,
    sel: COLORREF,
    sel_edge: COLORREF,
    tab: COLORREF,
    alpha: u8,
    band_alpha: u8,
    shadow: bool,
    band_on_hover: bool,
    radius: i32,
    outline: Option<(COLORREF, i32)>,
    gradient: Option<(COLORREF, bool)>,
    title_font: String,
    title_size: i32,
    title_bold: bool,
    label_font: String,
    label_size: i32,
    title_italic: bool,
    title_underline: bool,
    label_bold: bool,
    label_italic: bool,
    label_underline: bool,
    header: i32,
    header_image: String,
    header_fit: u8,
    header_opacity: u8,
    border: Option<theme::Border>,
    /// A picture lies over the whole title bar.
    covered: bool,
    buttons_in: [i32; 2],
    keep_hover: bool,
    keep_buttons: bool,
    buttons: bool,
    image: String,
    image_fit: u8,
    image_opacity: u8,
}

fn colorref(c: u32) -> COLORREF {
    rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn style_from(t: &Theme) -> Style {
    Style {
        body: colorref(t.body),
        band: colorref(t.band),
        rule: colorref(t.solid(2)),
        text: colorref(t.solid(3)),
        dim: colorref(t.solid(4)),
        sel: colorref(t.solid(5)),
        sel_edge: colorref(t.solid(6)),
        tab: colorref(t.solid(7)),
        alpha: (t.alpha as u32 * t.opac[0] as u32 / 255) as u8,
        band_alpha: (t.alpha as u32 * t.opac[1] as u32 / 255) as u8,
        shadow: t.shadow,
        band_on_hover: t.band_on_hover,
        radius: t.radius,
        outline: t.outline.then(|| (colorref(t.solid(8)), t.outline_width)),
        gradient: t.gradient.then(|| (colorref(t.solid(9)), t.gradient_horizontal)),
        title_font: t.title_font.clone(),
        title_size: t.title_size,
        title_bold: t.title_bold,
        label_font: t.label_font.clone(),
        label_size: t.label_size,
        title_italic: t.title_italic,
        title_underline: t.title_underline,
        label_bold: t.label_bold,
        label_italic: t.label_italic,
        label_underline: t.label_underline,
        header: t.header_h,
        header_image: t.header_image.clone(),
        header_fit: t.header_fit,
        header_opacity: t.header_opacity,
        border: t.border(),
        covered: t.border().is_some_and(|b| b.covers_bar()),
        buttons_in: t.buttons_in,
        keep_hover: t.keep_hover,
        keep_buttons: t.keep_buttons,
        buttons: t.buttons,
        image: t.image.clone(),
        image_fit: t.image_fit,
        image_opacity: t.image_opacity,
    }
}

/// The look for a theme id (falling back to the first built-in theme if it has gone).
fn style_of(a: &App, id: &str) -> Style {
    a.themes.iter().find(|t| t.id == id).or_else(|| a.themes.first()).map(style_from).unwrap_or_else(|| style_from(&Theme::builtins()[0]))
}

// ---------------------------------------------------------------- items

struct Item {
    name: String,
    parse: String,
    pidl: *mut ITEMIDLIST, // absolute
    icon: HICON,
    folder: bool,
    /// When it was last changed (a number that grows with time) and how large it is; 0 for what is no file.
    changed: u64,
    size: u64,
}

/// One icon to be drawn: the shell's own, or a small picture of what is in the file.
#[derive(Clone)]
enum Picture {
    Icon(isize),
    Thumb(std::sync::Arc<Vec<u32>>),
}

impl Item {
    fn duplicate(&self) -> Item {
        unsafe {
            Item { name: self.name.clone(), parse: self.parse.clone(), pidl: ILClone(self.pidl), icon: CopyIcon(self.icon).unwrap_or_default(), folder: self.folder, changed: self.changed, size: self.size }
        }
    }
    fn free(self) {
        ICON_CACHE.with(|c| c.borrow_mut().clear());
        unsafe {
            let _ = DestroyIcon(self.icon);
            ILFree(Some(self.pidl));
        }
    }
}

/// Debug log, only written when a file named `debug` exists in %APPDATA%\Bounds.
fn log(msg: &str) {
    let d = data_dir();
    if d.join("debug").exists() || DIAG.load(Ordering::Relaxed) {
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

/// Desktop icon size in pixels (medium = 48): what Explorer shows, or else its saved setting, which it
/// writes only now and then.
fn desktop_icon_px() -> i32 {
    if let Some(px) = native::icon_size() {
        return px;
    }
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

/// When a file in this folder was last changed, and its size: the folder knows, so the disk is not asked again.
fn found_as(folder: &IShellFolder, child: *const ITEMIDLIST) -> (u64, u64) {
    let mut f = windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW::default();
    let known = unsafe { SHGetDataFromIDListW(folder, child, SHGDFIL_FINDDATA, &mut f as *mut _ as *mut c_void, std::mem::size_of_val(&f) as i32) }.is_ok();
    let whole = |high: u32, low: u32| (high as u64) << 32 | low as u64;
    if known { (whole(f.ftLastWriteTime.dwHighDateTime, f.ftLastWriteTime.dwLowDateTime), whole(f.nFileSizeHigh, f.nFileSizeLow)) } else { (0, 0) }
}

fn make_item(abs: *mut ITEMIDLIST, px: i32, (changed, size): (u64, u64)) -> Item {
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        SHGetFileInfoW(
            PCWSTR(abs as *const u16),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_DISPLAYNAME | SHGFI_ATTRIBUTES,
        );
        let name = sfi.szDisplayName; // copied out: the structure is packed on 32-bit Windows
        let n = name.iter().position(|&c| c == 0).unwrap_or(0);
        Item { name: String::from_utf16_lossy(&name[..n]), parse: parsing_name(abs), pidl: abs, icon: shell_icon(abs, px), folder: sfi.dwAttributes & 0x2000_0000 != 0, changed, size }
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
            let found = found_as(&folder, ids[0]);
            let abs = match folder_abs {
                None => ids[0],
                Some(p) => {
                    let c = ILCombine(Some(p), Some(ids[0]));
                    ILFree(Some(ids[0]));
                    c
                }
            };
            items.push(make_item(abs, px, found));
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

impl Item {
    /// What it is put in order by. (The ending comes from the file: Explorer may hide it in the name.)
    fn entry(&self) -> Entry {
        let file = self.parse.rsplit('\\').next().unwrap_or("");
        let ending = if self.folder { "" } else { file.rsplit_once('.').map_or("", |n| n.1) };
        Entry { folder: self.folder, name: self.name.clone(), ending: ending.into(), changed: self.changed, size: self.size }
    }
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
    /// The top edge of the body of a bound whose title bar is hidden: a place to grab it.
    Grab,
}

#[derive(Clone, Copy)]
struct Drag {
    mode: u8, // 0 move, 255 nothing (a press on a locked widget), else resize edges (L=1 R=2 T=4 B=8)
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
    Note(u32),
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
    /// The icon under the pointer (it gets a light highlight).
    hover_item: Option<usize>,
    drag: Option<Drag>,
    pending_item: Option<(POINT, usize)>,
    edit: Option<(HWND, EditKind)>,
    find: Option<search::Find>,
    full_h: i32,
    title_rect: Cell<RECT>,
    reveal: f32,
    reveal_to: f32,
    tick: u64,
    rest: RECT,
    no_reveal: bool,
    /// Since when the pointer has been on its title bar while it is rolled up (0: it is not).
    over_since: u64,
    /// While icons are dragged over their own bound: where they would go.
    drop_at: Option<usize>,
    seg_rects: RefCell<Vec<RECT>>,
    sb_drag: Option<(i32, i32)>,
    dpi: i32,
}

struct App {
    data: Vec<BoundData>,
    wins: Vec<Win>,
    desk: Vec<Item>,
    title_font: HFONT,
    label_font: HFONT,
    fonts: Vec<(i32, HFONT, HFONT)>,
    themes: Vec<Theme>,
    max_dpi: i32,
    icon_px: i32,
    quick_hidden: bool,
    next_id: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static CTL: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// The bound that is being moved, and the display scaling where the pointer is. It has that scaling until it is
    /// let go, however much of it is still on the monitor it comes from.
    static MOVING: Cell<Option<(HWND, i32)>> = const { Cell::new(None) };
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
const T_TABANIM: usize = 21;
const T_TRIM: usize = 24;
/// How long the lit tab takes to slide to the one you chose (a test can stretch it with BOUNDS_TAB_ANIM_MS).
static TAB_ANIM_LEN: AtomicU64 = AtomicU64::new(170);
thread_local! {
    /// Per bound window: the lit tab's id, where its highlight started and is going (left and right), and when.
    static TAB_ANIM: RefCell<std::collections::HashMap<isize, (u32, (i32, i32), (i32, i32), u64)>> = RefCell::new(std::collections::HashMap::new());
    /// The time one picture is made at (both of its renderings use the same, so the highlight matches).
    static TAB_NOW: Cell<u64> = const { Cell::new(0) };
}

/// The colour of the segmented tab control's body: the bar's colour, darkened.
fn seg_back(st: &Style) -> COLORREF {
    let c = st.band.0;
    let bright = |c: u32| (c & 0xFF) * 3 + ((c >> 8) & 0xFF) * 6 + ((c >> 16) & 0xFF);
    // Dark names stay readable only on a light one: a light theme's is just a little darker than its bar.
    let of = if bright(st.text.0) < bright(c) { 22 } else { 12 };
    let k = |sh: u32| (((c >> sh) & 0xFF) * of / 25) as u8;
    rgb(k(0), k(8), k(16))
}
static ROLL_MS: AtomicU32 = AtomicU32::new(400);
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
    if let Some((_, dpi)) = MOVING.with(|m| m.get()).filter(|m| m.0 == hwnd) {
        return dpi;
    }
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

/// The part of the monitor at (or nearest to) a point that the taskbar leaves free.
fn work_area_at(screen: POINT) -> RECT {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromPoint(screen, MONITOR_DEFAULTTONEAREST), &mut mi);
    }
    mi.rcWork
}

fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    r
}

const WM_PRESENT: u32 = WM_APP + 30;
const WM_OUTSIDE_CLICK: u32 = WM_APP + 14;
static FADE: AtomicU32 = AtomicU32::new(255);
static USE_COMP: AtomicBool = AtomicBool::new(false);

/// Draw through DirectComposition? Only when the desktop window has no redirection bitmap
/// (Windows 11 24H2 and later): there a per-pixel layered child never shows, elsewhere it does.
fn use_comp() -> bool {
    USE_COMP.load(Ordering::Relaxed)
}

/// What a tiny test window did when put in a candidate desktop window.
#[derive(Debug, Default, Clone)]
struct Probe {
    created: bool,
    error: u32,
    drawn: bool,
    above_icons: bool,
}

/// Put a nearly invisible layered child window in `parent` and see whether it can be created, drawn
/// and sits above the desktop icons (otherwise a bound there would be hidden behind them).
fn probe_host(parent: HWND) -> Probe {
    let mut p = Probe::default();
    if parent.is_invalid() {
        return p;
    }
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let t = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_CHILD | WS_VISIBLE, 40, 40, 24, 24, Some(parent), None, Some(hinst), None);
        let Ok(t) = t else {
            p.error = windows::Win32::Foundation::GetLastError().0;
            return p;
        };
        p.created = true;
        let _ = SetWindowPos(t, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        // Draw it (almost transparent, so it cannot be seen).
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: 24, biHeight: -24, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !bits.is_null() {
                std::ptr::write_bytes(bits as *mut u8, 0xFF, 24 * 24 * 4);
                let old = SelectObject(mem, bmp.into());
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 1, AlphaFormat: 0 };
                p.drawn = UpdateLayeredWindow(t, Some(screen), None, Some(&SIZE { cx: 24, cy: 24 }), Some(mem), Some(&POINT { x: 0, y: 0 }), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
                SelectObject(mem, old);
            }
            let _ = DeleteObject(bmp.into());
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        // Above the icons? Among the icons' own siblings the test window must come first; from another
        // desktop window it must be a window that is itself above the one that holds the icons.
        let dv = native::listview().and_then(|lv| GetParent(lv).ok());
        p.above_icons = match dv {
            None => true,
            Some(dv) => {
                let dv_host = GetParent(dv).unwrap_or_default();
                let first = |a: HWND, b: HWND, start: HWND, next_of_start: bool| -> bool {
                    // Walk from the top of `start`'s level; true if `a` is met before `b`.
                    let mut h = if next_of_start { GetWindow(start, GW_CHILD).unwrap_or_default() } else { GetTopWindow(None).unwrap_or_default() };
                    while !h.is_invalid() {
                        if h == a {
                            return true;
                        }
                        if h == b {
                            return false;
                        }
                        h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
                    }
                    false
                };
                if parent == dv_host {
                    first(t, dv, parent, true)
                } else if parent == dv {
                    true
                } else {
                    first(parent, dv_host, HWND::default(), false)
                }
            }
        };
        let _ = DestroyWindow(t);
    }
    p
}

/// The window the bounds should live in: the first candidate where a test window can be made, drawn
/// and is above the icons. (Program Manager on newer Windows; a WorkerW on older Windows 10.)
/// Wait (up to three minutes) until Explorer's desktop and its icon list exist and neither the
/// monitors nor the number of icons have changed for a moment.
fn wait_for_desktop() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut settle = Duration::from_secs(2);
    let mut age = 0;
    let mut last: (String, i32) = (String::new(), -1);
    let mut since = Instant::now();
    loop {
        let ready = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()).is_ok() } && native::listview().is_some();
        if ready {
            // Just after signing in everything is still arriving. When Explorer has been there for a while (Bounds
            // was updated, or opened by hand) two looks that agree are enough.
            age = age_of(native::listview().unwrap_or_default());
            settle = Duration::from_millis(if age < 300 { 2000 } else { 40 });
            let state = (layouts::signature(&layouts::monitors()), native::item_count());
            if state != last {
                last = state;
                since = Instant::now();
            } else if since.elapsed() >= settle && last.1 > 0 {
                break;
            } else if since.elapsed() >= Duration::from_secs(6) {
                break; // a desktop with no icons at all
            }
        }
        if start.elapsed() > Duration::from_secs(180) {
            break;
        }
        std::thread::sleep(if settle.as_millis() > 100 { Duration::from_millis(250) } else { settle });
    }
    log(&format!("desktop ready after {} ms (Explorer is {age} s old): {} icons, {}", start.elapsed().as_millis(), last.1, last.0));
}

fn pick_host(progman: HWND) -> HWND {
    let mut candidates: Vec<HWND> = vec![];
    for h in [native::desktop_host().unwrap_or_default(), progman, native::listview().and_then(|lv| unsafe { GetParent(lv).ok() }).unwrap_or_default()] {
        if !h.is_invalid() && !candidates.contains(&h) {
            candidates.push(h);
        }
    }
    let mut first_ok = None;
    for h in &candidates {
        let p = probe_host(*h);
        log(&format!("desktop: candidate {} {:?}: {:?}", class_of(*h), h.0, p));
        if first_ok.is_none() && p.created && p.drawn && p.above_icons {
            first_ok = Some(*h);
        }
    }
    first_ok.unwrap_or_else(|| native::desktop_host().unwrap_or(progman))
}

fn window_line(h: HWND) -> String {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        format!("{} {:?} style={:08X} ex={:08X} visible={} rect={},{} {}x{}", class_of(h), h.0, GetWindowLongW(h, GWL_STYLE) as u32, GetWindowLongW(h, GWL_EXSTYLE) as u32, IsWindowVisible(h).as_bool(), r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
}

/// `bounds.exe --diagnose`: write diagnose.txt (next to the settings) describing the desktop and what
/// happens when a window is put in each place bounds could live. Briefly makes tiny invisible windows.
fn diagnose() {
    let mut out: Vec<String> = vec![];
    let mut os = windows::Win32::System::SystemInformation::OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<windows::Win32::System::SystemInformation::OSVERSIONINFOW>() as u32, ..Default::default() };
    let ver = match unsafe { windows::Win32::System::SystemInformation::GetVersionExW(&mut os) } {
        Ok(()) => format!("Windows {}.{} build {}", os.dwMajorVersion, os.dwMinorVersion, os.dwBuildNumber),
        Err(_) => "Windows (version unknown)".into(),
    };
    out.push(format!("Bounds {} on {}", update::current_version(), ver));
    unsafe {
        let _ = OleInitialize(None);
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();
        out.push(format!("Program Manager: {}", window_line(progman)));
        out.push(format!("  its manifest/process dpi awareness: {:?}", GetThreadDpiAwarenessContext()));
        // Everything under it, then the other desktop windows.
        let mut h = GetWindow(progman, GW_CHILD).unwrap_or_default();
        while !h.is_invalid() {
            out.push(format!("  child: {}", window_line(h)));
            let mut c = GetWindow(h, GW_CHILD).unwrap_or_default();
            while !c.is_invalid() {
                out.push(format!("    grandchild: {}", window_line(c)));
                c = GetWindow(c, GW_HWNDNEXT).unwrap_or_default();
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
        let mut w = HWND::default();
        while let Ok(n) = FindWindowExW(None, Some(w), w!("WorkerW"), PCWSTR::null()) {
            if n.is_invalid() {
                break;
            }
            w = n;
            out.push(format!("WorkerW: {}", window_line(n)));
            let mut c = GetWindow(n, GW_CHILD).unwrap_or_default();
            while !c.is_invalid() {
                out.push(format!("  child: {}", window_line(c)));
                c = GetWindow(c, GW_HWNDNEXT).unwrap_or_default();
            }
        }
        out.push(format!("icon list: {:?}; held in: {:?}; layered icon layer: {}", native::listview().map(|h| h.0), native::desktop_host().map(window_line), native::defview_layered()));
        let ex = GetWindowLongW(progman, GWL_EXSTYLE) & 0x0020_0000 != 0;
        out.push(format!("Program Manager has no redirection bitmap: {ex}; composition available: {}", comp::available()));
        // The test windows.
        let sent = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
        out.push(format!("wallpaper-layer message sent: {}", sent.0 != 0));
        out.push(format!("icon layer now held in: {}", native::desktop_host().map(window_line).unwrap_or_default()));
        for h in [native::desktop_host().unwrap_or_default(), progman] {
            if !h.is_invalid() {
                out.push(format!("test window in {} {:?}: {:?}", class_of(h), h.0, probe_host(h)));
            }
        }
        out.push(format!("chosen: {:?}", pick_host(progman).0));
    }
    let path = data_dir().join("diagnose.txt");
    let text = out.join("\r\n");
    let _ = std::fs::write(&path, &text);
    // Show it in Notepad (no dialog of our own).
    let _ = std::process::Command::new("notepad.exe").arg(bounds_core::integration::path_for_others(&path)).spawn();
}

thread_local! {
    /// The Program Manager that has made its wallpaper layer.
    static LAYER_OF: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

/// Ask Program Manager to show the wallpaper in a layer of its own, under the icons. Without it there is nothing
/// behind the bounds that they could let through, and they come out solid. A new Explorer has to be asked again.
fn ask_for_wallpaper_layer(progman: HWND) {
    if progman.is_invalid() || LAYER_OF.with(|l| l.get()) == progman {
        return;
    }
    let answered = unsafe { SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None) }.0 != 0;
    log(&format!("desktop: asked {:?} for a wallpaper layer: {}", progman.0, if answered { "done" } else { "no answer yet" }));
    if answered {
        LAYER_OF.with(|l| l.set(progman));
    }
}

fn decide_renderer(parent: HWND) {
    let noredir = unsafe { GetWindowLongW(parent, GWL_EXSTYLE) } & 0x0020_0000 != 0;
    let on = (noredir || std::env::var_os("BOUNDS_FORCE_DCOMP").is_some()) && comp::available();
    USE_COMP.store(on, Ordering::Relaxed);
    log(&format!("renderer: {}", if on { "DirectComposition" } else { "layered window" }));
}
thread_local! {
    static BG_ONLY: Cell<bool> = const { Cell::new(false) };
    /// Icons to put on a bound's picture once its see-through background is worked out, so their
    /// soft edges and shadows keep their own transparency: (icon handle, x, y, size).
    static ICON_JOBS: RefCell<Vec<(Picture, i32, i32, i32)>> = const { RefCell::new(Vec::new()) };
    /// Where item highlights (selection, hover) were drawn: they are solid, but the names on them still get their shadow.
    static HL_RECTS: RefCell<Vec<RECT>> = const { RefCell::new(Vec::new()) };
    /// Icons whose names show in full, as Explorer does for the ones you have selected, and keeps
    /// doing after you click empty desktop (the highlight goes, the full name stays) until you
    /// click another icon: (bound window, item name).
    static EXPAND: RefCell<Vec<(isize, String)>> = const { RefCell::new(Vec::new()) };
    /// Item names that get a soft drop shadow: (text, where, DrawText flags, font).
    static LABEL_JOBS: RefCell<Vec<(String, RECT, u32, isize)>> = const { RefCell::new(Vec::new()) };
    /// Icons as premultiplied pixels at a size: (handle, size) -> pixels.
    static ICON_CACHE: RefCell<std::collections::HashMap<(isize, i32), std::rc::Rc<Vec<u32>>>> = RefCell::new(std::collections::HashMap::new());
    static SURF: RefCell<std::collections::HashMap<isize, (HDC, HBITMAP, i32, i32)>> = RefCell::new(std::collections::HashMap::new());
    static PENDING: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
}

/// Ask for a redraw of a bound (coalesced; done on the next message loop turn).
fn invalidate(hwnd: HWND) {
    let first = PENDING.with(|p| p.borrow_mut().insert(hwnd.0 as isize));
    if first {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_PRESENT, WPARAM(0), LPARAM(0));
        }
    }
}

fn drop_surface(hwnd: HWND) {
    if let Some((dc, bmp, ..)) = SURF.with(|s| s.borrow_mut().remove(&(hwnd.0 as isize))) {
        unsafe {
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bmp.into());
        }
    }
}

/// The soft shadow of the item names drawn in this picture (0..255 a pixel; empty if there are none).
fn label_shadow(w: i32, h: i32) -> Vec<u8> {
    let jobs: Vec<(String, RECT, u32, isize)> = LABEL_JOBS.with(|j| std::mem::take(&mut *j.borrow_mut()));
    if jobs.is_empty() || w <= 0 || h <= 0 {
        return vec![];
    }
    let n = (w * h) as usize;
    let mut mask = vec![0u8; n];
    unsafe {
        let screen = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut::<c_void>();
        let Ok(dib) = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            ReleaseDC(None, screen);
            return vec![];
        };
        let dc = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        let old = SelectObject(dc, dib.into());
        if !bits.is_null() {
            std::ptr::write_bytes(bits as *mut u8, 0, n * 4);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, rgb(255, 255, 255));
            for (text, r, fmt, font) in jobs.iter().filter(|j| !j.0.is_empty()) {
                SelectObject(dc, HFONT(*font as *mut c_void).into());
                let mut wv: Vec<u16> = text.encode_utf16().collect();
                let mut rr = RECT { left: r.left + 1, top: r.top + 1, right: r.right + 1, bottom: r.bottom + 1 };
                DrawTextW(dc, &mut wv, &mut rr, DRAW_TEXT_FORMAT(*fmt));
            }
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts(bits as *const u32, n);
            for (m, p) in mask.iter_mut().zip(px.iter()) {
                *m = (*p & 0xFF) as u8;
            }
        }
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(dib.into());
    }
    // Blur: two passes of a 3 x 3 average.
    let (wu, hu) = (w as usize, h as usize);
    for _ in 0..2 {
        let src = mask.clone();
        for y in 1..hu.saturating_sub(1) {
            for x in 1..wu.saturating_sub(1) {
                let mut sum = 0u32;
                for dy in 0..3 {
                    for dx in 0..3 {
                        sum += src[(y + dy - 1) * wu + x + dx - 1] as u32;
                    }
                }
                mask[y * wu + x] = (sum / 9) as u8;
            }
        }
    }
    mask
}

/// Give see-through edge pixels that are much darker than the solid pixels beside them (a rim blended with black) the
/// colour of those solid neighbours. `px` is straight (not multiplied) BGRA, `a` = top byte.
fn defringe(px: &mut [u32], w: i32, h: i32) {
    let lum = |p: u32| (((p >> 16) & 0xFF) * 3 + ((p >> 8) & 0xFF) * 6 + (p & 0xFF)) / 10;
    let src = px.to_vec();
    for y in 0..h {
        for x in 0..w {
            let p = src[(y * w + x) as usize];
            let a = p >> 24;
            if a == 0 {
                continue;
            }
            // Only a partly see-through pixel can be a blended rim (a solid dark outline is the artist's, and stays).
            let edge = a < 250;
            if !edge || lum(p) > 70 {
                continue;
            }
            // The solid, brighter pixels around it.
            let (mut n, mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32, 0u32);
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w || ny >= h {
                        continue;
                    }
                    let q = src[(ny * w + nx) as usize];
                    if q >> 24 >= 250 && lum(q) > lum(p) + 60 {
                        n += 1;
                        sr += (q >> 16) & 0xFF;
                        sg += (q >> 8) & 0xFF;
                        sb += q & 0xFF;
                    }
                }
            }
            if n >= 2 {
                px[(y * w + x) as usize] = (a << 24) | ((sr / n) << 16) | ((sg / n) << 8) | (sb / n);
            }
        }
    }
}

/// An icon as `size` x `size` premultiplied BGRA pixels (taken from the icon's own alpha, or its
/// mask for an old icon; larger pictures are averaged down, which keeps edges smooth).
fn icon_pm(icon: HICON, size: i32) -> Option<std::rc::Rc<Vec<u32>>> {
    if size <= 0 || icon.is_invalid() {
        return None;
    }
    let key = (icon.0 as isize, size);
    if let Some(v) = ICON_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Some(v);
    }
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let mut bm = BITMAP::default();
        let got = GetObjectW(ii.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut c_void));
        let (sw, sh) = (bm.bmWidth, bm.bmHeight);
        let done = |ii: &ICONINFO| {
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(ii.hbmColor.into());
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(ii.hbmMask.into());
            }
        };
        if got == 0 || sw <= 0 || sh <= 0 {
            done(&ii);
            return None;
        }
        let screen = GetDC(None);
        let fetch = |hb: HBITMAP, rows: i32| -> Vec<u32> {
            let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: sw, biHeight: -rows, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
            let mut buf = vec![0u32; (sw * rows) as usize];
            GetDIBits(screen, hb, 0, rows as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
            buf
        };
        let mut src = fetch(ii.hbmColor, sh);
        if !src.iter().any(|p| p >> 24 != 0) {
            // No alpha channel: the mask says what is see-through (black = the icon).
            let mask = fetch(ii.hbmMask, sh);
            for (p, m) in src.iter_mut().zip(mask.iter()) {
                *p = (*p & 0x00FF_FFFF) | if m & 0xFF == 0 { 0xFF00_0000 } else { 0 };
            }
        }
        ReleaseDC(None, screen);
        done(&ii);
        // A dark rim: the shell enlarges small pictures and blends their edge with the black behind it, so the
        // outermost pixels of a bright shape come out dark (a "black halo" once drawn). Where an edge pixel is
        // far darker than the solid pixels next to it, it takes their colour (its own transparency is kept).
        defringe(&mut src, sw, sh);
        // Premultiply.
        for p in src.iter_mut() {
            let a = *p >> 24;
            let pm = |sh: u32| ((((*p >> sh) & 0xFF) * a + 127) / 255) << sh;
            *p = (a << 24) | pm(16) | pm(8) | pm(0);
        }
        // Some icons only come small: the shell hands them over centred in a big, mostly empty picture,
        // and they would draw tiny. Where what is drawn fills well under two thirds of the picture, the
        // empty margin is cut away (the picture is then enlarged to the size wanted, as Explorer does).
        let (mut bx0, mut by0, mut bx1, mut by1) = (sw, sh, -1, -1);
        for y in 0..sh {
            for x in 0..sw {
                if src[(y * sw + x) as usize] >> 24 > 12 {
                    bx0 = bx0.min(x);
                    bx1 = bx1.max(x);
                    by0 = by0.min(y);
                    by1 = by1.max(y);
                }
            }
        }
        let (bw, bh) = (bx1 - bx0 + 1, by1 - by0 + 1);
        let (src, sw, sh) = if bx1 >= 0 && bw >= 4 && bh >= 4 && bw * 100 < sw * 66 && bh * 100 < sh * 66 {
            // A square around the drawn part, with a little room.
            let side = (bw.max(bh) * 108 / 100).max(bw.max(bh) + 2);
            let (cx, cy) = ((bx0 + bx1 + 1) / 2, (by0 + by1 + 1) / 2);
            let (x0, y0) = (cx - side / 2, cy - side / 2);
            let mut v = vec![0u32; (side * side) as usize];
            for y in 0..side {
                for x in 0..side {
                    let (sx, sy) = (x0 + x, y0 + y);
                    if sx >= 0 && sy >= 0 && sx < sw && sy < sh {
                        v[(y * side + x) as usize] = src[(sy * sw + sx) as usize];
                    }
                }
            }
            (v, side, side)
        } else {
            (src, sw, sh)
        };
        // To the size wanted: smaller pictures are enlarged by pixels, with smoothed seams; larger ones are shrunk by
        // averaging the source pixels each new pixel covers.
        let mut out = vec![0u32; (size * size) as usize];
        if sw < size || sh < size {
            let at = |x: i32, y: i32| src[(y.clamp(0, sh - 1) * sw + x.clamp(0, sw - 1)) as usize];
            for dy in 0..size {
                for dx in 0..size {
                    let fx = ((dx as f32 + 0.5) * sw as f32 / size as f32 - 0.5).max(0.0);
                    let fy = ((dy as f32 + 0.5) * sh as f32 / size as f32 - 0.5).max(0.0);
                    let (x0, y0) = (fx.floor() as i32, fy.floor() as i32);
                    // Pixel scaling: every source pixel stays a solid block, and only the one-pixel seam between two
                    // blocks is smoothed (the blend is squeezed to one new pixel wide), so the picture stays crisp.
                    let (kx, ky) = (size as f32 / sw as f32, size as f32 / sh as f32);
                    let sharp = |t: f32, k: f32| ((t - 0.5) * k + 0.5).clamp(0.0, 1.0);
                    let (tx, ty) = (sharp(fx - x0 as f32, kx), sharp(fy - y0 as f32, ky));
                    let mut c = [0f32; 4];
                    for (ox, oy, wgt) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
                        let p = at(x0 + ox, y0 + oy);
                        c[0] += (p >> 24) as f32 * wgt;
                        c[1] += ((p >> 16) & 0xFF) as f32 * wgt;
                        c[2] += ((p >> 8) & 0xFF) as f32 * wgt;
                        c[3] += (p & 0xFF) as f32 * wgt;
                    }
                    let q = |v: f32| v.round().clamp(0.0, 255.0) as u32;
                    out[(dy * size + dx) as usize] = (q(c[0]) << 24) | (q(c[1]) << 16) | (q(c[2]) << 8) | q(c[3]);
                }
            }
        } else {
        for dy in 0..size {
            for dx in 0..size {
                let (x0, x1) = ((dx * sw / size).min(sw - 1), (((dx + 1) * sw + size - 1) / size).clamp(1, sw));
                let (y0, y1) = ((dy * sh / size).min(sh - 1), (((dy + 1) * sh + size - 1) / size).clamp(1, sh));
                let (x1, y1) = (x1.max(x0 + 1), y1.max(y0 + 1));
                let mut acc = [0u32; 4];
                let mut n = 0u32;
                for sy in y0..y1.min(sh) {
                    for sx in x0..x1.min(sw) {
                        let p = src[(sy * sw + sx) as usize];
                        acc[0] += p >> 24;
                        acc[1] += (p >> 16) & 0xFF;
                        acc[2] += (p >> 8) & 0xFF;
                        acc[3] += p & 0xFF;
                        n += 1;
                    }
                }
                if n > 0 {
                    out[(dy * size + dx) as usize] = ((acc[0] / n) << 24) | ((acc[1] / n) << 16) | ((acc[2] / n) << 8) | (acc[3] / n);
                }
            }
        }
        }
        let rc = std::rc::Rc::new(out);
        ICON_CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() > 600 {
                c.clear();
            }
            c.insert(key, rc.clone());
        });
        Some(rc)
    }
}

fn push_surface(hwnd: HWND, dc: HDC, w: i32, h: i32) {
    unsafe {
        let screen = GetDC(None);
        let own = WIN_OP.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()).unwrap_or(1.0);
        let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: (FADE.load(Ordering::Relaxed).min(255) as f32 * own) as u8, AlphaFormat: 1 };
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        if let Err(e) = UpdateLayeredWindow(hwnd, Some(screen), None, Some(&size), Some(dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA) {
            log(&format!("UpdateLayeredWindow failed: {e}"));
        }
        ReleaseDC(None, screen);
    }
}

thread_local! { static WIN_OP: RefCell<std::collections::HashMap<isize, f32>> = RefCell::new(std::collections::HashMap::new()); }

/// One bound's own strength (0 to 1), on top of the whole-desktop fade.
fn set_window_opacity(h: HWND, v: f32) {
    let v = v.clamp(0.0, 1.0);
    WIN_OP.with(|m| {
        if v >= 1.0 {
            m.borrow_mut().remove(&(h.0 as isize));
        } else {
            m.borrow_mut().insert(h.0 as isize, v);
        }
    });
    if use_comp() {
        comp::set_opacity(h, v);
    } else if let Some((dc, w, hh)) = SURF.with(|s| s.borrow().get(&(h.0 as isize)).map(|v| (v.0, v.2, v.3))) {
        push_surface(h, dc, w, hh);
    }
}

/// Whole-desktop fade (quick hide): re-show every bound's last picture at a new strength.
fn set_fade(v: u32) {
    FADE.store(v.min(255), Ordering::Relaxed);
    comp::fade(v.min(255) as f32 / 255.0);
    let all: Vec<(isize, HDC, i32, i32)> = SURF.with(|s| s.borrow().iter().map(|(k, v)| (*k, v.0, v.2, v.3)).collect());
    for (k, dc, w, h) in all {
        push_surface(HWND(k as *mut c_void), dc, w, h);
    }
}

/// Draw a bound into a picture with per-pixel opacity: the background has the theme's
/// transparency, everything drawn on it (icons, text, highlights, outline) stays fully solid.
/// A bound's picture with per-pixel opacity (premultiplied BGRA): a DC holding it, its bitmap and
/// its pixels. The background has the theme's transparency; everything drawn on it stays solid.
unsafe fn compose(hwnd: HWND, cr: &RECT) -> Option<(HDC, HBITMAP, *mut u32)> {
    unsafe {
        let (w, h) = (cr.right, cr.bottom);
        if w <= 0 || h <= 0 {
            return None;
        }
        let (a_body, a_band, title_h, band, radius, bt) = app(|a| {
            let wi = win_index(a, hwnd)?;
            let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
            let st = style_of(a, &leader.theme);
            let title_h = lay(hwnd, cr, false, native::spacing(), a.icon_px).title_h;
            let band = !st.band_on_hover || a.wins[wi].hover_win || st.keep_hover;
            // (A note is solid while it is written: the text box on it is, and its edges would stand out.)
            let body = if matches!(a.wins[wi].edit, Some((_, EditKind::Note(_)))) { 255 } else { st.alpha.max(2) };
            Some((body, st.band_alpha.max(2), title_h, band, st.radius, body_top_a(a, hwnd, cr)))
        })
        .flatten()?;
        let screen = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let (mut b1, mut b0) = (std::ptr::null_mut::<c_void>(), std::ptr::null_mut::<c_void>());
        let d1 = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut b1, None, 0).unwrap_or_default();
        let d0 = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut b0, None, 0).unwrap_or_default();
        if d1.is_invalid() || d0.is_invalid() || b1.is_null() || b0.is_null() {
            ReleaseDC(None, screen);
            return None;
        }
        let (m1, m0) = (CreateCompatibleDC(Some(screen)), CreateCompatibleDC(Some(screen)));
        ReleaseDC(None, screen);
        SelectObject(m1, d1.into());
        let o0 = SelectObject(m0, d0.into());
        ICON_JOBS.with(|j| j.borrow_mut().clear());
        LABEL_JOBS.with(|j| j.borrow_mut().clear());
        HL_RECTS.with(|j| j.borrow_mut().clear());
        TAB_NOW.with(|c| c.set(now_ms()));
        render(hwnd, m1, cr);
        BG_ONLY.with(|b| b.set(true));
        render(hwnd, m0, cr);
        BG_ONLY.with(|b| b.set(false));
        let _ = GdiFlush();
        let n = (w * h) as usize;
        let p1 = std::slice::from_raw_parts_mut(b1 as *mut u32, n);
        let p0 = std::slice::from_raw_parts(b0 as *const u32, n);
        // A light, soft, black shadow under the item names: their shapes, nudged down-right and blurred.
        let shadow = label_shadow(w, h);
        // Pixels of item highlights: solid like the icons, though they are the same in both pictures.
        let mut hl = vec![false; n];
        for r in HL_RECTS.with(|j| std::mem::take(&mut *j.borrow_mut())) {
            for y in r.top.max(0)..r.bottom.min(h) {
                for x in r.left.max(0)..r.right.min(w) {
                    hl[(y * w + x) as usize] = true;
                }
            }
        }
        // A picture border keeps its own see-through parts: what is under it is the bound's background.
        let border = border::inside_pixels(hwnd, w, h);
        for y in 0..h as usize {
            let surf = if band && (y as i32) < title_h { a_band } else { a_body } as u32;
            for x in 0..w as usize {
                let i = y * w as usize + x;
                let c = p1[i];
                let bg = (c ^ p0[i]) & 0x00FF_FFFF == 0;
                let solid = !bg || hl[i];
                let f = if solid { 0 } else { border.as_ref().map(|p| p.px[i]).unwrap_or(0) };
                let fa = f >> 24;
                let a0 = if solid { 255 } else { fa + surf * (255 - fa) / 255 };
                let (mut a, mut keep) = (a0, 255u32);
                if bg && !shadow.is_empty() && shadow[i] > 0 {
                    // Thin strokes blur to a faint haze, so the blurred shape is boosted a little: about as
                    // dark as Windows' own icon names have, fading out over a couple of pixels.
                    let k = (shadow[i] as u32 * 5 / 2).min(200);
                    keep = 255 - k;
                    a = (a0 * keep + 255 * k) / 255;
                }
                let pm = |sh: u32| {
                    let v = (c >> sh) & 0xFF;
                    let v = if fa == 0 {
                        (v * a0 + 127) / 255
                    } else {
                        // The picture as it is, and the background showing through it at its own strength.
                        let p = (f >> sh) & 0xFF;
                        (p + (v.saturating_sub(p) * surf + 127) / 255).min(a0)
                    };
                    ((v * keep + 127) / 255) << sh
                };
                p1[i] = (a << 24) | pm(16) | pm(8) | pm(0);
            }
        }
        // Icons last, with their own transparency (their soft edges blend with what is behind the bound).
        let jobs: Vec<(Picture, i32, i32, i32)> = ICON_JOBS.with(|j| std::mem::take(&mut *j.borrow_mut()));
        for (picture, ix, iy, size) in jobs {
            let icon = if let Picture::Icon(h) = picture { icon_pm(HICON(h as *mut c_void), size) } else { None };
            let px: &[u32] = match (&picture, &icon) {
                (Picture::Thumb(p), _) => p,
                (_, Some(p)) => p,
                _ => continue,
            };
            for ry in 0..size {
                let y = iy + ry;
                if y < title_h || y >= h {
                    continue;
                }
                for rx in 0..size {
                    let x = ix + rx;
                    if x < 0 || x >= w {
                        continue;
                    }
                    let sp = px[(ry * size + rx) as usize];
                    let a = sp >> 24;
                    if a == 0 {
                        continue;
                    }
                    let i = y as usize * w as usize + x as usize;
                    let dp = p1[i];
                    let mix = |sh: u32| ((((sp >> sh) & 0xFF) + ((dp >> sh) & 0xFF) * (255 - a) / 255).min(255)) << sh;
                    p1[i] = mix(24) | mix(16) | mix(8) | mix(0);
                }
            }
        }
        // The strip for a hidden title bar is empty: nothing there, not even the body's colour.
        if bt > 0 {
            for px in p1.iter_mut().take((bt as usize * w as usize).min(n)) {
                *px = 0;
            }
        }
        // A drop-down carries its label at the bottom: swap the title bar and the body.
        if bt == 0 && is_flipped(hwnd) && h > title_h + 2 {
            let (th, wu) = (title_h as usize, w as usize);
            let head: Vec<u32> = p1[..th * wu].to_vec();
            p1.copy_within(th * wu..n, 0);
            p1[n - th * wu..n].copy_from_slice(&head);
        }
        SelectObject(m0, o0);
        let _ = DeleteDC(m0);
        let _ = DeleteObject(d0.into());
        // Round the corners in the picture itself (a composition visual ignores the window region).
        let rad = radius * dpi_of(hwnd) / 96 / 2;
        if rad > 0 {
            let (wu, hu) = (w as usize, h as usize);
            for cy in 0..(rad as usize).min(hu) {
                for cx in 0..(rad as usize).min(wu) {
                    let dx = rad as f32 - cx as f32 - 0.5;
                    let dy = rad as f32 - cy as f32 - 0.5;
                    let d = (dx * dx + dy * dy).sqrt() - rad as f32;
                    if d > -1.0 {
                        let keep = (-d).clamp(0.0, 1.0);
                        let bty = bt.max(0) as usize;
                        for (x, y) in [(cx, bty + cy), (wu - 1 - cx, bty + cy), (cx, hu - 1 - cy), (wu - 1 - cx, hu - 1 - cy)] {
                            if y >= hu {
                                continue;
                            }
                            let i = y * wu + x;
                            let c = p1[i];
                            let sc = |sh: u32| ((((c >> sh) & 0xFF) as f32 * keep) as u32) << sh;
                            p1[i] = sc(24) | sc(16) | sc(8) | sc(0);
                        }
                    }
                }
            }
        }
        Some((m1, d1, b1 as *mut u32))
    }
}

/// Draw a bound and show it (composition visual, or per-pixel layered window).
fn present(hwnd: HWND) {
    PENDING.with(|p| p.borrow_mut().remove(&(hwnd.0 as isize)));
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        update_flip(hwnd);
        sync_shape(hwnd);
        let cr = client(hwnd);
        // A rolled-up bound that is open or on the move is drawn once at its full size.
        if let Some(full) = full_picture_height(hwnd) {
            present_full(hwnd, cr, full.max(cr.bottom));
            deco_update(hwnd);
            return;
        }
        PICTURE.with(|p| p.borrow_mut().remove(&(hwnd.0 as isize)));
        comp::unreveal(hwnd);
        let (w, h) = (cr.right, cr.bottom);
        let Some((m1, d1, bits)) = compose(hwnd, &cr) else { return };
        if use_comp() && comp::show(hwnd, std::slice::from_raw_parts(bits, (w * h) as usize), w, h) {
            let _ = DeleteDC(m1);
            let _ = DeleteObject(d1.into());
        } else {
            push_surface(hwnd, m1, w, h);
            drop_surface(hwnd);
            SURF.with(|s| s.borrow_mut().insert(hwnd.0 as isize, (m1, d1, w, h)));
        }
    }
    deco_update(hwnd);
}

/// The open height of a rolled-up bound that is opening, open or closing under the pointer (only where
/// composition draws the bounds: elsewhere each frame is drawn as it comes).
fn full_picture_height(hwnd: HWND) -> Option<i32> {
    if !use_comp() {
        return None;
    }
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let rolled = a.data.iter().any(|d| d.id == w.group && d.rolled);
        (rolled && (w.reveal > 0.0 || w.reveal_to > 0.0)).then_some(w.full_h)
    })
    .flatten()
}

thread_local! {
    /// The windows whose full open picture is up: (width, height) it was drawn at.
    static PICTURE: RefCell<std::collections::HashMap<isize, (i32, i32)>> = RefCell::new(std::collections::HashMap::new());
}

/// Is the picture on screen already good for the window's present size? Then a resize or a repaint
/// request (every step of the motion causes both) must not draw it again.
fn picture_current(hwnd: HWND) -> bool {
    if full_picture_height(hwnd).is_none() {
        return false;
    }
    let cr = client(hwnd);
    PICTURE.with(|p| p.borrow().get(&(hwnd.0 as isize)).is_some_and(|&(w, h)| w == cr.right && cr.bottom <= h))
}

/// The radius of a bound's corners in pixels, as the picture draws them.
fn corner_px(hwnd: HWND) -> i32 {
    let radius = app(|a| {
        let wi = win_index(a, hwnd)?;
        let g = a.wins[wi].group;
        a.data.iter().find(|d| d.id == g).map(|d| style_of(a, &d.theme).radius)
    })
    .flatten()
    .unwrap_or(12);
    radius * dpi_of(hwnd) / 96 / 2
}

/// Draw a bound at `full` height and show as much of it as its window is tall now. A drop-down's title
/// bar, which sits on the bottom edge, goes up as a picture of its own so it can ride that edge.
fn present_full(hwnd: HWND, cr: RECT, full: i32) {
    unsafe {
        let whole = RECT { left: 0, top: 0, right: cr.right, bottom: full };
        let Some((m1, d1, bits)) = compose(hwnd, &whole) else { return };
        let (w, h) = (whole.right, whole.bottom);
        let px = std::slice::from_raw_parts(bits, (w * h) as usize);
        let cell = native::spacing();
        let title = app(|a| lay(hwnd, &whole, false, cell, a.icon_px).title_h).unwrap_or(0);
        let bar = if is_flipped(hwnd) && h > title + 2 { title } else { 0 };
        comp::unreveal(hwnd);
        if bar > 0 {
            comp::footer(hwnd, &px[((h - bar) * w) as usize..], w, bar);
        }
        comp::reveal(hwnd, w, cr.bottom, corner_px(hwnd), false);
        if comp::show(hwnd, &px[..((h - bar) * w) as usize], w, h - bar) {
            PICTURE.with(|p| p.borrow_mut().insert(hwnd.0 as isize, (w, h)));
        }
        let _ = DeleteDC(m1);
        let _ = DeleteObject(d1.into());
    }
}

/// Is there still such a window? (Explorer takes those on the desktop with it when it stops.)
fn alive(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() }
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

// A bound resting against the top of the screen is a drop-down: it rolls up to its bar, opens
// downwards and carries its label (title bar) at the bottom, as the leading edge. Everything is
// still laid out with the title bar on top; the picture is cut in two and the halves swapped on
// the way out, and pointer positions are swapped back on the way in (so text is never mirrored).
thread_local! { static FLIP: RefCell<std::collections::HashMap<isize, bool>> = RefCell::new(std::collections::HashMap::new()); }

/// Is the bound resting on the top of its screen? (`bare`: rows at its top that are empty.)
fn docked_at_top(hwnd: HWND, bare: i32) -> bool {
    let r = rect_in_parent(hwnd);
    unsafe {
        let mut o = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
        let sr = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y };
        let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(mon, &mut mi).as_bool() && sr.top + bare <= mi.rcWork.top + 24 * dpi_of(hwnd) / 96
    }
}

/// Work out (and remember) whether this bound shows its label at the bottom right now.
fn update_flip(hwnd: HWND) {
    let wanted = app(|a| {
        let wi = win_index(a, hwnd)?;
        let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
        Some(leader.rolled || leader.keep_open)
    })
    .flatten()
    .unwrap_or(false);
    let on = wanted && docked_at_top(hwnd, 0);
    FLIP.with(|m| m.borrow_mut().insert(hwnd.0 as isize, on));
}

fn is_flipped(hwnd: HWND) -> bool {
    FLIP.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied().unwrap_or(false))
}

fn head_px(hwnd: HWND) -> i32 {
    header96(hwnd) * dpi_of(hwnd) / 96
}

/// A y shown in the window -> the y in the title-bar-on-top layout.
fn int_y(hwnd: HWND, y: i32) -> i32 {
    if !is_flipped(hwnd) {
        return y;
    }
    let (h, th) = (client(hwnd).bottom, head_px(hwnd));
    if h <= th + 2 {
        y
    } else if y < h - th {
        y + th
    } else {
        y - (h - th)
    }
}

/// The y in the title-bar-on-top layout -> where it is shown.
fn disp_y(hwnd: HWND, y: i32) -> i32 {
    if !is_flipped(hwnd) {
        return y;
    }
    let (h, th) = (client(hwnd).bottom, head_px(hwnd));
    if h <= th + 2 {
        y
    } else if y >= th {
        y - th
    } else {
        y + (h - th)
    }
}

// ---------------------------------------------------------------- layout

struct Lay {
    s: i32,
    w: i32,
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
    /// The width each tab's name asks for, as last drawn.
    tabs: Vec<i32>,
}

/// What a bound's theme says about its title bar (at 100% scaling): its height, and how far in from the left and
/// right the buttons stay.
#[derive(Clone, Copy)]
struct Head {
    h: i32,
    ends: [i32; 2],
}

impl Style {
    fn head(&self) -> Head {
        Head { h: self.header, ends: self.buttons_in }
    }
}

// By window: the width each tab's name asks for. Drawing measures them; everything else (what is under the
// pointer, where a dragged tab lands) then finds the tabs where they were drawn.
thread_local! { static TAB_WANTS: RefCell<std::collections::HashMap<isize, Vec<i32>>> = RefCell::new(std::collections::HashMap::new()); }

thread_local! { static HEADS: RefCell<std::collections::HashMap<isize, Head>> = RefCell::new(std::collections::HashMap::new()); }

/// Title bar height (at 100% scaling) for a bound window.
fn header96(hwnd: HWND) -> i32 {
    HEADS.with(|h| h.borrow().get(&(hwnd.0 as isize)).map(|h| h.h)).unwrap_or(28)
}

/// How far in the title bar's buttons stay on a bound `w` wide. A narrow one has them nearer its edges, so that
/// there is always room for a name between them.
fn button_ends(ends: [i32; 2], w: i32, dpi: i32) -> [i32; 2] {
    let ends = ends.map(|v| v.max(0) * dpi / 96);
    let (both, room) = (ends[0] + ends[1], (w - 120 * dpi / 96).max(0));
    if both <= room { ends } else { ends.map(|v| v * room / both) }
}

fn lay(hwnd: HWND, cr: &RECT, portal: bool, cell: (i32, i32), icon_px: i32) -> Lay {
    let dpi = dpi_of(hwnd);
    let s = |v: i32| v * dpi / 96;
    let title_h = s(header96(hwnd));
    let b = s(4);
    // The desktop's icon cell is in its own scaling; follow this monitor's.
    let nd = native::dpi().max(1);
    let cell = (cell.0 * dpi / nd, cell.1 * dpi / nd);
    let ends = HEADS.with(|h| h.borrow().get(&(hwnd.0 as isize)).map(|h| h.ends)).unwrap_or_default();
    let [from, to] = button_ends(ends, cr.right, dpi);
    let ham = RECT { left: from + b, top: b, right: from + b + s(22), bottom: title_h - b };
    let close = RECT { left: cr.right - to - b - s(22), top: b, right: cr.right - to - b, bottom: title_h - b };
    let up = if portal { RECT { left: ham.right + s(2), top: b, right: ham.right + s(2) + s(22), bottom: title_h - b } } else { RECT::default() };
    let left = if portal { up.right } else { ham.right } + s(6);
    let strip = RECT { left, top: 0, right: close.left - s(6), bottom: title_h };
    Lay { s: dpi, w: cr.right, title_h, pad: s(6), ham, close, up, strip, cw: cell.0, ch: cell.1, icon: icon_px * dpi / 96, grip: s(6), sb: s(10), tabs: TAB_WANTS.with(|t| t.borrow().get(&(hwnd.0 as isize)).cloned()).unwrap_or_default() }
}

/// Share `room` between tabs that ask for `wants`. All are as wide as each other, `cap` at most, while every name
/// fits; otherwise the short names give up what they do not need, and the longest ones are cut only when even that
/// is not enough.
fn share_tabs(room: i32, cap: i32, wants: &[i32]) -> Vec<i32> {
    let most = |fits: &dyn Fn(i32) -> bool| {
        // The highest level up to `room` that still fits.
        let (mut lo, mut hi) = (1, room.max(1));
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if fits(mid) { lo = mid } else { hi = mid - 1 }
        }
        lo
    };
    if wants.iter().sum::<i32>() <= room {
        let level = most(&|l| wants.iter().map(|w| (*w).max(l)).sum::<i32>() <= room).min(cap);
        wants.iter().map(|w| (*w).max(level)).collect()
    } else {
        let level = most(&|l| wants.iter().map(|w| (*w).min(l)).sum::<i32>() <= room);
        wants.iter().map(|w| (*w).min(level).max(1)).collect()
    }
}

fn pt_in(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn cols_of(l: &Lay, cr: &RECT) -> i32 {
    ((cr.right - 2 * l.pad) / l.cw).max(1)
}

/// A bound one row tall shows its row in the middle of the body (it looks best that way).
fn row_shift(l: &Lay, cr: &RECT) -> i32 {
    // The shift changes smoothly with the height (it fades out between one and two rows), so the
    // icons glide instead of jumping while a bound is resized or opening.
    let inner = cr.bottom - l.title_h - 2 * l.pad;
    let ch = l.ch.max(1);
    if inner <= 0 || inner >= ch * 2 {
        0
    } else if inner <= ch {
        ((inner - ch) / 2).max(-l.pad)
    } else {
        (inner - ch) / 2 * (2 * ch - inner) / ch
    }
}

/// How tall the grabbable strip at the top of a headerless bound's body is.
fn grab_h(l: &Lay) -> i32 {
    (l.s * 10 / 96).max(l.pad)
}

fn item_rect(l: &Lay, cr: &RECT, scroll: i32, i: usize) -> RECT {
    let cols = cols_of(l, cr);
    let (col, row) = (i as i32 % cols, i as i32 / cols - scroll);
    let x = l.pad + col * l.cw;
    let y = l.title_h + l.pad + row_shift(l, cr) + row * l.ch;
    RECT { left: x, top: y, right: x + l.cw, bottom: y + l.ch }
}

/// How many whole rows of icons show. (A row counts if it is a few pixels short: there is always some space below a name.)
fn rows_shown(l: &Lay, cr: &RECT) -> i32 {
    ((cr.bottom - l.title_h) / l.ch.max(1)).max(1)
}

fn max_scroll(l: &Lay, cr: &RECT, n: usize) -> i32 {
    let rows = n.div_ceil(cols_of(l, cr) as usize) as i32;
    (rows - rows_shown(l, cr)).max(0)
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

/// Where something `w` wide starts to be in the middle of the bound, or as near to it as the title bar's buttons let it.
fn centred(l: &Lay, w: i32) -> i32 {
    ((l.w - w) / 2).min(l.strip.right - w).max(l.strip.left)
}

/// The space between two tabs.
fn tab_gap(l: &Lay) -> i32 {
    if TAB_STYLE.load(Ordering::Relaxed) == 3 { l.s * 6 / 96 } else { 0 }
}

/// How much width `n` tabs have between them.
fn tabs_room(l: &Lay, n: usize) -> i32 {
    (l.strip.right - l.strip.left).max(1) - tab_gap(l) * (n.max(1) as i32 - 1)
}

/// Where a tab sits on the title bar. Every style shares this: the tabs are spread over the room
/// between the menu and close buttons (up to a sensible width) and centred in it. Flat tabs fill
/// the whole height; the others sit inside a small margin. Rounded tabs have gaps between them.
fn tab_rect(l: &Lay, n: usize, i: usize) -> RECT {
    let sc = |v: i32| v * l.s / 96;
    let style = TAB_STYLE.load(Ordering::Relaxed);
    let gap = tab_gap(l);
    let n_i = n.max(1) as i32;
    let room = tabs_room(l, n);
    let widths = share_tabs(room, sc(170), if l.tabs.len() == n { &l.tabs } else { &[] });
    // (Not drawn yet: all the same.)
    let w = (room / n_i).min(sc(170)).max(1);
    let width = |k: usize| widths.get(k).copied().unwrap_or(w);
    let total = (0..n.max(1)).map(width).sum::<i32>() + gap * (n_i - 1);
    let left0 = centred(l, total);
    // The pictured proportions of the settings page: tabs are about three quarters of the bar's height.
    // The pills (segmented, rounded) take nearly the whole bar, so their names sit comfortably inside.
    let m = (l.title_h / 20).max(1);
    let (top, bottom) = if style == 1 { (0, l.title_h - 1) } else { (m, l.title_h - m - 1) };
    let x0 = left0 + (0..i).map(|k| width(k) + gap).sum::<i32>();
    RECT { left: x0, top, right: x0 + width(i), bottom }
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

fn boundd_display_names(a: &App) -> HashSet<String> {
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

fn portal_folder(d: &BoundData, nav: &[PathBuf]) -> PathBuf {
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
        arrange(&mut items, a.data[di].order, Item::entry);
    }
    if let Some(items) = search::reloaded(a, wi, items) {
        search::put(&mut a.wins[wi], items);
    }
}

/// Re-read the desktop and every bound, then make the native icons match.
fn reload_all() {
    thumbs::follow_explorer();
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
        // Forget boundd items that no longer exist on the desktop.
        if !a.desk.is_empty() {
            let desk: Vec<String> = a.desk.iter().map(|i| i.parse.to_lowercase()).collect();
            for d in a.data.iter_mut().filter(|d| d.portal.is_empty()) {
                d.items.retain(|p| desk.contains(&p.to_lowercase()));
            }
        }
        // New arrivals go into the bound chosen for their kind.
        let sorted = sorting::sort_new(a);
        for wi in 0..a.wins.len() {
            rebuild_win_items(a, wi);
        }
        (a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>(), sorted)
    });
    if let Some((hwnds, (changed, waiting))) = hwnds {
        if changed {
            save_all();
        }
        if waiting {
            unsafe { SetTimer(Some(CTL.with(|c| c.get())), T_RELOAD, 500, None) };
        }
        native_layout(true);
        // Items just moved onto the desktop get placed once Explorer has shown them.
        let todo: Vec<(String, i32, i32, u8)> = PENDING_PLACE.with(|p| p.borrow_mut().drain(..).collect());
        if !todo.is_empty() {
            let here: Vec<String> = native::list().into_iter().map(|(n, _)| n).collect();
            let (ready, later): (Vec<_>, Vec<_>) = todo.into_iter().partition(|(n, ..)| here.contains(n));
            native::place_many(&ready.iter().map(|(n, x, y, _)| (n.clone(), *x, *y)).collect::<Vec<_>>());
            PENDING_PLACE.with(|p| p.borrow_mut().extend(later.into_iter().filter(|t| t.3 < 8).map(|(n, x, y, k)| (n, x, y, k + 1))));
        }
        raise_bounds();
        for h in hwnds {
            invalidate(h);
        }
        register_notify();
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
        let mut label = if got { icon } else { ncm.lfMessageFont };
        let mut title = ncm.lfCaptionFont;
        title.lfWeight = 600;
        title.lfQuality = ANTIALIASED_QUALITY;
        label.lfQuality = ANTIALIASED_QUALITY;
        (CreateFontIndirectW(&title), CreateFontIndirectW(&label))
    }
}

/// How long the Bounds that is already running has been up (0 if that cannot be told).
fn running_seconds() -> u64 {
    unsafe {
        FindWindowW(w!("BoundsCtl"), PCWSTR::null()).map_or(0, |ctl| age_of(ctl))
    }
}

/// How many seconds ago the program that this window belongs to was started (0 if it cannot be told).
fn age_of(hwnd: HWND) -> u64 {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let (mut made, mut ended, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(process, &mut made, &mut ended, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(process);
        let now = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        if ok { ticks(now).saturating_sub(ticks(made)) / 10_000_000 } else { 0 }
    }
}

fn main() {
    // A `bounds:` link comes from a web page or another program. So this is looked at before anything else, and only as
    // the first word: nothing in a link can be taken for one of the switches below. (The Store version may get the bare link.)
    let mut words = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned());
    if let Some(first) = words.next().filter(|w| w == "--link" || w.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("bounds:"))) {
        links::open(&if first == "--link" { words.next().unwrap_or_default() } else { first });
        return;
    }
    if std::env::args().any(|a| a == "--quit" || a == "--config") {
        unsafe {
            if let Ok(h) = FindWindowW(w!("BoundsCtl"), PCWSTR::null()) {
                let m = if std::env::args().any(|a| a == "--quit") { WM_CLOSE } else { WM_CONFIG };
                // The user just clicked something to get here: let the settings window that opens come to the front.
                let _ = AllowSetForegroundWindow(u32::MAX);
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
    // Writes what Windows says about the desktop and the places bounds could live, for troubleshooting.
    if std::env::args().any(|a| a == "--diagnose") {
        diagnose();
        return;
    }
    // Used by the demo recorder: write the quick-colour themes into the themes folder.
    if std::env::args().any(|a| a == "--make-quick-themes") {
        for (_, c) in theme::QUICK_COLOURS {
            let _ = theme::save_user(&Theme::quick(c));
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
                    bounds_core::integration::set_opens_links(false, &exe);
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
            let mut out = format!("native icon count: {}\next style: {ext:#x} (snap to grid: {}) auto-arrange: {auto}\nexplorer folder flags: {:?}\n", items.len(), ext & 0x80000 != 0, native::folder_flags());
            for (n, p) in items {
                out.push_str(&format!("  {n} @ {},{}\n", p.x, p.y));
            }
            let _ = std::fs::write(data_dir().join("list.txt"), out);
        }
        return;
    }
    // Watchdog: waits for the main process to die, then puts every icon back. After a crash it starts Bounds again.
    if let Some(pid) = args_value("--watchdog").and_then(|p| p.parse::<u32>().ok()) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let since = std::time::Instant::now();
                WaitForSingleObject(h, INFINITE);
                native::restore_all();
                let mut code = 0u32;
                if GetExitCodeProcess(h, &mut code).is_ok() && bounds_core::crash::start_again(code, since.elapsed()) {
                    log(&format!("Bounds crashed ({code:#010x}): starting it again"));
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).arg("--restart").spawn();
                    }
                }
            }
        }
        return;
    }

    unsafe {
        let mut _mx = CreateMutexW(None, true, w!("Local\\Bounds.SingleInstance")).ok();
        // After an update the old copy is still shutting down; give it a few seconds to let go.
        if std::env::args().any(|a| a == "--after-update" || a == "--restart") {
            for _ in 0..30 {
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    break;
                }
                // Let go of our own handle first, or the lock never disappears.
                if let Some(h) = _mx.take() {
                    let _ = CloseHandle(h);
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
                _mx = CreateMutexW(None, true, w!("Local\\Bounds.SingleInstance")).ok();
            }
        }
        // BOUNDS_TEST lets a throwaway test copy run next to the real one.
        if GetLastError() == ERROR_ALREADY_EXISTS && std::env::var_os("BOUNDS_TEST").is_none() && std::env::var_os("BOUNDS_MULTI").is_none() {
            // Starting Bounds again is how someone asks to see it: show the settings. (Not when the first
            // copy has only just started, as when two sign-in entries both start it.)
            if std::env::args().len() == 1 && running_seconds() > 30 {
                open_settings();
            }
            return;
        }
        update::cleanup_old();
        bounds_core::integration::refresh_store_startup();
        bounds_core::integration::refresh_installed_version();
        if std::env::var_os("BOUNDS_TEST").is_none() && std::env::var_os("BOUNDS_MULTI").is_none() {
            if let Ok(exe) = std::env::current_exe() {
                bounds_core::integration::refresh_links(&exe);
            }
        }
        // If the desktop right-click entry is on, point it (and its logo) at this copy (never from a test copy).
        if bounds_core::integration::desktop_entry() && std::env::var_os("BOUNDS_TEST").is_none() && std::env::var_os("BOUNDS_MULTI").is_none() {
            if let Ok(exe) = std::env::current_exe() {
                bounds_core::integration::set_desktop_entry(true, &exe);
            }
        }
        if let Some(tag) = update::staged_tag() {
            if update::is_newer(&tag, update::current_version()) && update::staged_path().exists() {
                if restart_to_update(&update::staged_path()).is_ok() {
                    update::clear_staged();
                    return; // the new version takes over
                }
            } else {
                update::clear_staged();
            }
        }
        let _ = OleInitialize(None);
        // Above-normal priority keeps the bounds and the mouse watcher responsive; the app is idle almost all the time.
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);

        // Anything a previous run left off-screen comes back first.
        native::restore_all();
        bounds_core::crash::install("Bounds");
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            native::restore_all();
            default_hook(i);
        }));
        let mut watchdog = std::env::current_exe().ok().and_then(|exe| std::process::Command::new(exe).args(["--watchdog", &std::process::id().to_string()]).creation_flags(0x0800_0008).spawn().ok());

        // Started at sign-in, Bounds can be up before Explorer has made the desktop (then there is no
        // window to put the bounds in) or while the displays are still being set up: wait for the
        // desktop and its icons to exist and settle.
        wait_for_desktop();
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();
        ask_for_wallpaper_layer(progman);
        // The bounds live in the window that holds the icons (Program Manager, or on older Windows
        // a WorkerW): anywhere else they would be hidden behind it.
        let host = pick_host(progman);
        log(&format!("desktop: bounds go in {} ({:?}); Program Manager is {:?}", class_of(host), host.0, progman.0));
        PARENT.with(|p| p.set(host));

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        // Test aid: BOUNDS_TEST_PARENT=1 hosts the bounds in a plain top-most window instead of the
        // desktop, so a test can capture exactly how they draw.
        if std::env::var_os("BOUNDS_TEST_PARENT").is_some() {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(deco_proc), hInstance: hinst, hbrBackground: CreateSolidBrush(rgb(0x2a, 0x7a, 0x4a)), lpszClassName: w!("BoundsTestDesk"), ..Default::default() });
            let t = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | if std::env::var_os("BOUNDS_TEST_NOREDIR").is_some() { WINDOW_EX_STYLE(0x0020_0000) } else { WINDOW_EX_STYLE(0) }, w!("BoundsTestDesk"), w!("Bounds test desk"), WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN, 100, 100, 900, 520, None, None, Some(hinst), None).unwrap_or_default();
            PARENT.with(|p| p.set(t));
        }
        decide_renderer(PARENT.with(|p| p.get()));
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(bound_proc), hInstance: hinst, hCursor: cursor, lpszClassName: w!("BoundsPanel"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ctl_proc), hInstance: hinst, lpszClassName: w!("BoundsCtl"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(tip_proc), hInstance: hinst, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("BoundsTip"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(pop_proc), hInstance: hinst, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("BoundsPop"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(preview_proc), hInstance: hinst, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("BoundsPreview"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(deco_proc), hInstance: hinst, hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), lpszClassName: w!("BoundsDeco"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(edit_host_proc), hInstance: hinst, lpszClassName: w!("BoundsEditHost"), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(band_proc), hInstance: hinst, lpszClassName: w!("BoundsBand"), ..Default::default() });
        TASKBAR_MSG.with(|t| t.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

        let ctl = CreateWindowExW(WS_EX_TOOLWINDOW, w!("BoundsCtl"), w!("Bounds"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None).unwrap_or_default();
        CTL.with(|c| c.set(ctl));
        CTL_RAW.store(ctl.0 as isize, Ordering::Relaxed);
        apply_settings();
        if let Some(ms) = std::env::var("BOUNDS_TAB_ANIM_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
            TAB_ANIM_LEN.store(ms, Ordering::Relaxed);
        }
        TEST_INPUT.store(std::env::var_os("BOUNDS_TEST").is_some(), Ordering::Relaxed);
        hover_watch();
        SetTimer(Some(ctl), T_FIRSTRUN, 2500, None);
        SetTimer(Some(ctl), T_GUARD, 500, None);
        start_mouse_watcher();

        let (title_font, label_font) = system_fonts(dpi_of(ctl).max(96) as u32);
        let mons = layouts::monitors();
        CUR_SIG.with(|c| *c.borrow_mut() = layouts::geom_key(&mons));
        PREV_MONS.with(|p| *p.borrow_mut() = mons.clone());
        // The layout for the monitors that are here now: the one remembered for them, or the nearest
        // remembered one carried over. (Never a reset to the corner: that destroyed layouts when the
        // monitors were still being set up.)
        let from = layouts::header_mons(&model::load_text().unwrap_or_default());
        let (mut data, how) = layout_for(&mons, &from, model::load());
        log(&format!("start: monitors {} -> bounds layout {how}", layouts::geom_key(&mons)));
        let next_id = data.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        keep_on_monitors(&mut data, &mons);
        model::regroup(&mut data);
        DERIVED_BASE.with(|d| {
            let mut d = d.borrow_mut();
            if d.is_some() {
                *d = Some(layout_fingerprint(&data));
            }
        });
        theme::install_pictures();
        APP.with(|a| {
            *a.borrow_mut() = Some(App { data, wins: vec![], desk: vec![], title_font, label_font, fonts: vec![], themes: theme::load_all(), max_dpi: 96, icon_px: desktop_icon_px(), quick_hidden: false, next_id });
        });
        app(rebuild_fonts);
        // The very first start: keep the desktop exactly as it was, before Bounds moves a single icon.
        {
            let st = settings::load();
            // (A test copy skips it, unless BOUNDS_FIRST_SNAPSHOT asks to exercise it.)
            let test_copy = std::env::var_os("BOUNDS_MULTI").is_some() || std::env::var_os("BOUNDS_TEST").is_some();
            if !st.welcomed && !st.first_snapshot && (!test_copy || std::env::var_os("BOUNDS_FIRST_SNAPSHOT").is_some()) {
                save_layout(layouts::Kind::Manual, Some("Before Bounds".to_string()));
                settings::update(|s| s.first_snapshot = true);
            }
        }
        let group_ids: Vec<u32> = app(|a| a.data.iter().filter(|d| d.tab == 0).map(|d| d.id).collect()).unwrap_or_default();
        app(|a| {
            for g in group_ids {
                ensure_window(a, g);
            }
        });
        reload_all();
        widgets::wake();
        // (PCs that stay half awake while they sleep tell only those that ask when they are back.)
        let _ = RegisterSuspendResumeNotification(HANDLE(ctl.0), DEVICE_NOTIFY_WINDOW_HANDLE);

        // Daily autosave: a first check shortly after start, then every hour.
        SetTimer(Some(ctl), T_AUTOSAVE_FIRST, 20_000, None);
        SetTimer(Some(ctl), T_AUTOSAVE, 3_600_000, None);
        SetTimer(Some(ctl), T_UPDATE_FIRST, 6_000, None);
        SetTimer(Some(ctl), T_UPDATE, 86_400_000, None);
        let _ = RegisterHotKey(Some(ctl), HK_QUICKHIDE, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'H' as u32);
        keys::register(ctl);
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(ctl));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        notes::save_open_notes();
        search::end_all();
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
        let _ = UnregisterHotKey(Some(ctl), keys::HK_GO);
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(ctl));
        OleUninitialize();
        // Everything is saved and put back. End here: when `main` returns, what the thread still holds is let go in no
        // set order, and a window that goes then asks for something that is gone already.
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_tabs_give_long_names_their_room() {
        // Every name fits in an equal share: all the same, and never wider than the cap.
        assert_eq!(share_tabs(300, 170, &[60, 40, 100]), [100, 100, 100]);
        assert_eq!(share_tabs(900, 170, &[60, 40, 100]), [170, 170, 170]);
        // One long name: the others keep an equal share of what is left.
        assert_eq!(share_tabs(240, 170, &[120, 40, 50]), [120, 60, 60]);
        assert_eq!(share_tabs(900, 170, &[250, 40, 50]), [250, 170, 170]);
        // Too much for the bar: only the longest are cut, to the same length.
        assert_eq!(share_tabs(200, 170, &[150, 40, 130]), [80, 40, 80]);
        for room in 1..400 {
            let w = share_tabs(room, 170, &[90, 30, 200, 61]);
            assert!(w.iter().sum::<i32>() <= room.max(4) && w.iter().all(|v| *v > 0), "{room}: {w:?}");
        }
        assert!(share_tabs(100, 170, &[]).is_empty());
    }

    /// A 256 x 256 icon picture with only a 20 x 20 glyph in the middle (what the shell hands over for an
    /// icon that only comes small), made into an icon.
    fn small_glyph_icon() -> HICON {
        unsafe {
            let n = 256;
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: n, biHeight: -n, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut::<c_void>();
            let screen = GetDC(None);
            let color = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (n * n) as usize);
            for y in 118..138 {
                for x in 118..138 {
                    px[(y * n + x) as usize] = 0xFF30_90E0;
                }
            }
            let mask = CreateBitmap(n, n, 1, 1, None);
            let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            let icon = CreateIconIndirect(&ii).unwrap();
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            ReleaseDC(None, screen);
            icon
        }
    }

    /// Probe: are the pixels the shell's image list icons hand over already multiplied by their alpha?
    /// The tray showed Windows' blank icon in 0.3.0 and 0.3.1: the wrong resource number was asked for.
    /// Clearing a bound's name in the settings used to stop Bounds: DrawText reads from the (missing) text.
    #[test]
    fn a_bound_without_a_title_can_be_drawn() {
        unsafe {
            let dc = CreateCompatibleDC(None);
            for shadow in [false, true] {
                let mut r = RECT { left: 0, top: 0, right: 120, bottom: 27 };
                paint::text_at(dc, "", &mut r, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX, rgb(1, 2, 3), shadow);
                assert_eq!((r.left, r.right), (0, 120));
            }
            let _ = DeleteDC(dc);
        }
    }

    #[test]
    fn the_tray_icon_is_the_logo() {
        let blank = unsafe { LoadIconW(None, IDI_APPLICATION).unwrap() };
        assert_ne!(logo_icon(), blank);
    }

    #[test]
    #[ignore]
    fn probe_shell_icon_alpha() {
        unsafe {
            for path in ["C:\\Windows\\System32\\notepad.exe", "C:\\Windows\\explorer.exe", "C:\\Windows"] {
                let wp = wide(path);
                let mut sfi = SHFILEINFOW::default();
                SHGetFileInfoW(PCWSTR(wp.as_ptr()), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX);
                let il = SHGetImageList::<IImageList>(SHIL_EXTRALARGE as i32).unwrap();
                let icon = il.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0).unwrap();
                let mut ii = ICONINFO::default();
                GetIconInfo(icon, &mut ii).unwrap();
                let mut bm = BITMAP::default();
                GetObjectW(ii.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut c_void));
                let (sw, sh) = (bm.bmWidth, bm.bmHeight);
                let screen = GetDC(None);
                let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: sw, biHeight: -sh, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
                let mut buf = vec![0u32; (sw * sh) as usize];
                GetDIBits(screen, ii.hbmColor, 0, sh as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
                let (mut semi, mut over, mut zero_rgb_semi) = (0, 0, 0);
                for p in &buf {
                    let a = p >> 24;
                    if a > 0 && a < 255 {
                        semi += 1;
                        let m = ((p >> 16) & 0xFF).max((p >> 8) & 0xFF).max(p & 0xFF);
                        if m > a + 1 {
                            over += 1;
                        }
                        if m == 0 {
                            zero_rgb_semi += 1;
                        }
                    }
                }
                eprintln!("{path}: {sw}x{sh} semi-transparent {semi}, with a colour above its alpha (so NOT premultiplied) {over}, black {zero_rgb_semi}");
            }
        }
    }

    /// A 24 x 24 icon: a bright red disc whose outer ring is half see-through and blended with black, as the
    /// shell leaves it after enlarging a small picture.
    fn dark_rimmed_disc() -> HICON {
        unsafe {
            let n = 24;
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: n, biHeight: -n, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut::<c_void>();
            let screen = GetDC(None);
            let color = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (n * n) as usize);
            let mut mask = vec![0xFFu8; (n * 4) as usize]; // 1 bit a pixel, rows padded to 16 bits: 24 px = 4 bytes
            for y in 0..n {
                for x in 0..n {
                    let (dx, dy) = (x as f32 + 0.5 - 12.0, y as f32 + 0.5 - 12.0);
                    let d = (dx * dx + dy * dy).sqrt();
                    if d <= 9.5 {
                        px[(y * n + x) as usize] = if d > 8.5 { 0x8C30_0000 } else { 0xFFE0_2020 };
                        mask[(y * 4 + x / 8) as usize] &= !(0x80 >> (x % 8)) as u8;
                    }
                }
            }
            let hm = CreateBitmap(n, n, 1, 1, Some(mask.as_ptr() as *const c_void));
            let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: hm, hbmColor: color };
            let icon = CreateIconIndirect(&ii).unwrap();
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(hm.into());
            ReleaseDC(None, screen);
            icon
        }
    }

    #[test]
    fn a_dark_rim_on_a_bright_icon_is_not_drawn() {
        let out = icon_pm(dark_rimmed_disc(), 48).expect("icon pixels");
        let mut worst = 255u32;
        let mut seen = 0;
        for p in out.iter() {
            let a = p >> 24;
            if a > 60 {
                seen += 1;
                // Back to straight colour: the red channel of a red disc must stay red all the way to the edge.
                let r = (((p >> 16) & 0xFF) * 255 / a).min(255);
                worst = worst.min(r);
            }
        }
        assert!(seen > 500, "nothing drawn");
        assert!(worst > 150, "an edge pixel is dark (red {worst} of 255)");
    }

    /// How much of a square picture the drawn (visible) part fills: its width.
    fn drawn_width(px: &[u32], size: i32) -> i32 {
        let (mut lo, mut hi) = (size, -1);
        for y in 0..size {
            for x in 0..size {
                if px[(y * size + x) as usize] >> 24 > 100 {
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
        }
        if hi < 0 { 0 } else { hi - lo + 1 }
    }

    #[test]
    fn an_icon_that_only_comes_small_is_enlarged_to_fill_its_place() {
        let icon = small_glyph_icon();
        let out = icon_pm(icon, 51).expect("icon pixels");
        let w = drawn_width(&out, 51);
        // 20 of 256 would be 4 pixels wide; enlarged, it fills most of the 51.
        assert!(w >= 40, "the glyph is {w} px wide in 51");
        if let Some(dir) = std::env::var_os("BOUNDS_DUMP_ICON") {
            let bytes: Vec<u8> = out.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect();
            let _ = std::fs::write(std::path::Path::new(&dir).join("icon_51.rgba"), bytes);
        }
    }

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }

    #[test]
    fn built_in_themes_become_styles() {
        for t in Theme::builtins() {
            let st = style_from(&t);
            assert_eq!(st.alpha, t.alpha);
            assert_eq!(st.outline.is_some(), t.outline);
        }
    }

    #[test]
    fn gap_is_the_most_common_spacing() {
        // Three bounds in a row with 12 px between them, plus one stray 40 px gap.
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

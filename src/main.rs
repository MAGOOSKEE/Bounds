//! Bounds: free desktop bounds. Boundd items leave the desktop (their native icon is moved
//! off-screen); every other icon stays a normal desktop icon. Everything is put back on exit.
#![windows_subsystem = "windows"]

mod comp;
mod icons;
mod native;

use bounds_core::theme::{self, Theme};
use bounds_core::{ipc, layouts, model, settings, update};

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
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{IImageList, TaskDialogIndirect, EM_SETSEL, ILD_TRANSPARENT, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TASKDIALOG_NOTIFICATIONS, TDCBF_CANCEL_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_COMMAND_LINKS, TDN_CREATED};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use model::{data_dir, BoundData};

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
    top_image: String,
    top_flip: u8,
    top_image_alt: String,
    top_height: i32,
    top_over: i32,
    top_mode: u8,
    top_cap: i32,
    top_cap_r: i32,
    top_side: i32,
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
        top_image: t.top_image.clone(),
        top_flip: t.top_flip,
        top_image_alt: t.top_image_alt.clone(),
        top_height: t.top_height,
        top_over: t.top_over.min(t.top_height),
        top_mode: t.top_mode,
        top_cap: t.top_cap,
        top_cap_r: if t.top_cap_r > 0 { t.top_cap_r } else { t.top_cap },
        top_side: t.top_side,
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
}

impl Item {
    fn duplicate(&self) -> Item {
        unsafe {
            Item { name: self.name.clone(), parse: self.parse.clone(), pidl: ILClone(self.pidl), icon: CopyIcon(self.icon).unwrap_or_default(), folder: self.folder }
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
    /// The top edge of the body of a bound whose title bar is hidden: a place to grab it.
    Grab,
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
    /// The icon under the pointer (it gets a light highlight).
    hover_item: Option<usize>,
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
    let k = |sh: u32| (((c >> sh) & 0xFF) * 12 / 25) as u8;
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
    let uptime_s = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    // Right after the computer started everything is still arriving; later it is only a short pause.
    let settle = if uptime_s < 600 { Duration::from_millis(2000) } else { Duration::from_millis(300) };
    let mut last: (String, i32) = (String::new(), -1);
    let mut since = Instant::now();
    loop {
        let ready = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()).is_ok() } && native::listview().is_some();
        if ready {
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
        std::thread::sleep(Duration::from_millis(250));
    }
    log(&format!("desktop ready after {} ms (uptime {} s): {} icons, {}", start.elapsed().as_millis(), uptime_s, last.1, last.0));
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
    let ver = std::process::Command::new("cmd").args(["/c", "ver"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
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
        out.push(format!("icon list: {:?}; held in: {:?}; layered icon layer: {}", native::listview().map(|h| h.0), native::desktop_host().map(|h| window_line(h)), native::defview_layered()));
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
    let _ = std::process::Command::new("notepad.exe").arg(&path).spawn();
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
    static ICON_JOBS: RefCell<Vec<(isize, i32, i32, i32)>> = const { RefCell::new(Vec::new()) };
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
            for (text, r, fmt, font) in &jobs {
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
            Some((st.alpha.max(2), st.band_alpha.max(2), title_h, band, st.radius, body_top_a(a, hwnd, cr)))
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
        for y in 0..h as usize {
            let surf = if band && (y as i32) < title_h { a_band } else { a_body } as u32;
            for x in 0..w as usize {
                let i = y * w as usize + x;
                let c = p1[i];
                let bg = (c ^ p0[i]) & 0x00FF_FFFF == 0;
                let a0 = if bg && !hl[i] { surf } else { 255 };
                let (mut a, mut keep) = (a0, 255u32);
                if bg && !shadow.is_empty() && shadow[i] > 0 {
                    // Thin strokes blur to a faint haze, so the blurred shape is boosted a little: about as
                    // dark as Windows' own icon names have, fading out over a couple of pixels.
                    let k = (shadow[i] as u32 * 5 / 2).min(200);
                    keep = 255 - k;
                    a = (a0 * keep + 255 * k) / 255;
                }
                let pm = |sh: u32| (((((c >> sh) & 0xFF) * a0 * keep / 255) + 127) / 255) << sh;
                p1[i] = (a << 24) | pm(16) | pm(8) | pm(0);
            }
        }
        // Icons last, with their own transparency (their soft edges blend with what is behind the bound).
        let jobs: Vec<(isize, i32, i32, i32)> = ICON_JOBS.with(|j| std::mem::take(&mut *j.borrow_mut()));
        for (hi, ix, iy, size) in jobs {
            let Some(px) = icon_pm(HICON(hi as *mut c_void), size) else { continue };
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

/// Is the bound resting on the top of its screen?
fn docked_at_top(hwnd: HWND) -> bool {
    let r = rect_in_parent(hwnd);
    unsafe {
        let mut o = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
        let sr = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y };
        let mon = MonitorFromRect(&sr, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(mon, &mut mi).as_bool() && sr.top <= mi.rcWork.top + 24 * dpi_of(hwnd) / 96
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
    let on = wanted && docked_at_top(hwnd);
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

thread_local! { static HEADER_H: RefCell<std::collections::HashMap<isize, i32>> = RefCell::new(std::collections::HashMap::new()); }

/// Title bar height (at 100% scaling) for a bound window.
fn header96(hwnd: HWND) -> i32 {
    HEADER_H.with(|h| h.borrow().get(&(hwnd.0 as isize)).copied()).unwrap_or(28)
}

fn lay(hwnd: HWND, cr: &RECT, portal: bool, cell: (i32, i32), icon_px: i32) -> Lay {
    let dpi = dpi_of(hwnd);
    let s = |v: i32| v * dpi / 96;
    let title_h = s(header96(hwnd));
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

/// Where a tab sits on the title bar. Every style shares this: the tabs are spread over the room
/// between the menu and close buttons (up to a sensible width) and centred in it. Flat tabs fill
/// the whole height; the others sit inside a small margin. Rounded tabs have gaps between them.
fn tab_rect(l: &Lay, n: usize, i: usize) -> RECT {
    let sc = |v: i32| v * l.s / 96;
    let style = TAB_STYLE.load(Ordering::Relaxed);
    let gap = if style == 3 { sc(6) } else { 0 };
    let n_i = n.max(1) as i32;
    let avail = (l.strip.right - l.strip.left).max(1);
    let w = ((avail - gap * (n_i - 1)) / n_i).min(sc(170)).max(1);
    let total = w * n_i + gap * (n_i - 1);
    let left0 = l.strip.left + ((avail - total) / 2).max(0);
    // The pictured proportions of the settings page: tabs are about three quarters of the bar's height.
    let m = (l.title_h * 3 / 22).max(2);
    let (top, bottom) = if style == 1 { (0, l.title_h - 1) } else { (m, l.title_h - m - 1) };
    let x0 = left0 + i as i32 * (w + gap);
    RECT { left: x0, top, right: x0 + w, bottom }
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

/// Re-read the desktop and every bound, then make the native icons match.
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
        // Forget boundd items that no longer exist on the desktop.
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

// ---------------------------------------------------------------- icons taken off the desktop

thread_local! {
    /// The spots last given to Explorer (display name -> spot, or None = kept off-screen).
    static LAST_ASSIGN: RefCell<std::collections::HashMap<String, Option<(i32, i32)>>> = RefCell::new(std::collections::HashMap::new());
}

/// For every icon that belongs to a bound: None, to keep it out of sight (Bounds draws it itself).
fn native_assign(a: &App) -> std::collections::HashMap<String, Option<(i32, i32)>> {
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
fn native_layout(force: bool) {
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
static DISPLAY_SNAP: Mutex<Option<Vec<BoundData>>> = Mutex::new(None);

fn save_all() {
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

fn create_window(d: &BoundData, header: i32) -> HWND {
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
fn w_theme(a: &App, w: &Win) -> String {
    a.data.iter().find(|d| d.id == w.group).map(|d| d.theme.clone()).unwrap_or_default()
}

thread_local! {
    static FONT_CACHE: RefCell<std::collections::HashMap<String, HFONT>> = RefCell::new(std::collections::HashMap::new());
    static IMG_SRC: RefCell<std::collections::HashMap<String, Option<(HBITMAP, i32, i32)>>> = RefCell::new(std::collections::HashMap::new());
    static IMG_SCALED: RefCell<std::collections::HashMap<String, HBITMAP>> = RefCell::new(std::collections::HashMap::new());
}

/// A theme's own fonts, or the Windows system fonts when it names none.
fn style_fonts(a: &App, st: &Style, dpi: i32) -> (HFONT, HFONT) {
    let (bt, bl) = fonts_for(a, dpi);
    let t = if st.title_font.is_empty() && st.title_size == 0 && st.title_bold && !st.title_italic && !st.title_underline { bt } else { custom_font(bt, &st.title_font, st.title_size, st.title_bold, st.title_italic, st.title_underline, dpi, "t") };
    let l = if st.label_font.is_empty() && st.label_size == 0 && !st.label_bold && !st.label_italic && !st.label_underline { bl } else { custom_font(bl, &st.label_font, st.label_size, st.label_bold, st.label_italic, st.label_underline, dpi, "l") };
    (t, l)
}

unsafe extern "system" fn font_probe(_lf: *const LOGFONTW, _tm: *const windows::Win32::Graphics::Gdi::TEXTMETRICW, _ty: u32, lp: LPARAM) -> i32 {
    unsafe { *(lp.0 as *mut bool) = true };
    0
}

thread_local! { static FONT_SEEN: RefCell<std::collections::HashMap<String, bool>> = RefCell::new(std::collections::HashMap::new()); }

/// Is a font family installed? GDI names are at most 31 characters, so a longer name is cut the same way.
fn font_installed(family: &str) -> bool {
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
fn usable_family(family: &str) -> String {
    if family.is_empty() || font_installed(family) {
        return family.to_string();
    }
    if family.starts_with("Segoe UI Variable") && font_installed("Segoe UI Semibold") {
        return "Segoe UI Semibold".to_string();
    }
    String::new() // the Windows font
}

fn custom_font(base: HFONT, family: &str, size_pt: i32, bold: bool, italic: bool, underline: bool, dpi: i32, kind: &str) -> HFONT {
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

fn gradient_fill(dc: HDC, r: &RECT, c1: COLORREF, c2: COLORREF, horizontal: bool) {
    let tv = |x: i32, y: i32, c: COLORREF| TRIVERTEX { x, y, Red: ((c.0 & 0xFF) as u16) << 8, Green: (((c.0 >> 8) & 0xFF) as u16) << 8, Blue: (((c.0 >> 16) & 0xFF) as u16) << 8, Alpha: 0 };
    let v = [tv(r.left, r.top, c1), tv(r.right, r.bottom, c2)];
    let g = GRADIENT_RECT { UpperLeft: 0, LowerRight: 1 };
    unsafe {
        let _ = GradientFill(dc, &v, &g as *const _ as *const c_void, 1, if horizontal { GRADIENT_FILL_RECT_H } else { GRADIENT_FILL_RECT_V });
    }
}

/// A theme picture, scaled once to the size of `dest` and kept, then blended into it.
fn theme_image(dc: HDC, dest: &RECT, path: &str, fit: u8, opacity: u8) {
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
    static TEX_SRC: RefCell<std::collections::HashMap<String, Option<(HBITMAP, i32, i32)>>> = RefCell::new(std::collections::HashMap::new());
    /// Decorative tops laid out at a given size: (dc holding the picture, its bitmap).
    static TEX: RefCell<std::collections::HashMap<String, (HDC, HBITMAP)>> = RefCell::new(std::collections::HashMap::new());
    /// The window that shows the part of a bound's decorative top sticking out above it.
    /// (overhang window, how far it reaches left of and above the bound).
    static DECO: RefCell<std::collections::HashMap<isize, (HWND, i32, i32, bool)>> = RefCell::new(std::collections::HashMap::new());
}

/// The decorative top laid out `w` x `h` pixels (premultiplied alpha), kept for reuse.
/// Which picture a decorative top uses when its bound is a drop-down at the top of the screen
/// (`dropdown`): (path, hangs from the bottom, drawn upside down).
fn top_variant(st: &Style, dropdown: bool) -> (&str, bool, bool) {
    let at_bottom = dropdown && st.top_flip != 1;
    if at_bottom && st.top_flip == 2 && !st.top_image_alt.is_empty() {
        (&st.top_image_alt, true, false)
    } else {
        (&st.top_image, at_bottom, at_bottom)
    }
}

fn texture(st: &Style, w: i32, h: i32, dropdown: bool) -> Option<HDC> {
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
fn deco_update(hwnd: HWND) {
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
fn deco_follow(hwnd: HWND) {
    let Some((d, side, over, from_bottom)) = DECO.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()) else { return };
    let rb = rect_in_parent(hwnd);
    unsafe {
        let y = if from_bottom { rb.bottom - over } else { rb.top - over };
        let _ = SetWindowPos(d, Some(hwnd), rb.left - side, y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE);
    }
}

fn deco_destroy(hwnd: HWND) {
    if let Some((d, ..)) = DECO.with(|m| m.borrow_mut().remove(&(hwnd.0 as isize))) {
        comp::drop_window(d);
        drop_surface(d);
        unsafe {
            let _ = DestroyWindow(d);
        }
    }
}

/// Themes changed on disk (or one was applied): reload the library and repaint every bound.
fn refresh_themes() {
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
                unsafe {
                    let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, hd * dpi_of(h) / 96, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
        }
        round_corners(h);
        invalidate(h);
    }
}

/// Bounds' windows share the desktop's input queue, so keyboard focus or mouse capture left on one
/// of them could keep the desktop's icon list from selecting. Hand both back.
fn return_focus_to_desktop() {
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
fn raise_bounds() {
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
fn ensure_window(a: &mut App, leader: u32) {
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

fn add_bound(x: i32, y: i32, w: i32, h: i32, portal: Option<String>) {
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
fn add_paths(bound_id: u32, paths: Vec<String>) {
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

fn delete_bound(id: u32) {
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
    reload_all();
    save_all();
}

/// A bound moved to a monitor with different scaling (or the scaling changed): keep it in proportion.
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

fn set_alpha(hwnd: HWND, _alpha: u8) {
    invalidate(hwnd);
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t) // ease-out cubic
}

/// A rolled-up bound slides open while the pointer is on its title bar and closes when it leaves.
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

/// One animation frame for every bound that is still opening or closing.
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
        let dt = now.saturating_sub(w.tick) as f32 / ROLL_MS.load(Ordering::Relaxed).max(20) as f32;
        w.tick = now;
        w.reveal = if w.reveal_to > w.reveal { (w.reveal + dt).min(w.reveal_to) } else { (w.reveal - dt).max(w.reveal_to) };
        let full = w.full_h.max(title_h + 10);
        let h = title_h + ((full - title_h) as f32 * smooth(w.reveal)) as i32;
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
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w_, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    round_corners(hwnd);
    present(hwnd);
}

fn cursor_in_window(hwnd: HWND) -> bool {
    let c = cursor_pos();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom
}

/// After a menu or drag ends, close any revealed bound the pointer is no longer over.
fn settle_reveals() {
    let hs = app(|a| a.wins.iter().filter(|w| w.reveal_to > 0.0).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        if !cursor_in_window(h) {
            reveal_set(h, 0.0);
        }
    }
}

/// Is the bound resting on the bottom of its screen (on the taskbar)?
fn docked_at_bottom(hwnd: HWND) -> bool {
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
fn auto_roll_on_dock(hwnd: HWND) {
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

fn toggle_rollup(hwnd: HWND) {
    toggle_rollup_by(hwnd, false);
}

/// Roll a bound up or down; `double_click` says the double-click on its title did it.
fn toggle_rollup_by(hwnd: HWND, double_click: bool) {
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
        unsafe {
            // (If it is folding up, the frames come from here.)
            SetTimer(Some(CTL.with(|c| c.get())), T_ANIM, 15, None);
        }
        round_corners(hwnd);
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

/// The pixels behind a device context whose bitmap is a 32-bit top-down DIB section: (first pixel,
/// width, height, pixels per row). None for any other kind of bitmap.
unsafe fn dib_pixels(dc: HDC) -> Option<(*mut u32, i32, i32, i32)> {
    unsafe {
        let hb = GetCurrentObject(dc, OBJ_BITMAP);
        if hb.is_invalid() {
            return None;
        }
        let mut bm = BITMAP::default();
        if GetObjectW(hb.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 || bm.bmBits.is_null() || bm.bmBitsPixel != 32 {
            return None;
        }
        Some((bm.bmBits as *mut u32, bm.bmWidth, bm.bmHeight, bm.bmWidthBytes / 4))
    }
}

/// How much of the pixel centred at (px, py) lies inside a rounded rectangle (0..1, smooth at the edge).
fn rr_coverage(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, rad: f32) -> f32 {
    let (qx, qy) = ((px - cx).abs() - (hw - rad), (py - cy).abs() - (hh - rad));
    let d = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt() + qx.max(qy).min(0.0) - rad;
    (0.5 - d).clamp(0.0, 1.0)
}

/// A rounded rectangle with smooth (anti-aliased) edges, drawn straight into the picture. `radius`
/// is the corner diameter, as for `RoundRect`. Falls back to GDI where the picture is not a DIB.
fn round_fill(dc: HDC, r: &RECT, fillc: COLORREF, edge: Option<COLORREF>, radius: i32) {
    unsafe {
        if let Some((bits, w, h, stride)) = dib_pixels(dc) {
            let mut clip = RECT::default();
            if GetClipBox(dc, &mut clip) == NULLREGION {
                return;
            }
            let (x0, y0) = (r.left.max(clip.left).max(0), r.top.max(clip.top).max(0));
            let (x1, y1) = (r.right.min(clip.right).min(w), r.bottom.min(clip.bottom).min(h));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let (cx, cy) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
            let (hw, hh) = ((r.right - r.left) as f32 / 2.0, (r.bottom - r.top) as f32 / 2.0);
            let rad = (radius as f32 / 2.0).clamp(0.0, hw.min(hh));
            let ch = |c: COLORREF| (c.0 & 0xFF, (c.0 >> 8) & 0xFF, (c.0 >> 16) & 0xFF);
            let (fr, fg, fb) = ch(fillc);
            let (er, eg, eb) = edge.map(ch).unwrap_or((0, 0, 0));
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let outer = rr_coverage(px, py, cx, cy, hw, hh, rad);
                    if outer <= 0.0 {
                        continue;
                    }
                    // Inside the one-pixel line (if any): the fill; on the line: the edge colour.
                    let inner = if edge.is_some() { rr_coverage(px, py, cx, cy, hw - 1.0, hh - 1.0, (rad - 1.0).max(0.0)) } else { outer };
                    let ring = outer - inner;
                    let p = bits.add((y * stride + x) as usize);
                    let bg = *p;
                    let mix = |sh: u32, f: u32, e: u32| -> u32 {
                        let b = ((bg >> sh) & 0xFF) as f32;
                        let v = b * (1.0 - outer) + f as f32 * inner + e as f32 * ring;
                        (v.round().clamp(0.0, 255.0)) as u32
                    };
                    *p = (bg & 0xFF00_0000) | (mix(16, fr, er) << 16) | (mix(8, fg, eg) << 8) | mix(0, fb, eb);
                }
            }
            return;
        }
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

/// Shorten `t` with an ellipsis so it fits `avail` pixels.
fn ellipsize(dc: HDC, t: &str, avail: i32) -> String {
    if text_w(dc, t) <= avail {
        return t.to_string();
    }
    let mut v: Vec<char> = t.chars().collect();
    while !v.is_empty() {
        v.pop();
        let c: String = v.iter().collect::<String>() + "\u{2026}";
        if text_w(dc, &c) <= avail {
            return c;
        }
    }
    "\u{2026}".into()
}

/// An icon's name the way the desktop shows it: wrapped at spaces onto at most `max` lines; a word
/// too long for a line (or text that runs past the last line) ends in an ellipsis.
/// The icons selected in this bound are the ones whose names show in full now (and no other bound's).
fn sync_expand(hwnd: HWND) {
    let names: Vec<String> = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        Some(w.sel.iter().filter_map(|&i| w.items.get(i).map(|it| it.name.clone())).collect::<Vec<_>>())
    })
    .flatten()
    .unwrap_or_default();
    if names.is_empty() {
        return;
    }
    let before = EXPAND.with(|e| e.borrow().iter().map(|(h, _)| *h).collect::<std::collections::HashSet<_>>());
    EXPAND.with(|e| *e.borrow_mut() = names.into_iter().map(|n| (hwnd.0 as isize, n)).collect());
    for h in before {
        if h != hwnd.0 as isize {
            invalidate(HWND(h as *mut c_void));
        }
    }
}

fn label_lines(dc: HDC, name: &str, avail: i32, max: usize) -> Vec<String> {
    // More than two lines means the whole name is wanted (a selected icon): a word too long for
    // the line is broken where it runs out of room, instead of cut short.
    let full = max > 2;
    let mut words: Vec<String> = name.split_whitespace().map(String::from).collect();
    let mut lines: Vec<String> = vec![];
    let mut cur = String::new();
    let mut i = 0;
    while i < words.len() {
        let try_ = if cur.is_empty() { words[i].clone() } else { format!("{cur} {}", words[i]) };
        if text_w(dc, &try_) <= avail {
            cur = try_;
            i += 1;
        } else if cur.is_empty() {
            if full {
                let chars: Vec<char> = words[i].chars().collect();
                let mut n = chars.len();
                while n > 1 && text_w(dc, &chars[..n].iter().collect::<String>()) > avail {
                    n -= 1;
                }
                lines.push(chars[..n].iter().collect());
                words[i] = chars[n..].iter().collect();
                if words[i].is_empty() {
                    i += 1;
                }
            } else {
                // One word wider than the line: show its start and an ellipsis, then go on to the next line.
                lines.push(ellipsize(dc, &words[i], avail));
                i += 1;
            }
            if lines.len() == max {
                return lines;
            }
        } else {
            lines.push(std::mem::take(&mut cur));
            if lines.len() == max - 1 {
                // Everything left goes on the last line.
                let rest = words[i..].join(" ");
                lines.push(if full { rest } else { ellipsize(dc, &rest, avail) });
                return lines;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines.truncate(max);
    lines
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
        let _ = BeginPaint(hwnd, &mut ps);
        let _ = EndPaint(hwnd, &ps);
    }
    present(hwnd);
}

/// Draw one bound into any device context (used for painting and for layout previews).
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
        let st = style_of(a, &leader.theme);
        let portal = !d.portal.is_empty();
        let explore = portal && d.explore;
        let l = lay(hwnd, &cr, explore, cell, a.icon_px);
        let rolled = cr.bottom <= l.title_h + 2;
        let (title_font, label_font) = style_fonts(a, &st, l.s);
        let mem_ids = members_ro(a, w.group);

        match st.gradient {
            Some((c2, horizontal)) => gradient_fill(mem, &cr, st.body, c2, horizontal),
            None => fill(mem, &cr, st.body),
        }
        // Title band, visually separate from the body.
        // A theme can keep the pointer-over look all the time (readable over pictures).
        let hov = w.hover_win || st.keep_hover;
        let show_band = !st.band_on_hover || hov;
        // (A rolled-up bound that is open under the pointer keeps its title bar too: it is the way to roll it back.)
        let header_on = header_shown(w.hover_win, w.edit.is_some(), rolled || leader.rolled || is_flipped(hwnd));
        if show_band && header_on {
            fill(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: l.title_h }, st.band);
            if !rolled {
                // The line between the title bar and the body: on the body's side, so for a drop-down (its
                // label at the bottom) it is the top of the label.
                if is_flipped(hwnd) && cr.bottom > l.title_h + 2 {
                    fill(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: 1 }, st.rule);
                } else {
                    fill(mem, &RECT { left: 0, top: l.title_h - 1, right: cr.right, bottom: l.title_h }, st.rule);
                }
            }
        }
        // Pictures sit on the background. One picture used for both parts spreads across them.
        if !st.image.is_empty() && st.image == st.header_image && st.image_fit == st.header_fit {
            theme_image(mem, &cr, &st.image, st.image_fit, st.image_opacity);
        } else {
            if !st.image.is_empty() && cr.bottom > l.title_h {
                theme_image(mem, &RECT { left: 0, top: l.title_h, right: cr.right, bottom: cr.bottom }, &st.image, st.image_fit, st.image_opacity);
            }
            if !st.header_image.is_empty() && header_on {
                theme_image(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: l.title_h }, &st.header_image, st.header_fit, st.header_opacity);
            }
        }
        // Item highlights go in both pictures (so the shadow of the names shows on them too); the
        // full picture draws them once more further down, over any decorative top.
        let draw_highlights = |mem: HDC| {
            if rolled {
                return;
            }
            let clip = CreateRectRgn(0, l.title_h, cr.right, cr.bottom);
            SelectClipRgn(mem, Some(clip));
            SelectObject(mem, label_font.into());
            let line_h = {
                let mut tm = TEXTMETRICW::default();
                let _ = GetTextMetricsW(mem, &mut tm);
                tm.tmHeight
            };
            let expanded: Vec<String> = EXPAND.with(|e| e.borrow().iter().filter(|(h, _)| *h == hwnd.0 as isize).map(|(_, n)| n.clone()).collect());
            for (i, it) in w.items.iter().enumerate() {
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                let mut rr = RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 };
                if w.sel.contains(&i) {
                    // A name shown in full reaches below the cell: the highlight goes round all of it.
                    if expanded.contains(&it.name) && !matches!(w.edit, Some((_, EditKind::Item(k))) if k == i) {
                        let lines = label_lines(mem, &it.name, (r.right - r.left - 4).max(10), 10);
                        let bottom = r.top + (l.s * 4 / 96) + l.icon + 2 + lines.len() as i32 * line_h + 2;
                        rr.bottom = rr.bottom.max(bottom);
                    }
                    round_fill(mem, &rr, st.sel, Some(st.sel_edge), 8);
                    HL_RECTS.with(|j| j.borrow_mut().push(rr));
                } else if w.hover_item == Some(i) && w.drag.is_none() && w.marquee.is_none() {
                    // The pointer is over it: a lighter version of the selection.
                    let hr = RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 };
                    icons::fill_alpha(mem, &hr, st.sel_edge, 46);
                    HL_RECTS.with(|j| j.borrow_mut().push(hr));
                }
            }
            SelectClipRgn(mem, None);
            let _ = DeleteObject(clip.into());
        };
        if BG_ONLY.with(|b| b.get()) {
            draw_highlights(mem);
            return Some(());
        }
        // The part of the decorative top that lies on the bound, under the title and the icons.
        if !st.top_image.is_empty() || !st.top_image_alt.is_empty() {
            let (th, over, side) = (st.top_height * l.s / 96, st.top_over * l.s / 96, st.top_side * l.s / 96);
            if th > over {
                let dropdown = is_flipped(hwnd);
                let (_, at_bottom, _) = top_variant(&st, dropdown);
                if let Some(tdc) = texture(&st, cr.right + 2 * side, th, dropdown) {
                    let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
                    let n = (th - over).min(cr.bottom);
                    // Where it shows (rows of the window as seen) and which rows of the picture; the
                    // window is laid out with the title bar on top, so for a drop-down the rows
                    // shown are looked up in that layout, a piece at a time.
                    let (yd0, src0) = if at_bottom { (cr.bottom - n, 0) } else { (0, over) };
                    let swapped = dropdown && cr.bottom > l.title_h + 2;
                    let mut k = 0;
                    while k < n {
                        let yd = yd0 + k;
                        let iy = int_y(hwnd, yd);
                        let run = if swapped && yd < cr.bottom - l.title_h { (cr.bottom - l.title_h - yd).min(n - k) } else { n - k };
                        let _ = AlphaBlend(mem, 0, iy, cr.right, run, tdc, side, src0 + k, cr.right, run, bf);
                        k += run;
                    }
                }
            }
        }
        SelectObject(mem, title_font.into());
        // With the title bar hidden everything below still works out where it would go (so the
        // pointer can find it), but an empty clip keeps it from showing.
        let hide_rgn = if header_on { None } else { Some(CreateRectRgn(0, 0, 0, 0)) };
        if let Some(r) = hide_rgn {
            SelectClipRgn(mem, Some(r));
        }
        // The menu and close buttons have their own "keep" option.
        let btn = (w.hover_win || st.keep_buttons) && st.buttons;
        let ctl_c = if btn { st.text } else { st.dim };
        if st.keep_buttons && st.buttons && !w.hover_win {
            // A backing behind the buttons, so they read over a picture.
            round_fill(mem, &l.ham, st.tab, None, 6);
            round_fill(mem, &l.close, st.tab, None, 6);
            if explore {
                round_fill(mem, &l.up, st.tab, None, 6);
            }
        }
        if btn {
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
        if mem_ids.len() > 1 && tab_strip() {
            let n = mem_ids.len();
            let style = TAB_STYLE.load(Ordering::Relaxed);
            let sc = |v: i32| v * l.s / 96;
            // The lit tab slides to a newly chosen one.
            let now = TAB_NOW.with(|c| c.get());
            let now = if now == 0 { now_ms() } else { now };
            let act_idx = mem_ids.iter().position(|mi| a.data[*mi].id == w.active).unwrap_or(0);
            let ar = tab_rect(&l, n, act_idx);
            let (hl_l, hl_r, busy) = TAB_ANIM.with(|m| {
                let mut m = m.borrow_mut();
                let e = m.entry(hwnd.0 as isize).or_insert((w.active, (ar.left, ar.right), (ar.left, ar.right), 0));
                let at = |e: &(u32, (i32, i32), (i32, i32), u64)| -> (i32, i32, bool) {
                    if e.3 == 0 {
                        return (e.2 .0, e.2 .1, false);
                    }
                    let t = (now.saturating_sub(e.3) as f32 / TAB_ANIM_LEN.load(Ordering::Relaxed) as f32).clamp(0.0, 1.0);
                    let k = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
                    ((e.1 .0 as f32 + (e.2 .0 - e.1 .0) as f32 * k).round() as i32, (e.1 .1 as f32 + (e.2 .1 - e.1 .1) as f32 * k).round() as i32, t < 1.0)
                };
                if e.0 != w.active {
                    let cur = at(e);
                    e.0 = w.active;
                    e.1 = (cur.0, cur.1);
                    e.2 = (ar.left, ar.right);
                    e.3 = now;
                } else if e.3 == 0 || now.saturating_sub(e.3) >= TAB_ANIM_LEN.load(Ordering::Relaxed) {
                    e.2 = (ar.left, ar.right);
                }
                at(e)
            });
            if busy {
                unsafe {
                    SetTimer(Some(CTL.with(|c| c.get())), T_TABANIM, 15, None);
                }
            }
            let lit_rect = |tr: &RECT| RECT { left: hl_l, right: hl_r, ..*tr };
            if style == 2 {
                // Segmented: one joined control, darker than the bar, with a thin edge.
                let (first, last) = (tab_rect(&l, n, 0), tab_rect(&l, n, n - 1));
                round_fill(mem, &RECT { left: first.left, top: first.top, right: last.right, bottom: first.bottom }, seg_back(&st), Some(st.rule), first.bottom - first.top);
            }
            for (i, mi) in mem_ids.iter().enumerate() {
                let td = &a.data[*mi];
                let tr = tab_rect(&l, n, i);
                let active = td.id == w.active;
                let hovered = w.hover == Hit::Tab(i);
                match style {
                    1 => {
                        // Flat: square tabs the full height of the bar, the active one lit with an underline.
                        if active {
                            let lr = lit_rect(&tr);
                            fill(mem, &lr, st.tab);
                            let u = sc(2).max(2);
                            if is_flipped(hwnd) && cr.bottom > l.title_h + 2 {
                                fill(mem, &RECT { left: lr.left, top: lr.top, right: lr.right, bottom: lr.top + u }, st.sel_edge);
                            } else {
                                fill(mem, &RECT { left: lr.left, top: lr.bottom - u, right: lr.right, bottom: lr.bottom }, st.sel_edge);
                            }
                        } else if hovered {
                            fill(mem, &tr, st.rule);
                        }
                        if i > 0 {
                            fill(mem, &RECT { left: tr.left, top: tr.top + sc(6), right: tr.left + 1, bottom: tr.bottom - sc(6) }, st.rule);
                        }
                    }
                    2 => {
                        // Segmented: the lit segment is raised inside the control.
                        let inset = |r: RECT| RECT { left: r.left + sc(2), top: r.top + sc(2), right: r.right - sc(2), bottom: r.bottom - sc(2) };
                        let seg = inset(tr);
                        let pill = seg.bottom - seg.top;
                        if active {
                            round_fill(mem, &inset(lit_rect(&tr)), st.tab, None, pill);
                        } else if hovered {
                            round_fill(mem, &seg, st.rule, None, pill);
                        }
                        let prev_active = i > 0 && a.data[mem_ids[i - 1]].id == w.active;
                        if i > 0 && !active && !prev_active {
                            fill(mem, &RECT { left: tr.left, top: tr.top + sc(5), right: tr.left + 1, bottom: tr.bottom - sc(5) }, st.rule);
                        }
                    }
                    _ => {
                        // Rounded: separate rounded tabs.
                        let pill = tr.bottom - tr.top;
                        if active {
                            round_fill(mem, &lit_rect(&tr), st.tab, None, pill);
                        } else if hovered {
                            round_fill(mem, &tr, st.rule, None, pill);
                        }
                    }
                }
                // Names sit a little in from the ends (more in a pill, whose ends curve away), centred on
                // the whole bar so a short tab never cuts them off.
                let room = ((tr.right - tr.left) - text_w(mem, &td.title)) / 2;
                let inset = if style == 1 { sc(8) } else { room.clamp(sc(4), sc(12)) };
                let mut t = RECT { left: tr.left + inset, right: tr.right - inset, top: 0, bottom: l.title_h };
                let lit = active || hovered;
                text_at(mem, &td.title, &mut t, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX | DT_NOCLIP, if lit { st.text } else { st.dim }, false);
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
            if st.keep_hover && w.edit.is_none() {
                // A backing behind the whole title.
                round_fill(mem, &RECT { left: x - l.s * 4 / 96, top: ty0, right: (x + total + l.s * 4 / 96).min(l.strip.right), bottom: ty1 }, st.tab, None, 8);
            }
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
                    text_at(mem, t, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX, if last { st.text } else { st.dim }, st.shadow);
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
        if let Some(r) = hide_rgn {
            SelectClipRgn(mem, None);
            let _ = DeleteObject(r.into());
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
            let expanded: Vec<String> = EXPAND.with(|e| e.borrow().iter().filter(|(h, _)| *h == hwnd.0 as isize).map(|(_, n)| n.clone()).collect());
            for (i, it) in w.items.iter().enumerate() {
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                if w.sel.contains(&i) {
                    round_fill(mem, &RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 }, st.sel, Some(st.sel_edge), 8);
                } else if w.hover_item == Some(i) && w.drag.is_none() && w.marquee.is_none() {
                    icons::fill_alpha(mem, &RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 }, st.sel_edge, 46);
                }
                let ix = r.left + (l.cw - l.icon) / 2;
                let iy = r.top + (l.s * 4 / 96);
                ICON_JOBS.with(|j| j.borrow_mut().push((it.icon.0 as isize, ix, iy, l.icon)));
                let editing = matches!(w.edit, Some((_, EditKind::Item(k))) if k == i);
                if !editing && !expanded.contains(&it.name) {
                    let avail = (r.right - r.left - 4).max(10);
                    let mut y = iy + l.icon + 2;
                    for ln in label_lines(mem, &it.name, avail, 2) {
                        let mut lr = RECT { left: r.left + 2, top: y, right: r.right - 2, bottom: y + line_h };
                        let fmt = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                        if st.shadow {
                            LABEL_JOBS.with(|j| j.borrow_mut().push((ln.clone(), lr, fmt.0, label_font.0 as isize)));
                        }
                        text_at(mem, &ln, &mut lr, fmt, st.text, false);
                        y += line_h;
                    }
                }
            }
            // Names shown in full go last, over whatever is below them.
            for (i, it) in w.items.iter().enumerate() {
                if !expanded.contains(&it.name) || matches!(w.edit, Some((_, EditKind::Item(k))) if k == i) {
                    continue;
                }
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                let avail = (r.right - r.left - 4).max(10);
                let lines = label_lines(mem, &it.name, avail, 10);
                let mut y = r.top + (l.s * 4 / 96) + l.icon + 2;
                let bottom = y + lines.len() as i32 * line_h + 2;
                if w.sel.contains(&i) && bottom > r.bottom - 2 {
                    // The highlight goes round the whole name.
                    round_fill(mem, &RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom }, st.sel, Some(st.sel_edge), 8);
                }
                for ln in lines {
                    let mut lr = RECT { left: r.left + 2, top: y, right: r.right - 2, bottom: y + line_h };
                    let fmt = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                    if st.shadow {
                        LABEL_JOBS.with(|j| j.borrow_mut().push((ln.clone(), lr, fmt.0, label_font.0 as isize)));
                    }
                    text_at(mem, &ln, &mut lr, fmt, st.text, false);
                    y += line_h;
                }
            }
            if let Some(at) = w.drop_at {
                // Where dragged icons will land: a bar at the front of that spot.
                let r = item_rect(&l, &cr, w.scroll, at);
                let bar = RECT { left: r.left - l.s * 2 / 96, top: r.top + l.s * 4 / 96, right: r.left + l.s * 2 / 96, bottom: r.bottom - l.s * 4 / 96 };
                round_fill(mem, &bar, st.sel_edge, None, 3);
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
            // The scrollbar appears while the pointer is over the bound (or being dragged).
            if w.hover_win || w.sb_drag.is_some() {
                if let Some((_, thumb, _)) = scrollbar(&l, &cr, w.scroll, w.items.len()) {
                    let grip = l.s * 6 / 96;
                    let left = thumb.left + (thumb.right - thumb.left - grip) / 2;
                    let pr = RECT { left, top: thumb.top, right: left + grip, bottom: thumb.bottom };
                    let hot = w.hover == Hit::Scroll || w.sb_drag.is_some();
                    icons::pill(mem, &pr, if hot { st.text } else { st.dim }, if hot { 230 } else { 150 });
                }
            }
            // (A demo recording can ask for the empty-bound hint to be left out.)
            if w.items.is_empty() && std::env::var_os("BOUNDS_DEMO_NOHINT").is_none() {
                let mut r = RECT { top: l.title_h, ..cr };
                let msg = if portal { "This folder is empty" } else { "Drag icons here" };
                text_at(mem, msg, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE, st.dim, false);
            }
        }
        if let Some((c, wpx)) = st.outline {
            // All the way round the bound as it shows: with the title bar hidden, from the top of the
            // body (the strip above it is empty), and never under a clip left over from drawing the title.
            SelectClipRgn(mem, None);
            let bt = body_top_a(a, hwnd, &cr);
            let wpx = (wpx * l.s / 96).max(1);
            let pen = CreatePen(PS_SOLID, wpx, c);
            let (op, ob) = (SelectObject(mem, pen.into()), SelectObject(mem, GetStockObject(NULL_BRUSH)));
            let rr = st.radius * l.s / 96;
            let half = wpx / 2;
            if is_flipped(hwnd) && cr.bottom > l.title_h + 2 {
                // A drop-down is shown with its title bar and body swapped, so the outline is drawn in
                // two clipped pieces that join up once they are.
                let (th, h) = (l.title_h, cr.bottom);
                let body = CreateRectRgn(0, th, cr.right, h);
                SelectClipRgn(mem, Some(body));
                let _ = RoundRect(mem, half, th + half, cr.right - half, th + h - half, rr, rr);
                let head = CreateRectRgn(0, 0, cr.right, th);
                SelectClipRgn(mem, Some(head));
                let _ = RoundRect(mem, half, -(h - th) + half, cr.right - half, th - half, rr, rr);
                SelectClipRgn(mem, None);
                let _ = DeleteObject(body.into());
                let _ = DeleteObject(head.into());
            } else {
                let _ = RoundRect(mem, half, bt + half, cr.right - half, cr.bottom - half, rr, rr);
            }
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
        a.data.iter().find(|d| d.id == g).map(|d| style_of(a, &d.theme).radius)
    })
    .flatten()
    .unwrap_or(12);
    unsafe {
        let cr = client(hwnd);
        let r = radius * dpi_of(hwnd) / 96;
        let bt = app(|a| body_top_a(a, hwnd, &cr)).unwrap_or(0);
        let rgn = CreateRoundRectRgn(0, bt, cr.right + 1, cr.bottom + 1, r, r);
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
        // A rolled-up bound that is open (under the pointer) can be resized taller or shorter; only
        // its bar, folded up, has no height to change.
        // (The edges are where they are shown: for a drop-down with its label at the bottom, the pointer's
        // height is turned back from the layout's to the window's own.)
        let zone = if leader.locked { 0 } else { resize_zone(&l, &cr, leader.rolled && cr.bottom <= l.title_h + 4, x, disp_y(hwnd, y)) };
        let header_on = header_shown(w.hover_win, w.edit.is_some(), leader.rolled || cr.bottom <= l.title_h + 2 || is_flipped(hwnd));
        let buttons = style_of(a, &leader.theme).buttons && header_on;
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
        } else if !header_on && y >= l.title_h && y < l.title_h + grab_h(&l) {
            Hit::Grab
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
            (0..w.items.len()).find(|&i| pt_in(&item_rect(&l, &cr, w.scroll, i), x, y)).map(Hit::Item).unwrap_or(Hit::Body)
        };
        Some(Snap { cr, l, hit, portal, rolled: leader.rolled, locked: leader.locked, ntabs, zone, sb: sbar })
    })
    .flatten()
}

/// Demo recording (BOUNDS_DEMO): a virtual pointer that the recorder moves with WM_DEMO_CURSOR,
/// so demonstrations can be recorded without touching the real mouse.
static DEMO_CURSOR: Mutex<Option<POINT>> = Mutex::new(None);
const WM_DEMO_CURSOR: u32 = WM_APP + 50;

fn cursor_pos() -> POINT {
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

/// Snap a bound rectangle (screen coordinates) to the screen edges and to other bounds.
/// `mode` 0 = moving the whole bound, otherwise the resize edges being dragged (L=1 R=2 T=4 B=8).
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
    static TIP: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static TIP_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

unsafe extern "system" fn tip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let cr = client(hwnd);
                fill(dc, &cr, rgb(78, 84, 96));
                fill(dc, &RECT { left: 1, top: 1, right: cr.right - 1, bottom: cr.bottom - 1 }, rgb(30, 33, 40));
                let (font, _) = app(|a| (a.label_font, 0)).unwrap_or((HFONT::default(), 0));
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
fn tip_show(text: &str, at: POINT) {
    if text.is_empty() {
        tip_hide();
        return;
    }
    TIP_TEXT.with(|t| *t.borrow_mut() = text.to_string());
    unsafe {
        let dpi = GetDpiForSystem() as i32;
        let (font, _) = app(|a| (a.label_font, 0)).unwrap_or((HFONT::default(), 0));
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        let tw = text_w(dc, text);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        let (w, h) = (tw + 18 * dpi / 96, 24 * dpi / 96);
        let (vx, vy, vw, vh) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let x = (at.x + 18 * dpi / 96).min(vx + vw - w).max(vx);
        let y = (at.y + 22 * dpi / 96).min(vy + vh - h).max(vy);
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

fn tip_hide() {
    let h = TIP.with(|t| t.replace(HWND::default()));
    if !h.is_invalid() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

thread_local! { static COMBO_CURSOR: Cell<Option<HCURSOR>> = const { Cell::new(None) }; }

/// The cursor for moving a bound by its title text: the four-way move arrows, a slash, and a text
/// reticle (the I-beam), drawn here because Windows has no cursor for the two together.
fn combo_cursor() -> HCURSOR {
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
fn cursor_for(hwnd: HWND, x: i32, y: i32) -> Option<HCURSOR> {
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
        Hit::Grab if !s.locked => load(IDC_SIZEALL),
        _ => None,
    }
}

/// Over Explorer's own window the cursor is Explorer's to set; to change it from here this thread
/// briefly shares Explorer's input, sets it, and lets go.
fn set_cursor_over_explorer(cur: HCURSOR) {
    unsafe {
        let Some(lv) = native::listview() else { return };
        let (them, me) = (GetWindowThreadProcessId(lv, None), GetCurrentThreadId());
        if them == 0 || them == me {
            SetCursor(Some(cur));
            return;
        }
        if AttachThreadInput(me, them, true).as_bool() {
            SetCursor(Some(cur));
            let _ = AttachThreadInput(me, them, false);
        }
    }
}

fn set_hover(hwnd: HWND, in_win: bool, hit: Hit) {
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
fn bound_under(p: POINT, except: HWND) -> Option<HWND> {
    app(|a| a.wins.iter().map(|w| w.hwnd).filter(|h| *h != except).find(|h| unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(*h, &mut r);
        p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
    }))
    .flatten()
}

const T_TWEEN: usize = 16;
const T_GUARD: usize = 17;
static LAST_SPACING: AtomicU64 = AtomicU64::new(0);
static LAST_ND: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The desktop's icon cell at 96 dpi: what a bound's size is counted in.
fn cell96() -> (i32, i32) {
    let (cx, cy) = native::spacing();
    let nd = native::dpi().max(1);
    (cx * 96 / nd, cy * 96 / nd)
}

/// A size made of `n` icon cells and a fixed part (padding, title bar) when a cell changes by `f`.
fn scale_cells(len: i32, fixed: i32, f: f32) -> i32 {
    (fixed as f32 + (len - fixed).max(0) as f32 * f).round() as i32
}

/// The desktop's icon size changed: every bound keeps showing the same number of icons across and
/// down, and a bound that grew pushes the ones beside and below it along, keeping the gaps between them.
fn rescale_windows(fw: f32, fh: f32) {
    let hs = app(|a| a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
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
static OWN_CHANGE_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Twice a second: keep the icon size in step with the desktop, and keep hidden icons hidden.
/// When Explorer brings every hidden icon back at once (a desktop refresh), Bounds restarts.
/// If the window that holds the icons is not the one the bounds live in (Windows moved the icon
/// layer), rebuild the bounds in the right one: otherwise they would be hidden.
fn rehost_if_needed() {
    if std::env::var_os("BOUNDS_TEST_PARENT").is_some() {
        return;
    }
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

const T_REHIDE: usize = 18;
const T_GLIDE: usize = 19;

/// Icons that Bounds moved a good way slide there; this runs the frames.
fn start_glide_timer() {
    if native::glides_active() {
        unsafe {
            SetTimer(Some(CTL.with(|c| c.get())), T_GLIDE, 15, None);
        }
    }
}
static REHIDE_STEP: AtomicU32 = AtomicU32::new(0);

/// A few quick looks, right after a mouse button comes up on the desktop, at whether Explorer put
/// hidden icons back in view; if it did they go straight out again (waiting for the twice-a-second
/// guard would show them for as long as half a second, or restart Bounds if they all came back).
fn rehide_tick(ctl: HWND) {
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

/// A bound whose title bar is out of reach (rolled off the edge of the screen, or left there by a
/// change of resolution) is moved back, as little as it takes, so it can be grabbed again.
fn rescue_offscreen(hwnd: HWND) {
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
        let (bar_top, bar_bottom) = if is_flipped(hwnd) { (sr.bottom - th, sr.bottom) } else { (sr.top, sr.top + th) };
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

/// Loose icons as they were last seen for the current monitor set-up (what is written to its file).
thread_local! { static LAST_ICONS: RefCell<Vec<(String, i32, i32)>> = const { RefCell::new(Vec::new()) }; }
/// No remembering of icon places before this time (right after a start or a display change Explorer is still moving them).
static ICONS_QUIET_UNTIL: AtomicU64 = AtomicU64::new(0);
static ICON_TICK: AtomicU32 = AtomicU32::new(0);

/// Every few seconds, while all is calm, remember where the loose icons are for these monitors.
fn snapshot_loose_icons() {
    if ICON_TICK.fetch_add(1, Ordering::Relaxed) % 10 != 0 || now_ms() < ICONS_QUIET_UNTIL.load(Ordering::Relaxed) || SAVE_PAUSED.load(Ordering::Relaxed) {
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
fn restore_loose_icons() {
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

const T_ICONS: usize = 20;
static ICONS_STEP: AtomicU32 = AtomicU32::new(0);

/// Schedule putting the loose icons back: soon, and again once Explorer has finished.
fn schedule_icon_restore() {
    ICONS_QUIET_UNTIL.store(now_ms() + 10_000, Ordering::Relaxed);
    ICONS_STEP.store(0, Ordering::Relaxed);
    unsafe {
        SetTimer(Some(CTL.with(|c| c.get())), T_ICONS, 2500, None);
    }
}

fn guard_tick() {
    rehost_if_needed();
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
    // Icon size: the desktop's icon spacing changes with it.
    let (cx, cy) = native::spacing_fresh();
    let key = ((cx as u64) << 32) | cy as u64;
    let prev = LAST_SPACING.swap(key, Ordering::Relaxed);
    let nd = native::dpi().max(1);
    let prev_nd = LAST_ND.swap(nd, Ordering::Relaxed);
    if prev != 0 && prev != key {
        let px = desktop_icon_px();
        let (old_cx, old_cy) = ((prev >> 32) as i32, (prev & 0xFFFF_FFFF) as i32);
        app(|a| {
            // The saved setting may lag behind; follow the spacing's change if it did not move.
            a.icon_px = if px != a.icon_px { px } else { (a.icon_px * cy / old_cy.max(1)).clamp(16, 256) };
        });
        // A bound is a number of icon cells: it grows and shrinks with the cell. (Measured at 96 dpi, so a
        // change of display scale, which the bounds follow on their own, is not counted twice.)
        let prev_nd = if prev_nd > 0 { prev_nd } else { nd };
        let fw = (cx as f32 * 96.0 / nd as f32) / (old_cx.max(1) as f32 * 96.0 / prev_nd as f32);
        let fh = (cy as f32 * 96.0 / nd as f32) / (old_cy.max(1) as f32 * 96.0 / prev_nd as f32);
        if (fw - 1.0).abs() > 0.025 || (fh - 1.0).abs() > 0.025 {
            log(&format!("icon size changed: cell {old_cx}x{old_cy} -> {cx}x{cy}; bounds scale by {fw:.2} x {fh:.2}"));
            rescale_windows(fw, fh);
        }
        refresh_display_metrics();
        save_all();
        return;
    }
    // Icons that should be out of sight.
    let names: HashSet<String> = LAST_ASSIGN.with(|l| l.borrow().iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k.clone()).collect());
    if names.is_empty() {
        return;
    }
    let (back, total) = native::hidden_back(&names);
    if back == 0 {
        return;
    }
    if back == total && total >= 2 && now_ms() > OWN_CHANGE_UNTIL.load(Ordering::Relaxed) && std::env::var_os("BOUNDS_MULTI").is_none() {
        log("desktop refreshed: restarting");
        restart_self();
    } else {
        native_layout(true);
    }
}

/// Start a fresh copy (it waits for this one to finish) and close this one cleanly.
fn restart_self() {
    if let Ok(exe) = std::env::current_exe() {
        if std::process::Command::new(exe).arg("--restart").spawn().is_ok() {
            unsafe {
                let _ = PostMessageW(Some(CTL.with(|c| c.get())), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}
const TWEEN_MS: f32 = 220.0;
thread_local! {
    /// A bound gliding into the one it was dropped on: (it, target, from, to, start).
    static MERGE: Cell<Option<(HWND, HWND, RECT, RECT, u64)>> = const { Cell::new(None) };
    /// Bounds fading in after being taken out of a tab group: (window, start).
    static FADE_IN: RefCell<Vec<(HWND, u64)>> = const { RefCell::new(Vec::new()) };
}

/// After dragging a bound by its title, drop onto another bound to make a tab group. The bound
/// first glides into place and fades, then becomes a tab.
fn try_merge_tabs(hwnd: HWND) {
    let c = cursor_pos();
    let Some(target) = bound_under(c, hwnd) else { return };
    let (from, mut to) = (rect_in_parent(hwnd), rect_in_parent(target));
    // Aim at the target's title bar, at the dragged bound's own width.
    to.bottom = to.top + (from.bottom - from.top).min(to.bottom - to.top);
    MERGE.with(|m| m.set(Some((hwnd, target, from, to, now_ms()))));
    unsafe {
        SetTimer(Some(CTL.with(|c| c.get())), T_TWEEN, 15, None);
    }
}

/// One frame of the tab animations.
fn tween_tick() {
    let now = now_ms();
    if let Some((src, target, from, to, t0)) = MERGE.with(|m| m.get()) {
        let f = smooth(now.saturating_sub(t0) as f32 / TWEEN_MS);
        let lerp = |a: i32, b: i32| a + ((b - a) as f32 * f) as i32;
        unsafe {
            let _ = SetWindowPos(src, None, lerp(from.left, to.left), lerp(from.top, to.top), lerp(from.right - from.left, to.right - to.left), lerp(from.bottom - from.top, to.bottom - to.top), SWP_NOZORDER | SWP_NOACTIVATE);
        }
        present(src);
        set_window_opacity(src, 1.0 - f);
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
        unsafe {
            let _ = KillTimer(Some(CTL.with(|c| c.get())), T_TWEEN);
        }
    }
}

fn merge_into(hwnd: HWND, target: HWND) {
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

/// Add an empty tab to this bound and switch to it.
fn new_tab(hwnd: HWND) {
    app(|a| {
        let Some(wi) = win_index(a, hwnd) else { return };
        let group = a.wins[wi].group;
        let Some(leader) = a.data.iter().find(|d| d.id == group).cloned() else { return };
        let id = a.next_id;
        a.next_id += 1;
        for m in members(a, group) {
            a.data[m].tab = group;
        }
        let mut d = BoundData::new(id, "New tab", leader.x, leader.y);
        d.w = leader.w;
        d.h = leader.h;
        d.theme = leader.theme.clone();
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
        let made = app(|a| {
            ensure_window(a, id);
            a.wins.iter().find(|w| w.group == id).map(|w| w.hwnd)
        })
        .flatten();
        // The separated bound fades in.
        if let Some(h) = made {
            set_window_opacity(h, 0.0);
            FADE_IN.with(|f| f.borrow_mut().push((h, now_ms())));
            unsafe {
                SetTimer(Some(CTL.with(|c| c.get())), T_TWEEN, 15, None);
            }
        }
        reload_all();
        save_all();
        invalidate(hwnd);
    }
}

// ---------------------------------------------------------------- rename editor

unsafe extern "system" fn deco_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(-1); // HTTRANSPARENT: clicks go to what is underneath
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn edit_host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CTLCOLOREDIT {
        let bound = HWND(unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut c_void);
        if !bound.is_invalid() {
            return unsafe { SendMessageW(bound, msg, Some(wp), Some(lp)) };
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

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
            EditKind::Title(tid) => {
                let dt = a.data.iter().find(|x| x.id == tid).unwrap_or(d);
                let mem = members(a, w.group);
                let mut r = w.title_rect.get();
                let tab = if mem.len() > 1 && tab_strip() { mem.iter().position(|&m| a.data[m].id == tid) } else { None };
                if let Some(i) = tab {
                    // Over the tab itself, not the middle of the title bar.
                    let tr = tab_rect(&l, mem.len(), i);
                    let inset = l.s * 2 / 96;
                    r = RECT { left: tr.left + inset, top: tr.top + inset, right: tr.right - inset, bottom: tr.bottom - inset };
                } else {
                    let min_w = l.s * 140 / 96;
                    if r.right - r.left < min_w {
                        let mid = (r.left + r.right) / 2;
                        r.left = mid - min_w / 2;
                        r.right = mid + min_w / 2;
                    }
                }
                Some((r, dt.title.clone(), style_fonts(a, &style_of(a, &w_theme(a, w)), l.s).0, false))
            }
            EditKind::Item(i) => {
                let ir = item_rect(&l, &cr, w.scroll, i);
                let top = ir.top + l.s * 4 / 96 + l.icon;
                let r = RECT { left: ir.left, top, right: ir.right, bottom: (top + l.s * 40 / 96).min(cr.bottom) };
                Some((r, w.items.get(i)?.name.clone(), style_fonts(a, &style_of(a, &w_theme(a, w)), l.s).1, true))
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
        // The bound is drawn as one per-pixel picture, which cannot hold child controls, so the
        // text box lives in a small host window beside it on the desktop surface.
        let rb = rect_in_parent(hwnd);
        let (ew, eh) = (r.right - r.left, r.bottom - r.top);
        let host = CreateWindowExW(WS_EX_LAYERED, w!("BoundsEditHost"), w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN, rb.left + r.left, rb.top + disp_y(hwnd, r.top), ew, eh, Some(PARENT.with(|p| p.get())), None, Some(hinst), None).unwrap_or_default();
        if host.is_invalid() {
            return;
        }
        SetWindowLongPtrW(host, GWLP_USERDATA, hwnd.0 as isize);
        // A layered window gets its own surface, so it (and the text box in it) shows on any desktop.
        let _ = SetLayeredWindowAttributes(host, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetWindowPos(host, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR(tw.as_ptr()), style, 0, 0, ew, eh, Some(host), None, Some(hinst), None).unwrap_or_default();
        if edit.is_invalid() {
            let _ = DestroyWindow(host);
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
    let text;
    unsafe {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(edit, &mut buf);
        text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let _ = RemoveWindowSubclass(edit, Some(edit_sub), 1);
        let host = GetParent(edit).unwrap_or_default();
        let _ = DestroyWindow(edit);
        if !host.is_invalid() && class_of(host) == "BoundsEditHost" {
            let _ = DestroyWindow(host);
        }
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
    // Explorer re-lays out the desktop after a rename; that is ours to mend, not a refresh.
    OWN_CHANGE_UNTIL.store(now_ms() + 4000, Ordering::Relaxed);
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
                let _ = ILRemoveLastID(Some(parent_abs));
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
thread_local! {
    /// The monitors as they were before the last change, to carry bounds over to a new resolution.
    static PREV_MONS: RefCell<Vec<layouts::Mon>> = const { RefCell::new(Vec::new()) };
}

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

/// A small picture of the desktop: wallpaper, loose icons and every bound, over all monitors.
/// The whole desktop window, rendered by Windows into a `w` x `h` picture whose top-left is the
/// virtual-screen point (ox, oy). None if the capture came back empty.
fn capture_desktop(ox: i32, oy: i32, w: i32, h: i32) -> Option<HBITMAP> {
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

fn render_preview(mons: &[layouts::Mon]) -> Option<HBITMAP> {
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
fn save_layout(kind: layouts::Kind, name: Option<String>) -> Option<String> {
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
fn replace_bounds(new: Vec<BoundData>) {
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
    let same = l.meta.mons.is_empty() && l.meta.signature == layouts::signature(&mons) || layouts::same_geometry(&l.meta.mons, &mons);
    layouts::remap(&mut l.bounds, &l.meta, &mons, RES_UNIFORM.load(Ordering::Relaxed), &deco_of());
    replace_bounds(l.bounds);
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
/// While set, nothing is saved: the monitors are changing and what Windows does on the way must not
/// overwrite the layout that belongs to the old (or the new) set-up.
static SAVE_PAUSED: AtomicBool = AtomicBool::new(false);

/// Bounds that no longer touch any monitor are put on the primary one; the rest are left alone.
fn keep_on_monitors(data: &mut [BoundData], mons: &[layouts::Mon]) {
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
    static DERIVED_BASE: RefCell<Option<Vec<(u32, i32, i32, i32, i32, bool)>>> = const { RefCell::new(None) };
}

fn layout_fingerprint(data: &[BoundData]) -> Vec<(u32, i32, i32, i32, i32, bool)> {
    data.iter().map(|d| (d.id, d.x, d.y, d.w, d.h, d.rolled)).collect()
}

/// The same layout, give or take the pixel or two a window gets rounded by.
fn same_fingerprint(a: &[(u32, i32, i32, i32, i32, bool)], b: &[(u32, i32, i32, i32, i32, bool)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.0 == q.0 && p.5 == q.5 && (p.1 - q.1).abs() <= 3 && (p.2 - q.2).abs() <= 3 && (p.3 - q.3).abs() <= 3 && (p.4 - q.4).abs() <= 3)
}

/// What each bound needs beyond its window, in pixels: (decoration each side, decoration above, title bar height).
fn deco_of() -> impl Fn(&BoundData) -> (i32, i32, i32) {
    let themes = theme::load_all();
    move |d: &BoundData| {
        let dpi = if d.dpi > 0 { d.dpi } else { 96 };
        match themes.iter().find(|t| t.id == d.theme) {
            Some(t) => {
                let hang = !t.top_image.is_empty() || !t.top_image_alt.is_empty();
                (if hang { t.top_side * dpi / 96 } else { 0 }, if hang { t.top_over.min(t.top_height) * dpi / 96 } else { 0 }, t.header_h * dpi / 96)
            }
            None => (0, 0, theme::DEFAULT_HEADER_H * dpi / 96),
        }
    }
}

/// The bounds for a monitor set-up: the layout remembered for exactly it; else the remembered one
/// for the most similar set-up, carried over (and the bounds file's own, if it says what it was for).
fn layout_for(mons: &[layouts::Mon], current: Vec<BoundData>) -> (Vec<BoundData>, &'static str) {
    let (mut d, how) = layout_for_raw(mons, current);
    adapt_to_icon_cell(&mut d, mons);
    (d, how)
}

/// Bounds saved at another desktop icon size: the same number of icons across and down at this one, and
/// the arrangement tidied if that made them overlap.
fn adapt_to_icon_cell(data: &mut [BoundData], mons: &[layouts::Mon]) {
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

fn layout_for_raw(mons: &[layouts::Mon], current: Vec<BoundData>) -> (Vec<BoundData>, &'static str) {
    if let Some((d, derived)) = layouts::read_config_flagged(mons) {
        // (A layout that was only ever worked out from another set-up stays marked so until the person changes it.)
        DERIVED_BASE.with(|b| *b.borrow_mut() = derived.then(|| layout_fingerprint(&d)));
        return (d, "remembered for these monitors");
    }
    let text = model::load_text().unwrap_or_default();
    let header = layouts::header_mons(&text);
    let also = (!header.is_empty()).then(|| layouts::Config { mons: header, bounds: current.clone(), derived: text.lines().take_while(|l| !l.starts_with("[bound ")).any(|l| l.trim() == "derived=1") });
    if let Some((om, mut od)) = layouts::closest_config(mons, also) {
        layouts::fit(&mut od, &om, layouts::virtual_origin(&om), mons, RES_UNIFORM.load(Ordering::Relaxed), &deco_of());
        keep_on_monitors(&mut od, mons);
        DERIVED_BASE.with(|b| *b.borrow_mut() = Some(layout_fingerprint(&od)));
        return (od, "carried over from a similar set-up");
    }
    DERIVED_BASE.with(|b| *b.borrow_mut() = None);
    (current, "as saved")
}

fn on_display_change() {
    SAVE_PAUSED.store(true, Ordering::Relaxed);
    on_display_change_inner();
    SAVE_PAUSED.store(false, Ordering::Relaxed);
    save_all();
}

fn on_display_change_inner() {
    let snap = DISPLAY_SNAP.lock().ok().and_then(|mut s| s.take());
    let mons = layouts::monitors();
    let key = layouts::geom_key(&mons);
    let old_key = CUR_SIG.with(|c| c.borrow().clone());
    let old_mons = PREV_MONS.with(|p| p.borrow().clone());
    // The bounds as the person left them, before Windows touched anything.
    if let Some(before) = snap {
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
    refresh_display_metrics();
    if !changed {
        return;
    }
    // (The rescaling above may have changed the data: go on from what it was.)
    app(|a| a.data = before.clone());
    let (mut data, how) = layout_for(&mons, before);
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


// ---------------------------------------------------------------- first run and update news

const T_FIRSTRUN: usize = 15;
static NEWS_BALLOON: AtomicBool = AtomicBool::new(false);
/// The settings page that lists what each version brought.
const PAGE_WHATS_NEW: &str = "14";

/// A moment after start: welcome a new user, or tell an existing one what an update brought.
fn first_run_checks() {
    if std::env::var_os("BOUNDS_TEST").is_some() || std::env::var_os("BOUNDS_MULTI").is_some() {
        return;
    }
    let st = settings::load();
    let cur = update::current_version().to_string();
    if !st.welcomed {
        settings::update(|s| {
            s.welcomed = true;
            s.seen_version = cur.clone();
        });
        open_settings_with(&["--welcome"]);
    } else if st.seen_version != cur {
        settings::update(|s| s.seen_version = cur.clone());
        if !st.seen_version.is_empty() {
            NEWS_BALLOON.store(true, Ordering::Relaxed);
            balloon(&format!("Bounds was updated to {cur}"), "Click here to see what's new.");
        }
    }
}

// ---------------------------------------------------------------- settings window and commands

fn open_settings() {
    open_settings_with(&[]);
}

fn open_settings_with(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        let sp = exe.with_file_name("bounds-settings.exe");
        if sp.exists() {
            let _ = std::process::Command::new(sp).args(args).spawn();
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

fn bound_command(id: u32, rest: &[&str]) {
    match rest {
        ["delete"] => delete_bound(id),
        ["set", key, value] => {
            let leader = app(|a| {
                let d = a.data.iter_mut().find(|d| d.id == id)?;
                match *key {
                    "title" => d.title = value.trim().to_string(),
                    "theme" => d.theme = value.to_string(),
                    "locked" => d.locked = *value == "1",
                    "explore" => d.explore = *value == "1",
                    _ => {}
                }
                let group = if d.tab == 0 { d.id } else { d.tab };
                let (theme_id, locked) = (d.theme.clone(), d.locked);
                // Theme and lock belong to the whole tab group.
                if *key == "theme" || *key == "locked" {
                    for m in a.data.iter_mut().filter(|m| (if m.tab == 0 { m.id } else { m.tab }) == group) {
                        m.theme = theme_id.clone();
                        m.locked = locked;
                    }
                }
                if *key == "explore" {
                    if let Some(w) = a.wins.iter_mut().find(|w| w.active == id) {
                        w.nav.clear();
                        w.scroll = 0;
                    }
                }
                let alpha = style_of(a, &theme_id).alpha;
                a.wins.iter().find(|w| w.group == group).map(|w| (w.hwnd, alpha))
            })
            .flatten();
            if leader.is_some() {
                refresh_themes();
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
            ["new-bound"] => add_bound(120, 120, 420, 300, None),
            ["reload-themes"] => refresh_themes(),
            ["theme-all", id] => {
                app(|a| {
                    for d in a.data.iter_mut() {
                        d.theme = id.to_string();
                    }
                });
                refresh_themes();
                save_all();
            }
            ["install-update"] => check_and_install(),
            ["check-update"] => check_updates(true),
            ["bound", id, rest @ ..] => {
                if let Ok(id) = id.parse::<u32>() {
                    bound_command(id, rest);
                }
            }
            _ => log(&format!("unknown command: {line}")),
        }
    }
}


// ---------------------------------------------------------------- layout preview (all displays)

thread_local! {
    static PREVIEW: RefCell<Option<(HWND, HBITMAP, i32, i32)>> = const { RefCell::new(None) };
    static PREVIEW_T0: Cell<u64> = const { Cell::new(0) };
    /// Where each part of the picture goes (in the preview window): (destination, source in the picture).
    static PREVIEW_MAP: RefCell<Vec<(RECT, RECT)>> = const { RefCell::new(Vec::new()) };
    /// A line about the preview being only an approximation, if it is.
    static PREVIEW_NOTE: RefCell<String> = const { RefCell::new(String::new()) };
}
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
                    if let Some((_, bmp, _, _)) = *p.borrow() {
                        // Each monitor shows the part of the picture that was its own (a single-screen layout, or
                        // the main screen of a dual one, goes on the main display); a monitor with nothing saved
                        // for it stays black.
                        let mem = CreateCompatibleDC(Some(dc));
                        let old = SelectObject(mem, bmp.into());
                        SetStretchBltMode(dc, HALFTONE);
                        for (d, s) in PREVIEW_MAP.with(|m| m.borrow().clone()) {
                            let _ = StretchBlt(dc, d.left, d.top, d.right - d.left, d.bottom - d.top, Some(mem), s.left, s.top, s.right - s.left, s.bottom - s.top, SRCCOPY);
                        }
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
                    // A layout for another resolution or scale: say that Bounds will have to fit it.
                    let note = PREVIEW_NOTE.with(|n| n.borrow().clone());
                    if !note.is_empty() {
                        let nh = 64 * dpi / 96;
                        let nw = (pm.rect.right - pm.rect.left).min(760 * dpi / 96);
                        let nx = pm.rect.left - ox + ((pm.rect.right - pm.rect.left) - nw) / 2;
                        let nr = RECT { left: nx, top: y - nh - 14 * dpi / 96, right: nx + nw, bottom: y - 14 * dpi / 96 };
                        icons::fill_alpha(dc, &nr, rgb(40, 30, 0), 215);
                        let mut nt = RECT { left: nr.left + 14 * dpi / 96, top: nr.top, right: nr.right - 14 * dpi / 96, bottom: nr.bottom };
                        text_at(dc, &note, &mut nt, DT_WORDBREAK | DT_VCENTER | DT_CENTER | DT_NOPREFIX, rgb(255, 224, 140), false);
                    }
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
    // Which part of the picture goes where.
    let meta = layouts::list().into_iter().find(|m| m.id == id);
    let mut map: Vec<(RECT, RECT)> = vec![];
    let mut note = String::new();
    match meta.as_ref().filter(|m| !m.mons.is_empty()) {
        Some(m) => {
            let (sox, soy) = m.origin;
            for (n, s) in layouts::preview_pairs(&m.mons, &mons) {
                // The saved monitor's part of the picture, fitted into this monitor (nothing is stretched out of shape).
                let src = RECT { left: s.rect.left - sox, top: s.rect.top - soy, right: s.rect.right - sox, bottom: s.rect.bottom - soy };
                let (sw, sh) = ((src.right - src.left).max(1) as f32, (src.bottom - src.top).max(1) as f32);
                let (dw, dh) = ((n.rect.right - n.rect.left) as f32, (n.rect.bottom - n.rect.top) as f32);
                let k = (dw / sw).min(dh / sh);
                let (w_, h_) = ((sw * k) as i32, (sh * k) as i32);
                let dl = n.rect.left - ox + ((dw as i32) - w_) / 2;
                let dt = n.rect.top - oy + ((dh as i32) - h_) / 2;
                map.push((RECT { left: dl, top: dt, right: dl + w_, bottom: dt + h_ }, src));
            }
            if layouts::preview_differs(&m.mons, &mons) {
                let desc = |v: &[layouts::Mon]| v.iter().map(|x| format!("{} × {} at {}%", x.rect.right - x.rect.left, x.rect.bottom - x.rect.top, x.dpi * 100 / 96)).collect::<Vec<_>>().join(" + ");
                note = format!("This layout was saved for {}. Yours is {}, so Bounds fits it to your display: it can look different from this picture.", desc(&m.mons), desc(&mons));
            }
        }
        None => {
            // An older layout that does not say what it was for: the whole picture over the whole desktop, as before.
            map.push((RECT { left: 0, top: 0, right: vw, bottom: vh }, RECT { left: 0, top: 0, right: bw, bottom: bh }));
        }
    }
    log(&format!("preview {id}: {} monitor(s) shown: {}; {}", map.len(), map.iter().map(|(d, s)| format!("picture {},{} {}x{} -> screen {},{} {}x{}", s.left, s.top, s.right - s.left, s.bottom - s.top, d.left + ox, d.top + oy, d.right - d.left, d.bottom - d.top)).collect::<Vec<_>>().join(" | "), if note.is_empty() { "no disclaimer".to_string() } else { format!("disclaimer: {note}") }));
    PREVIEW_MAP.with(|p| *p.borrow_mut() = map);
    PREVIEW_NOTE.with(|p| *p.borrow_mut() = note);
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

unsafe extern "system" fn restore_dialog_cb(hwnd: HWND, msg: TASKDIALOG_NOTIFICATIONS, _wp: WPARAM, _lp: LPARAM, _data: isize) -> windows::core::HRESULT {
    // Come to the front when it opens (Bounds has no window of its own to open it from).
    if msg == TDN_CREATED {
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
    windows::Win32::Foundation::S_OK
}

/// Ask what to do before a snapshot replaces the current setup: save the current one first,
/// just restore, or cancel. Returns 1, 2 or 0.
fn ask_restore(name: &str) -> i32 {
    let title = wide("Restore layout");
    let main = wide(&format!("Restore “{name}”?"));
    let content = wide("Your current bounds and icon positions will be replaced with the ones saved in this layout.");
    let save_first = wide("Save my current setup first, then restore\nKeeps a layout of how things are now, so you can come back to it.");
    let just = wide("Restore without saving\nThe current setup is replaced and not kept.");
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: 1001, pszButtonText: PCWSTR(save_first.as_ptr()) },
        TASKDIALOG_BUTTON { nButtonID: 1002, pszButtonText: PCWSTR(just.as_ptr()) },
    ];
    let mut cfg = TASKDIALOGCONFIG::default();
    cfg.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    cfg.hwndParent = CTL.with(|c| c.get());
    cfg.dwFlags = TDF_USE_COMMAND_LINKS | TDF_ALLOW_DIALOG_CANCELLATION;
    cfg.dwCommonButtons = TDCBF_CANCEL_BUTTON;
    cfg.pszWindowTitle = PCWSTR(title.as_ptr());
    cfg.pszMainInstruction = PCWSTR(main.as_ptr());
    cfg.pszContent = PCWSTR(content.as_ptr());
    cfg.cButtons = buttons.len() as u32;
    cfg.pButtons = buttons.as_ptr();
    cfg.nDefaultButton = 1001;
    cfg.pfCallback = Some(restore_dialog_cb);
    let mut pressed = 0i32;
    let ok = unsafe { TaskDialogIndirect(&cfg, Some(&mut pressed), None, None) }.is_ok();
    if !ok {
        // No modern dialog available: a plain yes/no, which also offers to save first.
        let t = format!("Restore “{name}”?\n\nYour current bounds will be replaced with the ones saved in this layout.\n\nSave your current setup first?\n\nYes: save it, then restore.   No: restore without saving.   Cancel: do nothing.");
        return match message_box(&t, "Restore layout", MB_YESNOCANCEL | MB_ICONQUESTION) {
            IDYES => 1,
            IDNO => 2,
            _ => 0,
        };
    }
    match pressed {
        1001 => 1,
        1002 => 2,
        _ => 0,
    }
}

/// Ask before replacing the current bounds with a saved layout (every way of restoring one comes here).
fn confirm_restore(id: &str) {
    let name = layouts::list().into_iter().find(|m| m.id == id).map(|m| m.name).unwrap_or_default();
    match ask_restore(&name) {
        1 => {
            save_layout(layouts::Kind::Manual, Some(format!("Before restoring {name}")));
            restore_layout(id);
        }
        2 => {
            restore_layout(id);
        }
        _ => {}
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

/// Right-click on a tab: take it out of the group, or open the usual bound menu.
fn tab_menu(hwnd: HWND, tab: usize) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        add(menu, 1, w!("Separate bound"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 2, w!("Bound options..."), false);
        let cmd = track(menu);
        let _ = DestroyMenu(menu);
        match cmd {
            1 => tear_off(hwnd, tab),
            2 => bound_menu(hwnd),
            _ => {}
        }
    }
}

/// The hamburger / title-bar menu for the active bound of a window.
fn bound_menu(hwnd: HWND) {
    let info = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        let tabs: Vec<(u32, String)> = members_ro(a, w.group).iter().map(|&m| (a.data[m].id, a.data[m].title.clone())).collect();
        Some((d.id, leader.rolled, leader.locked, leader.theme.clone(), !d.portal.is_empty(), d.explore, a.themes.iter().map(|t| (t.id.clone(), t.name.clone())).collect::<Vec<_>>(), tabs))
    })
    .flatten();
    let Some((id, rolled, locked, theme_id, portal, explore, themes, tabs)) = info else { return };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Ok(styles) = CreatePopupMenu() else { return };
        for (i, (tid, name)) in themes.iter().enumerate().take(60) {
            let n = wide(name);
            add(styles, 200 + i, PCWSTR(n.as_ptr()), *tid == theme_id);
        }
        add(menu, 1, w!("Rename bound"), false);
        if tabs.len() > 1 {
            // The tabs, to switch between (the only way in the "menu only" tab style).
            if let Ok(tab_menu) = CreatePopupMenu() {
                for (i, (tid, title)) in tabs.iter().enumerate().take(40) {
                    let n = wide(title);
                    add(tab_menu, 400 + i, PCWSTR(n.as_ptr()), *tid == id);
                }
                let _ = AppendMenuW(menu, MF_POPUP, tab_menu.0 as usize, w!("Tabs"));
            }
            add(menu, 9, w!("Separate this tab"), false);
        }
        let _ = AppendMenuW(menu, MF_POPUP, styles.0 as usize, w!("Theme"));
        if let Ok(colours) = CreatePopupMenu() {
            for (i, (cname, _)) in theme::QUICK_COLOURS.iter().enumerate() {
                let n = wide(cname);
                add(colours, 500 + i, PCWSTR(n.as_ptr()), false);
            }
            let _ = AppendMenuW(menu, MF_POPUP, colours.0 as usize, w!("Colour"));
        }
        add(menu, 2, if rolled { w!("Roll down") } else { w!("Roll up") }, false);
        add(menu, 3, w!("Lock bound"), locked);
        if portal {
            add(menu, 4, w!("Open folder in Explorer"), false);
            add(menu, 8, w!("Explore folders in this bound"), explore);
        } else {
            add(menu, 5, w!("Sort icons by name"), false);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 6, w!("Create new tab"), false);
        add(menu, 7, w!("Delete bound"), false);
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
            6 => new_tab(hwnd),
            7 => delete_bound(id),
            9 => {
                if let Some(i) = tabs.iter().position(|t| t.0 == id) {
                    tear_off(hwnd, i);
                }
            }
            c if (500..520).contains(&c) => {
                // One colour sets the whole look of this bound (and its tabs).
                if let Some((_, base)) = theme::QUICK_COLOURS.get((c - 500) as usize) {
                    let t = Theme::quick(*base);
                    if theme::save_user(&t).is_ok() {
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                let g = a.wins[wi].group;
                                for m in members(a, g) {
                                    a.data[m].theme = t.id.clone();
                                }
                            }
                            a.themes = theme::load_all();
                        });
                        refresh_themes();
                        round_corners(hwnd);
                        invalidate(hwnd);
                        save_all();
                    }
                }
            }
            c if (400..440).contains(&c) => {
                let to = (c - 400) as usize;
                app(|a| {
                    let wi = win_index(a, hwnd)?;
                    let mem = members(a, a.wins[wi].group);
                    a.wins[wi].active = a.data[*mem.get(to)?].id;
                    a.wins[wi].sel.clear();
                    a.wins[wi].scroll = 0;
                    a.wins[wi].nav.clear();
                    Some(())
                });
                reload_all();
            }
            c if (200..400).contains(&c) => {
                let new_theme = themes.get((c - 200) as usize).map(|t| t.0.clone()).unwrap_or_default();
                let h = app(|a| {
                    let wi = win_index(a, hwnd)?;
                    let g = a.wins[wi].group;
                    for m in members(a, g) {
                        a.data[m].theme = new_theme.clone();
                    }
                    Some(style_of(a, &new_theme).alpha)
                })
                .flatten();
                if let Some(_alpha) = h {
                    refresh_themes();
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

/// Dragged out of a folder link onto the bare desktop: ask, then move (Ctrl = copy) the real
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
                DRAG_FROM.with(|d| *d.borrow_mut() = Some((hwnd, names.iter().map(|(p, _)| p.clone()).collect())));
                DESK_DROP.with(|d| d.set(false));
                MODAL.with(|m| m.set(m.get() + 1));
                let _ = DoDragDrop(&data, &source, DROPEFFECT_MOVE | DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect);
                MODAL.with(|m| m.set(m.get().saturating_sub(1)));
                DRAG_NORMAL.with(|d| d.set(false));
                DRAG_FROM.with(|d| *d.borrow_mut() = None);
                set_drop_marker(hwnd, None);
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

/// Bounds' own menu: tray icon, desktop right-click entry, empty bound area.
fn app_menu() {
    let hidden = app(|a| a.quick_hidden).unwrap_or(false);
    let entry = desktop_entry_installed();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        add(menu, 50, w!("Settings…"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 1, w!("Create Bound Here"), false);
        add(menu, 5, w!("Create Folder Link Here…"), false);
        let Ok(btn) = CreatePopupMenu() else { return };
        let mode = BAND_MODE.load(Ordering::Relaxed);
        add(btn, 20, w!("Right mouse button"), mode == 2);
        add(btn, 21, w!("Left and right buttons together"), mode == 3);
        add(btn, 22, w!("Left mouse button"), mode == 1);
        let _ = AppendMenuW(menu, MF_POPUP, btn.0 as usize, w!("Draw bounds on the desktop with"));
        add(menu, 2, if hidden { w!("Show bounds\tCtrl+Alt+H") } else { w!("Hide bounds\tCtrl+Alt+H") }, false);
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

/// Hide or show every bound and icon with a quick fade.
fn toggle_quick_hide() {
    let hiding = app(|a| {
        a.quick_hidden = !a.quick_hidden;
        a.quick_hidden
    })
    .unwrap_or(false);
    QH_HIDDEN.store(hiding, Ordering::Relaxed);
    let mode = HIDE_MODE.load(Ordering::Relaxed);
    if !hiding {
        // Make everything visible at zero strength, then fade up.
        if mode != 1 {
            set_fade(0);
            for (h, _) in bound_styles() {
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNA);
                }
            }
        }
        if mode != 2 {
            native::set_alpha(0);
            native::set_visible(true);
        }
    }
    QH_ANIM.with(|q| q.set((now_ms(), hiding)));
    unsafe {
        SetTimer(Some(CTL.with(|c| c.get())), T_QH, 15, None);
    }
}

/// (window, its style's opacity) for every bound.
fn bound_styles() -> Vec<(HWND, u8)> {
    app(|a| {
        a.wins
            .iter()
            .map(|w| {
                let t = a.data.iter().find(|d| d.id == w.group).map(|d| d.theme.clone()).unwrap_or_default();
                (w.hwnd, style_of(a, &t).alpha)
            })
            .collect()
    })
    .unwrap_or_default()
}

fn qh_tick() {
    let (t0, hiding) = QH_ANIM.with(|q| q.get());
    let f = (now_ms().saturating_sub(t0) as f32 / QH_MS as f32).min(1.0);
    let p = smooth(if hiding { 1.0 - f } else { f });
    // Quick-hide can cover everything, only the loose icons, or only the bounds.
    let mode = HIDE_MODE.load(Ordering::Relaxed);
    if mode != 1 {
        set_fade((255.0 * p) as u32);
    }
    if mode != 2 {
        native::set_alpha((255.0 * p) as u8);
    }
    if f >= 1.0 {
        unsafe {
            let _ = KillTimer(Some(CTL.with(|c| c.get())), T_QH);
        }
        if hiding {
            if mode != 1 {
                for (h, _) in bound_styles() {
                    unsafe {
                        let _ = ShowWindow(h, SW_HIDE);
                    }
                }
            }
            if mode != 2 {
                native::set_visible(false);
            }
        }
        native::clear_alpha();
        set_fade(255);
        if hiding && !settings::load().intro_shown {
            settings::update(|s| s.intro_shown = true);
            message_box(
                "You double-clicked an empty part of your desktop. That hides every bound and icon so you can see your wallpaper.\n\nDouble-click an empty spot again to bring them back. You can also press Ctrl+Alt+H, or use the Bounds icon in the tray.\n\nThis note only appears once. You can turn the double-click off in Settings.",
                "Where did your Bounds go?",
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
}

// ---------------------------------------------------------------- desktop drag to create a bound

const WM_BAND_START: u32 = WM_APP + 5;
const WM_BAND_END: u32 = WM_APP + 7;
const WM_RAISE: u32 = WM_APP + 8;
const WM_QUICKHIDE: u32 = WM_APP + 9;
const WM_BAND_CANCEL: u32 = WM_APP + 12;
const WM_DESKTOP_DBLCLICK: u32 = WM_APP + 13;
/// Marks mouse input Bounds itself sends, so its own watcher never reacts to it.
const MAGIC: usize = 0xB0B0_0001;
const T_RAISE: usize = 5;

/// Buttons that must be held to draw a bound: 1 = left, 2 = right, 3 = both.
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
    /// Right-button drawing: the right button was taken from Windows and is replayed as a left drag.
    right_pending: bool,
    synth: bool,
}
static HOOK: Mutex<HookState> = Mutex::new(HookState { down: 0, armed: false, active: false, start: POINT { x: 0, y: 0 }, suppress_rup: false, last_down_ms: 0, last_down_pt: POINT { x: 0, y: 0 }, last_moved: false, last_valid: false, right_pending: false, synth: false });
static DBLHIDE: AtomicBool = AtomicBool::new(true);
static TEST_INPUT: AtomicBool = AtomicBool::new(false);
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

/// Send mouse input to Windows (marked as ours).
fn inject(flags: MOUSE_EVENT_FLAGS, p: POINT) {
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
fn on_mouse(msg: u32, pt: POINT, data: u32) -> bool {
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

unsafe extern "system" fn ll_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
            // The rectangle that stays under the Create menu: translucent violet, darker at the edge.
            fill(dc, &cr, rgb(70, 18, 150));
            fill(dc, &RECT { left: 1, top: 1, right: (cr.right - 1).max(1), bottom: (cr.bottom - 1).max(1) }, rgb(82, 34, 152));
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn band_start(start: POINT) {
    pop_close(); // never leave an old rectangle or popup behind
    BAND_START.with(|b| b.set(start));
    // A drag that starts on an icon moves icons; it is never a selection to make a bound from.
    BAND_ON_ICON.with(|b| b.set(native::hit_icon(start)));
}

thread_local! { static BAND_END_PT: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) }; }

/// The drag ended. Windows drew the selection rectangle while it lasted; now Bounds draws the same
/// rectangle itself and keeps it while the popup is up. Evaluate shortly after release so Explorer
/// has finished its own selection (a bound is only offered if the drag selected nothing).
/// The rectangle that stays where a bound-drawing drag ended, under the Create popup.
fn band_window(r: RECT) {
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

fn band_end(to: POINT) {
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

static SNAP: AtomicBool = AtomicBool::new(true);
static REVEAL_HOVER: AtomicBool = AtomicBool::new(true);
static DIAG: AtomicBool = AtomicBool::new(false);
static HIDE_MODE: AtomicU32 = AtomicU32::new(0);
/// How tabs look: 0 menu only, 1 flat, 2 segmented, 3 rounded.
static TAB_STYLE: AtomicU32 = AtomicU32::new(3);
/// When a bound shows its title bar: 0 always, 1 only while the pointer is over it, 2 never.
static TITLEBAR: AtomicU32 = AtomicU32::new(0);

/// Does a bound show its title bar right now? A rolled-up bound and one being renamed always do
/// (otherwise there would be nothing to roll down, or nowhere to type).
fn header_shown(hover: bool, editing: bool, rolled: bool) -> bool {
    rolled || editing || match TITLEBAR.load(Ordering::Relaxed) {
        1 => hover,
        2 => false,
        _ => true,
    }
}

/// Where a bound's body rectangle starts inside its window. Normally 0 (the title bar is the top
/// of the same shape). With the title bar hidden, the strip it would use above the body is empty
/// and see-through: the body is its own rounded rectangle, and the title bar pops up in that strip,
/// tucked behind the body's top edge, when the pointer comes.
fn body_top_a(a: &App, hwnd: HWND, cr: &RECT) -> i32 {
    if TITLEBAR.load(Ordering::Relaxed) == 0 {
        return 0;
    }
    let Some(wi) = win_index_ro(a, hwnd) else { return 0 };
    let w = &a.wins[wi];
    let l = lay(hwnd, cr, false, native::spacing(), a.icon_px);
    // (A drop-down at the top of the screen always has its label.)
    let rolled = a.data.iter().any(|d| d.id == w.group && d.rolled) || cr.bottom <= l.title_h + 2 || is_flipped(hwnd);
    if header_shown(w.hover_win, w.edit.is_some(), rolled) { 0 } else { l.title_h }
}

thread_local! {
    /// The body offset each window was last shaped with (its region follows it).
    static SHAPE_TOP: RefCell<std::collections::HashMap<isize, i32>> = RefCell::new(std::collections::HashMap::new());
}

/// Keep a window's shape (its region, its mouse area) in step with whether its title bar shows.
fn sync_shape(hwnd: HWND) {
    let cr = client(hwnd);
    let bt = app(|a| body_top_a(a, hwnd, &cr)).unwrap_or(0);
    let old = SHAPE_TOP.with(|m| m.borrow_mut().insert(hwnd.0 as isize, bt));
    if old.unwrap_or(0) != bt {
        round_corners(hwnd);
    }
}

/// Are tabs drawn as a strip (any style but "menu only")?
fn tab_strip() -> bool {
    TAB_STYLE.load(Ordering::Relaxed) != 0
}
static DBL_ROLL: AtomicBool = AtomicBool::new(true);
static TAB_HOVER: AtomicBool = AtomicBool::new(false);
static SNAP_CELLS: AtomicBool = AtomicBool::new(true);
static DIAG_EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DIAG_SHOT_NOW: AtomicBool = AtomicBool::new(false);
const T_DIAG: usize = 13;
const T_HOVER: usize = 14;
static AUTOSAVE: AtomicBool = AtomicBool::new(true);
static MENU_LOOK_SET: AtomicBool = AtomicBool::new(false);

/// Read settings.ini into the live switches (at start, and when the settings window changes it).
/// How the right-click menus and the Create menu look: 0 follow Windows, 1 light, 2 dark.
static MENU_MODE: AtomicU32 = AtomicU32::new(0);
/// A new resolution: false = best fit (sizes kept in icon cells, edges kept, no overlaps); true = scale
/// the whole arrangement with the resolution.
static RES_UNIFORM: AtomicBool = AtomicBool::new(false);

/// Are Windows' apps set to the dark look?
fn windows_apps_dark() -> bool {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let (mut data, mut size) = (1u32, 4u32);
    let r = unsafe { SHRegGetValueW(HKEY_CURRENT_USER, key, w!("AppsUseLightTheme"), SRRF_RT_REG_DWORD as i32, None, Some(&mut data as *mut u32 as *mut c_void), Some(&mut size)) };
    r == ERROR_SUCCESS && data == 0
}

fn menus_dark() -> bool {
    match MENU_MODE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => windows_apps_dark(),
    }
}

/// Tell Windows how this program's own menus should look. (Windows has no documented switch for
/// it; this is the same pair of calls other programs with a dark mode use.)
fn apply_menu_look() {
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

fn apply_settings() {
    let st = settings::load();
    if MENU_MODE.swap(st.menu_mode, Ordering::Relaxed) != st.menu_mode || !MENU_LOOK_SET.swap(true, Ordering::Relaxed) {
        apply_menu_look();
    }
    BAND_MODE.store(st.create_buttons, Ordering::Relaxed);
    RES_UNIFORM.store(st.resolution_scale == 1, Ordering::Relaxed);
    MAX_AUTOSAVES.store(st.max_autosaves, Ordering::Relaxed);
    AUTO_UPDATE.store(st.auto_update, Ordering::Relaxed);
    AUTOSAVE.store(st.autosave, Ordering::Relaxed);
    DBLHIDE.store(st.dblclick_hide, Ordering::Relaxed);
    SNAP.store(st.snap, Ordering::Relaxed);
    REVEAL_HOVER.store(st.reveal_hover, Ordering::Relaxed);
    ROLL_MS.store(st.roll_ms, Ordering::Relaxed);
    DIAG.store(st.diagnostics, Ordering::Relaxed);
    HIDE_MODE.store(st.hide_mode, Ordering::Relaxed);
    let looks_changed = TAB_STYLE.swap(st.tab_style, Ordering::Relaxed) != st.tab_style || TITLEBAR.swap(st.titlebar, Ordering::Relaxed) != st.titlebar;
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
fn hover_clear_poll() {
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

fn hover_poll() {
    hover_clear_poll();
    if QH_HIDDEN.load(Ordering::Relaxed) || MODAL.with(|m| m.get()) > 0 {
        return;
    }
    let items = app(|a| {
        a.wins
            .iter()
            .filter(|w| a.data.iter().any(|d| d.id == w.group && d.rolled))
            .map(|w| (w.hwnd, w.reveal_to, w.no_reveal, w.edit.is_some() || w.drag.is_some()))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if items.is_empty() {
        return;
    }
    let c = cursor_pos();
    let under = unsafe { WindowFromPoint(c) };
    for (h, to, no_reveal, busy) in items {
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
            if inside && c.y < r.top + strip && !no_reveal && REVEAL_HOVER.load(Ordering::Relaxed) && (under == h || unsafe { IsChild(h, under).as_bool() }) {
                reveal_set(h, 1.0);
            }
        } else if !inside && !busy {
            reveal_set(h, 0.0);
        }
    }
}

fn diag_dir() -> std::path::PathBuf {
    data_dir().join("diagnostics")
}

fn class_of(h: HWND) -> String {
    if h.is_invalid() {
        return "-".into();
    }
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut cls) } as usize;
    String::from_utf16_lossy(&cls[..n])
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}

/// Who is who in the log: this program, Explorer (owner of the desktop list) or another program.
fn who(h: HWND, lv_pid: u32) -> String {
    if h.is_invalid() {
        return "none".into();
    }
    let pid = pid_of(h);
    let tag = if pid == std::process::id() { "bounds" } else if pid == lv_pid { "explorer" } else { "other" };
    format!("{}({tag} pid {pid})", class_of(h))
}

/// Record one line about the desktop's state, and now and then a screenshot (turn this on in
/// General > Troubleshooting; the files stay on this computer in %APPDATA%\Bounds\diagnostics).
fn diag_tick() {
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
    let due = DIAG_SHOT_NOW.swap(false, Ordering::Relaxed) || (t / 500) % 2 == 0;
    if due {
        diag_shot(&dir, t);
    }
}

fn diag_shot(dir: &std::path::Path, t: u64) {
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
        if (t / 500) % 40 == 0 {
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

fn diag_event(text: String) {
    if DIAG.load(Ordering::Relaxed) {
        if let Ok(mut v) = DIAG_EVENTS.try_lock() {
            if v.len() < 500 {
                v.push(text);
            }
        }
        DIAG_SHOT_NOW.store(true, Ordering::Relaxed);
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
    static POP_LEFT: Cell<u64> = const { Cell::new(0) };
}
const T_POP: usize = 2;
const T_FADE: usize = 4;
const FADE_MS: u64 = 160;
const T_EVAL: usize = 3;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

thread_local! {
    /// Icons the drag selected: the popup then offers only a bound made of them.
    static POP_SEL: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The drag began on an icon (it was moving icons, not selecting).
    static BAND_ON_ICON: Cell<bool> = const { Cell::new(false) };
}

fn pop_rows() -> Vec<&'static str> {
    if POP_SEL.with(|p| !p.borrow().is_empty()) {
        vec!["Create Bound with Selected Items"]
    } else {
        vec!["Create Bound Here", "Create Folder Link Here"]
    }
}

/// Size of the Create menu's parts at a given dpi: (border + padding, row height).
fn pop_metrics(dpi: i32) -> (i32, i32) {
    (1 + 2 * dpi / 96, 24 * dpi / 96)
}

fn pop_row_at(hwnd: HWND, y: i32) -> i32 {
    let (top, rh) = pop_metrics(unsafe { GetDpiForWindow(hwnd) } as i32);
    let n = pop_rows().len() as i32;
    ((y - top) / rh.max(1)).clamp(0, n - 1)
}

unsafe extern "system" fn pop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
static POP_SCREEN: Mutex<Option<RECT>> = Mutex::new(None);

fn over_popup(pt: POINT) -> bool {
    POP_SCREEN.try_lock().ok().and_then(|g| *g).is_some_and(|r| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom)
}

fn pop_close() {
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
const BAND_ALPHA: u8 = 122;
/// The Create menu and its rectangle stay fully shown within about a centimetre of them, fade out
/// as the pointer moves away, and are gone at two inches (measured at 96 dpi, scaled with the screen).
const STABLE_PX: f64 = 38.0;
const GONE_PX: f64 = 192.0;
/// How long they wait, faded away, for the pointer to come back.
const DORMANT_MS: u64 = 2500;

fn set_pop_alpha(f: f32) {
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
    POP_LEFT.with(|l| l.set(now_ms()));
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

/// How far a point is from a rectangle (0 inside it).
fn dist_to_rect(p: POINT, r: &RECT) -> f64 {
    let dx = (r.left - p.x).max(0).max(p.x - r.right) as f64;
    let dy = (r.top - p.y).max(0).max(p.y - r.bottom) as f64;
    dx.hypot(dy)
}

/// The rectangle that stays under the menu together with the menu itself: what the pointer is measured from.
fn pop_box() -> RECT {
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
fn pop_tick() {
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
fn band_evaluate() {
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
fn create_from_selection(r: RECT, names: Vec<String>) {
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
fn pick_folder(title: &str) -> Option<String> {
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

fn create_from_rect(r: RECT, portal: bool) {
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
fn create_default(portal: bool) {
    let c = cursor_pos();
    create_from_rect(RECT { left: c.x, top: c.y, right: c.x + 420, bottom: c.y + 300 }, portal);
}

// ---------------------------------------------------------------- drag and drop

#[implement(IDropTarget)]
struct BoundDrop {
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

fn target_bound(hwnd: HWND, pt: &POINTL) -> Option<u32> {
    // Dropping on a tab targets that tab's bound; otherwise the active bound.
    let mut p = POINT { x: pt.x, y: pt.y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    p.y = int_y(hwnd, p.y);
    let cr = client(hwnd);
    let cell = native::spacing();
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let mem = members(a, w.group);
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        if mem.len() > 1 && tab_strip() && p.y < l.title_h {
            if let Some(i) = (0..mem.len()).find(|&i| pt_in(&tab_rect(&l, mem.len(), i), p.x, p.y)) {
                return Some(a.data[mem[i]].id);
            }
        }
        Some(w.active)
    })
    .flatten()
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for BoundDrop_Impl {
    fn DragEnter(&self, _data: windows::core::Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = DROPEFFECT_MOVE };
        Ok(())
    }
    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = DROPEFFECT_MOVE };
        // Icons dragged within their own bound: show where they would land.
        if drag_from_here(self.hwnd) {
            set_drop_marker(self.hwnd, insert_index(self.hwnd, pt));
        }
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        set_drop_marker(self.hwnd, None);
        Ok(())
    }
    fn Drop(&self, data: windows::core::Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        set_drop_marker(self.hwnd, None);
        if drag_from_here(self.hwnd) {
            if let Some(at) = insert_index(self.hwnd, pt) {
                let parses = DRAG_FROM.with(|d| d.borrow().as_ref().map(|(_, p)| p.clone())).unwrap_or_default();
                PENDING_REORDER.with(|p| p.borrow_mut().push((self.hwnd, parses, at)));
                unsafe {
                    *effect = DROPEFFECT_NONE; // nothing for the files themselves to do
                    let _ = PostMessageW(Some(CTL.with(|c| c.get())), WM_APP + 4, WPARAM(0), LPARAM(0));
                }
                return Ok(());
            }
        }
        let paths = data.as_ref().map(drop_paths).unwrap_or_default();
        let target = target_bound(self.hwnd, pt);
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

thread_local! {
    static PENDING_DROP: RefCell<Vec<(u32, Vec<String>)>> = const { RefCell::new(Vec::new()) };
    /// The bound icons are being dragged from, and their parsing names (to rearrange within it).
    static DRAG_FROM: RefCell<Option<(HWND, Vec<String>)>> = const { RefCell::new(None) };
    static PENDING_REORDER: RefCell<Vec<(HWND, Vec<String>, usize)>> = const { RefCell::new(Vec::new()) };
}

/// Where dropped icons would go in this bound: before the item at this index (or at the end).
fn insert_index(hwnd: HWND, pt: &POINTL) -> Option<usize> {
    let mut p = POINT { x: pt.x, y: pt.y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    p.y = int_y(hwnd, p.y);
    let cr = client(hwnd);
    let cell = native::spacing();
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        if !d.portal.is_empty() {
            return None; // a folder link keeps its own (name) order
        }
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        let cols = cols_of(&l, &cr);
        let col = ((p.x - l.pad + l.cw / 2) / l.cw.max(1)).clamp(0, cols);
        let row = ((p.y - l.title_h - l.pad) / l.ch.max(1)).max(0) + w.scroll;
        Some(((row * cols + col) as usize).min(w.items.len()))
    })
    .flatten()
}

fn drag_from_here(hwnd: HWND) -> bool {
    DRAG_FROM.with(|d| d.borrow().as_ref().is_some_and(|(h, _)| *h == hwnd))
}

fn set_drop_marker(hwnd: HWND, at: Option<usize>) {
    let changed = app(|a| {
        let wi = win_index(a, hwnd)?;
        let ch = a.wins[wi].drop_at != at;
        a.wins[wi].drop_at = at;
        Some(ch)
    })
    .flatten()
    .unwrap_or(false);
    if changed {
        invalidate(hwnd);
    }
}

/// Move icons to a new place within their own bound.
fn reorder_items(hwnd: HWND, parses: Vec<String>, at: usize) {
    app(|a| {
        let Some(wi) = win_index(a, hwnd) else { return };
        let shown: Vec<String> = a.wins[wi].items.iter().map(|i| i.parse.clone()).collect();
        // The first shown item from the insertion point on that is not itself moving.
        let before = shown.iter().skip(at).find(|p| !parses.iter().any(|m| m.eq_ignore_ascii_case(p))).cloned();
        let active = a.wins[wi].active;
        let Some(d) = a.data.iter_mut().find(|d| d.id == active) else { return };
        let moving: Vec<String> = d.items.iter().filter(|p| parses.iter().any(|m| m.eq_ignore_ascii_case(p))).cloned().collect();
        d.items.retain(|p| !parses.iter().any(|m| m.eq_ignore_ascii_case(p)));
        let pos = before.and_then(|b| d.items.iter().position(|p| p.eq_ignore_ascii_case(&b))).unwrap_or(d.items.len());
        for (k, m) in moving.into_iter().enumerate() {
            d.items.insert(pos + k, m);
        }
        rebuild_win_items(a, wi);
        let n = a.wins[wi].items.len();
        a.wins[wi].sel = (0..n).filter(|&i| parses.iter().any(|m| m.eq_ignore_ascii_case(&a.wins[wi].items[i].parse))).collect();
    });
    invalidate(hwnd);
    save_all();
}

#[implement(IDropSource)]
struct DragSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & 1 == 0 {
            // An icon from a normal bound released on the bare desktop is already a desktop file.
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

// ---------------------------------------------------------------- bound window procedure

unsafe extern "system" fn bound_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        m if m == WM_PRESENT => {
            present(hwnd);
            LRESULT(0)
        }
        WM_MOVE => {
            deco_follow(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_SHOWWINDOW => {
            if let Some((d, ..)) = DECO.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()) {
                unsafe {
                    let _ = ShowWindow(d, if wp.0 != 0 { SW_SHOWNA } else { SW_HIDE });
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DESTROY => {
            deco_destroy(hwnd);
            comp::drop_window(hwnd);
            drop_surface(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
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
            let cur = cursor_for(hwnd, p.x, int_y(hwnd, p.y)).or_else(|| unsafe { LoadCursorW(None, IDC_ARROW).ok() });
            unsafe { SetCursor(cur) };
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let (x, y) = (lo(lp), int_y(hwnd, hi(lp)));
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
                if let (Some(tab), true) = (d.tab, d.moved) {
                    // A tab dragged along the bar changes places; pulled well away it separates.
                    let mut p = c;
                    unsafe {
                        let _ = ScreenToClient(hwnd, &mut p);
                    }
                    let cr = client(hwnd);
                    let cell = native::spacing();
                    let th = app(|a| lay(hwnd, &cr, false, cell, a.icon_px).title_h).unwrap_or(28);
                    if p.y < -th * 2 || p.y > th * 3 {
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].drag = None;
                            }
                        });
                        unsafe { let _ = ReleaseCapture(); }
                        tear_off(hwnd, tab);
                        return LRESULT(0);
                    }
                    let moved_to = app(|a| {
                        let wi = win_index(a, hwnd)?;
                        let l = lay(hwnd, &cr, false, cell, a.icon_px);
                        let mem = members(a, a.wins[wi].group);
                        let n = mem.len();
                        let to = (0..n).find(|&i| { let r = tab_rect(&l, n, i); p.x >= r.left && p.x < r.right }).unwrap_or(if p.x < l.strip.left { 0 } else { n - 1 });
                        if to == tab || tab >= n {
                            return None;
                        }
                        let moving = a.data.remove(mem[tab]);
                        let mem2 = members(a, a.wins[wi].group);
                        let at = if to >= mem2.len() { mem2[mem2.len() - 1] + 1 } else if to > tab { mem2[to - 1] + 1 } else { mem2[to] };
                        a.data.insert(at, moving);
                        Some(to)
                    })
                    .flatten();
                    if let Some(to) = moved_to {
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                if let Some(dr) = a.wins[wi].drag.as_mut() {
                                    dr.tab = Some(to);
                                }
                            }
                        });
                        invalidate(hwnd);
                    }
                    return LRESULT(0);
                }
                if d.moved {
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
            if let (Hit::Tab(i), true) = (hit, TAB_HOVER.load(Ordering::Relaxed)) {
                let switched = app(|a| {
                    let wi = win_index(a, hwnd)?;
                    if a.wins[wi].drag.is_some() {
                        return None;
                    }
                    let mem = members(a, a.wins[wi].group);
                    let id = a.data[*mem.get(i)?].id;
                    if a.wins[wi].active == id {
                        return None;
                    }
                    a.wins[wi].active = id;
                    a.wins[wi].sel.clear();
                    a.wins[wi].scroll = 0;
                    a.wins[wi].nav.clear();
                    rebuild_win_items(a, wi);
                    Some(())
                })
                .flatten();
                if switched.is_some() {
                    invalidate(hwnd);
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
                return_focus_to_desktop();
            }
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let (x, y) = (lo(lp), int_y(hwnd, hi(lp)));
            unsafe { let _ = SetFocus(Some(hwnd)); }
            finish_edit(hwnd, true);
            let Some(s) = snapshot(hwnd, x, y) else { return LRESULT(0) };
            let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
            if alt && !s.locked && s.zone == 0 && matches!(s.hit, Hit::Body | Hit::None | Hit::Title | Hit::Item(_)) {
                let c = cursor_pos();
                app(|a| {
                    if let Some(wi) = win_index(a, hwnd) {
                        a.wins[wi].drag = Some(Drag { mode: 0, c0: c, r0: rect_in_parent(hwnd), moved: false, on_text: false, tab: None });
                    }
                });
                unsafe { SetCapture(hwnd); }
                return LRESULT(0);
            }
            match s.hit {
                Hit::Ham => bound_menu(hwnd),
                Hit::Close => {
                    let id = app(|a| a.wins.iter().find(|w| w.hwnd == hwnd).map(|w| w.active)).flatten();
                    if let Some(id) = id {
                        delete_bound(id);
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
                    sync_expand(hwnd);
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
                Hit::Grab => {
                    if !s.locked {
                        let c = cursor_pos();
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].drag = Some(Drag { mode: 0, c0: c, r0: rect_in_parent(hwnd), moved: false, on_text: false, tab: None });
                            }
                        });
                        unsafe { SetCapture(hwnd); }
                    }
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
            tip_hide();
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
                sync_expand(hwnd);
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
                        if bound_under(cursor_pos(), hwnd).is_some() {
                            try_merge_tabs(hwnd);
                        } else {
                            auto_roll_on_dock(hwnd);
                        }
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
            let (x, y) = (lo(lp), int_y(hwnd, hi(lp)));
            let Some(s) = snapshot(hwnd, x, y) else { return LRESULT(0) };
            match s.hit {
                Hit::Item(i) => open_item(hwnd, i),
                Hit::Body if s.portal => open_portal_folder(hwnd),
                Hit::Title | Hit::None if y < s.l.title_h && s.zone == 0 => {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    if ctrl && s.portal {
                        open_portal_folder(hwnd);
                    } else if DBL_ROLL.load(Ordering::Relaxed) && !s.locked {
                        app(|a| {
                            if let Some(wi) = win_index(a, hwnd) {
                                a.wins[wi].drag = None;
                            }
                        });
                        finish_edit(hwnd, false);
                        toggle_rollup_by(hwnd, true);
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
                sync_expand(hwnd);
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
            let (x, y) = (lo(lp), int_y(hwnd, hi(lp)));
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
                Hit::Tab(i) => tab_menu(hwnd, i),
                Hit::Body | Hit::Title | Hit::None | Hit::Grab => bound_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let st = app(|a| {
                let wi = win_index(a, hwnd)?;
                let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
                Some(style_of(a, &leader.theme))
            })
            .flatten()
            .unwrap_or_else(|| style_from(&Theme::builtins()[0]));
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
            } else if ev == WM_USER + 5 && NEWS_BALLOON.swap(false, Ordering::Relaxed) {
                // NIN_BALLOONUSERCLICK: the "updated" note was clicked.
                open_settings_with(&["--page", PAGE_WHATS_NEW]);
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
                confirm_restore(&m.id);
            }
            LRESULT(0)
        }
        0x02E0 | 0x001A => {
            // WM_DPICHANGED / WM_SETTINGCHANGE: display scaling (or Windows' light/dark setting) may have changed.
            apply_menu_look();
            unsafe { SetTimer(Some(hwnd), T_DISPLAY, 1500, None) };
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            if let Ok(mut s) = DISPLAY_SNAP.lock() {
                if s.is_none() {
                    *s = app(|a| a.data.clone());
                }
            }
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
        WM_DESKTOP_DBLCLICK => {
            let p = unpack(lp);
            if DBLHIDE.load(Ordering::Relaxed) && (QH_HIDDEN.load(Ordering::Relaxed) || !native::hit_icon(p)) {
                toggle_quick_hide();
            }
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
            // And check shortly that it did not pull the hidden icons back (a move can make it lay
            // the whole desktop out again).
            REHIDE_STEP.store(0, Ordering::Relaxed);
            unsafe { SetTimer(Some(hwnd), T_REHIDE, 30, None) };
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_REHIDE => {
            rehide_tick(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_GLIDE => {
            if !native::glide_step() {
                unsafe {
                    let _ = KillTimer(Some(hwnd), T_GLIDE);
                }
            }
            LRESULT(0)
        }
        m if m == WM_DEMO_CURSOR && std::env::var_os("BOUNDS_DEMO").is_some() => {
            if let Ok(mut d) = DEMO_CURSOR.lock() {
                *d = Some(unpack(lp));
            }
            LRESULT(0)
        }
        WM_OUTSIDE_CLICK => {
            let c = unpack(lp);
            let cleared = app(|a| {
                let mut hs = vec![];
                for w in a.wins.iter_mut().filter(|w| !w.sel.is_empty() && w.edit.is_none()) {
                    let mut r = RECT::default();
                    unsafe {
                        let _ = GetWindowRect(w.hwnd, &mut r);
                    }
                    if !(c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom) {
                        w.sel.clear();
                        w.anchor = None;
                        hs.push(w.hwnd);
                    }
                }
                hs
            })
            .unwrap_or_default();
            for h in cleared {
                invalidate(h);
            }
            // Clicking another icon (one out on the desktop) puts the full names back to short; clicking
            // empty desktop leaves them as they are.
            if !EXPAND.with(|e| e.borrow().is_empty()) && native::hit_icon(c) {
                let hs: Vec<isize> = EXPAND.with(|e| e.borrow().iter().map(|(h, _)| *h).collect());
                EXPAND.with(|e| e.borrow_mut().clear());
                for h in hs {
                    invalidate(HWND(h as *mut c_void));
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_GUARD => {
            guard_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_TABANIM => {
            let now = now_ms();
            let running: Vec<isize> = TAB_ANIM.with(|m| m.borrow().iter().filter(|(_, e)| e.3 != 0 && now.saturating_sub(e.3) < TAB_ANIM_LEN.load(Ordering::Relaxed) + 30).map(|(h, _)| *h).collect());
            for h in &running {
                invalidate(HWND(*h as *mut c_void));
            }
            if running.is_empty() {
                unsafe { let _ = KillTimer(Some(hwnd), T_TABANIM); }
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_ICONS => {
            restore_loose_icons();
            let step = ICONS_STEP.fetch_add(1, Ordering::Relaxed);
            if step >= 2 {
                unsafe { let _ = KillTimer(Some(hwnd), T_ICONS); }
            } else {
                unsafe { SetTimer(Some(hwnd), T_ICONS, 5000, None) };
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_TWEEN => {
            tween_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_FIRSTRUN => {
            unsafe { let _ = KillTimer(Some(hwnd), T_FIRSTRUN); }
            first_run_checks();
            // At sign-in Windows may still be putting the icons where the monitors were before.
            schedule_icon_restore();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_DIAG => {
            diag_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_HOVER => {
            hover_poll();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_RAISE => {
            unsafe { let _ = KillTimer(Some(hwnd), T_RAISE); }
            raise_bounds();
            // A click on the bare desktop should select icons there: hand focus back if a bound has it.
            return_focus_to_desktop();
            if !app(|a| a.wins.iter().any(|w| w.edit.is_some())).unwrap_or(false) && MODAL.with(|m| m.get()) == 0 {
                native::focus_and_repaint();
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
            let moves: Vec<_> = PENDING_REORDER.with(|p| p.borrow_mut().drain(..).collect());
            for (h, parses, at) in moves {
                reorder_items(h, parses, at);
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
        let mut label = if got { icon } else { ncm.lfMessageFont };
        let mut title = ncm.lfCaptionFont;
        title.lfWeight = 600;
        title.lfQuality = ANTIALIASED_QUALITY;
        label.lfQuality = ANTIALIASED_QUALITY;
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
            return;
        }
        update::cleanup_old();
        // If the desktop right-click entry is on, point it (and its logo) at this copy (never from a test copy).
        if bounds_core::integration::desktop_entry() && std::env::var_os("BOUNDS_TEST").is_none() && std::env::var_os("BOUNDS_MULTI").is_none() {
            if let Ok(exe) = std::env::current_exe() {
                bounds_core::integration::set_desktop_entry(true, &exe);
            }
        }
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
        // Above-normal priority keeps the bounds and the mouse watcher responsive; the app is idle almost all the time.
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);

        // Anything a previous run left off-screen comes back first.
        native::restore_all();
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
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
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
        SetTimer(Some(ctl), T_HOVER, 70, None);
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
        let (mut data, how) = layout_for(&mons, model::load());
        log(&format!("start: monitors {} -> bounds layout {how}", layouts::geom_key(&mons)));
        let next_id = data.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        keep_on_monitors(&mut data, &mons);
        let leaders: Vec<u32> = data.iter().filter(|d| d.tab == 0 || !data.iter().any(|o| o.id == d.tab)).map(|d| d.id).collect();
        let mut data2 = data;
        for d in data2.iter_mut() {
            if d.tab != 0 && !leaders.contains(&d.tab) && !leaders.contains(&d.id) {
                d.tab = 0;
            }
        }
        DERIVED_BASE.with(|d| {
            let mut d = d.borrow_mut();
            if d.is_some() {
                *d = Some(layout_fingerprint(&data2));
            }
        });
        APP.with(|a| {
            *a.borrow_mut() = Some(App { data: data2, wins: vec![], desk: vec![], title_font, label_font, fonts: vec![], themes: theme::load_all(), max_dpi: 96, icon_px: desktop_icon_px(), quick_hidden: false, next_id });
        });
        app(|a| rebuild_fonts(a));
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

        // Daily autosave: a first check shortly after start, then every hour.
        SetTimer(Some(ctl), T_AUTOSAVE_FIRST, 20_000, None);
        SetTimer(Some(ctl), T_AUTOSAVE, 3_600_000, None);
        SetTimer(Some(ctl), T_UPDATE_FIRST, 6_000, None);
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

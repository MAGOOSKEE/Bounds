//! What is on the desktop and in the folders of folder links, with the icons.
//!
//! Reading that can take a while: a folder on another computer, or links whose icon is made on the spot. The windows of
//! the bounds belong to the desktop, so whatever holds them up holds up the desktop and the pointer with it. That is why
//! every place is read on a thread of its own: the bounds show what is known, and the news as it comes in.
use std::collections::HashMap;
use std::sync::{Arc, Condvar};
use std::time::{Duration, Instant};

use super::*;
use bounds_core::renames::{self, Files, Here};

/// A place has been read.
pub(crate) const WM_READ: u32 = WM_APP + 71;
/// Something changed in a place that is watched. In which one, the number above this says.
pub(crate) const WM_CHANGED: u32 = WM_APP + 0x200;
/// The most places that are watched; the number after them stands for the scripts of custom widgets.
pub(crate) const MOST: usize = 60;
pub(crate) const T_SCRIPTS: usize = 27;

/// The desktop (None), or a folder.
type Place = Option<PathBuf>;

/// So long after a change its place is read, so that many changes at once are one.
const SOON_MS: u64 = 250;
/// And the longest that is put off where changes keep coming that change nothing here.
const LATE_MS: u64 = 4_000;
/// A folder that cannot be reached (its computer is off, its drive is not plugged in) is tried again so often.
const RETRY_MS: u64 = 30_000;
/// How long what somebody just did waits for the news, so that it shows in one go; longer for a folder not seen before.
const WAIT_MS: u64 = 80;
const WAIT_NEW_MS: u64 = 150;

// ---------------------------------------------------------------- icons

/// An icon of Windows, shared by everything that shows it.
pub(crate) struct Icon {
    handle: isize,
    /// Which one it is in Windows' list, of which size, and from which time (`TIMES`).
    which: (i32, i32, u32),
    /// Its pixels in the sizes it was drawn in last.
    drawn: Mutex<Vec<(i32, Arc<Vec<u32>>)>>,
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyIcon(self.handle());
        }
    }
}

impl Icon {
    pub(crate) fn handle(&self) -> HICON {
        HICON(self.handle as *mut c_void)
    }

    /// As `size` x `size` premultiplied pixels.
    pub(crate) fn pixels(&self, size: i32) -> Option<Arc<Vec<u32>>> {
        let mut drawn = self.drawn.lock().ok()?;
        if let Some((_, p)) = drawn.iter().find(|(s, _)| *s == size) {
            return Some(p.clone());
        }
        let p = Arc::new(icon_pixels(self.handle(), size)?);
        if drawn.len() >= 3 {
            drawn.remove(0);
        }
        drawn.push((size, p.clone()));
        Some(p)
    }
}

/// The file, when it was changed, its size, and the size of the icon.
type Key = (String, u64, u64, i32);
/// Icons that were asked for already. Asking Windows is what takes the time.
static KEPT: Mutex<Option<HashMap<Key, Arc<Icon>>>> = Mutex::new(None);
/// Counted on when Windows' icons became others: the same number in its list may be another picture then.
static TIMES: AtomicU32 = AtomicU32::new(0);

/// Ask Windows again for the icon of this file, or for all.
fn forget_icons(of: Option<&str>) {
    if let Some(m) = KEPT.lock().ok().as_mut().and_then(|k| k.as_mut()) {
        match of.map(str::to_lowercase) {
            Some(file) => m.retain(|k, _| k.0 != file),
            None => m.clear(),
        }
    }
    if of.is_none() {
        TIMES.fetch_add(1, Ordering::Relaxed);
    }
}

/// The icon the shell would draw for this item in this size (with shortcut overlay).
fn shell_icon(pidl: *const ITEMIDLIST, px: i32) -> Icon {
    let which = if px <= 32 { SHIL_LARGE } else if px <= 48 { SHIL_EXTRALARGE } else { SHIL_JUMBO } as i32;
    let time = TIMES.load(Ordering::Relaxed);
    let made = |h: HICON, i: i32| Icon { handle: h.0 as isize, which: (i, which, time), drawn: Mutex::new(vec![]) };
    let ask = |flags| unsafe {
        let mut sfi = SHFILEINFOW::default();
        SHGetFileInfoW(PCWSTR(pidl as *const u16), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_PIDL | flags);
        sfi
    };
    let i = ask(SHGFI_SYSICONINDEX | SHGFI_OVERLAYINDEX).iIcon;
    let overlay = ((i >> 24) & 0xFF) as u32;
    unsafe {
        if let Ok(h) = SHGetImageList::<IImageList>(which).and_then(|l| l.GetIcon(i & 0x00FF_FFFF, ILD_TRANSPARENT.0 | (overlay << 8))) {
            return made(h, i);
        }
    }
    made(ask(SHGFI_ICON | SHGFI_LARGEICON).hIcon, i)
}

fn icon_of(pidl: *const ITEMIDLIST, parse: &str, changed: u64, size: u64, px: i32) -> Arc<Icon> {
    // (The Recycle Bin and the like change their icon and not their name.)
    let key = (changed != 0 && !parse.starts_with("::")).then(|| (parse.to_lowercase(), changed, size, if px <= 32 { 32 } else if px <= 48 { 48 } else { 256 }));
    if let Some(i) = key.as_ref().and_then(|k| KEPT.lock().ok()?.as_ref()?.get(k).cloned()) {
        return i;
    }
    let icon = Arc::new(shell_icon(pidl, px));
    icon.pixels(px);
    if let (Some(k), Ok(mut kept)) = (key, KEPT.lock()) {
        let m = kept.get_or_insert_with(HashMap::new);
        if m.len() >= 400 {
            m.retain(|_, i| Arc::strong_count(i) > 1);
        }
        m.insert(k, icon.clone());
    }
    icon
}

// ---------------------------------------------------------------- items

pub(crate) struct Item {
    pub(crate) name: String,
    pub(crate) parse: String,
    pub(crate) pidl: *mut ITEMIDLIST, // absolute, its own
    pub(crate) icon: Arc<Icon>,
    pub(crate) folder: bool,
    /// When it was last changed (a number that grows with time) and how large it is; 0 for what is no file.
    pub(crate) changed: u64,
    pub(crate) size: u64,
    /// The file's number, for what is on the desktop: it stays the same under another name.
    pub(crate) id: Option<renames::Id>,
}

// (An item list is plain memory, and Windows' memory for these can be given back by any thread.)
unsafe impl Send for Item {}

impl Clone for Item {
    fn clone(&self) -> Item {
        Item { name: self.name.clone(), parse: self.parse.clone(), pidl: unsafe { ILClone(self.pidl) }, icon: self.icon.clone(), ..*self }
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.pidl)) };
    }
}

impl Item {
    /// What it is put in order by. (The ending comes from the file: Explorer may hide it in the name.)
    pub(crate) fn entry(&self) -> Entry {
        let file = self.parse.rsplit('\\').next().unwrap_or("");
        let ending = if self.folder { "" } else { file.rsplit_once('.').map_or("", |n| n.1) };
        Entry { folder: self.folder, name: self.name.clone(), ending: ending.into(), changed: self.changed, size: self.size }
    }

    /// Would it look the same, and be put in the same place?
    fn same(&self, o: &Item) -> bool {
        (&self.name, &self.parse, self.icon.which, self.folder, self.changed, self.size) == (&o.name, &o.parse, o.icon.which, o.folder, o.changed, o.size)
    }
}

/// When a file in this folder was last changed, and its size: the folder knows, so the disk is not asked again.
fn found_as(folder: &IShellFolder, child: *const ITEMIDLIST) -> (u64, u64) {
    let mut f = windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW::default();
    let known = unsafe { SHGetDataFromIDListW(folder, child, SHGDFIL_FINDDATA, &mut f as *mut _ as *mut c_void, std::mem::size_of_val(&f) as i32) }.is_ok();
    let whole = |high: u32, low: u32| (high as u64) << 32 | low as u64;
    if known { (whole(f.ftLastWriteTime.dwHighDateTime, f.ftLastWriteTime.dwLowDateTime), whole(f.nFileSizeHigh, f.nFileSizeLow)) } else { (0, 0) }
}

/// An item with its icon. This takes the time: only on a thread that nothing waits for.
pub(crate) fn make_item(abs: *mut ITEMIDLIST, parse: String, px: i32, (changed, size): (u64, u64)) -> Item {
    let mut sfi = SHFILEINFOW::default();
    unsafe {
        SHGetFileInfoW(PCWSTR(abs as *const u16), windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_PIDL | SHGFI_DISPLAYNAME | SHGFI_ATTRIBUTES);
    }
    let name = sfi.szDisplayName; // copied out: the structure is packed on 32-bit Windows
    let n = name.iter().position(|&c| c == 0).unwrap_or(0);
    Item { name: String::from_utf16_lossy(&name[..n]), icon: icon_of(abs, &parse, changed, size, px), parse, pidl: abs, folder: sfi.dwAttributes & 0x2000_0000 != 0, changed, size, id: None }
}

/// What is in a folder (None: the desktop) and wanted by its full name. None: it cannot be read.
fn children(folder_abs: Option<&Id>, px: i32, wanted: impl Fn(&str) -> bool) -> Option<Vec<Item>> {
    let mut items = Vec::new();
    unsafe {
        let folder: IShellFolder = match folder_abs {
            None => SHGetDesktopFolder().ok()?,
            Some(p) => SHBindToObject(None::<&IShellFolder>, p.0, None::<&IBindCtx>).ok()?,
        };
        let mut en: Option<IEnumIDList> = None;
        folder.EnumObjects(HWND::default(), (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32, &mut en).ok().ok()?;
        let Some(en) = en else { return Some(items) };
        loop {
            let mut ids = [std::ptr::null_mut::<ITEMIDLIST>(); 1];
            if en.Next(&mut ids, None) != S_OK {
                break;
            }
            let found = found_as(&folder, ids[0]);
            let abs = match folder_abs {
                None => ids[0],
                Some(p) => {
                    let c = ILCombine(Some(p.0), Some(ids[0]));
                    ILFree(Some(ids[0]));
                    c
                }
            };
            let parse = parsing_name(abs);
            if wanted(&parse) {
                items.push(make_item(abs, parse, px, found));
            } else {
                ILFree(Some(abs));
            }
        }
    }
    Some(items)
}

// ---------------------------------------------------------------- reading

/// An item list that is given back.
struct Id(*mut ITEMIDLIST);

unsafe impl Send for Id {}

impl Drop for Id {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) };
    }
}

struct Read {
    place: Place,
    px: i32,
    took: u64,
    /// What is in it, and the folders to watch for changes. None: it cannot be read.
    found: Option<(Vec<Item>, Vec<Id>)>,
}

static DONE: Mutex<Vec<Read>> = Mutex::new(Vec::new());
static NEWS: Condvar = Condvar::new();

fn read(place: &Place, px: i32) -> Option<(Vec<Item>, Vec<Id>)> {
    match place {
        None => {
            let dirs = desktop_dirs();
            let mut items = children(None, px, |p| shown_on_desktop(p, &dirs))?;
            for dir in &dirs {
                let ids = numbers_in(dir);
                for i in items.iter_mut().filter(|i| std::path::Path::new(&i.parse).parent() == Some(dir)) {
                    i.id = i.parse.rsplit('\\').next().and_then(|n| ids.get(&n.to_lowercase()).copied());
                }
            }
            // The top of everything (the Recycle Bin and the like are there), and the two folders that make the desktop.
            let top = unsafe { SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None) }.ok();
            Some((items, top.into_iter().chain(dirs.iter().filter_map(|d| parse_path(&d.to_string_lossy()))).map(Id).collect()))
        }
        Some(folder) => {
            let id = Id(parse_path(&folder.to_string_lossy())?);
            Some((children(Some(&id), px, |_| true)?, vec![id]))
        }
    }
}

/// The number of every file and folder in a folder, by its name in lower case. (All in one go: no file is opened for it.)
/// Only where a number is not given out again, as on every disk that Windows itself can be on.
fn numbers_in(dir: &std::path::Path) -> HashMap<String, renames::Id> {
    use windows::Win32::Storage::FileSystem::*;
    const FILE_SUPPORTS_OPEN_BY_FILE_ID: u32 = 0x0100_0000;
    let mut all = HashMap::new();
    let path = wide(&dir.to_string_lossy());
    unsafe {
        let Ok(folder) = CreateFileW(PCWSTR(path.as_ptr()), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) else { return all };
        let mut can = 0u32;
        let lasting = GetVolumeInformationByHandleW(folder, None, None, None, Some(&mut can), None).is_ok() && can & FILE_SUPPORTS_OPEN_BY_FILE_ID != 0;
        let mut part = vec![0u64; if lasting { 8 * 1024 } else { 0 }];
        while lasting && GetFileInformationByHandleEx(folder, FileIdBothDirectoryInfo, part.as_mut_ptr() as *mut c_void, (part.len() * 8) as u32).is_ok() {
            let mut at = part.as_ptr() as *const u8;
            loop {
                let f = &*(at as *const FILE_ID_BOTH_DIR_INFO);
                let name = std::slice::from_raw_parts(std::ptr::addr_of!((*(at as *const FILE_ID_BOTH_DIR_INFO)).FileName) as *const u16, f.FileNameLength as usize / 2);
                // (Some disks say -1 for a number that is too long for this.)
                if f.FileId != 0 && f.FileId != -1 {
                    all.insert(String::from_utf16_lossy(name).to_lowercase(), f.FileId as u64);
                }
                if f.NextEntryOffset == 0 {
                    break;
                }
                at = at.add(f.NextEntryOffset as usize);
            }
        }
        let _ = CloseHandle(folder);
    }
    all
}

struct Busy {
    since: u64,
    /// Something changed on the way: once more after this.
    again: bool,
    /// Nobody asked for it, there was only word of a change.
    told: bool,
}

#[derive(Default)]
struct Reader {
    busy: HashMap<Place, Busy>,
    /// Changed: when each is read again.
    due: HashMap<Place, u64>,
    /// How long a change waits in each, and when it was last read for one.
    pace: HashMap<Place, (u64, u64)>,
    ids: HashMap<Place, Vec<Id>>,
    watched: Watched,
}

#[derive(Default, PartialEq, Clone)]
struct Watched {
    places: Vec<Place>,
    scripts: bool,
    /// Explorer's list of icons: another one means another Explorer, which has to be told anew.
    explorer: isize,
}

thread_local! {
    static READER: RefCell<Reader> = RefCell::new(Reader::default());
    /// Which file is which, whatever its name.
    static FILES: RefCell<Files> = RefCell::new(Files::default());
}

fn icon_size(a: &App) -> i32 {
    a.icon_px * a.max_dpi / 96
}

/// The desktop, and for every folder link the folder it shows. (Those behind another tab too: it opens at once then.)
fn places(a: &App) -> Vec<Place> {
    let mut v = vec![None];
    for d in a.data.iter().filter(|d| !d.portal.is_empty()) {
        let nav = a.wins.iter().find(|w| w.active == d.id).map_or(&[][..], |w| &w.nav);
        let p = Some(portal_folder(d, nav));
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// Have these read.
fn ask(which: &[Place], px: i32, told: bool) {
    for place in which {
        let begin = READER.with(|r| {
            let mut r = r.borrow_mut();
            r.due.remove(place);
            if let Some(b) = r.busy.get_mut(place) {
                b.again = true;
                b.told &= told;
                return false;
            }
            r.busy.insert(place.clone(), Busy { since: now_ms(), again: false, told });
            true
        });
        if !begin {
            continue;
        }
        let p = place.clone();
        let began = std::thread::Builder::new().spawn(move || {
            let t = Instant::now();
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let found = read(&p, px);
            if let Ok(mut d) = DONE.lock() {
                d.push(Read { place: p, px, took: t.elapsed().as_millis() as u64, found });
            }
            NEWS.notify_all();
            post_ctl(WM_READ, 0, LPARAM(0));
            unsafe { CoUninitialize() };
        });
        if began.is_err() {
            READER.with(|r| r.borrow_mut().busy.remove(place));
            changed(place.clone(), RETRY_MS);
        }
    }
}

/// Take in what has been read. Is anything different from before, and has the desktop been read?
fn take() -> (bool, bool) {
    let done = DONE.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default();
    let (mut different, mut desktop) = (false, false);
    for Read { place, px, took, found } in done {
        let Some(size) = app(|a| icon_size(a)) else { continue };
        let was = READER.with(|r| r.borrow_mut().busy.remove(&place));
        let (told, again) = was.map_or((false, false), |b| (b.told, b.again));
        let (items, ids) = match found {
            Some((i, ids)) => (Some(i), ids),
            None => {
                log(&format!("folders: {place:?} cannot be read"));
                changed(place.clone(), RETRY_MS);
                (None, vec![])
            }
        };
        let news = app(|a| {
            let old = if place.is_none() { a.desk_read.then_some(&a.desk) } else { a.read.get(&place.clone().unwrap_or_default()).and_then(|o| o.as_ref()) };
            let news = match (old, &items) {
                (Some(o), Some(n)) => o.len() != n.len() || !o.iter().zip(n).all(|(o, n)| o.same(n)),
                (None, None) => place.as_ref().is_some_and(|p| !a.read.contains_key(p)),
                _ => true,
            };
            match (&place, items) {
                (None, Some(i)) => (a.desk, a.desk_read) = (i, true),
                (None, None) => {}
                (Some(p), i) => drop(a.read.insert(p.clone(), i)),
            }
            news
        })
        .unwrap_or(false);
        READER.with(|r| {
            let mut r = r.borrow_mut();
            if !ids.is_empty() {
                r.ids.insert(place.clone(), ids);
            }
            if told {
                // A place that is always busy, or that takes long to read, is looked at less often.
                let pace = r.pace.get(&place).map_or(SOON_MS, |p| p.0);
                let next = if news { SOON_MS } else { pace * 2 };
                r.pace.insert(place.clone(), (next.max(took * 10).min(LATE_MS), now_ms()));
            }
        });
        different |= news;
        desktop |= place.is_none();
        if again || px != size {
            ask(&[place], size, told);
        }
    }
    (different, desktop)
}

/// There is word of a change: read this place in a moment.
pub(crate) fn changed(place: Place, after: u64) {
    let now = now_ms();
    READER.with(|r| {
        let mut r = r.borrow_mut();
        // (After a quiet while a place is as quick as any.)
        let pace = r.pace.get(&place).filter(|p| now.saturating_sub(p.1) < 10_000).map_or(SOON_MS, |p| p.0);
        let at = now + after.max(pace);
        let due = r.due.entry(place).or_insert(at);
        *due = at.min(*due);
    });
    wind();
}

/// Set the timer for what is due first.
fn wind() {
    if let Some(first) = READER.with(|r| r.borrow().due.values().min().copied()) {
        let ms = first.saturating_sub(now_ms()).clamp(10, 60_000) as u32;
        unsafe { SetTimer(Some(CTL.with(|c| c.get())), T_RELOAD, ms, None) };
    }
}

/// The timer: read what is due.
pub(crate) fn tick() {
    unsafe {
        let _ = KillTimer(Some(CTL.with(|c| c.get())), T_RELOAD);
    }
    let Some((shown, px)) = app(|a| (places(a), icon_size(a))) else { return };
    let now = now_ms();
    let due = READER.with(|r| {
        let mut r = r.borrow_mut();
        r.due.retain(|p, _| shown.contains(p));
        r.due.iter().filter(|(_, at)| **at <= now + 5).map(|(p, _)| p.clone()).collect::<Vec<_>>()
    });
    ask(&due, px, true);
    wind();
}

/// A place was read (`WM_READ`).
pub(crate) fn arrived() {
    let (different, desktop) = take();
    if different || desktop {
        show(different);
    }
}

/// Read everything again after something was done, and show it. What is not there in a moment shows when it is.
pub(crate) fn reload_within(ms: u64) {
    thumbs::follow_explorer();
    let Some((which, px, new)) = app(|a| {
        let v = places(a);
        let new = v.iter().flatten().any(|p| !a.read.contains_key(p));
        (v, icon_size(a), new)
    }) else {
        return;
    };
    ask(&which, px, false);
    let ms = if new { ms.max(WAIT_NEW_MS) } else { ms };
    let begun = Instant::now();
    loop {
        take();
        let left = READER.with(|r| still_to_wait(r.borrow().busy.iter().map(|(p, b)| (p.is_none(), now_ms().saturating_sub(b.since))), ms, begun.elapsed().as_millis() as u64));
        let Ok(done) = DONE.lock() else { break };
        if left == 0 {
            break;
        }
        if done.is_empty() {
            let _ = NEWS.wait_timeout(done, Duration::from_millis(left));
        }
    }
    show(true);
}

/// How much longer to wait for what is being read, given as (is it the desktop, for how long already). For the desktop
/// that is `ms`, for a folder never long, and not at all for one that has been at it for a while: its computer is away.
fn still_to_wait(busy: impl Iterator<Item = (bool, u64)>, ms: u64, waited: u64) -> u64 {
    busy.filter(|(_, since)| *since < 2_000).map(|(desktop, _)| if desktop { ms } else { ms.min(WAIT_NEW_MS) }.saturating_sub(waited)).max().unwrap_or(0)
}

/// "Refresh": nothing that was kept is trusted.
pub(crate) fn refresh() {
    forget_icons(None);
    custom::look_again();
    reload_all();
}

/// Re-read the desktop and every bound, then make the native icons match.
pub(crate) fn reload_all() {
    reload_within(WAIT_MS);
}

/// Give a window the icons of what it shows, as far as that has been read.
pub(crate) fn rebuild_win_items(a: &mut App, wi: usize) {
    let active = a.wins[wi].active;
    let Some(d) = a.data.iter().find(|d| d.id == active) else { return };
    let items: Vec<Item> = if d.portal.is_empty() {
        d.items.iter().filter_map(|p| a.desk.iter().find(|i| i.parse.eq_ignore_ascii_case(p)).cloned()).collect()
    } else {
        let mut v = a.read.get(&portal_folder(d, &a.wins[wi].nav)).cloned().flatten().unwrap_or_default();
        arrange(&mut v, d.order, Item::entry);
        v
    };
    if let Some(items) = search::reloaded(a, wi, items) {
        search::put(&mut a.wins[wi], items);
    }
}

/// The words for a folder link that shows nothing.
pub(crate) fn nothing(a: &App, folder: &std::path::Path) -> &'static str {
    match a.read.get(folder) {
        Some(Some(_)) => "This folder is empty",
        Some(None) => "This folder can\u{2019}t be reached",
        None => "Opening\u{2026}",
    }
}

/// Show in the bounds what is known.
fn show(redraw: bool) {
    // While the desktop is being read, what is not on the list may just be new.
    let sure = READER.with(|r| !r.borrow().busy.contains_key(&None));
    let Some((hwnds, sure, news, (sorted, waiting))) = app(|a| {
        let sure = sure && a.desk_read && !a.desk.is_empty();
        let mut news = renames::News::default();
        if sure {
            // Follow what has another name now, and forget what no longer exists on the desktop.
            let here: Vec<Here> = a.desk.iter().map(|i| Here { path: &i.parse, name: &i.name, id: i.id }).collect();
            let mut bounds: Vec<&mut Vec<String>> = a.data.iter_mut().filter(|d| d.portal.is_empty()).map(|d| &mut d.items).collect();
            news = FILES.with(|f| f.borrow_mut().follow(&here, &mut bounds, now_ms()));
        }
        // New arrivals go into the bound chosen for their kind.
        let sorted = if sure { sorting::sort_new(a) } else { (false, false) };
        for wi in 0..a.wins.len() {
            rebuild_win_items(a, wi);
        }
        // Folders that no bound shows any more. (Those on the way back up stay: they show at once then.)
        let keep: HashSet<PathBuf> = a.data.iter().map(|d| PathBuf::from(&d.portal)).chain(a.wins.iter().flat_map(|w| w.nav.iter().cloned())).collect();
        a.read.retain(|p, _| keep.contains(p));
        (a.wins.iter().map(|w| w.hwnd).collect::<Vec<_>>(), sure, news, sorted)
    }) else {
        return;
    };
    if sorted || news.changed {
        save_all();
    }
    if waiting {
        changed(None, 500);
    } else if news.again {
        changed(None, renames::GONE_MS);
    }
    native::renamed(&news.names);
    lay_out(true, sure);
    // Items just moved onto the desktop get placed once Explorer has shown them.
    let todo: Vec<(String, i32, i32, u8)> = PENDING_PLACE.with(|p| p.borrow_mut().drain(..).collect());
    if !todo.is_empty() {
        let here: Vec<String> = native::list().into_iter().map(|(n, _)| n).collect();
        let (ready, later): (Vec<_>, Vec<_>) = todo.into_iter().partition(|(n, ..)| here.contains(n));
        native::place_many(&ready.iter().map(|(n, x, y, _)| (n.clone(), *x, *y)).collect::<Vec<_>>());
        let later: Vec<_> = later.into_iter().filter(|t| t.3 < 8).map(|(n, x, y, k)| (n, x, y, k + 1)).collect();
        if !later.is_empty() {
            PENDING_PLACE.with(|p| p.borrow_mut().extend(later));
            changed(None, 300);
        }
    }
    raise_bounds();
    if redraw || sorted || news.changed {
        for h in hwnds {
            invalidate(h);
        }
    }
    watch();
}

// ---------------------------------------------------------------- word of changes

/// Have Explorer tell of changes in the places that are shown: in them and not in what is inside them, let alone on the
/// whole PC. (It once was the whole PC, Bounds' own files with it: with an Explorer window open there, saving where the
/// icons are was itself a change, after which everything was read and saved again, without end.)
pub(crate) fn watch() {
    let ctl = CTL.with(|c| c.get());
    if ctl.is_invalid() {
        return;
    }
    let Some((places, scripts)) = app(|a| (places(a), a.data.iter().any(|d| d.widget_kind() == "custom"))) else { return };
    let explorer = native::listview().map_or(0, |h| h.0 as isize);
    let new = READER.with(|r| {
        let mut r = r.borrow_mut();
        r.ids.retain(|p, _| places.contains(p));
        r.pace.retain(|p, _| places.contains(p));
        let places: Vec<Place> = places.into_iter().filter(|p| r.ids.contains_key(p)).take(MOST).collect();
        let now = Watched { places, scripts, explorer };
        if r.watched == now {
            return None;
        }
        r.watched = now.clone();
        Some(now.places.iter().map(|p| r.ids[p].iter().map(|id| id.0).collect::<Vec<_>>()).collect::<Vec<_>>())
    });
    let Some(new) = new else { return };
    stop();
    for (i, ids) in new.iter().enumerate() {
        listen(ctl, ids, false, i);
    }
    // The scripts of custom widgets and the folders with their pictures, so that a change is seen at once.
    if let Some(id) = scripts.then(|| parse_path(&bounds_core::script::folder().to_string_lossy())).flatten().map(Id) {
        listen(ctl, &[id.0], true, MOST);
    }
}

fn listen(ctl: HWND, ids: &[*mut ITEMIDLIST], inside: bool, which: usize) {
    let events = SHCNE_DISKEVENTS.0 | SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0;
    let entries: Vec<SHChangeNotifyEntry> = ids.iter().map(|p| SHChangeNotifyEntry { pidl: *p, fRecursive: BOOL(inside as i32) }).collect();
    let id = unsafe { SHChangeNotifyRegister(ctl, SHCNRF_SOURCE(0x0003), events as i32, WM_CHANGED + which as u32, entries.len() as i32, entries.as_ptr()) };
    NOTIFY.with(|n| n.borrow_mut().push(id));
}

pub(crate) fn stop() {
    for id in NOTIFY.with(|n| n.borrow_mut().drain(..).collect::<Vec<_>>()) {
        unsafe {
            let _ = SHChangeNotifyDeregister(id);
        }
    }
}

/// Explorer says that something changed (`WM_CHANGED` and the numbers above it).
pub(crate) fn told(ctl: HWND, which: usize, wp: WPARAM, lp: LPARAM) {
    if which == MOST {
        unsafe { SetTimer(Some(ctl), T_SCRIPTS, 250, None) };
        return;
    }
    if lp.0 as u32 & (SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0) as u32 != 0 {
        // Icons became others, and it does not say whose.
        forget_icons(None);
        for p in app(|a| places(a)).unwrap_or_default() {
            changed(p, 0);
        }
        return;
    }
    // The one or two items it is about.
    if wp.0 != 0 {
        for id in unsafe { *(wp.0 as *const [*const ITEMIDLIST; 2]) } {
            if !id.is_null() {
                forget_icons(Some(&parsing_name(id)));
            }
        }
    }
    if let Some(p) = READER.with(|r| r.borrow().watched.places.get(which).cloned()) {
        changed(p, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_away_holds_nothing_up() {
        let wait = |busy: &[(bool, u64)], ms, waited| still_to_wait(busy.iter().copied(), ms, waited);
        assert_eq!(wait(&[], 2_000, 0), 0);
        // At the start the desktop is waited for, a folder only for a moment.
        assert_eq!(wait(&[(true, 0), (false, 0)], 2_000, 0), 2_000);
        assert_eq!(wait(&[(false, 100)], 2_000, 100), 50);
        assert_eq!(wait(&[(false, 200)], 2_000, 200), 0);
        // Later, one that has been read for long is not waited for at all.
        assert_eq!(wait(&[(false, 5_000)], WAIT_MS, 0), 0);
        assert_eq!(wait(&[(false, 5_000), (true, 10)], WAIT_MS, 10), 70);
    }

    #[test]
    fn a_folder_is_read_with_its_icons() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let dir = std::env::temp_dir().join(format!("bounds-folders-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Inside")).unwrap();
        std::fs::write(dir.join("One.txt"), "1").unwrap();
        let (mut items, ids) = read(&Some(dir.clone()), 48).unwrap();
        items.sort_by(|a, b| a.parse.cmp(&b.parse));
        assert_eq!((items.len(), ids.len()), (2, 1));
        assert!(items[0].folder && items[0].parse.ends_with("Inside") && items[1].parse.ends_with("One.txt") && items[1].size == 1);
        assert_eq!(items[1].icon.pixels(48).unwrap().len(), 48 * 48);
        // Read again, nothing is different, and the icon is the one that is there already.
        let again = read(&Some(dir.clone()), 48).unwrap().0;
        let one = again.iter().find(|i| i.parse == items[1].parse).unwrap();
        assert!(one.same(&items[1]) && Arc::ptr_eq(&one.icon, &items[1].icon));
        // A file has the same number under another name, and a new one with the old name has another.
        let first = numbers_in(&dir);
        assert_eq!(first.len(), 4); // with "." and ".."
        std::fs::rename(dir.join("One.txt"), dir.join("Two.txt")).unwrap();
        std::fs::write(dir.join("One.txt"), "1").unwrap();
        let then = numbers_in(&dir);
        assert!(then["two.txt"] == first["one.txt"] && then["one.txt"] != first["one.txt"] && then["inside"] == first["inside"]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(read(&Some(dir.clone()), 48).is_none() && numbers_in(&dir).is_empty());
    }
}

//! Looking for a file in a folder link: a box in its title bar, and in the bound only what has the typed words in its
//! name, from the folder it shows at once and from the ones inside it as they are looked through. Esc ends it, and so
//! does a click anywhere else: a bound never stays half empty because of a search that somebody forgot.
use bounds_core::order::{arrange, Order};
use bounds_core::seek;

use super::*;

/// The box has news for the bound: one of the numbers below.
pub(crate) const WM_FIND: u32 = WM_APP + 66;
/// The folders inside were looked through (as far as `FOUND` says).
pub(crate) const WM_FOUND: u32 = WM_APP + 67;
pub(crate) const TYPED: usize = 0;
const LEAVE: usize = 1;
const TO_RESULTS: usize = 2;

/// So long after the last letter the folders inside are looked through, and so often there is word of what was found.
const WAIT_MS: u64 = 180;
const TELL_MS: u64 = 400;

pub(crate) struct Find {
    hwnd: isize,
    edit: HWND,
    /// The folder it looks in: when the bound shows another one, the search is over.
    folder: PathBuf,
    words: Vec<String>,
    /// Everything in that folder, and what was found in the ones inside it.
    all: Vec<Item>,
    found: Vec<Item>,
    run: u64,
    busy: bool,
}

impl Drop for Find {
    fn drop(&mut self) {
        if let Ok(mut r) = RUNS.lock() {
            r.remove(&self.hwnd);
        }
        // (Nothing in here asks for the app, which can be in use now: the box only posts its messages.)
        unsafe {
            let host = GetParent(self.edit).unwrap_or_default();
            let _ = DestroyWindow(self.edit);
            if !host.is_invalid() && class_of(host) == "BoundsEditHost" {
                let _ = DestroyWindow(host);
            }
        }
    }
}

/// The number of the search each bound waits for; a thread whose number is no longer here stops.
static RUNS: Mutex<std::collections::BTreeMap<isize, u64>> = Mutex::new(std::collections::BTreeMap::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Bound, number of the search, what it found so far, and whether that is all.
static FOUND: Mutex<Vec<(isize, u64, Vec<Item>, bool)>> = Mutex::new(Vec::new());

/// Is something being looked for in this bound?
pub(crate) fn on(hwnd: HWND) -> bool {
    app(|a| win_index(a, hwnd).is_some_and(|wi| a.wins[wi].find.is_some())).unwrap_or(false)
}

/// The words for an empty bound while something is looked for.
pub(crate) fn nothing(f: &Find) -> &'static str {
    if f.busy { "Searching\u{2026}" } else { "Nothing found" }
}

pub(crate) fn is_box(f: &Option<Find>, edit: HWND) -> bool {
    f.as_ref().is_some_and(|f| f.edit == edit)
}

/// Where the search box is in the title bar.
pub(crate) fn field(l: &Lay) -> RECT {
    let s = |v: i32| v * l.s / 96;
    let room = (l.strip.right - l.strip.left).max(s(40));
    let w = room.min(s(380));
    let left = ((l.w - w) / 2).clamp(l.strip.left, (l.strip.left + room - w).max(l.strip.left));
    RECT { left, top: l.title_h / 2 - s(11), right: left + w, bottom: l.title_h / 2 + s(11) }
}

/// Of that, the part one types in (beside the magnifier), for letters of this height.
fn inside(l: &Lay, line: i32) -> RECT {
    let f = field(l);
    let top = l.title_h / 2 - line / 2;
    RECT { left: f.left + l.s * 28 / 96, top, right: (f.right - l.s * 8 / 96).max(f.left + l.s * 30 / 96), bottom: top + line }
}

/// Place and font of the box, for the bound as it is now.
fn spot(hwnd: HWND) -> Option<(RECT, HFONT)> {
    let cr = client(hwnd);
    app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        let d = a.data.iter().find(|d| d.id == w.active).filter(|d| !d.portal.is_empty())?;
        let l = lay(hwnd, &cr, d.explore, native::spacing(), a.icon_px);
        let font = style_fonts(a, &style_of(a, &w_theme(a, w)), l.s).1;
        let line = unsafe {
            let dc = GetDC(None);
            let old = SelectObject(dc, font.into());
            let mut tm = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut tm);
            SelectObject(dc, old);
            ReleaseDC(None, dc);
            tm.tmHeight
        };
        Some((inside(&l, line), font))
    })
    .flatten()
}

/// Begin to look for something in a folder link (or go to the box again).
pub(crate) fn begin(hwnd: HWND) {
    if let Some(edit) = app(|a| win_index(a, hwnd).and_then(|wi| a.wins[wi].find.as_ref().map(|f| f.edit))).flatten() {
        unsafe {
            let _ = SetFocus(Some(edit));
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        return;
    }
    finish_edit(hwnd, true);
    let Some((r, font)) = spot(hwnd) else { return };
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    let Some(edit) = text_box(hwnd, &r, "", font, style) else { return };
    unsafe {
        let _ = SetWindowSubclass(edit, Some(box_sub), 1, hwnd.0 as usize);
    }
    let began = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let folder = portal_folder(a.data.iter().find(|d| d.id == w.active)?, &w.nav);
        let all = w.items.clone();
        a.wins[wi].find = Some(Find { hwnd: hwnd.0 as isize, edit, folder, words: vec![], all, found: vec![], run: 0, busy: false });
        Some(())
    })
    .flatten();
    if began.is_none() {
        return;
    }
    reveal_set(hwnd, 1.0);
    unsafe {
        let _ = SetFocus(Some(edit));
    }
    hover_watch();
    invalidate(hwnd);
}

/// The search is over: the bound shows its folder again, with what was chosen still chosen.
pub(crate) fn end(hwnd: HWND) {
    let was = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &mut a.wins[wi];
        let mut f = w.find.take()?;
        let all = std::mem::take(&mut f.all);
        put(w, all);
        w.scroll = 0;
        let typing = unsafe { GetFocus() } == f.edit;
        Some((w.sel.first().copied(), typing))
    })
    .flatten();
    let Some((chosen, typing)) = was else { return };
    match chosen {
        Some(i) => keys::select(hwnd, i),
        None => invalidate(hwnd),
    }
    if keys::on(hwnd) {
        keys::back(hwnd);
    } else if typing {
        unsafe {
            let _ = SetFocus(Some(hwnd));
        }
        return_focus_to_desktop();
    }
}

/// The mouse was pressed here: every search in another place is over.
pub(crate) fn pressed_at(p: POINT) {
    if MODAL.with(|m| m.get()) > 0 {
        return; // (in a menu, say)
    }
    let searching: Vec<HWND> = app(|a| a.wins.iter().filter(|w| w.find.is_some()).map(|w| w.hwnd).collect()).unwrap_or_default();
    for h in searching {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(h, &mut r);
        }
        if !pt_in(&r, p.x, p.y) {
            end(h);
        }
    }
}

pub(crate) fn end_all() {
    for h in app(|a| a.wins.iter().filter(|w| w.find.is_some()).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default() {
        end(h);
    }
}

/// A press in the title bar of a bound that is searching. True: it was in the box, which has the keyboard now.
pub(crate) fn pressed_bar(hwnd: HWND, l: &Lay, x: i32, y: i32) -> bool {
    if !pt_in(&field(l), x, y) {
        return false;
    }
    let edit = app(|a| win_index(a, hwnd).and_then(|wi| a.wins[wi].find.as_ref().map(|f| f.edit))).flatten();
    if let Some(edit) = edit {
        unsafe {
            let _ = SetFocus(Some(edit));
        }
    }
    edit.is_some()
}

/// The bound was moved or became larger: the box goes along.
pub(crate) fn place(hwnd: HWND) {
    let Some(edit) = app(|a| win_index(a, hwnd).and_then(|wi| a.wins[wi].find.as_ref().map(|f| f.edit))).flatten() else { return };
    let Some((r, _)) = spot(hwnd) else { return };
    let (rb, w, h) = (rect_in_parent(hwnd), r.right - r.left, r.bottom - r.top);
    unsafe {
        let host = GetParent(edit).unwrap_or_default();
        let _ = SetWindowPos(host, Some(HWND_TOP), rb.left + r.left, rb.top + disp_y(hwnd, r.top), w, h, SWP_NOACTIVATE);
        let _ = SetWindowPos(edit, None, 0, 0, w, h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE);
    }
}

pub(crate) fn act(hwnd: HWND, what: usize) {
    match what {
        TYPED => typed(hwnd),
        LEAVE => end(hwnd),
        TO_RESULTS => {
            let first = app(|a| win_index(a, hwnd).filter(|wi| !a.wins[*wi].items.is_empty()).map(|wi| a.wins[wi].sel.first().copied().unwrap_or(0))).flatten();
            if let Some(i) = first {
                unsafe {
                    let _ = SetFocus(Some(hwnd));
                }
                keys::take(hwnd);
                keys::select(hwnd, i);
            }
        }
        _ => {}
    }
}

/// The words changed: show what fits at once, and have the folders inside looked through.
fn typed(hwnd: HWND) {
    let Some(edit) = app(|a| win_index(a, hwnd).and_then(|wi| a.wins[wi].find.as_ref().map(|f| f.edit))).flatten() else { return };
    unsafe {
        let _ = InvalidateRect(Some(edit), None, true); // (the hint comes or goes)
    }
    let words = seek::words(&edit_text(edit));
    app(|a| {
        let px = a.icon_px * a.max_dpi / 96;
        let wi = win_index(a, hwnd)?;
        let f = a.wins[wi].find.as_mut().filter(|f| f.words != words)?;
        // What no longer fits goes; the rest stays until there is word from the new search.
        f.words = words;
        f.found.retain(|x| seek::fits(file_name(&x.parse), &f.words) && !f.words.is_empty());
        look(f, px);
        a.wins[wi].scroll = 0;
        a.wins[wi].sel.clear();
        fill(a, wi);
        Some(())
    });
    invalidate(hwnd);
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or("")
}

/// Have the folders inside looked through, on a thread of its own.
fn look(f: &mut Find, px: i32) {
    let Ok(mut runs) = RUNS.lock() else { return };
    if f.words.is_empty() {
        runs.remove(&f.hwnd);
        (f.busy, f.run) = (false, 0);
        return;
    }
    let (hwnd, run, folder, words) = (f.hwnd, NEXT.fetch_add(1, Ordering::Relaxed), f.folder.clone(), f.words.clone());
    runs.insert(hwnd, run);
    (f.busy, f.run) = (true, run);
    std::thread::spawn(move || {
        let wanted = || RUNS.lock().is_ok_and(|r| r.get(&hwnd) == Some(&run));
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        // What was found, with its icons: making them takes a moment too, so that is done here and once for each.
        let mut made: std::collections::HashMap<PathBuf, Item> = Default::default();
        let mut tell = |found: &[seek::Found], all: bool| {
            let mut items = vec![];
            for x in found {
                if !made.contains_key(&x.path) && wanted() {
                    let path = x.path.to_string_lossy();
                    if let Some(p) = parse_path(&path) {
                        made.insert(x.path.clone(), folders::make_item(p, path.into_owned(), px, (x.changed, x.size)));
                    }
                }
                items.extend(made.get(&x.path).cloned());
            }
            if let Ok(mut l) = FOUND.lock() {
                l.push((hwnd, run, items, all));
            }
            post_ctl(WM_FOUND, 0, LPARAM(0));
        };
        std::thread::sleep(std::time::Duration::from_millis(WAIT_MS));
        let (mut told, mut said) = (now_ms(), 0);
        let found = seek::look(&folder, &words, |so_far| {
            if so_far.len() > said && now_ms().saturating_sub(told) > TELL_MS {
                (told, said) = (now_ms(), so_far.len());
                tell(so_far, false);
            }
            wanted()
        });
        if wanted() {
            tell(&found, true);
        }
        drop(made);
        unsafe { CoUninitialize() };
    });
}

/// Word from the threads.
pub(crate) fn arrived() {
    let news = FOUND.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default();
    for (h, run, found, all) in news {
        let hwnd = HWND(h as *mut c_void);
        let mine = app(|a| {
            let wi = win_index(a, hwnd)?;
            let f = a.wins[wi].find.as_mut().filter(|f| f.run == run)?;
            f.busy = !all;
            f.found = found;
            fill(a, wi);
            Some(())
        })
        .flatten();
        if mine.is_some() {
            invalidate(hwnd);
        }
    }
}

/// The folder was read again. None: the bound shows these now, or what fits of them. Otherwise nothing is looked for.
pub(crate) fn reloaded(a: &mut App, wi: usize, items: Vec<Item>) -> Option<Vec<Item>> {
    let px = a.icon_px * a.max_dpi / 96;
    let w = &a.wins[wi];
    let here = a.data.iter().find(|d| d.id == w.active && !d.portal.is_empty()).map(|d| portal_folder(d, &w.nav));
    let w = &mut a.wins[wi];
    match &mut w.find {
        None => return Some(items),
        Some(f) if here.as_ref() == Some(&f.folder) => {
            f.all = items;
            // (A search that is still going on is not begun again: files that change all the time would never let it end.)
            if !f.busy {
                look(f, px);
            }
        }
        Some(_) => {
            w.find = None;
            return Some(items);
        }
    }
    fill(a, wi);
    None
}

/// Show what fits.
fn fill(a: &mut App, wi: usize) {
    let order = a.data.iter().find(|d| d.id == a.wins[wi].active).map(|d| d.order).unwrap_or(Order::Name);
    let w = &mut a.wins[wi];
    let Some(f) = &w.find else { return };
    // (By the file's own name too: Explorer can hide its ending.)
    let fits = |i: &&Item| seek::fits(&i.name, &f.words) || seek::fits(file_name(&i.parse), &f.words);
    let mut items: Vec<Item> = f.all.iter().filter(fits).cloned().collect();
    let mut more = f.found.clone();
    arrange(&mut more, order, Item::entry);
    items.extend(more);
    put(w, items);
}

/// Give a bound these icons; those that were chosen stay so.
pub(crate) fn put(w: &mut Win, items: Vec<Item>) {
    let kept: Vec<String> = w.sel.iter().filter_map(|&i| w.items.get(i).map(|it| it.parse.to_lowercase())).collect();
    w.items = items;
    w.sel = (0..w.items.len()).filter(|&i| kept.contains(&w.items[i].parse.to_lowercase())).collect();
    w.anchor = w.anchor.filter(|&i| i < w.items.len());
}

/// What was found can lie in several folders, but Explorer's menu and a drag are for one: of the chosen icons only
/// those stay chosen that lie beside this one.
pub(crate) fn one_folder(hwnd: HWND, at: Option<usize>) {
    let fewer = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &mut a.wins[wi];
        w.find.as_ref()?;
        let at = at.or(w.anchor).filter(|i| w.sel.contains(i)).or(w.sel.last().copied())?;
        let home = |i: usize| w.items.get(i).and_then(|it| it.parse.rsplit_once('\\')).map(|p| p.0.to_lowercase());
        let kept: Vec<usize> = w.sel.iter().copied().filter(|&i| home(i) == home(at)).collect();
        let fewer = kept.len() < w.sel.len();
        w.sel = kept;
        fewer.then_some(())
    })
    .flatten();
    if fewer.is_some() {
        invalidate(hwnd);
    }
}

/// What the empty box is for. (Windows can draw such a hint itself, but in a grey that a dark theme swallows.)
fn hint(edit: HWND, bound: HWND) {
    let colours = app(|a| {
        let w = &a.wins[win_index(a, bound)?];
        Some(title_box(bound, &style_of(a, &w_theme(a, w))))
    })
    .flatten();
    let Some((ink, back)) = colours else { return };
    let mix = |shift: u32| (((ink.0 >> shift & 255) * 60 + (back.0 >> shift & 255) * 40) / 100) << shift;
    unsafe {
        let _ = HideCaret(Some(edit));
        let dc = GetDC(Some(edit));
        let font = HFONT(SendMessageW(edit, WM_GETFONT, None, None).0 as *mut c_void);
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(mix(0) | mix(8) | mix(16)));
        let mut r = client(edit);
        let mut text: Vec<u16> = "Search this folder".encode_utf16().collect();
        DrawTextW(dc, &mut text, &mut r, DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, old);
        ReleaseDC(Some(edit), dc);
        let _ = ShowCaret(Some(edit));
    }
}

unsafe extern "system" fn box_sub(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, bound: usize) -> LRESULT {
    let key = VIRTUAL_KEY(wp.0 as u16);
    let what = match key {
        VK_ESCAPE => Some(LEAVE),
        VK_RETURN | VK_DOWN | VK_TAB => Some(TO_RESULTS),
        _ => None,
    };
    match msg {
        WM_KEYDOWN => {
            if let Some(what) = what {
                unsafe {
                    let _ = PostMessageW(Some(HWND(bound as *mut c_void)), WM_FIND, WPARAM(what), LPARAM(0));
                }
                return LRESULT(0);
            }
        }
        WM_CHAR if [VK_ESCAPE, VK_RETURN, VK_TAB].contains(&key) => return LRESULT(0),
        WM_PAINT if unsafe { GetWindowTextLengthW(hwnd) } == 0 => {
            let r = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            hint(hwnd, HWND(bound as *mut c_void));
            return r;
        }
        WM_NCDESTROY => unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(box_sub), 1);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

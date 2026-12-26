//! Using bounds without a mouse. Ctrl+Alt+B shows the desktop and goes to a bound; from there Tab goes to the next
//! one, Ctrl+Tab to the next tab, the menu key opens a menu, and letters go to an icon by its name. A ring shows
//! which bound the keys go to.
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use super::*;

pub(crate) const HK_GO: i32 = 2;
pub(crate) const T_GO: usize = 25;

/// How long the letters of a name may be apart.
const TYPING_MS: u64 = 1000;

thread_local! {
    /// The bound the keys go to, while they are what is being used (and not the mouse).
    static AT: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// The one before that: where to come back to.
    static LAST: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static TYPED: RefCell<(String, u64)> = const { RefCell::new((String::new(), 0)) };
    /// Where a menu opens that a key asked for.
    static MENU_AT: Cell<Option<POINT>> = const { Cell::new(None) };
}

/// Do the keys go to this bound, with the ring round it?
pub(crate) fn on(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && AT.with(|a| a.get()) == hwnd
}

/// Where a menu opens: at the pointer, or beside what a key asked it for.
pub(crate) fn menu_point() -> POINT {
    MENU_AT.with(|m| m.get()).unwrap_or_else(cursor_pos)
}

/// The keys are used on this bound from now on.
pub(crate) fn take(hwnd: HWND) {
    let before = AT.with(|a| a.replace(hwnd));
    if before == hwnd {
        return;
    }
    LAST.with(|l| l.set(hwnd));
    // Only one bound shows a selected icon. (`anchor` still knows which it was here.)
    app(|a| win_index(a, before).map(|wi| a.wins[wi].sel.clear()));
    shut(before);
    invalidate(hwnd);
}

/// The mouse is used again, or another window has the keyboard: no ring any more.
pub(crate) fn done() {
    shut(AT.with(|a| a.replace(HWND::default())));
}

fn shut(hwnd: HWND) {
    if hwnd.is_invalid() || !alive(hwnd) {
        return;
    }
    if !cursor_in_window(hwnd) {
        reveal_set(hwnd, 0.0);
    }
    invalidate(hwnd);
}

/// The bound lost the keyboard to `to`. (Its own text box and its menus do not count.)
pub(crate) fn lost(hwnd: HWND, to: HWND) {
    // (The box a name is typed in can lie in a window of its own over the bound.)
    let own = !to.is_invalid() && unsafe { IsChild(hwnd, to).as_bool() || class_of(GetParent(to).unwrap_or_default()) == "BoundsEditHost" };
    if on(hwnd) && !own && MENU_AT.with(|m| m.get()).is_none() {
        done();
    }
}

/// A name or a note was typed in the bound, and its text box is gone: the keys go to the bound again.
pub(crate) fn back(hwnd: HWND) {
    if !on(hwnd) {
        return;
    }
    if on_desktop(unsafe { GetForegroundWindow() }) {
        unsafe {
            let _ = SetFocus(Some(hwnd));
        }
    } else {
        done();
    }
}

/// Go to a bound: it gets the keyboard, opens if it is rolled up, and a screen reader says its name.
fn enter(hwnd: HWND) {
    take(hwnd);
    unsafe {
        let _ = SetFocus(Some(hwnd));
    }
    reveal_set(hwnd, 1.0);
    let mut first = None;
    app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        if w.sel.is_empty() && !w.items.is_empty() {
            first = Some(w.anchor.unwrap_or(0).min(w.items.len() - 1));
        }
        Some(())
    });
    access::changed(hwnd, EVENT_OBJECT_FOCUS, 0);
    match first {
        Some(i) => select(hwnd, i),
        None => invalidate(hwnd),
    }
}

/// Every bound, as one reads them: screen by screen from the left, and on each in rows from the top.
fn in_order() -> Vec<HWND> {
    let hs: Vec<HWND> = app(|a| a.wins.iter().map(|w| w.hwnd).collect()).unwrap_or_default();
    let places: Vec<(i32, RECT)> = hs
        .iter()
        .map(|h| unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(*h, &mut r);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut mi);
            (mi.rcMonitor.left, r)
        })
        .collect();
    reading_order(&places).into_iter().map(|i| hs[i]).collect()
}

/// The order in which one would read these (left edge of its screen, rectangle): those that begin above the middle of
/// the first in a row are in that row.
fn reading_order(places: &[(i32, RECT)]) -> Vec<usize> {
    let mut left: Vec<usize> = (0..places.len()).collect();
    left.sort_by_key(|&i| (places[i].0, places[i].1.top, places[i].1.left));
    let mut out = vec![];
    while let Some(&first) = left.first() {
        let (screen, r) = places[first];
        let middle = r.top + (r.bottom - r.top) / 2;
        let (mut row, rest): (Vec<usize>, Vec<usize>) = left.into_iter().partition(|&i| i == first || (places[i].0 == screen && places[i].1.top < middle));
        row.sort_by_key(|&i| (places[i].1.left, places[i].1.top));
        out.append(&mut row);
        left = rest;
    }
    out
}

/// Tab: the next bound (or the one before).
fn next_bound(hwnd: HWND, back: bool) {
    let all = in_order();
    if let Some(i) = all.iter().position(|h| *h == hwnd) {
        enter(all[(i + if back { all.len() - 1 } else { 1 }) % all.len()]);
    }
}

/// Ctrl+Tab: the next tab of this bound (or the one before).
fn next_tab(hwnd: HWND, back: bool) {
    let to = app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        let tabs = members_ro(a, w.group);
        let i = tabs.iter().position(|t| a.data[*t].id == w.active)?;
        (tabs.len() > 1).then(|| (i + if back { tabs.len() - 1 } else { 1 }) % tabs.len())
    })
    .flatten();
    if let Some(i) = to {
        access::show_tab(hwnd, i);
        enter(hwnd);
    }
}

/// The keys this module knows, pressed in a bound. False: it is not one of them.
pub(crate) fn pressed(hwnd: HWND, key: VIRTUAL_KEY) -> bool {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    match key {
        VK_TAB if down(VK_CONTROL) => next_tab(hwnd, down(VK_SHIFT)),
        VK_TAB => next_bound(hwnd, down(VK_SHIFT)),
        VK_PRIOR | VK_NEXT => {
            take(hwnd);
            return widgets::turn(hwnd, if key == VK_NEXT { 1 } else { -1 });
        }
        VK_SPACE => return widgets::press(hwnd),
        VK_BACK if access::go_up(hwnd) => enter(hwnd),
        _ => return false,
    }
    true
}

/// Esc with nothing selected: the keyboard goes back to the icons on the desktop.
pub(crate) fn leave() {
    done();
    return_focus_to_desktop();
}

/// A letter was typed in a bound: go to the icon whose name begins with what was typed.
pub(crate) fn typed(hwnd: HWND, c: char) {
    if c.is_control() {
        return;
    }
    let now = now_ms();
    let text = TYPED.with(|t| {
        let mut t = t.borrow_mut();
        if now.saturating_sub(t.1) > TYPING_MS {
            t.0.clear();
        }
        t.0.extend(c.to_lowercase());
        t.1 = now;
        t.0.clone()
    });
    let to = app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        named(&w.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), w.sel.last().copied(), &text)
    })
    .flatten();
    if let Some(i) = to {
        take(hwnd);
        select(hwnd, i);
    }
}

/// The next of these names that begins with `text`, from the one at `from` on and round again. One letter, or the same
/// one again and again, goes to the next name each time; more of them stay where they still fit.
fn named(names: &[&str], from: Option<usize>, text: &str) -> Option<usize> {
    let first = text.chars().next().filter(|c| !c.is_whitespace())?;
    let one = text.chars().all(|c| c == first);
    let begins = |i: usize, with: &str| names[i].to_lowercase().starts_with(with);
    let n = names.len();
    let look = |start: usize, with: &str| (0..n).map(|k| (start + k) % n).find(|&i| begins(i, with));
    if n == 0 {
        return None;
    }
    if text.chars().count() > 1 {
        if let Some(i) = look(from.unwrap_or(0), text) {
            return Some(i);
        }
    }
    if one { look(from.map_or(0, |i| i + 1), &first.to_string()) } else { None }
}

/// The menu key, or Shift+F10: the menu of the selected icons, or else that of the bound.
pub(crate) fn menu(hwnd: HWND) {
    let Some((r, item)) = access::menu_place(hwnd) else { return };
    take(hwnd);
    let mut p = POINT { x: r.left + (r.right - r.left) / if item { 2 } else { 1 }, y: r.top + (r.bottom - r.top) / if item { 2 } else { 1 } };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    MENU_AT.with(|m| m.set(Some(p)));
    if item { item_menu(hwnd) } else { bound_menu(hwnd) }
    MENU_AT.with(|m| m.set(None));
    // Back to where the keys were, unless the menu led somewhere else.
    if on(hwnd) && alive(hwnd) {
        let elsewhere = app(|a| win_index(a, hwnd).is_some_and(|wi| a.wins[wi].edit.is_some() || a.wins[wi].find.is_some())).unwrap_or(true);
        if !elsewhere && on_desktop(unsafe { GetForegroundWindow() }) {
            to_front(hwnd);
        }
    } else {
        done();
    }
}

// ---------------------------------------------------------------- from anywhere in Windows

/// Ask Windows for Ctrl+Alt+B. AltGr is the same as Ctrl+Alt, and on some keyboards AltGr+B types a character
/// ({ in Hungarian, Czech and Croatian): there, or if another program has it already, it is Ctrl+Alt+Shift+B.
pub(crate) fn register(ctl: HWND) {
    let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    let typed = layouts().into_iter().any(|l| types_with_altgr(l, 'B'));
    unsafe {
        if typed || RegisterHotKey(Some(ctl), HK_GO, mods, 'B' as u32).is_err() {
            let with_shift = RegisterHotKey(Some(ctl), HK_GO, mods | MOD_SHIFT, 'B' as u32);
            log(&format!("keys: Ctrl+Alt+B is taken (types a character: {typed}), with Shift: {with_shift:?}"));
        }
    }
}

/// The keyboard layouts this person has.
fn layouts() -> Vec<HKL> {
    unsafe {
        let mut all = vec![HKL::default(); GetKeyboardLayoutList(None).max(0) as usize];
        let n = GetKeyboardLayoutList(Some(&mut all)).max(0) as usize;
        all.truncate(n);
        all
    }
}

fn types_with_altgr(layout: HKL, key: char) -> bool {
    let mut state = [0u8; 256];
    (state[VK_CONTROL.0 as usize], state[VK_MENU.0 as usize]) = (0x80, 0x80);
    let mut out = [0u16; 8];
    // (4: leave the state of the keyboard as it is.)
    unsafe { ToUnicodeEx(key as u32, MapVirtualKeyExW(key as u32, MAPVK_VK_TO_VSC, Some(layout)), &state, &mut out, 4, Some(layout)) != 0 }
}

/// Is this the desktop, or Bounds' own unseen window (which has the keyboard while a menu is open)?
fn on_desktop(fg: HWND) -> bool {
    fg.is_invalid() || fg == CTL.with(|c| c.get()) || matches!(class_of(fg).as_str(), "Progman" | "WorkerW")
}

fn to_front(hwnd: HWND) {
    unsafe {
        let _ = SetForegroundWindow(FindWindowW(w!("Progman"), None).unwrap_or_default());
    }
    enter(hwnd);
}

/// Ctrl+Alt+B: show the desktop if other windows are in front of it, then go to the bound that was used last (or the
/// first one). Pressed again there: the next one.
pub(crate) fn go(ctl: HWND) {
    if MODAL.with(|m| m.get()) > 0 {
        return;
    }
    if QH_HIDDEN.load(Ordering::Relaxed) {
        toggle_quick_hide();
    }
    let at = AT.with(|a| a.get());
    if !at.is_invalid() && alive(at) && on_desktop(unsafe { GetForegroundWindow() }) {
        return next_bound(at, false);
    }
    let fg = unsafe { GetForegroundWindow() };
    if on_desktop(fg) || class_of(fg) == "Shell_TrayWnd" {
        arrive();
        return;
    }
    unsafe {
        let shown = CoCreateInstance::<_, IShellDispatch4>(&Shell, None, CLSCTX_INPROC_SERVER).and_then(|s| s.ToggleDesktop());
        log(&format!("keys: show the desktop: {shown:?}"));
        // (Windows takes a moment to bring it forward.)
        SetTimer(Some(ctl), T_GO, 250, None);
    }
}

/// The desktop is there: go to the bound.
pub(crate) fn arrive() {
    let last = LAST.with(|l| l.get());
    let to = in_order();
    if let Some(h) = to.iter().find(|h| **h == last).or(to.first()) {
        to_front(*h);
    }
}

/// Select one icon and bring it into view.
pub(crate) fn select(hwnd: HWND, i: usize) {
    let (cr, cell) = (client(hwnd), native::spacing());
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        let w = &mut a.wins[wi];
        let (row, visible) = (i as i32 / cols_of(&l, &cr), rows_shown(&l, &cr));
        w.scroll = w.scroll.clamp((row - visible + 1).max(0), row).min(max_scroll(&l, &cr, w.items.len()));
        (w.sel, w.anchor) = (vec![i], Some(i));
        Some(())
    });
    sync_expand(hwnd);
    invalidate(hwnd);
    access::selected(hwnd, i);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_visited_as_one_reads() {
        let at = |x: i32, y: i32| (if x < 2000 { 0 } else { 2000 }, RECT { left: x, top: y, right: x + 400, bottom: y + 300 });
        // Two rows that are not quite level, and a second screen: that comes after all of the first.
        let places = [at(900, 60), at(100, 90), at(500, 40), at(500, 400), at(100, 420), at(2100, 0)];
        assert_eq!(reading_order(&places), [1, 2, 0, 4, 3, 5]);
        assert_eq!(reading_order(&[]), Vec::<usize>::new());
    }

    #[test]
    fn letters_go_to_a_name() {
        let names = ["Apple", "Books", "banana", "Bills", "Über", "Work notes"];
        // The same letter goes round all that begin with it.
        assert_eq!([named(&names, None, "b"), named(&names, Some(1), "bb"), named(&names, Some(2), "bbb"), named(&names, Some(3), "b")], [Some(1), Some(2), Some(3), Some(1)]);
        // More letters stay on a name they still fit, and find it from anywhere.
        assert_eq!([named(&names, Some(3), "bi"), named(&names, Some(5), "ba"), named(&names, Some(0), "work n"), named(&names, None, "ü")], [Some(3), Some(2), Some(5), Some(4)]);
        assert_eq!([named(&names, Some(1), "x"), named(&names, None, "bx"), named(&names, None, " "), named(&[], None, "a")], [None; 4]);
    }
}

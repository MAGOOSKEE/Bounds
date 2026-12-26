//! What a screen reader (Narrator, NVDA) is told about a bound: its name, whether it is rolled up, its tabs,
//! its buttons and what is in it, and it can press, switch and open them. Without this a bound is an unnamed
//! window. It answers Windows' older accessibility interface, which Windows translates for newer readers.
use windows::core::{implement, BSTR, GUID, PCWSTR as Pcw};
use windows::Win32::Foundation::{DISP_E_MEMBERNOTFOUND, E_INVALIDARG, E_NOTIMPL, S_FALSE};
use windows::Win32::System::Com::{IDispatch, IDispatch_Impl, ITypeInfo, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;

use super::*;

/// (Missing from the Windows library: scrolled out of view.)
const STATE_SYSTEM_OFFSCREEN: u32 = 0x10000;

/// Do what a part of the bound is for (its number as in `parts`; 0: the bound itself).
pub(crate) const WM_ACCESS_DO: u32 = WM_APP + 63;

#[derive(Clone, Copy, PartialEq)]
enum What {
    Bound,
    Menu,
    Up,
    Tab(usize),
    Item(usize),
    /// What a widget shows.
    Widget,
}

struct Part {
    what: What,
    name: String,
    role: u32,
    state: u32,
    /// Where it is in the window.
    rect: RECT,
    action: &'static str,
}

/// The bound (first) and everything in it, as it is now.
fn parts(hwnd: HWND) -> Option<Vec<Part>> {
    let (cr, cell) = (client(hwnd), native::spacing());
    app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        let explore = !d.portal.is_empty() && d.explore;
        let l = lay(hwnd, &cr, explore, cell, a.icon_px);
        let shut = cr.bottom <= l.title_h + 2;
        // (A drop-down at the top of the screen has its title bar at the bottom.)
        let shown = |r: RECT| {
            let top = disp_y(hwnd, r.top);
            RECT { top, bottom: top + r.bottom - r.top, ..r }
        };
        let count = w.items.len();
        let mut about = if !d.widget.is_empty() {
            format!("{}, widget", d.title)
        } else {
            format!("{}, {} with {count} item{}", d.title, if d.portal.is_empty() { "bound" } else { "folder link" }, if count == 1 { "" } else { "s" })
        };
        if leader.locked {
            about.push_str(", locked");
        }
        let rolled = if leader.rolled { if shut { STATE_SYSTEM_COLLAPSED } else { STATE_SYSTEM_EXPANDED } } else { 0 };
        let mut v = vec![Part { what: What::Bound, name: about, role: ROLE_SYSTEM_GROUPING, state: rolled, rect: cr, action: if leader.rolled { "Unroll" } else { "Roll up" } }];
        v.push(Part { what: What::Menu, name: "Bound menu".into(), role: ROLE_SYSTEM_PUSHBUTTON, state: 0, rect: shown(l.ham), action: "Press" });
        if explore && !w.nav.is_empty() {
            v.push(Part { what: What::Up, name: "Up one folder".into(), role: ROLE_SYSTEM_PUSHBUTTON, state: 0, rect: shown(l.up), action: "Press" });
        }
        let tabs = members(a, w.group);
        if tabs.len() > 1 {
            for (i, t) in tabs.iter().enumerate() {
                let state = STATE_SYSTEM_SELECTABLE | if a.data[*t].id == w.active { STATE_SYSTEM_SELECTED } else { 0 };
                v.push(Part { what: What::Tab(i), name: a.data[*t].title.clone(), role: ROLE_SYSTEM_PAGETAB, state, rect: shown(tab_rect(&l, tabs.len(), i)), action: "Switch" });
            }
        }
        if !d.widget.is_empty() {
            let note = d.widget_kind() == "notes";
            v.push(Part {
                what: What::Widget,
                name: widgets::spoken(&d.widget),
                role: if note { ROLE_SYSTEM_TEXT } else { ROLE_SYSTEM_STATICTEXT },
                state: STATE_SYSTEM_READONLY | if shut { STATE_SYSTEM_OFFSCREEN } else { 0 },
                rect: shown(RECT { top: l.title_h, ..cr }),
                action: match d.widget_kind() {
                    "notes" => "Edit",
                    "custom" if custom::plays(&d.widget) => "Play or pause",
                    _ => "",
                },
            });
        }
        for (i, it) in w.items.iter().enumerate() {
            let r = item_rect(&l, &cr, w.scroll, i);
            let hidden = shut || r.top < l.title_h || r.top >= cr.bottom;
            let state = STATE_SYSTEM_SELECTABLE | if w.sel.contains(&i) { STATE_SYSTEM_SELECTED } else { 0 } | if hidden { STATE_SYSTEM_OFFSCREEN } else { 0 };
            v.push(Part { what: What::Item(i), name: it.name.clone(), role: ROLE_SYSTEM_LISTITEM, state, rect: shown(r), action: "Open" });
        }
        Some(v)
    })
    .flatten()
}

/// Answer a program that asks what this window is.
pub(crate) fn answer(hwnd: HWND, wp: WPARAM) -> LRESULT {
    let me: IAccessible = Reader { hwnd }.into();
    unsafe { LresultFromObject(&IAccessible::IID, wp, &me) }
}

pub(crate) fn act(hwnd: HWND, n: usize) {
    let Some(what) = parts(hwnd).and_then(|p| p.get(n).map(|p| p.what)) else { return };
    match what {
        What::Bound => toggle_rollup(hwnd),
        What::Menu => bound_menu(hwnd),
        What::Up => {
            go_up(hwnd);
        }
        What::Tab(i) => show_tab(hwnd, i),
        What::Item(i) => open_item(hwnd, i),
        What::Widget => {
            if let Some(id) = note_of(hwnd) {
                begin_edit(hwnd, EditKind::Note(id));
            }
            widgets::press(hwnd);
        }
    }
    if !matches!(what, What::Menu) {
        changed(hwnd, EVENT_OBJECT_REORDER, 0);
    }
}

/// Show another tab of the bound.
pub(crate) fn show_tab(hwnd: HWND, i: usize) {
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let mem = members(a, a.wins[wi].group);
        let id = a.data[*mem.get(i)?].id;
        let w = &mut a.wins[wi];
        (w.active, w.scroll, w.anchor) = (id, 0, None);
        w.sel.clear();
        w.nav.clear();
        Some(())
    });
    reload_all();
}

/// In a folder link that shows a folder inside it: back to the one around that. False: there is none.
pub(crate) fn go_up(hwnd: HWND) -> bool {
    let up = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &mut a.wins[wi];
        w.nav.pop()?;
        (w.scroll, w.anchor) = (0, None);
        w.sel.clear();
        Some(())
    })
    .flatten()
    .is_some();
    if up {
        reload_all();
    }
    up
}

/// Where a menu asked for with a key belongs (in the window): at the selected icon (true), or at the bound's button.
pub(crate) fn menu_place(hwnd: HWND) -> Option<(RECT, bool)> {
    let selected = app(|a| win_index(a, hwnd).and_then(|wi| a.wins[wi].sel.last().copied())).flatten();
    let all = parts(hwnd)?;
    let item = selected.and_then(|i| all.iter().find(|p| p.what == What::Item(i) && p.state & STATE_SYSTEM_OFFSCREEN == 0)).map(|p| (p.rect, true));
    item.or_else(|| all.iter().find(|p| p.what == What::Menu).map(|p| (p.rect, false)))
}

/// Tell screen readers that something about the bound is different now.
pub(crate) fn changed(hwnd: HWND, event: u32, child: i32) {
    unsafe { NotifyWinEvent(event, hwnd, OBJID_CLIENT.0, child) };
}

/// The keyboard went to the icon `i`: a screen reader reads it out.
pub(crate) fn selected(hwnd: HWND, i: usize) {
    if let Some(n) = parts(hwnd).and_then(|p| p.iter().position(|p| p.what == What::Item(i))) {
        changed(hwnd, EVENT_OBJECT_FOCUS, n as i32);
        changed(hwnd, EVENT_OBJECT_SELECTION, n as i32);
    }
}

// (Not agile: a reader's questions have to arrive on the thread of the windows, which has the bounds.)
#[implement(IAccessible, Agile = false)]
struct Reader {
    hwnd: HWND,
}

fn none<T>() -> windows::core::Result<T> {
    Err(S_FALSE.into())
}

impl Reader {
    fn all(&self) -> windows::core::Result<Vec<Part>> {
        parts(self.hwnd).ok_or_else(|| E_INVALIDARG.into())
    }

    fn one(&self, v: &VARIANT) -> windows::core::Result<(usize, Part)> {
        let n = i32::try_from(v)? as usize;
        self.all()?.into_iter().nth(n).map(|p| (n, p)).ok_or_else(|| E_INVALIDARG.into())
    }
}

impl IDispatch_Impl for Reader_Impl {
    fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> windows::core::Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const Pcw, _: u32, _: u32, _: *mut i32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, _: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, _: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IAccessible_Impl for Reader_Impl {
    fn accParent(&self) -> windows::core::Result<IDispatch> {
        // The window itself (its frame), which Windows describes.
        unsafe {
            let mut p = std::ptr::null_mut();
            AccessibleObjectFromWindow(self.hwnd, OBJID_WINDOW.0 as u32, &IDispatch::IID, &mut p)?;
            Ok(windows::core::Interface::from_raw(p))
        }
    }
    fn accChildCount(&self) -> windows::core::Result<i32> {
        Ok(self.all()?.len() as i32 - 1)
    }
    fn get_accChild(&self, _: &VARIANT) -> windows::core::Result<IDispatch> {
        none() // the parts have no objects of their own: they are asked about by number
    }
    fn get_accName(&self, v: &VARIANT) -> windows::core::Result<BSTR> {
        Ok(BSTR::from(self.one(v)?.1.name))
    }
    fn get_accValue(&self, _: &VARIANT) -> windows::core::Result<BSTR> {
        none()
    }
    fn get_accDescription(&self, _: &VARIANT) -> windows::core::Result<BSTR> {
        none()
    }
    fn get_accRole(&self, v: &VARIANT) -> windows::core::Result<VARIANT> {
        Ok((self.one(v)?.1.role as i32).into())
    }
    fn get_accState(&self, v: &VARIANT) -> windows::core::Result<VARIANT> {
        Ok((self.one(v)?.1.state as i32).into())
    }
    fn get_accHelp(&self, _: &VARIANT) -> windows::core::Result<BSTR> {
        none()
    }
    fn get_accHelpTopic(&self, _: *mut BSTR, _: &VARIANT) -> windows::core::Result<i32> {
        none()
    }
    fn get_accKeyboardShortcut(&self, _: &VARIANT) -> windows::core::Result<BSTR> {
        none()
    }
    fn accFocus(&self) -> windows::core::Result<VARIANT> {
        if unsafe { GetFocus() } != self.hwnd {
            return none();
        }
        let first = self.all()?.iter().position(|p| matches!(p.what, What::Item(_)) && p.state & STATE_SYSTEM_SELECTED != 0);
        Ok((first.unwrap_or(0) as i32).into())
    }
    fn accSelection(&self) -> windows::core::Result<VARIANT> {
        match self.all()?.iter().position(|p| matches!(p.what, What::Item(_)) && p.state & STATE_SYSTEM_SELECTED != 0) {
            Some(n) => Ok((n as i32).into()),
            None => none(),
        }
    }
    fn get_accDefaultAction(&self, v: &VARIANT) -> windows::core::Result<BSTR> {
        Ok(BSTR::from(self.one(v)?.1.action))
    }
    fn accSelect(&self, flags: i32, v: &VARIANT) -> windows::core::Result<()> {
        let i = match self.one(v)?.1.what {
            What::Item(i) => i,
            // Selecting a tab is switching to it.
            What::Tab(_) => return self.accDoDefaultAction(v),
            _ => return none(),
        };
        if flags as u32 & (SELFLAG_TAKEFOCUS | SELFLAG_TAKESELECTION) == 0 {
            return Err(E_INVALIDARG.into());
        }
        app(|a| {
            if let Some(wi) = win_index(a, self.hwnd) {
                (a.wins[wi].sel, a.wins[wi].anchor) = (vec![i], Some(i));
            }
        });
        invalidate(self.hwnd);
        Ok(())
    }
    fn accLocation(&self, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32, v: &VARIANT) -> windows::core::Result<()> {
        let r = self.one(v)?.1.rect;
        let mut p = POINT { x: r.left, y: r.top };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut p);
            (*x, *y, *w, *h) = (p.x, p.y, r.right - r.left, r.bottom - r.top);
        }
        Ok(())
    }
    fn accNavigate(&self, dir: i32, from: &VARIANT) -> windows::core::Result<VARIANT> {
        let (n, count) = (i32::try_from(from)?, self.all()?.len() as i32 - 1);
        let to = match dir as u32 {
            NAVDIR_FIRSTCHILD if n == 0 => 1,
            NAVDIR_LASTCHILD if n == 0 => count,
            NAVDIR_NEXT if n > 0 => n + 1,
            NAVDIR_PREVIOUS if n > 1 => n - 1,
            _ => return none(),
        };
        if to < 1 || to > count { none() } else { Ok(to.into()) }
    }
    fn accHitTest(&self, x: i32, y: i32) -> windows::core::Result<VARIANT> {
        let mut p = POINT { x, y };
        let _ = unsafe { ScreenToClient(self.hwnd, &mut p) };
        let all = self.all()?;
        if !pt_in(&all[0].rect, p.x, p.y) {
            return none();
        }
        let on = all.iter().skip(1).position(|q| q.state & STATE_SYSTEM_OFFSCREEN == 0 && pt_in(&q.rect, p.x, p.y));
        Ok((on.map_or(0, |n| n as i32 + 1)).into())
    }
    fn accDoDefaultAction(&self, v: &VARIANT) -> windows::core::Result<()> {
        let n = self.one(v)?.0;
        // (Posted: a menu would keep the reader waiting until it is closed.)
        unsafe { PostMessageW(Some(self.hwnd), WM_ACCESS_DO, WPARAM(n), LPARAM(0)) }
    }
    fn put_accName(&self, _: &VARIANT, _: &BSTR) -> windows::core::Result<()> {
        Err(DISP_E_MEMBERNOTFOUND.into())
    }
    fn put_accValue(&self, _: &VARIANT, _: &BSTR) -> windows::core::Result<()> {
        Err(DISP_E_MEMBERNOTFOUND.into())
    }
}

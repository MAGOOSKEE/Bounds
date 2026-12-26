//! The tray and bound menus.
use super::*;
use bounds_core::order::{Order, ORDERS};

// ---------------------------------------------------------------- menus

pub(crate) fn menu_owner() -> HWND {
    let ctl = CTL.with(|c| c.get());
    unsafe {
        let _ = SetForegroundWindow(ctl);
    }
    ctl
}

pub(crate) fn track(menu: HMENU) -> i32 {
    let ctl = menu_owner();
    let c = keys::menu_point();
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

pub(crate) fn add(menu: HMENU, id: usize, text: PCWSTR, checked: bool) {
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED }, id, text);
    }
}

/// The little pictures of one menu's lines. (Windows only borrows them: they go when this does.)
#[derive(Default)]
struct Pictures(Vec<HBITMAP>);

impl Drop for Pictures {
    fn drop(&mut self) {
        for b in self.0.drain(..) {
            unsafe {
                let _ = DeleteObject(b.into());
            }
        }
    }
}

impl Pictures {
    /// Put a picture before a line, found by its number or its place.
    fn put(&mut self, menu: HMENU, id: usize, by_place: bool, px: &[u32], side: i32) {
        unsafe {
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut::<c_void>();
            let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
            std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len().min((side * side) as usize));
            let info = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_BITMAP, hbmpItem: bmp, ..Default::default() };
            let _ = SetMenuItemInfoW(menu, id as u32, by_place, &info);
            self.0.push(bmp);
        }
    }

    /// A small bound in a theme's colours.
    fn theme(&mut self, menu: HMENU, id: usize, body: u32, band: u32) {
        let side = menu_side();
        self.put(menu, id, false, &small_bound(side, body, band), side);
    }

    /// One of the program's own icons, before the line with this number.
    fn icon(&mut self, menu: HMENU, id: usize, icon: &[u8]) {
        let side = menu_side();
        self.put(menu, id, false, &icon_pixels(icon, side), side);
    }

    /// The same for the last line so far (one that opens a menu has no number).
    fn icon_last(&mut self, menu: HMENU, icon: &[u8]) {
        let side = menu_side();
        let last = unsafe { GetMenuItemCount(Some(menu)) } - 1;
        self.put(menu, last.max(0) as usize, true, &icon_pixels(icon, side), side);
    }
}

fn menu_side() -> i32 {
    16 * dpi_at(cursor_pos()) / 96
}

/// Colour and strength of a pixel, the way Windows wants them (already multiplied).
fn premultiplied(c: u32, a: f32) -> u32 {
    let a = a.clamp(0.0, 1.0);
    let part = |sh: u32| ((((c >> sh) & 0xFF) as f32 * a).round() as u32) << sh;
    ((a * 255.0).round() as u32) << 24 | part(16) | part(8) | part(0)
}

fn small_bound(side: i32, body: u32, band: u32) -> Vec<u32> {
    let s = side as f32;
    let (c, half, r) = (s / 2.0, s / 2.0 - s / 16.0, s * 0.2);
    let mixed = |a: u32, b: u32, f: f32| [16, 8, 0].iter().fold(0, |v, sh| v | ((((a >> sh) & 0xFF) as f32 * (1.0 - f) + ((b >> sh) & 0xFF) as f32 * f).round() as u32) << sh);
    // (A thin line of the opposite brightness, or a white one is lost on a white menu.)
    let light = ((body >> 16) & 0xFF) + ((body >> 8) & 0xFF) + (body & 0xFF) > 382;
    let line = mixed(body, if light { 0x000000 } else { 0xFFFFFF }, 0.32);
    (0..side * side)
        .map(|i| {
            let (x, y) = ((i % side) as f32 + 0.5, (i / side) as f32 + 0.5);
            let outer = rr_coverage(x, y, c, c, half, half, r);
            let inner = rr_coverage(x, y, c, c, half - 1.0, half - 1.0, r - 1.0);
            let fill = if y < s * 0.375 { band } else { body };
            premultiplied(if outer > 0.0 { mixed(line, fill, inner / outer) } else { 0 }, outer)
        })
        .collect()
}

fn icon_pixels(icon: &[u8], side: i32) -> Vec<u32> {
    let ink = if menus_dark() { 0xc3c6cd } else { 0x4c4f57 };
    let [a, b] = icons::cover(icon, side as usize);
    a.iter().zip(&b).map(|(a, b)| premultiplied(ink, a + b)).collect()
}

/// Right-click on a tab: take it out of the group, or open the usual bound menu.
pub(crate) fn tab_menu(hwnd: HWND, tab: usize) {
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
const ORDER_ID: i32 = 730;

/// The ways to put icons in order, as a menu of their own. `now`: the one in use.
fn order_menu(menu: HMENU, name: PCWSTR, now: Option<Order>) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    for (i, (order, _, label)) in ORDERS.iter().enumerate() {
        let label = wide(label);
        add(m, ORDER_ID as usize + i, PCWSTR(label.as_ptr()), now == Some(*order));
    }
    unsafe {
        let _ = AppendMenuW(menu, MF_POPUP, m.0 as usize, name);
    }
}

pub(crate) fn bound_menu(hwnd: HWND) {
    let info = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        let tabs: Vec<(u32, String)> = members_ro(a, w.group).iter().map(|&m| (a.data[m].id, a.data[m].title.clone())).collect();
        Some((d.id, leader.rolled, leader.locked, (leader.theme.clone(), leader.bar), !d.portal.is_empty(), d.explore, a.themes.iter().map(|t| (t.id.clone(), t.name.clone(), theme::category(t) == 1, (t.body, t.band))).collect::<Vec<_>>(), tabs, d.widget.clone()))
    })
    .flatten();
    let Some((id, rolled, locked, (theme_id, bar), portal, explore, themes, tabs, widget)) = info else { return };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Ok(styles) = CreatePopupMenu() else { return };
        let mut pictures = Pictures::default();
        // The decorative themes have a menu of their own, after the plain built-in ones.
        let decor = CreatePopupMenu().ok();
        // The favourites come first, all in one menu; each keeps its usual place too.
        let st = settings::load();
        if themes.iter().any(|(tid, ..)| st.is_favourite(tid)) {
            if let Ok(m) = CreatePopupMenu() {
                for (i, (tid, name, _, look)) in themes.iter().enumerate().take(200).filter(|(_, (tid, ..))| st.is_favourite(tid)) {
                    let n = wide(name);
                    add(m, 200 + i, PCWSTR(n.as_ptr()), *tid == theme_id);
                    pictures.theme(m, 200 + i, look.0, look.1);
                }
                let _ = AppendMenuW(styles, MF_POPUP, m.0 as usize, w!("Favourites"));
                let _ = AppendMenuW(styles, MF_SEPARATOR, 0, PCWSTR::null());
            }
        }
        for (i, (tid, name, decorative, look)) in themes.iter().enumerate().take(200) {
            let n = wide(name);
            let into = match decor {
                Some(m) if *decorative => {
                    if GetMenuItemCount(Some(m)) == 0 {
                        let _ = AppendMenuW(styles, MF_POPUP, m.0 as usize, w!("Decorative"));
                    }
                    m
                }
                _ => styles,
            };
            add(into, 200 + i, PCWSTR(n.as_ptr()), *tid == theme_id);
            pictures.theme(into, 200 + i, look.0, look.1);
        }
        // The bound's own theme, unless it has gone from the library.
        if themes.iter().any(|(tid, ..)| *tid == theme_id) {
            let _ = AppendMenuW(styles, MF_SEPARATOR, 0, PCWSTR::null());
            add(styles, 10, w!("Keep this theme in Favourites"), st.is_favourite(&theme_id));
        }
        let named = |s: &str| wide(&format!("{s} {}", if widget.is_empty() { "bound" } else { "widget" }));
        add(menu, 1, PCWSTR(named("Rename").as_ptr()), false);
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
            for (i, (cname, base)) in theme::QUICK_COLOURS.iter().enumerate() {
                let (n, t) = (wide(cname), Theme::quick(*base));
                add(colours, 500 + i, PCWSTR(n.as_ptr()), t.id == theme_id);
                pictures.theme(colours, 500 + i, t.body, t.band);
            }
            let _ = AppendMenuW(menu, MF_POPUP, colours.0 as usize, w!("Colour"));
        }
        if let Ok(bars) = CreatePopupMenu() {
            add(bars, 700, w!("As in Settings"), bar == 0);
            let _ = AppendMenuW(bars, MF_SEPARATOR, 0, PCWSTR::null());
            for (i, name) in [w!("Always visible"), w!("On mouseover"), w!("Never")].into_iter().enumerate() {
                add(bars, 701 + i, name, bar == i as u32 + 1);
            }
            let _ = AppendMenuW(menu, MF_POPUP, bars.0 as usize, w!("Title bar"));
        }
        add(menu, 2, if rolled { w!("Roll down") } else { w!("Roll up") }, false);
        add(menu, 3, PCWSTR(named("Lock").as_ptr()), locked);
        if portal {
            add(menu, 11, w!("Search\tCtrl+F"), false);
            add(menu, 4, w!("Open folder in Explorer"), false);
            add(menu, 8, w!("Explore folders in this bound"), explore);
            order_menu(menu, w!("Sort by"), app(|a| a.data.iter().find(|d| d.id == id).map(|d| d.order)).flatten());
        } else if widgets::kind(&widget) == "custom" {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let options = custom::options(&widget);
            for (i, (name, on)) in options.iter().enumerate() {
                let t = wide(&name.replace('&', "&&"));
                add(menu, custom::ID_OPTION + i, PCWSTR(t.as_ptr()), *on);
            }
            if !options.is_empty() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            for (i, t) in custom::menu_lines(&widget) {
                let t = wide(t);
                add(menu, i, PCWSTR(t.as_ptr()), false);
            }
        } else if widget.is_empty() {
            order_menu(menu, w!("Sort icons now"), None);
            if let Ok(kinds) = CreatePopupMenu() {
                let on = sorting::kinds_of(id);
                for (i, kind) in bounds_core::sort::KINDS.iter().enumerate() {
                    let n = wide(kind.label);
                    add(kinds, 600 + i, PCWSTR(n.as_ptr()), on[i]);
                }
                let _ = AppendMenuW(kinds, MF_SEPARATOR, 0, PCWSTR::null());
                add(kinds, 650, w!("Sort the desktop now"), false);
                let _ = AppendMenuW(menu, MF_POPUP, kinds.0 as usize, w!("Put new items of these types here"));
            }
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 6, w!("Create new tab"), false);
        add(menu, 7, PCWSTR(named("Delete").as_ptr()), false);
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
            11 => search::begin(hwnd),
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
            c if (ORDER_ID..ORDER_ID + ORDERS.len() as i32).contains(&c) => {
                let order = ORDERS[(c - ORDER_ID) as usize].0;
                app(|a| {
                    let App { desk, data, .. } = a;
                    let d = data.iter_mut().find(|d| d.id == id)?;
                    if d.portal.is_empty() {
                        // Once, now: after it the icons stay where they are put.
                        arrange(&mut d.items, order, |p| desk.iter().find(|i| i.parse.eq_ignore_ascii_case(p)).map(|i| i.entry()).unwrap_or_default());
                    } else {
                        d.order = order;
                    }
                    Some(())
                });
                reload_all();
                save_all();
            }
            6 => new_tab(hwnd),
            7 => close_bound(id),
            10 => {
                settings::update(|s| s.set_favourite(&theme_id, !s.is_favourite(&theme_id)));
            }
            9 => {
                if let Some(i) = tabs.iter().position(|t| t.0 == id) {
                    tear_off(hwnd, i);
                }
            }
            c if (600..620).contains(&c) => sorting::toggle_kind(id, (c - 600) as usize),
            650 => sorting::sort_now(),
            c if (700..704).contains(&c) => set_bar(hwnd, (c - 700) as u32),
            c if (710..720).contains(&c) => custom::menu_chosen(&widget, c as usize),
            c if (720..730).contains(&c) => custom::option_chosen(&widget, c as usize - custom::ID_OPTION),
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

pub(crate) fn open_portal_folder(hwnd: HWND) {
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
pub(crate) fn selected_items(hwnd: HWND) -> Vec<(*mut ITEMIDLIST, String, String, usize)> {
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        Some(w.sel.iter().filter_map(|&i| w.items.get(i).map(|it| (unsafe { ILClone(it.pidl) }, it.parse.clone(), it.name.clone(), i))).collect::<Vec<_>>())
    })
    .flatten()
    .unwrap_or_default()
}

pub(crate) fn free_items(items: Vec<(*mut ITEMIDLIST, String, String, usize)>) {
    for (p, ..) in items {
        unsafe { ILFree(Some(p)) };
    }
}

/// The real Explorer context menu for the selected items. "Rename" is handled in place.
pub(crate) fn item_menu(hwnd: HWND) {
    search::one_folder(hwnd, None);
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
        let c = keys::menu_point();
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

pub(crate) fn path_list(paths: &[String]) -> Vec<u16> {
    let mut v: Vec<u16> = vec![];
    for p in paths {
        v.extend(p.encode_utf16());
        v.push(0);
    }
    v.push(0);
    v
}

/// Delete the selected files (to the Recycle Bin) after asking.
pub(crate) fn delete_selected(hwnd: HWND) {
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

thread_local! { pub(crate) static PENDING_PLACE: RefCell<Vec<(String, i32, i32, u8)>> = const { RefCell::new(Vec::new()) }; }

/// Dragged out of a folder link onto the bare desktop: ask, then move (Ctrl = copy) the real
/// files onto the desktop and put their icons where they were dropped.
pub(crate) fn portal_to_desktop(files: Vec<(String, String)>, screen: POINT) {
    if files.is_empty() {
        return;
    }
    let copy = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let verb = if copy { "Copy" } else { "Move" };
    let what = if files.len() == 1 { format!("“{}”", files[0].1) } else { format!("these {} items", files.len()) };
    let one = files.len() == 1;
    let note = if copy && one { "A copy will be placed on your desktop; the original stays in the folder." } else if copy { "Copies will be placed on your desktop; the originals stay in the folder." } else if one { "It will be moved out of the folder and onto your desktop." } else { "They will be moved out of the folder and onto your desktop." };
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

pub(crate) fn start_item_drag(hwnd: HWND, index: usize) {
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
    search::one_folder(hwnd, Some(index));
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

pub(crate) fn desktop_entry_installed() -> bool {
    bounds_core::integration::desktop_entry()
}

pub(crate) fn set_desktop_entry(on: bool) {
    if let Ok(exe) = std::env::current_exe() {
        bounds_core::integration::set_desktop_entry(on, &exe);
    }
}

/// Bounds' own menu: tray icon, desktop right-click entry, empty bound area.
pub(crate) fn app_menu() {
    let hidden = app(|a| a.quick_hidden).unwrap_or(false);
    let entry = desktop_entry_installed();
    let kinds = widgets::rows(0, 100);
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let mut pictures = Pictures::default();
        add(menu, 50, w!("Settings…"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 1, w!("Create Bound"), false);
        add(menu, 5, w!("Create Folder Link…"), false);
        pictures.icon(menu, 1, icons::BOUND);
        pictures.icon(menu, 5, icons::FOLDER);
        if let Ok(m) = CreatePopupMenu() {
            for (i, r) in kinds.iter().enumerate() {
                if matches!(r.what, widgets::What::NewScript) || i == widgets::KINDS.len() {
                    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
                }
                let name = wide(&r.name.replace('&', "&&"));
                add(m, 3000 + i, PCWSTR(name.as_ptr()), false);
                pictures.icon(m, 3000 + i, r.icon);
            }
            add(m, 62, w!("Add From a File…"), false);
            add(m, 60, w!("Open Widgets Folder"), false);
            add(m, 61, w!("More in the Store…"), false);
            let _ = AppendMenuW(menu, MF_POPUP, m.0 as usize, w!("Create Widget"));
            pictures.icon_last(menu, icons::WIDGET);
        }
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
        if !bounds_core::integration::is_packaged() {
            add(menu, 40, w!("Check for updates…"), false);
        }
        if bounds_core::integration::desktop_entry_possible() {
            add(menu, 4, w!("Add “Configure Bounds” to desktop menu"), entry);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(menu, 9, w!("Exit Bounds"), false);
        let cmd = track(menu);
        let _ = DestroyMenu(menu);
        match cmd {
            1 => create_default(false),
            5 => create_default(true),
            60 => custom::open_folder(),
            62 => custom::add_from_file(),
            61 => open_settings_with(&["--page", "18"]),
            c if (3000..3000 + kinds.len() as i32).contains(&c) => {
                widgets::place_row(None, &kinds[(c - 3000) as usize]);
            }
            2 => toggle_quick_hide(),
            3 => folders::refresh(),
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
                if restart_to_update(&update::staged_path()).is_ok() {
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
            20..=22 => {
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

pub(crate) const T_QH: usize = 11;
pub(crate) const QH_MS: u64 = 230;
thread_local! { pub(crate) static QH_ANIM: Cell<(u64, bool)> = const { Cell::new((0, false)) }; }

/// Hide or show every bound and icon with a quick fade.
pub(crate) fn toggle_quick_hide() {
    let hiding = app(|a| {
        a.quick_hidden = !a.quick_hidden;
        a.quick_hidden
    })
    .unwrap_or(false);
    widgets::wake(); // (it goes back to sleep if they were hidden)
    QH_HIDDEN.store(hiding, Ordering::Relaxed);
    if hiding {
        search::end_all();
        together::let_go();
    }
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
    frame_clock::start(CTL.with(|c| c.get()), T_QH);
}

/// (window, its style's opacity) for every bound.
pub(crate) fn bound_styles() -> Vec<(HWND, u8)> {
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

pub(crate) fn qh_tick() {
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
        frame_clock::stop(T_QH);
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

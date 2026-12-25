//! The window procedure of a bound.
use super::*;

// ---------------------------------------------------------------- bound window procedure

/// The `mode` of a press on a locked widget: a click if it stays in place, and never a move.
const PRESS: u8 = 255;

/// When logging is on (a file called `debug` in the data folder, or Diagnostics in Settings), note any
/// message that kept a window busy for long enough to be felt as a stutter.
pub(crate) fn slow_note(what: &str, msg: u32, wp: usize, t0: std::time::Instant) {
    let ms = t0.elapsed().as_millis();
    if ms >= 30 {
        log(&format!("slow: {what} message {msg:#06x} (wparam {wp}) took {ms} ms"));
    }
}

thread_local! {
    /// Where a note was clicked to write in it.
    pub(crate) static NOTE_CLICK: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

/// The number of the bound that is showing in this window, if it is a note.
pub(crate) fn note_of(hwnd: HWND) -> Option<u32> {
    app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        a.data.iter().find(|d| d.id == w.active && d.widget_kind() == "notes").map(|d| d.id)
    })
    .flatten()
}

/// Is this a rolled-up bound that is closed, and that a click on its title bar opens?
fn opens_on_click(hwnd: HWND) -> bool {
    OPEN_ON.load(Ordering::Relaxed) == 2
        && app(|a| {
            let w = &a.wins[win_index(a, hwnd)?];
            Some(w.reveal_to == 0.0 && a.data.iter().any(|d| d.id == w.group && d.rolled))
        })
        .flatten()
        .unwrap_or(false)
}

pub(crate) unsafe extern "system" fn bound_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let t0 = std::time::Instant::now();
    let r = unsafe { bound_proc_inner(hwnd, msg, wp, lp) };
    slow_note("bound", msg, wp.0, t0);
    r
}

pub(crate) unsafe extern "system" fn bound_proc_inner(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
            search::place(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_SHOWWINDOW => {
            if let Some(d) = deco_window(hwnd) {
                unsafe {
                    let _ = ShowWindow(d, if wp.0 != 0 { SW_SHOWNA } else { SW_HIDE });
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DESTROY => {
            deco_destroy(hwnd);
            SHAPE_TOP.with(|m| m.borrow_mut().remove(&(hwnd.0 as isize)));
            comp::drop_window(hwnd);
            drop_surface(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        // A screen reader asks what this is.
        WM_GETOBJECT if lp.0 as i32 == OBJID_CLIENT.0 => access::answer(hwnd, wp),
        m if m == search::WM_FIND => {
            search::act(hwnd, wp.0);
            LRESULT(0)
        }
        m if m == access::WM_ACCESS_DO => {
            access::act(hwnd, wp.0);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            round_corners(hwnd);
            search::place(hwnd);
            if !picture_current(hwnd) {
                invalidate(hwnd);
            }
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
            hover_watch();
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
                if d.mode == PRESS {
                    return LRESULT(0);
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
                    if d.mode == 0 {
                        scale_on_the_way(hwnd, &mut d, c);
                    }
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
                    if y < s.l.title_h && !no_reveal && OPEN_ON.load(Ordering::Relaxed) == 0 {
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
            let busy = keys::on(hwnd) || MODAL.with(|m| m.get()) > 0 || app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].edit.is_some() || a.wins[wi].find.is_some() || a.wins[wi].drag.is_some())).flatten().unwrap_or(false);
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
            keys::done();
            unsafe { let _ = SetFocus(Some(hwnd)); }
            finish_edit(hwnd, true);
            let Some(s) = snapshot(hwnd, x, y) else { return LRESULT(0) };
            let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
            // (Several picked ones stay so only while they are being moved.)
            let several = together::has(hwnd) && s.zone == 0 && !s.locked && (alt || matches!(s.hit, Hit::Title | Hit::None | Hit::Grab | Hit::Tab(_)));
            if !several {
                together::let_go();
            }
            if search::on(hwnd) {
                if s.zone == 0 && search::pressed_bar(hwnd, &s.l, x, y) {
                    return LRESULT(0);
                }
                // What was found can be used; anything else about the bound ends the search.
                if alt || s.zone != 0 || !matches!(s.hit, Hit::Item(_) | Hit::Body | Hit::Scroll | Hit::Ham) {
                    search::end(hwnd);
                }
            }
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
            if let (Some(id), Hit::Body, 0) = (note_of(hwnd), &s.hit, s.zone) {
                NOTE_CLICK.with(|c| c.set(Some((x, y))));
                begin_edit(hwnd, EditKind::Note(id));
                return LRESULT(0);
            }
            match s.hit {
                Hit::Ham => bound_menu(hwnd),
                Hit::Close => {
                    let id = app(|a| a.wins.iter().find(|w| w.hwnd == hwnd).map(|w| w.active)).flatten();
                    if let Some(id) = id {
                        close_bound(id);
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
                        a.wins[wi].drag = Some(Drag { mode: 0, c0: c, r0: rect_in_parent(hwnd), moved: false, on_text: false, tab: (!several).then_some(i) });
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
                    let (c, mode) = (cursor_pos(), if s.locked { PRESS } else { 0 });
                    app(|a| {
                        if let Some(wi) = win_index(a, hwnd) {
                            a.wins[wi].drag = Some(Drag { mode, c0: c, r0: rect_in_parent(hwnd), moved: false, on_text: false, tab: None });
                        }
                    });
                    unsafe { SetCapture(hwnd); }
                }
                Hit::Title | Hit::None => {
                    if s.locked && s.zone == 0 && y >= s.l.title_h {
                        return LRESULT(0);
                    }
                    if s.locked && opens_on_click(hwnd) {
                        reveal_set(hwnd, 1.0);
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
                MOVING.with(|m| m.set(None));
                if d.moved && together::landed(hwnd) {
                    save_all();
                } else if d.moved {
                    // (Before it rolls up at a screen's edge: that keeps the width it has now.)
                    check_dpi(hwnd);
                    if d.mode == 0 && d.tab.is_none() {
                        if bound_under(cursor_pos(), hwnd).is_some() {
                            try_merge_tabs(hwnd);
                        } else {
                            auto_roll_on_dock(hwnd);
                        }
                    }
                    check_dpi(hwnd);
                    save_all();
                } else if together::has(hwnd) {
                    together::let_go(); // a click on one of several, and no more
                } else if msg == WM_LBUTTONUP && int_y(hwnd, hi(lp)) < head_px(hwnd) && opens_on_click(hwnd) {
                    reveal_set(hwnd, 1.0);
                } else if (d.mode == 0 || d.mode == PRESS) && !d.on_text && d.tab.is_none() && msg == WM_LBUTTONUP && int_y(hwnd, hi(lp)) >= head_px(hwnd) {
                    widgets::clicked(hwnd, lo(lp), int_y(hwnd, hi(lp)));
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
                // (Of quick clicks every second one comes as a double click.)
                Hit::Grab => widgets::clicked(hwnd, x, y),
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
            if widgets::wheel(hwnd, delta) {
                return LRESULT(0);
            }
            let cr = client(hwnd);
            let cell = native::spacing();
            app(|a| {
                let wi = win_index(a, hwnd)?;
                let l = lay(hwnd, &cr, false, cell, a.icon_px);
                let n = a.wins[wi].items.len();
                let widget = a.data.iter().any(|d| d.id == a.wins[wi].active && !d.widget.is_empty());
                // (A note goes three lines at a time, like text elsewhere.)
                let (step, most) = if widget { (3, notes::note_scroll_max(hwnd)) } else { (1, max_scroll(&l, &cr, n)) };
                a.wins[wi].scroll = (a.wins[wi].scroll - delta.signum() * step).clamp(0, most);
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
            } else if k == VK_ESCAPE.0 && together::has(hwnd) {
                together::let_go();
            } else if ctrl && k == 'F' as u16 {
                search::begin(hwnd);
            } else if k == VK_ESCAPE.0 && search::on(hwnd) {
                search::end(hwnd);
            } else if k == VK_ESCAPE.0 && sel.is_empty() {
                keys::leave();
            } else if k == VK_ESCAPE.0 {
                app(|a| {
                    if let Some(wi) = win_index(a, hwnd) {
                        a.wins[wi].sel.clear();
                    }
                });
                invalidate(hwnd);
            } else if keys::pressed(hwnd, VIRTUAL_KEY(k)) {
            } else if k == VK_DELETE.0 && !sel.is_empty() {
                delete_selected(hwnd);
            } else if k == VK_F2.0 && sel.len() == 1 {
                begin_edit(hwnd, EditKind::Item(sel[0]));
            } else if let (true, Some(id)) = (k == VK_RETURN.0, note_of(hwnd)) {
                begin_edit(hwnd, EditKind::Note(id));
            } else if k == VK_RETURN.0 && !sel.is_empty() {
                for i in sel.iter().take(10) {
                    open_item(hwnd, *i);
                }
            } else if [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END].iter().any(|v| v.0 == k) {
                walk(hwnd, VIRTUAL_KEY(k));
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32) {
                keys::typed(hwnd, c);
            }
            LRESULT(0)
        }
        // (With the mouse a menu opens on WM_RBUTTONUP: this is the menu key, or Shift+F10.)
        WM_CONTEXTMENU if lp.0 as i32 == -1 => {
            keys::menu(hwnd);
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            keys::lost(hwnd, HWND(wp.0 as *mut c_void));
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = (lo(lp), int_y(hwnd, hi(lp)));
            together::let_go();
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
                    search::one_folder(hwnd, Some(i));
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
                let st = style_of(a, &leader.theme);
                let title = matches!(a.wins[wi].edit, Some((_, EditKind::Title(_))) | None) || search::is_box(&a.wins[wi].find, HWND(lp.0 as *mut c_void));
                let note = matches!(a.wins[wi].edit, Some((_, EditKind::Note(_))));
                Some(if title { title_box(hwnd, &st) } else { (st.text, if note { st.body } else { st.tab }) })
            })
            .flatten();
            let (words, back) = st.unwrap_or_else(|| {
                let st = style_from(&Theme::builtins()[0]);
                (st.text, st.tab)
            });
            unsafe {
                let dc = HDC(wp.0 as *mut c_void);
                SetTextColor(dc, words);
                SetBkColor(dc, back);
                // (A note is written on the theme's own paper.)
                if let Some(paper) = notes::paper(HWND(lp.0 as *mut c_void)) {
                    SetBkMode(dc, TRANSPARENT);
                    return LRESULT(paper.0 as isize);
                }
                static_brush(back)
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

/// The arrow keys, Home and End: select the next icon that way and bring it into view.
fn walk(hwnd: HWND, key: VIRTUAL_KEY) {
    let (cr, cell) = (client(hwnd), native::spacing());
    let to = app(|a| {
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        let w = &a.wins[win_index(a, hwnd)?];
        step_to(w.sel.last().copied(), w.items.len(), cols_of(&l, &cr).max(1) as usize, key)
    })
    .flatten();
    keys::take(hwnd);
    if let Some(i) = to {
        keys::select(hwnd, i);
    }
}

/// Which of `n` icons in rows of `cols` a key goes to from the one selected (none yet: the first).
fn step_to(from: Option<usize>, n: usize, cols: usize, key: VIRTUAL_KEY) -> Option<usize> {
    let last = n.checked_sub(1)?;
    let Some(i) = from else { return Some(if key == VK_END { last } else { 0 }) };
    Some(match key {
        VK_LEFT => i.saturating_sub(1),
        VK_RIGHT => (i + 1).min(last),
        VK_UP => i.checked_sub(cols).unwrap_or(i),
        VK_DOWN if i + cols <= last => i + cols,
        // The last row can be short: down from above its gap goes to its end.
        VK_DOWN if i / cols < last / cols => last,
        VK_HOME => 0,
        VK_END => last,
        _ => i,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_stay_on_the_icons() {
        // Seven icons in rows of three: 0 1 2 / 3 4 5 / 6
        let go = |from, key| step_to(from, 7, 3, key);
        assert_eq!([go(None, VK_RIGHT), go(None, VK_END), go(Some(0), VK_LEFT), go(Some(2), VK_RIGHT), go(Some(6), VK_RIGHT)], [Some(0), Some(6), Some(0), Some(3), Some(6)]);
        assert_eq!([go(Some(1), VK_UP), go(Some(4), VK_UP), go(Some(1), VK_DOWN), go(Some(5), VK_DOWN), go(Some(6), VK_DOWN)], [Some(1), Some(1), Some(4), Some(6), Some(6)]);
        assert_eq!(step_to(None, 0, 3, VK_DOWN), None);
    }
}

pub(crate) fn static_brush(c: COLORREF) -> LRESULT {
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

pub(crate) fn open_item(hwnd: HWND, i: usize) {
    // A folder inside a portal navigates in place; everything else opens like on the desktop.
    let act = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let it = w.items.get(i)?;
        let steps = seek::steps(&portal_folder(d, &w.nav), std::path::Path::new(&it.parse));
        Some((!d.portal.is_empty() && d.explore && it.folder && std::path::Path::new(&it.parse).is_dir(), steps, unsafe { ILClone(it.pidl) }))
    })
    .flatten();
    let Some((navigate, steps, pidl)) = act else { return };
    if navigate {
        unsafe { ILFree(Some(pidl)) };
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                a.wins[wi].nav.extend(steps);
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

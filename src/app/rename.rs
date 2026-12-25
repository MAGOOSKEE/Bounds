//! Renaming a bound or an item in place.
use super::*;

// 32-bit Windows has these two only under their older names.
#[cfg(target_pointer_width = "32")]
#[allow(non_snake_case)]
unsafe fn GetWindowLongPtrW(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> isize {
    unsafe { GetWindowLongW(hwnd, index) as isize }
}
#[cfg(target_pointer_width = "32")]
#[allow(non_snake_case)]
unsafe fn SetWindowLongPtrW(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX, value: isize) -> isize {
    unsafe { SetWindowLongW(hwnd, index, value as i32) as isize }
}

// ---------------------------------------------------------------- rename editor

pub(crate) unsafe extern "system" fn deco_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(-1); // HTTRANSPARENT: clicks go to what is underneath
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub(crate) unsafe extern "system" fn edit_host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_COMMAND && (wp.0 >> 16) as u32 == EN_CHANGE {
        // (Only a search asks what is in the box while it is typed.)
        unsafe {
            let _ = PostMessageW(Some(HWND(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut c_void)), search::WM_FIND, WPARAM(search::TYPED), LPARAM(0));
        }
    }
    if msg == WM_CTLCOLOREDIT {
        let bound = HWND(unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut c_void);
        if !bound.is_invalid() {
            return unsafe { SendMessageW(bound, msg, Some(wp), Some(lp)) };
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub(crate) unsafe extern "system" fn edit_sub(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, parent: usize) -> LRESULT {
    let parent = HWND(parent as *mut c_void);
    // A note keeps Enter for new lines.
    let note = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as i32 & ES_WANTRETURN != 0;
    match msg {
        WM_KEYDOWN | WM_CHAR if note && wp.0 as u16 == VK_RETURN.0 => {}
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
    if note {
        return notes::edit_message(hwnd, msg, wp, lp);
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// What is in a text box, however long.
pub(crate) fn edit_text(edit: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(edit).max(0) as usize + 1];
        let n = GetWindowTextW(edit, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// A text box over this part of a bound. The caller gives it the messages it wants to hear about.
pub(crate) fn text_box(hwnd: HWND, r: &RECT, text: &str, font: HFONT, style: WINDOW_STYLE) -> Option<HWND> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let tw = wide(text);
        // The bound is drawn as one per-pixel picture, which cannot hold child controls, so the
        // text box lives in a small host window beside it on the desktop surface.
        let rb = rect_in_parent(hwnd);
        let (ew, eh) = (r.right - r.left, r.bottom - r.top);
        let host = CreateWindowExW(WS_EX_LAYERED, w!("BoundsEditHost"), w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN, rb.left + r.left, rb.top + disp_y(hwnd, r.top), ew, eh, Some(PARENT.with(|p| p.get())), None, Some(hinst), None).unwrap_or_default();
        if host.is_invalid() {
            return None;
        }
        SetWindowLongPtrW(host, GWLP_USERDATA, hwnd.0 as isize);
        // A layered window gets its own surface, so it (and the text box in it) shows on any desktop.
        let _ = SetLayeredWindowAttributes(host, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetWindowPos(host, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR(tw.as_ptr()), style, 0, 0, ew, eh, Some(host), None, Some(hinst), None).unwrap_or_default();
        if edit.is_invalid() {
            let _ = DestroyWindow(host);
            return None;
        }
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        Some(edit)
    }
}

pub(crate) fn begin_edit(hwnd: HWND, kind: EditKind) {
    finish_edit(hwnd, true);
    let mut writing = None;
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
            EditKind::Note(_) => {
                // (A title bar that hides shows while a note is written; one that never shows does not.)
                let st = style_of(a, &w_theme(a, w));
                let p = notes::place(hwnd, &st, style_fonts(a, &st, l.s).1, &cr, l.title_h, l.s, bare_top(a, hwnd));
                let paper = border::paper(hwnd, &st, &cr, l.title_h, p.rows(), &p.r);
                let (r, font) = (p.r, p.font);
                writing = Some((p, paper));
                Some((r, notes::shown(&notes::note(&d.widget)), font, true))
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
        let mut style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_CENTER as u32) | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        if multi {
            style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_CENTER as u32) | WINDOW_STYLE(ES_MULTILINE as u32) | WINDOW_STYLE(ES_AUTOVSCROLL as u32);
        }
        if matches!(kind, EditKind::Note(_)) {
            style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
        }
        let Some(edit) = text_box(hwnd, &r, &text, font, style) else { return };
        let _ = SetWindowSubclass(edit, Some(edit_sub), 1, hwnd.0 as usize);
        app(|a| {
            if let Some(wi) = win_index(a, hwnd) {
                a.wins[wi].edit = Some((edit, kind));
            }
        });
        let _ = SetFocus(Some(edit));
        if let Some((p, paper)) = writing {
            notes::begin(hwnd, edit, &p, paper, NOTE_CLICK.with(|c| c.take()));
        } else {
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        // (A hidden title bar shows while its name is typed.)
        invalidate(hwnd);
    }
}

pub(crate) fn finish_edit(hwnd: HWND, commit: bool) {
    let taken = app(|a| {
        let wi = win_index(a, hwnd)?;
        a.wins[wi].edit.take()
    })
    .flatten();
    let Some((edit, kind)) = taken else { return };
    let text;
    let place = app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        let (cr, st) = (client(hwnd), style_of(a, &w_theme(a, w)));
        let l = lay(hwnd, &cr, false, native::spacing(), a.icon_px);
        matches!(kind, EditKind::Note(_)).then(|| notes::place(hwnd, &st, style_fonts(a, &st, l.s).1, &cr, l.title_h, l.s, bare_top(a, hwnd)))
    })
    .flatten();
    if let Some(p) = place {
        let scroll = notes::scroll_of(edit, &p);
        app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].scroll = scroll));
    }
    unsafe {
        text = edit_text(edit);
        let _ = RemoveWindowSubclass(edit, Some(edit_sub), 1);
        let host = GetParent(edit).unwrap_or_default();
        let _ = DestroyWindow(edit);
        if !host.is_invalid() && class_of(host) == "BoundsEditHost" {
            let _ = DestroyWindow(host);
        }
    }
    notes::drop_paper(edit);
    invalidate(hwnd);
    keys::back(hwnd);
    if let EditKind::Note(id) = kind {
        let widget = app(|a| a.data.iter().find(|d| d.id == id).map(|d| d.widget.clone())).flatten();
        // (Esc closes a note too, but never throws words away.)
        if let Some(Err(e)) = widget.map(|w| notes::keep(&w, &text)) {
            message_box(&format!("This note could not be saved.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
        }
        return;
    }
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
            access::changed(hwnd, EVENT_OBJECT_NAMECHANGE, 0);
        }
        EditKind::Item(i) => rename_item(hwnd, i, &text),
        EditKind::Note(_) => {}
    }
}

pub(crate) fn rename_item(hwnd: HWND, index: usize, new_name: &str) {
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

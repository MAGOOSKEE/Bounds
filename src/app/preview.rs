//! The preview of a saved layout over every display.
use super::*;

// ---------------------------------------------------------------- layout preview (all displays)

thread_local! {
    pub(crate) static PREVIEW: RefCell<Option<(HWND, HBITMAP, i32, i32)>> = const { RefCell::new(None) };
    pub(crate) static PREVIEW_T0: Cell<u64> = const { Cell::new(0) };
    /// Where each part of the picture goes (in the preview window): (destination, source in the picture).
    pub(crate) static PREVIEW_MAP: RefCell<Vec<(RECT, RECT)>> = const { RefCell::new(Vec::new()) };
    /// A line about the preview being only an approximation, if it is.
    pub(crate) static PREVIEW_NOTE: RefCell<String> = const { RefCell::new(String::new()) };
}
pub(crate) const T_PREVIEW: usize = 12;

pub(crate) unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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

pub(crate) fn close_preview() {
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
pub(crate) fn show_preview(id: &str) {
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

pub(crate) fn preview_tick() {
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

pub(crate) unsafe extern "system" fn restore_dialog_cb(hwnd: HWND, msg: TASKDIALOG_NOTIFICATIONS, _wp: WPARAM, _lp: LPARAM, _data: isize) -> windows::core::HRESULT {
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
pub(crate) fn ask_restore(name: &str) -> i32 {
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
pub(crate) fn confirm_restore(id: &str) {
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

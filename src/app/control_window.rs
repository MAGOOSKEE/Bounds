//! The hidden window that runs timers and takes messages.
use super::*;

// ---------------------------------------------------------------- control window

/// The Bounds logo (the program icon) at the tray size.
pub(crate) fn logo_icon() -> HICON {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        // The logo is resource number 1 (build.rs). Not `ptr::dangling`: that is 2 for a u16, which is
        // no icon at all, and Windows then shows its blank program icon.
        match LoadImageW(Some(hinst), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
            Ok(h) => HICON(h.0),
            Err(_) => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        }
    }
}

pub(crate) fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: WM_TRAY, hIcon: logo_icon(), ..Default::default() };
    for (i, c) in "Bounds".encode_utf16().enumerate() {
        nid.szTip[i] = c;
    }
    nid
}

pub(crate) fn register_notify() {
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
        // The scripts of custom widgets, so that a change is seen at once.
        let scripts = app(|a| a.data.iter().any(|d| d.widget_kind() == "custom")).unwrap_or(false).then(|| bounds_core::script::folder().to_string_lossy().into_owned());
        for p in portals.into_iter().chain(scripts) {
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

pub(crate) unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let t0 = std::time::Instant::now();
    let r = unsafe { ctl_proc_inner(hwnd, msg, wp, lp) };
    slow_note("control", msg, wp.0, t0);
    r
}

pub(crate) unsafe extern "system" fn ctl_proc_inner(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // One frame of the screen: a step for everything that is moving.
        frame_clock::WM_FRAME => {
            for id in frame_clock::running() {
                unsafe { ctl_proc_inner(hwnd, WM_TIMER, WPARAM(id), LPARAM(0)) };
            }
            frame_clock::done();
            LRESULT(0)
        }
        // A test copy can be told its graphics device is gone.
        m if m == WM_TEST_LOSE_GRAPHICS && std::env::var_os("BOUNDS_MULTI").is_some() => {
            comp::pretend_lost();
            LRESULT(0)
        }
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
            widgets::redraw();
            if other_screens() {
                display_change_begins();
            } else {
                unsafe { SetTimer(Some(hwnd), T_DISPLAY, 1500, None) };
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            display_change_begins();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_DISPLAY => {
            unsafe { let _ = KillTimer(Some(hwnd), T_DISPLAY); }
            // Explorer may need a moment longer for its icons, and the bounds are sized in those. (Two seconds at most.)
            if spacing_lags() && DISPLAY_WAITS.fetch_add(1, Ordering::Relaxed) < 4 {
                unsafe { SetTimer(Some(hwnd), T_DISPLAY, 500, None) };
                return LRESULT(0);
            }
            DISPLAY_WAITS.store(0, Ordering::Relaxed);
            on_display_change();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_AUTOSAVE_FIRST => {
            unsafe { let _ = KillTimer(Some(hwnd), T_AUTOSAVE_FIRST); }
            autosave_if_due();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_TRIM => {
            unsafe { let _ = KillTimer(Some(hwnd), T_TRIM); }
            comp::trim();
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
        WM_ICONS_MOVED => {
            icons_moved(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_REHIDE => {
            rehide_tick(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_GLIDE => {
            if !native::glide_step() {
                frame_clock::stop(T_GLIDE);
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
            search::pressed_at(c);
            together::pressed_at(c);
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
                frame_clock::stop(T_TABANIM);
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
            check_recovery();
            // At sign-in Windows may still be putting the icons where the monitors were before.
            schedule_icon_restore();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_DIAG => {
            diag_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == widgets::T_WIDGET => {
            widgets::tick();
            LRESULT(0)
        }
        m if m == custom::WM_WIDGET_DATA => {
            custom::data_came();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == notes::T_NOTE => {
            if !notes::save_open_notes() {
                unsafe { let _ = KillTimer(Some(hwnd), notes::T_NOTE); }
            }
            LRESULT(0)
        }
        // The clock was set, or the PC woke up.
        WM_TIMECHANGE | WM_POWERBROADCAST => {
            widgets::wake();
            LRESULT(1)
        }
        search::WM_FOUND => {
            search::arrived();
            LRESULT(0)
        }
        playing::WM_PLAYING => {
            playing::changed();
            LRESULT(0)
        }
        thumbs::WM_THUMBS => {
            // (Several usually come in together: they are drawn in one go.)
            unsafe { SetTimer(Some(hwnd), thumbs::T_THUMBS, 60, None) };
            LRESULT(0)
        }
        WM_TIMER if wp.0 == thumbs::T_THUMBS => {
            unsafe { let _ = KillTimer(Some(hwnd), thumbs::T_THUMBS); }
            thumbs::arrived();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == keys::T_GO => {
            unsafe { let _ = KillTimer(Some(hwnd), keys::T_GO); }
            keys::arrive();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_HOVER => {
            hover_tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_RAISE => {
            unsafe { let _ = KillTimer(Some(hwnd), T_RAISE); }
            raise_bounds();
            keys::done();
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
            match wp.0 as i32 {
                HK_QUICKHIDE => toggle_quick_hide(),
                keys::HK_GO => keys::go(hwnd),
                _ => {}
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
            custom::look_again();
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
            unsafe {
                let _ = EndMenu(); // (An open menu would keep Bounds from closing until it is gone.)
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            notes::save_open_notes();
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

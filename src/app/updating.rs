//! Updates, and what is said after one.
use super::*;

// ---------------------------------------------------------------- updates

pub(crate) const WM_UPDATE_RESULT: u32 = WM_APP + 30;
pub(crate) const WM_UPDATE_READY: u32 = WM_APP + 31;
pub(crate) const WM_UPDATE_STAGED: u32 = WM_APP + 32;
pub(crate) const T_UPDATE_FIRST: usize = 9;
pub(crate) const T_UPDATE: usize = 10;

pub(crate) static AUTO_UPDATE: AtomicBool = AtomicBool::new(true);
pub(crate) static UPDATE_REPO: Mutex<String> = Mutex::new(String::new());
pub(crate) static UPDATE_RESULT: Mutex<Option<(bool, Result<Option<update::Release>, String>)>> = Mutex::new(None);
pub(crate) static PENDING_UPDATE: Mutex<Option<update::Release>> = Mutex::new(None);
pub(crate) static STAGED: Mutex<Option<Result<PathBuf, String>>> = Mutex::new(None);

pub(crate) fn update_repo() -> String {
    let r = UPDATE_REPO.lock().map(|r| r.clone()).unwrap_or_default();
    if r.is_empty() { update::DEFAULT_REPO.to_string() } else { r }
}

pub(crate) fn message_box(text: &str, title: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let (t, c) = (wide(text), wide(title));
    unsafe { MessageBoxW(Some(CTL.with(|c| c.get())), PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), flags | MB_SETFOREGROUND | MB_TOPMOST) }
}

/// Look for a newer release in the background. `manual` = the user asked, so always report back.
pub(crate) fn check_updates(manual: bool) {
    let repo = update_repo();
    std::thread::spawn(move || {
        let r = update::check(&repo);
        if let Ok(mut slot) = UPDATE_RESULT.lock() {
            *slot = Some((manual, r));
        }
        post_ctl(WM_UPDATE_RESULT, 0, LPARAM(0));
    });
}

pub(crate) fn start_install(rel: update::Release) {
    std::thread::spawn(move || {
        let r = update::download(&rel);
        if let Ok(mut slot) = STAGED.lock() {
            *slot = Some(r);
        }
        post_ctl(WM_UPDATE_READY, 0, LPARAM(0));
    });
}

/// Download a newer release in the background and keep it for the next start.
pub(crate) fn auto_stage(rel: update::Release) {
    std::thread::spawn(move || {
        let have = update::staged_tag().as_deref() == Some(rel.tag.as_str()) && update::staged_path().exists();
        if have || update::download(&rel).is_ok() {
            update::write_staged_tag(&rel.tag);
            post_ctl(WM_UPDATE_STAGED, 0, LPARAM(0));
        }
    });
}

pub(crate) fn balloon(title: &str, text: &str) {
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

pub(crate) fn on_update_result() {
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

/// Tell the user, close the settings window if it is open (it is started again by the new version), swap
/// the programs and start the new one. The caller quits afterwards.
pub(crate) fn restart_to_update(path: &PathBuf) -> Result<(), String> {
    bounds_core::notice::show("Bounds is now restarting to apply updates", 2200);
    let reopen = bounds_core::notice::close_settings();
    let r = update::install_and_restart(path, reopen);
    if r.is_err() && reopen {
        open_settings();
    }
    r
}

pub(crate) fn on_update_ready() {
    let Some(r) = STAGED.lock().ok().and_then(|mut s| s.take()) else { return };
    match r {
        Err(e) => {
            message_box(&format!("The update could not be downloaded.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
        }
        Ok(path) => match restart_to_update(&path) {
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

/// Present while the recovery program still has to be checked after a change of version.
fn recovery_mark() -> PathBuf {
    data_dir().join("recovery-check.txt")
}

/// Once after an update: make sure the recovery program is this version's too. Only for someone who has
/// update checks on (it asks GitHub), and tried again at the next start if it could not be done.
pub(crate) fn check_recovery() {
    if update::store_managed() || !recovery_mark().exists() || !AUTO_UPDATE.load(Ordering::Relaxed) {
        return;
    }
    let repo = update_repo();
    std::thread::spawn(move || {
        if update::refresh_recovery(&repo).is_ok() {
            let _ = std::fs::remove_file(recovery_mark());
        }
    });
}

pub(crate) const T_FIRSTRUN: usize = 15;
pub(crate) static NEWS_BALLOON: AtomicBool = AtomicBool::new(false);
/// The settings page that lists what each version brought.
pub(crate) const PAGE_WHATS_NEW: &str = "14";

/// A moment after start: welcome a new user, or tell an existing one what an update brought.
pub(crate) fn first_run_checks() {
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
        // Note that the recovery program needs checking; the mark stays until that has been done.
        if !st.seen_version.is_empty() {
            let _ = std::fs::write(recovery_mark(), &cur);
        }
        if std::env::args().any(|a| a == "--reopen-settings") {
            // The settings window was open when the update began: it comes back, on what the update brought.
            open_settings_with(&["--page", PAGE_WHATS_NEW]);
        } else if !st.seen_version.is_empty() {
            NEWS_BALLOON.store(true, Ordering::Relaxed);
            balloon(&format!("Bounds was updated to {cur}"), "Click here to see what's new.");
        }
    }
}

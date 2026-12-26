//! The settings program, and what it asks Bounds to do.
use super::*;

// ---------------------------------------------------------------- settings window and commands

pub(crate) fn open_settings() {
    open_settings_with(&[]);
}

pub(crate) fn open_settings_with(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        let sp = exe.with_file_name("bounds-settings.exe");
        if sp.exists() {
            let _ = std::process::Command::new(sp).args(args).spawn();
            return;
        }
    }
    message_box("The settings program (bounds-settings.exe) was not found next to Bounds.", "Bounds", MB_OK | MB_ICONWARNING);
}

/// Check, download and install in one go (the settings window's "Install update").
pub(crate) fn check_and_install() {
    let repo = update_repo();
    std::thread::spawn(move || {
        match update::check(&repo) {
            Ok(Some(rel)) => {
                let r = update::download(&rel);
                if let Ok(mut slot) = STAGED.lock() {
                    *slot = Some(r);
                }
                post_ctl(WM_UPDATE_READY, 0, LPARAM(0));
            }
            Ok(None) => {}
            Err(e) => {
                if let Ok(mut slot) = STAGED.lock() {
                    *slot = Some(Err(e));
                }
                post_ctl(WM_UPDATE_READY, 0, LPARAM(0));
            }
        }
    });
}

pub(crate) fn bound_command(id: u32, rest: &[&str]) {
    match rest {
        ["delete"] => delete_bound(id),
        ["set", key, value] => {
            if let ("bar", Ok(bar)) = (*key, value.parse()) {
                // (It belongs to the whole tab group.)
                let group = app(|a| a.data.iter().find(|d| d.id == id).map(|d| if d.tab == 0 { d.id } else { d.tab })).flatten();
                if let Some(h) = app(|a| a.wins.iter().find(|w| Some(w.group) == group).map(|w| w.hwnd)).flatten() {
                    set_bar(h, bar);
                }
                return;
            }
            let leader = app(|a| {
                let d = a.data.iter_mut().find(|d| d.id == id)?;
                match *key {
                    "title" => d.title = value.trim().to_string(),
                    "theme" => d.theme = value.to_string(),
                    "locked" => d.locked = *value == "1",
                    "explore" => d.explore = *value == "1",
                    "order" => d.order = bounds_core::order::Order::from_file(value),
                    _ => {}
                }
                let group = if d.tab == 0 { d.id } else { d.tab };
                let (theme_id, locked) = (d.theme.clone(), d.locked);
                // Theme and lock belong to the whole tab group.
                if *key == "theme" || *key == "locked" {
                    for m in a.data.iter_mut().filter(|m| (if m.tab == 0 { m.id } else { m.tab }) == group) {
                        m.theme = theme_id.clone();
                        m.locked = locked;
                    }
                }
                if *key == "explore" {
                    if let Some(w) = a.wins.iter_mut().find(|w| w.active == id) {
                        w.nav.clear();
                        w.scroll = 0;
                    }
                }
                let alpha = style_of(a, &theme_id).alpha;
                a.wins.iter().find(|w| w.group == group).map(|w| (w.hwnd, alpha))
            })
            .flatten();
            if leader.is_some() {
                refresh_themes();
            }
            reload_all();
            save_all();
        }
        _ => {}
    }
}

/// Run what the settings window asked for.
pub(crate) fn run_commands() {
    for line in ipc::take() {
        let p: Vec<&str> = line.split('\t').collect();
        match p.as_slice() {
            ["reload-settings"] => apply_settings(),
            ["save-layout", name] => {
                save_layout(layouts::Kind::Manual, if name.trim().is_empty() { None } else { Some(name.trim().to_string()) });
            }
            ["restore-layout", id] => confirm_restore(id),
            // A setup file was opened: its themes and settings are in place, its bounds are this layout.
            ["use-setup", id] => {
                save_layout(layouts::Kind::Manual, Some("Before the imported setup".into()));
                apply_settings();
                refresh_themes();
                restore_layout(id);
            }
            ["preview-layout", id] => show_preview(id),
            ["new-bound"] => create_default(false),
            ["reload-themes"] => refresh_themes(),
            // A link on the website: the user has said yes to it, and the script is in the widgets folder.
            ["add-widget", file] if bounds_core::script::read_script(file).is_some() => custom::place(None, file),
            ["sort-now"] => sorting::sort_now(),
            ["theme-all", id] => {
                app(|a| {
                    for d in a.data.iter_mut() {
                        d.theme = id.to_string();
                    }
                });
                refresh_themes();
                save_all();
            }
            ["install-update"] => check_and_install(),
            ["store-startup", v] => {
                if let Ok(exe) = std::env::current_exe() {
                    bounds_core::integration::set_start_with_windows(*v == "on", &exe);
                }
            }
            ["check-update"] => check_updates(true),
            ["bound", id, rest @ ..] => {
                if let Ok(id) = id.parse::<u32>() {
                    bound_command(id, rest);
                }
            }
            _ => log(&format!("unknown command: {line}")),
        }
    }
}

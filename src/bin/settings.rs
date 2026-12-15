//! The Bounds settings window. A separate program so the always-running app stays tiny; it is
//! only loaded while the window is open. It edits the same files and asks the running Bounds
//! (through `ipc`) to apply anything that needs the live fences.
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use bounds_core::{integration, ipc, layouts, model, settings, update};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};

slint::include_modules!();

fn bounds_exe() -> PathBuf {
    std::env::current_exe().map(|p| p.with_file_name("bounds.exe")).unwrap_or_else(|_| PathBuf::from("bounds.exe"))
}

fn fence_rows() -> Vec<FenceRow> {
    model::load()
        .iter()
        .map(|d| {
            let portal = !d.portal.is_empty();
            let n = d.items.len();
            let mut detail = if portal { d.portal.clone() } else { format!("{n} item{}  ·  {}×{}", if n == 1 { "" } else { "s" }, d.w, d.h) };
            if d.tab != 0 {
                detail.push_str("  ·  in a tab group");
            }
            FenceRow { id: d.id as i32, title: d.title.clone().into(), kind: if portal { "Folder portal" } else { "Fence" }.into(), detail: detail.into(), style: d.style as i32, locked: d.locked, explore: d.explore, portal }
        })
        .collect()
}

fn layout_rows() -> Vec<LayoutRow> {
    layouts::list()
        .into_iter()
        .map(|m| {
            let img = slint::Image::load_from_path(&layouts::preview_path(&m.id));
            let mons = m.mons.len();
            LayoutRow {
                id: m.id.clone().into(),
                name: m.name.clone().into(),
                auto: m.kind == layouts::Kind::Auto,
                when: layouts::format_local(m.created).into(),
                detail: format!("{mons} monitor{}  ·  {} fence{}", if mons == 1 { "" } else { "s" }, m.fences, if m.fences == 1 { "" } else { "s" }).into(),
                has_preview: img.is_ok(),
                preview: img.unwrap_or_default(),
            }
        })
        .collect()
}

fn open_url(url: &str) {
    if url.starts_with("https://") {
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).creation_flags(0x0800_0000).spawn();
    }
}

fn main() {
    // One settings window at a time: bring the open one forward instead.
    unsafe {
        let _m = CreateMutexW(None, true, w!("Local\\Bounds.Settings")).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(PCWSTR::null(), w!("Bounds Settings")) {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
            return;
        }
        std::mem::forget(_m);
    }

    let ui = SettingsWindow::new().expect("settings window");
    let exe = bounds_exe();
    let st = settings::load();

    // `--page N` opens a given page (0 General, 1 Your fences, 2 Layouts, 3 Updates, 4 About, 5 Credits).
    let args: Vec<String> = std::env::args().collect();
    if let Some(n) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()) {
        ui.set_page(n.clamp(0, 5));
    }
    ui.set_version(update::current_version().into());
    ui.set_create_buttons(st.create_buttons as i32);
    ui.set_snap(st.snap);
    ui.set_reveal_hover(st.reveal_hover);
    ui.set_dblclick_hide(st.dblclick_hide);
    ui.set_autosave(st.autosave);
    ui.set_keep_autosaves(st.max_autosaves as i32);
    ui.set_auto_update(st.auto_update);
    ui.set_update_repo(if st.update_repo.is_empty() { update::DEFAULT_REPO.to_string() } else { st.update_repo.clone() }.into());
    ui.set_start_with_windows(integration::start_with_windows());
    ui.set_desktop_menu(integration::desktop_entry());
    ui.set_data_dir(model::data_dir().display().to_string().into());
    ui.set_update_status("Not checked yet.".into());

    let fences_model = Rc::new(VecModel::from(fence_rows()));
    let layouts_model = Rc::new(VecModel::from(layout_rows()));
    ui.set_fences(ModelRc::from(fences_model.clone()));
    ui.set_layouts(ModelRc::from(layouts_model.clone()));

    // A short message at the bottom.
    let toast_timer = Rc::new(Timer::default());
    let toast: Rc<dyn Fn(&str)> = {
        let weak = ui.as_weak();
        let timer = toast_timer.clone();
        Rc::new(move |msg: &str| {
            if let Some(u) = weak.upgrade() {
                u.set_toast(msg.into());
            }
            let w2 = weak.clone();
            timer.start(TimerMode::SingleShot, Duration::from_millis(2600), move || {
                if let Some(u) = w2.upgrade() {
                    u.set_toast(SharedString::new());
                }
            });
        })
    };
    // Actions that need the live fences start Bounds first if it is not running.
    let need_app = {
        let (toast, exe) = (toast.clone(), exe.clone());
        move || {
            if ipc::running() {
                return true;
            }
            let _ = std::process::Command::new(&exe).spawn();
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(100));
                if ipc::running() {
                    std::thread::sleep(Duration::from_millis(600));
                    return true;
                }
            }
            toast("Could not start Bounds.");
            false
        }
    };

    // ---- settings
    {
        let toast = toast.clone();
        let exe = exe.clone();
        ui.on_setting_bool(move |key, v| {
            match key.as_str() {
                "start_with_windows" => integration::set_start_with_windows(v, &exe),
                "desktop_menu" => integration::set_desktop_entry(v, &exe),
                "snap" => { settings::update(|s| s.snap = v); }
                "reveal_hover" => { settings::update(|s| s.reveal_hover = v); }
                "dblclick_hide" => { settings::update(|s| s.dblclick_hide = v); }
                "autosave" => { settings::update(|s| s.autosave = v); }
                "auto_update" => { settings::update(|s| s.auto_update = v); }
                _ => {}
            }
            ipc::send("reload-settings");
            toast("Saved");
        });
    }
    ui.on_setting_int(move |key, v| {
        match key.as_str() {
            "create_buttons" => { settings::update(|s| s.create_buttons = v.clamp(1, 3) as u32); }
            "max_autosaves" => { settings::update(|s| s.max_autosaves = v.clamp(1, 365) as u32); }
            _ => {}
        }
        ipc::send("reload-settings");
    });
    {
        let toast = toast.clone();
        ui.on_setting_text(move |key, v| {
            if key.as_str() == "update_repo" {
                let v = v.trim().to_string();
                settings::update(|s| s.update_repo = if v == update::DEFAULT_REPO { String::new() } else { v });
                ipc::send("reload-settings");
                toast("Saved");
            }
        });
    }

    // ---- fences
    {
        let need = need_app.clone();
        ui.on_new_fence(move || {
            if need() {
                ipc::send("new-fence");
            }
        });
    }
    ui.on_fence_title(|id, t| { ipc::send(&format!("fence\t{id}\tset\ttitle\t{t}")); });
    ui.on_fence_style(|id, s| { ipc::send(&format!("fence\t{id}\tset\tstyle\t{s}")); });
    ui.on_fence_lock(|id, v| { ipc::send(&format!("fence\t{id}\tset\tlocked\t{}", v as i32)); });
    ui.on_fence_explore(|id, v| { ipc::send(&format!("fence\t{id}\tset\texplore\t{}", v as i32)); });
    {
        let need = need_app.clone();
        ui.on_fence_delete(move |id| {
            if need() {
                ipc::send(&format!("fence\t{id}\tdelete"));
            }
        });
    }

    // ---- layouts
    {
        let (need, toast) = (need_app.clone(), toast.clone());
        ui.on_layout_save(move |name| {
            if need() {
                ipc::send(&format!("save-layout\t{name}"));
                toast("Saving the layout…");
            }
        });
    }
    {
        let (need, toast) = (need_app.clone(), toast.clone());
        ui.on_layout_restore(move |id| {
            if need() {
                // Bounds asks "Restore this layout?" itself, so there is one confirmation everywhere.
                ipc::send(&format!("restore-layout\t{id}"));
            }
        });
    }
    ui.on_layout_rename(|id, name| {
        if !name.trim().is_empty() {
            layouts::rename(&id, name.trim());
        }
    });
    {
        let (m, toast) = (layouts_model.clone(), toast.clone());
        ui.on_layout_delete(move |id| {
            layouts::delete(&id);
            m.set_vec(layout_rows());
            toast("Layout deleted");
        });
    }
    {
        let need = need_app.clone();
        ui.on_layout_preview(move |id| {
            if need() {
                // Let Bounds take the foreground so the picture opens in front.
                unsafe {
                    let _ = AllowSetForegroundWindow(u32::MAX);
                }
                ipc::send(&format!("preview-layout\t{id}"));
            }
        });
    }

    // ---- updates, about
    {
        let weak = ui.as_weak();
        ui.on_check_update(move || {
            let repo = {
                let s = settings::load();
                if s.update_repo.is_empty() { update::DEFAULT_REPO.to_string() } else { s.update_repo }
            };
            if let Some(u) = weak.upgrade() {
                u.set_update_status("Checking…".into());
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let r = update::check(&repo);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = weak.upgrade() {
                        u.set_update_status(
                            match r {
                                Ok(Some(rel)) => format!("Version {} is available (you have {}).", rel.tag, update::current_version()),
                                Ok(None) => format!("You are up to date ({}).", update::current_version()),
                                Err(e) => format!("Could not check: {e}"),
                            }
                            .into(),
                        );
                    }
                });
            });
        });
    }
    {
        let (need, weak) = (need_app.clone(), ui.as_weak());
        ui.on_install_update(move || {
            if need() {
                ipc::send("install-update");
                if let Some(u) = weak.upgrade() {
                    u.set_update_status("Downloading. Bounds will restart if an update is installed.".into());
                }
            }
        });
    }
    ui.on_open_url(|u| open_url(&u));
    ui.on_open_folder(|| {
        let _ = std::process::Command::new("explorer").arg(model::data_dir()).spawn();
    });
    // Keep the lists current while the window is open.
    let last: Rc<RefCell<(String, Vec<(String, String)>)>> = Rc::new(RefCell::new((String::new(), vec![])));
    let timer = Timer::default();
    {
        let (weak, fm, lm, last) = (ui.as_weak(), fences_model.clone(), layouts_model.clone(), last.clone());
        timer.start(TimerMode::Repeated, Duration::from_millis(1000), move || {
            let Some(u) = weak.upgrade() else { return };
            let fences_text = std::fs::read_to_string(model::data_dir().join("fences.ini")).unwrap_or_default();
            let ids: Vec<(String, String)> = layouts::list().into_iter().map(|m| (m.id, m.name)).collect();
            let mut l = last.borrow_mut();
            if l.0 != fences_text {
                l.0 = fences_text;
                fm.set_vec(fence_rows());
            }
            if l.1 != ids {
                l.1 = ids;
                lm.set_vec(layout_rows());
            }
            let _ = lm.row_count();
        });
    }

    ui.run().expect("run");
}

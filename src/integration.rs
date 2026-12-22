//! Windows integration switches that live in the registry (current user only).
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const MENU_KEY: &str = r"HKCU\Software\Classes\Directory\Background\shell\Bounds";

fn reg(args: &[&str]) -> bool {
    Command::new("reg").args(args).creation_flags(NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false)
}

const TASK: &str = "Bounds";

/// True when this copy runs from an installed package (the Microsoft Store build). Such a copy is
/// updated by the Store, starts through its package's start-up task and cannot add shell menu entries.
pub fn is_packaged() -> bool {
    use std::sync::OnceLock;
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    *PACKAGED.get_or_init(|| {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
        }
        let mut len = 0u32;
        // ERROR_INSUFFICIENT_BUFFER (122) when there is a package; APPMODEL_ERROR_NO_PACKAGE (15700) when not.
        unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) == 122 }
    })
}

/// The packaged build's start-up task (declared in the package manifest). Windows only lets the package's main
/// program (bounds.exe) change it, so the settings window asks the main program through `ipc`. The answer is kept in
/// a small file so every program can show it. `on` = Some(true/false) turns it on or off; None only refreshes the file.
fn store_startup(on: Option<bool>) {
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows_core::HSTRING;
    std::thread::spawn(move || -> Option<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let task = StartupTask::GetAsync(&HSTRING::from("BoundsStartup")).ok()?.join().ok()?;
        match on {
            Some(true) => {
                task.RequestEnableAsync().ok()?.join().ok()?;
            }
            Some(false) => {
                task.Disable().ok()?;
            }
            None => {}
        }
        let st = task.State().ok()?;
        let enabled = st == StartupTaskState::Enabled || st == StartupTaskState::EnabledByPolicy;
        let _ = std::fs::create_dir_all(crate::model::data_dir());
        let _ = std::fs::write(crate::model::data_dir().join("startup-state.txt"), if enabled { "1" } else { "0" });
        Some(())
    });
}

/// Whether this program is the package's main program (the only one Windows lets change the start-up task).
fn is_main_program() -> bool {
    std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.eq_ignore_ascii_case("bounds.exe"))).unwrap_or(false)
}

/// Main program, at start-up: write down whether the start-up task is on now (the user can change it in Windows).
pub fn refresh_store_startup() {
    if is_packaged() && is_main_program() {
        store_startup(None);
    }
}

pub fn start_with_windows() -> bool {
    if is_packaged() {
        return std::fs::read_to_string(crate::model::data_dir().join("startup-state.txt")).map(|t| t.trim() == "1").unwrap_or(false);
    }
    reg(&["query", RUN_KEY, "/v", "Bounds"]) || Command::new("schtasks").args(["/Query", "/TN", TASK]).creation_flags(NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false)
}

fn task_xml(exe: &Path) -> String {
    let user = std::env::var("USERDOMAIN").ok().zip(std::env::var("USERNAME").ok()).map(|(d, u)| format!("{d}\\{u}")).unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Bounds when you sign in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT0S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>2</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command></Exec></Actions>
</Task>
"#,
        exe.display()
    )
}

/// Start Bounds when you sign in. A scheduled task (not a Run entry) so there is no start-up
/// delay, and it runs at above-normal priority so the bounds are ready as the desktop appears.
pub fn set_start_with_windows(on: bool, exe: &Path) {
    if is_packaged() {
        if is_main_program() {
            store_startup(Some(on));
        } else {
            crate::ipc::send(if on { "store-startup\ton" } else { "store-startup\toff" });
        }
        return;
    }
    reg(&["delete", RUN_KEY, "/v", "Bounds", "/f"]); // an older install may have used this
    if on {
        let xml = std::env::temp_dir().join("bounds-task.xml");
        let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
        for u in task_xml(exe).encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        if std::fs::write(&xml, bytes).is_ok() {
            let ok = Command::new("schtasks").args(["/Create", "/TN", TASK, "/XML"]).arg(&xml).arg("/F").creation_flags(NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false);
            let _ = std::fs::remove_file(&xml);
            if !ok {
                // No permission for a task: fall back to the plain start-up entry.
                reg(&["add", RUN_KEY, "/v", "Bounds", "/d", &format!("\"{}\"", exe.display()), "/f"]);
            }
        }
    } else {
        let _ = Command::new("schtasks").args(["/Delete", "/TN", TASK, "/F"]).creation_flags(NO_WINDOW).output();
    }
}

/// The Bounds logo as an `.ico` file in the data folder (written when missing or out of date).
pub fn logo_file() -> std::path::PathBuf {
    const ICO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/logo.ico"));
    let p = crate::model::data_dir().join("logo.ico");
    if std::fs::metadata(&p).map(|m| m.len() as usize).ok() != Some(ICO.len()) {
        let _ = std::fs::create_dir_all(crate::model::data_dir());
        let _ = std::fs::write(&p, ICO);
    }
    p
}

pub fn desktop_entry() -> bool {
    // A packaged app's registry writes are private to it, so Explorer would never see this entry.
    !is_packaged() && reg(&["query", MENU_KEY])
}

/// The top entry of the desktop right-click menu ("Show more options" on Windows 11).
pub fn set_desktop_entry(on: bool, exe: &Path) {
    if is_packaged() {
        return;
    }
    if on {
        let e = exe.display().to_string();
        reg(&["add", MENU_KEY, "/ve", "/d", "Configure Bounds", "/f"]);
        reg(&["add", MENU_KEY, "/v", "Position", "/d", "Top", "/f"]);
        // The logo as a file on a local drive: Explorer's menus will not show an icon from a network drive. No quotes: the menu does not read a quoted path.
        reg(&["add", MENU_KEY, "/v", "Icon", "/d", &format!("{},0", logo_file().display()), "/f"]);
        reg(&["add", &format!(r"{MENU_KEY}\command"), "/ve", "/d", &format!("\"{e}\" --config"), "/f"]);
    } else {
        reg(&["delete", MENU_KEY, "/f"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Touches the real Task Scheduler (creates then removes the "Bounds" task), so it only runs on request:
    /// `cargo test -- --ignored startup_task`
    #[test]
    #[ignore]
    fn startup_task_round_trip() {
        let exe = std::env::current_exe().unwrap();
        let before = start_with_windows();
        set_start_with_windows(true, &exe);
        assert!(start_with_windows(), "the start-up entry should exist after enabling");
        set_start_with_windows(false, &exe);
        assert!(!start_with_windows(), "and be gone after disabling");
        if before {
            set_start_with_windows(true, &exe);
        }
    }
}

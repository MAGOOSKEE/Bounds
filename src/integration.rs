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

pub fn start_with_windows() -> bool {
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
    reg(&["query", MENU_KEY])
}

/// The top entry of the desktop right-click menu ("Show more options" on Windows 11).
pub fn set_desktop_entry(on: bool, exe: &Path) {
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

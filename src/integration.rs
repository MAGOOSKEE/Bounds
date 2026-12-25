//! Windows integration switches that live in the registry (current user only).
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const MENU_KEY: &str = r"HKCU\Software\Classes\Directory\Background\shell\Bounds";

fn reg(args: &[&str]) -> bool {
    Command::new("reg").args(args).creation_flags(NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false)
}

const TASK: &str = "Bounds";

/// True when this copy runs from an installed package (the Microsoft Store build). Such a copy is
/// updated by the Store, starts through its package's start-up task and adds its menu entry through its manifest.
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

/// Where other programs find one of Bounds' own files or folders. Windows keeps what a packaged app makes in
/// `%APPDATA%` in a private folder of that app; only the app itself sees it under the usual path.
pub fn path_for_others(p: &Path) -> PathBuf {
    let ours = std::env::var_os("APPDATA").is_some_and(|a| p.starts_with(a));
    if !is_packaged() || !ours {
        return p.to_path_buf();
    }
    // (An open file knows where it really lies.)
    std::fs::canonicalize(p).map_or_else(|_| p.to_path_buf(), |real| plain(&real))
}

/// A path without the `\\?\` Windows puts in front, which Explorer and Notepad cannot read.
fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (_, Some(rest)) => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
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

/// Where the setup program records an installed copy (the AppId in installer\bounds.iss).
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{B0D4E5A2-6C1F-4B7E-9A38-5D2C71E0F4A6}_is1";

fn reg_text(name: &str) -> Option<String> {
    reg_text_in(UNINSTALL_KEY, name)
}

fn reg_text_in(key: &str, name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (key, value) = (wide(key), wide(name));
    let mut buf = [0u16; 600];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(value.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]))
}

fn set_reg_text(key: &str, name: &str, data: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (key, value, data) = (wide(key), wide(name), wide(data));
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(value.as_ptr()), REG_SZ.0, Some(data.as_ptr() as *const _), (data.len() * 2) as u32);
    }
}

fn same_folder(a: &str, b: &Path) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.display().to_string().trim_end_matches('\\'))
}

fn is_installed_copy() -> bool {
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else { return false };
    reg_text("InstallLocation").is_some_and(|at| same_folder(&at, &dir))
}

/// An update swaps the programs without running the setup program, so Windows' Installed apps would go on
/// showing the version first installed. Called at start-up: if this is the installed copy, record the
/// version that is running.
pub fn refresh_installed_version() {
    if is_packaged() {
        return;
    }
    if !is_installed_copy() {
        return; // the two programs on their own, or a build of your own
    }
    let now = env!("CARGO_PKG_VERSION");
    if reg_text("DisplayVersion").as_deref() != Some(now) {
        set_reg_text(UNINSTALL_KEY, "DisplayVersion", now);
        if reg_text("DisplayName").is_some_and(|n| n.starts_with("Bounds version ")) {
            set_reg_text(UNINSTALL_KEY, "DisplayName", &format!("Bounds version {now}"));
        }
    }
}

// ---------------------------------------------------------------- `bounds:` links

const LINK_KEY: &str = r"Software\Classes\bounds";
const LINK_COMMAND: &str = r"Software\Classes\bounds\shell\open\command";

/// What Windows runs for a link. `--link` comes first: whatever stands in the link is behind it (see `main`).
fn link_command(exe: &Path) -> String {
    format!("\"{}\" --link \"%1\"", exe.display())
}

/// Whether this copy of Bounds opens `bounds:` links. (The Store package declares them once and for all, so there the
/// switch is only a setting, which Bounds looks at when a link comes.)
pub fn opens_links(exe: &Path) -> bool {
    if is_packaged() { crate::settings::load().links } else { reg_text_in(LINK_COMMAND, "").is_some_and(|c| c.eq_ignore_ascii_case(&link_command(exe))) }
}

pub fn set_opens_links(on: bool, exe: &Path) {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    if is_packaged() {
        return;
    }
    if on {
        set_reg_text(LINK_KEY, "", "URL:Bounds");
        set_reg_text(LINK_KEY, "URL Protocol", "");
        set_reg_text(r"Software\Classes\bounds\DefaultIcon", "", &format!("\"{}\",0", exe.display()));
        // (The name a browser shows when it asks.)
        set_reg_text(r"Software\Classes\bounds\shell\open", "FriendlyAppName", "Bounds");
        set_reg_text(LINK_COMMAND, "", &link_command(exe));
    } else if opens_links(exe) {
        // (Not if they belong to another copy.)
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, w!(r"Software\Classes\bounds")) };
    }
}

/// At start-up: an update brings this without the setup program. A copy that was only put somewhere adds nothing to
/// Windows by itself; there it is a switch in the settings.
pub fn refresh_links(exe: &Path) {
    if !is_packaged() && is_installed_copy() && crate::settings::load().links && !opens_links(exe) {
        set_opens_links(true, exe);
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

/// A packaged app's registry writes are private to it, so Explorer would never see an entry made that way. The
/// package declares one instead (the library in `menu`), which shows itself only while this file says "1".
fn menu_file() -> std::path::PathBuf {
    crate::model::data_dir().join("desktop-menu.txt")
}

/// Can the entry be there at all? Windows 10 shows a package's entries in folder windows, never on the desktop.
pub fn desktop_entry_possible() -> bool {
    !is_packaged() || windows_build() >= 22000
}

fn windows_build() -> u32 {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    // (GetVersionEx gives an old number to programs whose manifest does not name the newest Windows.)
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    unsafe { RtlGetVersion(&mut info) };
    info.dwBuildNumber
}

pub fn desktop_entry() -> bool {
    if !desktop_entry_possible() {
        return false;
    }
    if is_packaged() {
        return std::fs::read_to_string(menu_file()).is_ok_and(|t| t.trim() == "1");
    }
    reg(&["query", MENU_KEY])
}

/// "Configure Bounds" in the desktop right-click menu (for the setup version, under "Show more options" on Windows 11).
pub fn set_desktop_entry(on: bool, exe: &Path) {
    if is_packaged() {
        let _ = std::fs::write(menu_file(), if on { "1" } else { "0" });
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

/// The package's own shortcut on the desktop. (The setup program offers one too; a package has to make its own.)
/// It points at the app, not at a file: the package's folder changes with every update.
mod shortcut {
    use std::path::PathBuf;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, IShellLinkW, ILFree, SHGetKnownFolderPath, SHGetNameFromIDList, SHParseDisplayName, ShellLink, KF_FLAG_DEFAULT, SIGDN_DESKTOPABSOLUTEPARSING};

    /// The id Windows starts this app by.
    fn app_id() -> Option<String> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentPackageFamilyName(length: *mut u32, name: *mut u16) -> i32;
        }
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // (The length counts the closing zero.)
        (unsafe { GetCurrentPackageFamilyName(&mut len, buf.as_mut_ptr()) } == 0).then(|| format!("{}!Bounds", String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)])))
    }

    /// Where it can be: the second name is for a desktop that has the setup version's shortcut already.
    fn places() -> Vec<PathBuf> {
        let Ok(p) = (unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) }) else { return vec![] };
        let desktop = unsafe { p.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
        ["Configure Bounds.lnk", "Configure Bounds (2).lnk"].map(|n| PathBuf::from(&desktop).join(n)).to_vec()
    }

    /// What a shortcut points at, as Windows names it.
    fn target(link: &std::path::Path) -> Option<String> {
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link.as_os_str()), STGM_READ).ok()?;
            let id = l.GetIDList().ok()?;
            let name = SHGetNameFromIDList(id, SIGDN_DESKTOPABSOLUTEPARSING);
            ILFree(Some(id));
            let name = name.ok()?;
            let text = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as *const _));
            text
        }
    }

    pub fn find() -> Option<PathBuf> {
        let app = app_id()?;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        places().into_iter().find(|p| p.exists() && target(p).is_some_and(|t| t.ends_with(&app)))
    }

    pub fn make() -> Option<()> {
        if find().is_some() {
            return Some(());
        }
        let at = places().into_iter().find(|p| !p.exists())?;
        unsafe {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(format!("shell:AppsFolder\\{}", app_id()?)), None, &mut id, 0, None).ok()?;
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let set = link.SetIDList(id);
            ILFree(Some(id));
            set.ok()?;
            // (Bounds opens its settings window for this.)
            let _ = link.SetArguments(windows::core::w!("--config"));
            let _ = link.SetDescription(windows::core::w!("Opens the settings of Bounds"));
            link.cast::<IPersistFile>().ok()?.Save(&HSTRING::from(at.as_os_str()), true).ok()
        }
    }
}

/// Is the package's shortcut on the desktop?
pub fn desktop_shortcut() -> bool {
    is_packaged() && shortcut::find().is_some()
}

/// Put it there or take it away. Says whether that worked.
pub fn set_desktop_shortcut(on: bool) -> bool {
    if !is_packaged() {
        return false;
    }
    if on {
        return shortcut::make().is_some();
    }
    shortcut::find().is_none_or(|p| std::fs::remove_file(p).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_programs_get_paths_they_can_read() {
        assert_eq!(plain(Path::new(r"\\?\C:\Users\A\Bounds")), Path::new(r"C:\Users\A\Bounds"));
        assert_eq!(plain(Path::new(r"\\?\UNC\server\home\Bounds")), Path::new(r"\\server\home\Bounds"));
        assert_eq!(plain(Path::new(r"C:\Bounds")), Path::new(r"C:\Bounds"));
        // The installed version has no private folder.
        assert_eq!(path_for_others(&crate::model::data_dir()), crate::model::data_dir());
    }

    #[test]
    fn install_folders_match_whatever_the_case_or_trailing_slash() {
        assert!(same_folder("C:\\Users\\A\\Programs\\Bounds\\", Path::new("c:\\users\\a\\programs\\bounds")));
        assert!(!same_folder("C:\\Users\\A\\Programs\\Bounds", Path::new("C:\\Users\\A\\Downloads")));
    }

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

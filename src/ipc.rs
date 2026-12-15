//! How the settings window talks to the running Bounds: a line is appended to `commands.txt`
//! and the app is poked with a window message. Lines are tab separated.
use std::io::Write;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP};

use crate::model::data_dir;

pub const WM_COMMANDS: u32 = WM_APP + 40;

fn file() -> std::path::PathBuf {
    data_dir().join("commands.txt")
}

/// Whether Bounds is running (its hidden control window exists).
pub fn running() -> bool {
    unsafe { FindWindowW(w!("BoundsCtl"), PCWSTR::null()).is_ok() }
}

/// Queue a command for the running Bounds. Returns false if it is not running.
pub fn send(line: &str) -> bool {
    let Ok(h) = (unsafe { FindWindowW(w!("BoundsCtl"), PCWSTR::null()) }) else { return false };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file()) {
        let _ = writeln!(f, "{}", line.replace(['\r', '\n'], " "));
    }
    unsafe {
        let _ = PostMessageW(Some(h), WM_COMMANDS, WPARAM(0), LPARAM(0));
    }
    true
}

/// Take every queued command (used by the app).
pub fn take() -> Vec<String> {
    let work = data_dir().join("commands.processing");
    if std::fs::rename(file(), &work).is_err() {
        return vec![];
    }
    let t = std::fs::read_to_string(&work).unwrap_or_default();
    let _ = std::fs::remove_file(&work);
    t.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
}

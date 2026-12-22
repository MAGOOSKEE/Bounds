//! How the settings window talks to the running Bounds: a line is appended to `commands.txt`
//! and the app is poked with a window message. Lines are tab separated.
use std::io::Write;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP};

use crate::model::data_dir;

pub const WM_COMMANDS: u32 = WM_APP + 40;

fn file() -> std::path::PathBuf {
    data_dir().join("commands.txt")
}

/// Held while the file is written or taken, so a command sent while the last one is being read is
/// neither half read nor thrown away with it (easy to hit by applying themes in quick succession).
struct Lock(HANDLE);

impl Lock {
    fn take() -> Option<Lock> {
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\Bounds.Commands")).ok()?;
            // Never hang either program over this: after two seconds carry on without it.
            let _ = WaitForSingleObject(h, 2000);
            Some(Lock(h))
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Whether Bounds is running (its hidden control window exists).
pub fn running() -> bool {
    unsafe { FindWindowW(w!("BoundsCtl"), PCWSTR::null()).is_ok() }
}

/// Queue a command for the running Bounds. Returns false if it is not running.
pub fn send(line: &str) -> bool {
    let Ok(h) = (unsafe { FindWindowW(w!("BoundsCtl"), PCWSTR::null()) }) else { return false };
    {
        let _lock = Lock::take();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file()) {
            let _ = writeln!(f, "{}", line.replace(['\r', '\n'], " "));
        }
    }
    unsafe {
        let _ = PostMessageW(Some(h), WM_COMMANDS, WPARAM(0), LPARAM(0));
    }
    true
}

/// Take every queued command (used by the app).
pub fn take() -> Vec<String> {
    let _lock = Lock::take();
    let work = data_dir().join("commands.processing");
    if std::fs::rename(file(), &work).is_err() {
        return vec![];
    }
    let t = std::fs::read_to_string(&work).unwrap_or_default();
    let _ = std::fs::remove_file(&work);
    t.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
}

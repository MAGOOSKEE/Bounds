//! Bounds Recovery: puts every desktop icon back where it was before Bounds took it, for when
//! Bounds (and its watchdog) could not do it themselves. It is installed next to bounds.exe.
#![windows_subsystem = "windows"]

#[path = "../native.rs"]
#[allow(dead_code)]
mod native;
mod model {
    pub use bounds_core::model::data_dir;
}

use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    bounds_core::crash::install("Bounds Recovery");
    let silent = std::env::args().any(|a| a == "--silent");
    unsafe {
        // A running Bounds would only take the icons again: ask it to close first.
        if let Ok(h) = FindWindowW(w!("BoundsCtl"), PCWSTR::null()) {
            let _ = PostMessageW(Some(h), WM_CLOSE, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(150));
                if FindWindowW(w!("BoundsCtl"), PCWSTR::null()).is_err() {
                    break;
                }
            }
        }
    }
    let moved = native::restore_all();
    if !silent {
        let text = if moved == 0 {
            "Every desktop icon is where it should be.".to_string()
        } else {
            format!("Done: {moved} desktop icon{} put back where {} before Bounds.", if moved == 1 { "" } else { "s" }, if moved == 1 { "it was" } else { "they were" })
        };
        let t = wide(&text);
        unsafe {
            MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Bounds Recovery"), MB_OK | MB_ICONINFORMATION);
        }
    }
}

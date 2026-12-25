//! A crash note. Bounds is built to stop at once on an internal error (so a half-working program never
//! keeps moving icons around), which would leave nothing to look at: this writes a short note to
//! `%APPDATA%\Bounds\crash.txt` first. It stays on this computer and is never sent anywhere.
use crate::model::data_dir;

/// Keep the last note only (a long-running install should not collect them).
pub fn install(program: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write_note(program, &info.to_string());
        previous(info);
    }));
}

pub fn write_note(program: &str, what: &str) {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    let text = format!(
        "{program} {} stopped on an internal error at {:04}-{:02}-{:02} {:02}:{:02}:{:02}\r\n\r\n{what}\r\n\r\nThis note stays on this computer. If it keeps happening, the text above helps when reporting it at https://github.com/MAGOOSKEE/Bounds/issues\r\n",
        env!("CARGO_PKG_VERSION"),
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond
    );
    let _ = std::fs::write(data_dir().join("crash.txt"), text);
}

/// The last crash note, if there is one.
pub fn last_note() -> Option<String> {
    std::fs::read_to_string(data_dir().join("crash.txt")).ok().filter(|t| !t.trim().is_empty())
}

pub fn clear_note() {
    let _ = std::fs::remove_file(data_dir().join("crash.txt"));
}

/// Should Bounds be started again after it ended with this exit code? Only after a crash: Windows' own error codes
/// begin at 0xC0000000, while closing it or ending it in Task Manager gives a small number. And only if it had been
/// running for a while, so one that crashes as it starts is not started over and over.
pub fn start_again(code: u32, ran: std::time::Duration) -> bool {
    const CTRL_C: u32 = 0xC000_013A;
    const SIGNING_OUT: u32 = 0xC000_0142;
    code >= 0xC000_0000 && code != CTRL_C && code != SIGNING_OUT && ran.as_secs() >= 120
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn starts_again_only_after_a_crash() {
        let long = Duration::from_secs(600);
        for crash in [0xC000_0005, 0xC000_0409, 0xC000_00FD] {
            assert!(start_again(crash, long));
            assert!(!start_again(crash, Duration::from_secs(5)));
        }
        // Closed, ended in Task Manager, a debugger, Ctrl+C, signing out.
        for ended in [0, 1, 0x4001_0004, 0xC000_013A, 0xC000_0142] {
            assert!(!start_again(ended, long));
        }
    }
}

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

//! Light or dark, and whether to animate: what Windows is set to, and what the user chose for Bounds.
use std::ffi::c_void;
use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::{SHRegGetValueW, SRRF_RT_REG_DWORD};
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

/// Are Windows' apps set to the dark look?
pub fn windows_apps_dark() -> bool {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let (mut data, mut size) = (1u32, 4u32);
    let r = unsafe { SHRegGetValueW(HKEY_CURRENT_USER, key, w!("AppsUseLightTheme"), SRRF_RT_REG_DWORD as i32, None, Some(&mut data as *mut u32 as *mut c_void), Some(&mut size)) };
    r == ERROR_SUCCESS && data == 0
}

/// Whether Bounds' menus and settings window are dark. `mode`: 0 like Windows, 1 light, 2 dark.
pub fn dark(mode: u32) -> bool {
    match mode {
        1 => false,
        2 => true,
        _ => windows_apps_dark(),
    }
}

/// "Animation effects" is off in Windows' accessibility settings.
pub fn still() -> bool {
    let mut on = 1i32;
    let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut i32 as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    asked.is_ok() && on == 0
}

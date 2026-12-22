//! A small message that shows for a moment and goes away by itself ("Bounds is now restarting to apply
//! updates"), and the helpers the updater needs to close and reopen the settings window.
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

const BG: u32 = 0x1c1715; // COLORREF (blue-green-red) of #15171c
const EDGE: u32 = 0x332a26; // #262a33
const TEXT: u32 = 0xf5f2f1; // #f1f2f5

fn rgb(c: u32) -> COLORREF {
    COLORREF(c)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let k = GetDpiForSystem() as i32;
            let px = |v: i32| v * k / 96;
            let fill = |rc: &RECT, c: u32| {
                let b = CreateSolidBrush(rgb(c));
                FillRect(dc, rc, b);
                let _ = DeleteObject(b.into());
            };
            fill(&r, EDGE);
            let inner = RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
            fill(&inner, BG);
            let font = CreateFontW(-px(17), 0, 0, 0, 600, 0, 0, 0, FONT_CHARSET(1), FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0, w!("Segoe UI"));
            let old = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, rgb(TEXT));
            let n = GetWindowTextLengthW(hwnd) as usize;
            let mut buf = vec![0u16; n + 1];
            GetWindowTextW(hwnd, &mut buf);
            let mut t = RECT { left: inner.left + px(18), top: inner.top, right: inner.right - px(18), bottom: inner.bottom };
            DrawTextW(dc, &mut buf[..n], &mut t, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Show `text` in a small window in the middle of the main screen for `ms` milliseconds (the calling
/// thread keeps handling messages meanwhile, so the window stays alive and painted).
pub fn show(text: &str, ms: u32) {
    unsafe {
        let Ok(hi) = GetModuleHandleW(None) else { return };
        let class = w!("BoundsNotice");
        let _ = RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: class, ..Default::default() });
        let k = GetDpiForSystem() as i32;
        let (w_, h_) = (400 * k / 96, 96 * k / 96);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let t = wide(text);
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, PCWSTR(t.as_ptr()), WS_POPUP, (sw - w_) / 2, (sh - h_) / 2, w_, h_, None, None, Some(hi.into()), None) else { return };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hwnd);
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms as u64);
        while std::time::Instant::now() < end {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let _ = DestroyWindow(hwnd);
    }
}

/// Is the settings window open?
pub fn settings_open() -> bool {
    unsafe { FindWindowW(PCWSTR::null(), w!("Bounds Settings")).is_ok() }
}

/// Close the settings window (so it can be replaced by the new version) and wait for it to go.
/// Returns whether one was open.
pub fn close_settings() -> bool {
    unsafe {
        let Ok(h) = FindWindowW(PCWSTR::null(), w!("Bounds Settings")) else { return false };
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if FindWindowW(PCWSTR::null(), w!("Bounds Settings")).is_err() {
                break;
            }
        }
        true
    }
}

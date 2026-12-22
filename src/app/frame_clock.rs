//! Animations run in step with the screen. While something is moving, a thread waits for each frame
//! Windows composes and asks the control window for the next step; the rest of the time it sleeps.
//! (A window timer ticks every 15.6 ms at best, whatever the screen does, and waits behind other
//! messages.) The steps themselves go by the time passed, so a faster screen is smoother, not faster.
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// To the control window: run one step of every animation that is going.
pub(crate) const WM_FRAME: u32 = WM_APP + 60;

/// One bit for each animation that is going (its number, under 128).
static RUNNING: Mutex<u128> = Mutex::new(0);
static WAKE: Condvar = Condvar::new();
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// A step has been asked for and not yet done: no second one is queued behind it.
static ASKED: AtomicBool = AtomicBool::new(false);

fn running_bits() -> MutexGuard<'static, u128> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Step animation `id` on every frame until `stop(id)`.
pub(crate) fn start(ctl: HWND, id: usize) {
    static THREAD: Once = Once::new();
    TARGET.store(ctl.0 as isize, Ordering::Relaxed);
    *running_bits() |= 1u128 << id;
    THREAD.call_once(|| {
        std::thread::spawn(run);
    });
    WAKE.notify_one();
}

pub(crate) fn stop(id: usize) {
    *running_bits() &= !(1u128 << id);
}

/// The animations that are going.
pub(crate) fn running() -> Vec<usize> {
    let bits = *running_bits();
    (0..128).filter(|i| bits & (1u128 << i) != 0).collect()
}

/// The step asked for has been done: the next frame may ask again.
pub(crate) fn done() {
    ASKED.store(false, Ordering::Release);
}

fn run() {
    let mut last = Instant::now();
    loop {
        {
            let mut bits = running_bits();
            while *bits == 0 {
                bits = WAKE.wait(bits).unwrap_or_else(|e| e.into_inner());
                ASKED.store(false, Ordering::Release);
            }
        }
        let flushed = unsafe { DwmFlush() }.is_ok();
        // Where Windows does not wait (it can return at once), keep to a pace of our own.
        let since = last.elapsed();
        let least = Duration::from_millis(if flushed { 4 } else { 15 });
        if since < least {
            std::thread::sleep(least - since);
        }
        if *running_bits() == 0 {
            continue;
        }
        // One that was never answered (its window has gone) is given up on after a while.
        if !ASKED.swap(true, Ordering::AcqRel) || last.elapsed() > Duration::from_millis(100) {
            last = Instant::now();
            let ctl = HWND(TARGET.load(Ordering::Relaxed) as *mut std::ffi::c_void);
            if unsafe { PostMessageW(Some(ctl), WM_FRAME, WPARAM(0), LPARAM(0)) }.is_err() {
                done();
            }
        }
    }
}

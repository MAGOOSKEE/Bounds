//! Small pictures of what is in a file (a photo, a film, a PDF), as Explorer shows them. Windows makes and keeps them.
//! Asking for one can take a while, so a thread of its own does that and the file's icon shows until then; the thread
//! ends when it has had nothing to do for a while. Explorer's setting "Always show icons, never thumbnails" counts here too.
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;

use windows::Win32::Storage::FileSystem::GetFileAttributesW;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::*;

/// Some have arrived: draw the bounds again.
pub(crate) const WM_THUMBS: u32 = WM_APP + 65;
pub(crate) const T_THUMBS: usize = 26;

/// The most memory they may take. (Those on screen stay in any case.)
const MOST: usize = 16 << 20;
/// How long ago one must have been drawn last to be let go.
const OLD_MS: u64 = 30_000;
const IDLE: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    path: String,
    /// Another number when the file is changed.
    stamp: u64,
    size: i32,
}

enum State {
    Asked,
    /// Windows has none for this file.
    Nothing,
    Ready(Arc<Vec<u32>>),
}

#[derive(Default)]
struct Thumbs {
    /// With when each was drawn last.
    all: HashMap<Key, (State, u64)>,
    ask: Option<Sender<Key>>,
}

static THUMBS: Mutex<Option<Thumbs>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(true);
/// The control window has been told that some arrived, and has not drawn them yet.
static TOLD: AtomicBool = AtomicBool::new(false);

/// Read Explorer's setting (again).
pub(crate) fn follow_explorer() {
    let (mut icons_only, mut size) = (0u32, 4u32);
    let r = unsafe {
        SHRegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            w!("IconsOnly"),
            SRRF_RT_REG_DWORD as i32,
            None,
            Some(&mut icons_only as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    ON.store(r != ERROR_SUCCESS || icons_only == 0, Ordering::Relaxed);
}

/// Can this file have one? Programs, links and the like show their icon, which says more.
fn may_have(path: &str) -> bool {
    let name = path.rsplit('\\').next().unwrap_or("");
    let on_disk = path.as_bytes().get(1) == Some(&b':') || (path.starts_with("\\\\") && !path.starts_with("\\\\?"));
    let ending = name.rsplit_once('.').map_or("", |n| n.1).to_ascii_lowercase();
    on_disk && !ending.is_empty() && !["lnk", "url", "exe", "msi", "ico", "cur", "dll", "bat", "cmd", "txt", "ini", "zip", "7z", "rar"].contains(&ending.as_str())
}

/// The picture of this file as `size` x `size` premultiplied pixels, if there is one yet. If not, it is asked for.
pub(crate) fn get(path: &str, stamp: u64, size: i32) -> Option<Arc<Vec<u32>>> {
    if size < 16 || !ON.load(Ordering::Relaxed) || !may_have(path) {
        return None;
    }
    let key = Key { path: path.to_lowercase(), stamp, size };
    let mut lock = THUMBS.lock().ok()?;
    let t = lock.get_or_insert_with(Thumbs::default);
    if let Some((state, drawn)) = t.all.get_mut(&key) {
        *drawn = now_ms();
        return if let State::Ready(p) = state { Some(p.clone()) } else { None };
    }
    let ask = t.ask.get_or_insert_with(|| {
        let (ask, asked) = channel();
        std::thread::spawn(move || work(asked));
        ask
    });
    if ask.send(key.clone()).is_ok() {
        t.all.insert(key, (State::Asked, now_ms()));
    } else {
        t.ask = None; // (the thread is gone: the next look starts another)
    }
    None
}

/// Draw the bounds that have such files in them again, with what came in.
pub(crate) fn arrived() {
    TOLD.store(false, Ordering::Relaxed);
    let hs = app(|a| a.wins.iter().filter(|w| w.items.iter().any(|i| !i.folder && may_have(&i.parse))).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        invalidate(h);
    }
}

fn work(asked: Receiver<Key>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    loop {
        let key = match asked.recv_timeout(IDLE) {
            Ok(k) => k,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                // (Asking happens under the same lock, so nothing can come in between.)
                let Ok(mut lock) = THUMBS.lock() else { break };
                match asked.try_recv() {
                    Ok(k) => k,
                    Err(_) => {
                        if let Some(t) = lock.as_mut() {
                            t.ask = None;
                        }
                        break;
                    }
                }
            }
        };
        let got = picture(&key.path, key.size);
        let there = got.is_some();
        if let Some(t) = THUMBS.lock().ok().as_mut().and_then(|l| l.as_mut()) {
            t.all.insert(key, (got.map_or(State::Nothing, |p| State::Ready(Arc::new(p))), now_ms()));
            tidy(&mut t.all, now_ms());
        }
        if there && !TOLD.swap(true, Ordering::Relaxed) {
            unsafe {
                let _ = PostMessageW(Some(HWND(CTL_RAW.load(Ordering::Relaxed) as *mut c_void)), WM_THUMBS, WPARAM(0), LPARAM(0));
            }
        }
    }
    unsafe { CoUninitialize() };
}

/// Too many: let go of those that were not drawn lately.
fn tidy(all: &mut HashMap<Key, (State, u64)>, now: u64) {
    let bytes: usize = all.values().map(|(s, _)| if let State::Ready(p) = s { p.len() * 4 } else { 0 }).sum();
    if bytes > MOST || all.len() > 4000 {
        all.retain(|_, (state, drawn)| matches!(state, State::Asked) || now.saturating_sub(*drawn) < OLD_MS);
    }
}

fn picture(path: &str, size: i32) -> Option<Vec<u32>> {
    /// The file is somewhere else (OneDrive's "available when online"): opening it would download it.
    const ELSEWHERE: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000;
    let path = wide(path);
    unsafe {
        let attributes = GetFileAttributesW(PCWSTR(path.as_ptr()));
        if attributes == u32::MAX {
            return None;
        }
        let only_kept = if attributes & ELSEWHERE != 0 { SIIGBF_INCACHEONLY } else { SIIGBF(0) };
        let file: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let bitmap = file.GetImage(SIZE { cx: size, cy: size }, SIIGBF_THUMBNAILONLY | only_kept).ok()?;
        let mut about = BITMAP::default();
        let known = GetObjectW(bitmap.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut about as *mut BITMAP as *mut c_void)) != 0;
        let (w, h) = (about.bmWidth, about.bmHeight.abs());
        let mut pixels = vec![];
        if known && w > 0 && h > 0 && w <= size && h <= size {
            pixels = vec![0u32; (w * h) as usize];
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let screen = GetDC(None);
            if GetDIBits(screen, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS) == 0 {
                pixels.clear();
            }
            ReleaseDC(None, screen);
        }
        let _ = DeleteObject(bitmap.into());
        (!pixels.is_empty()).then(|| placed(pixels, w as usize, h as usize, size as usize))
    }
}

/// The picture in a square with room for an icon: in the middle, and down at the name under it.
fn placed(mut from: Vec<u32>, w: usize, h: usize, size: usize) -> Vec<u32> {
    if from.iter().all(|p| p >> 24 == 0) {
        from.iter_mut().for_each(|p| *p |= 0xFF00_0000); // it says nothing about see-through: it is solid
    }
    let mut to = vec![0u32; size * size];
    let (left, top) = ((size - w) / 2, size - h);
    for y in 0..h {
        let row = (top + y) * size + left;
        to[row..row + w].copy_from_slice(&from[y * w..(y + 1) * w]);
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_stands_on_the_name_in_the_middle() {
        let to = placed(vec![0x0011_2233; 2 * 1], 2, 1, 4);
        assert_eq!(to[12..], [0, 0xFF11_2233, 0xFF11_2233, 0]);
        assert!(to[..12].iter().all(|p| *p == 0));
        // One that knows see-through stays as it is.
        assert_eq!(placed(vec![0, 0xFF00_00FF], 1, 2, 2), [0, 0, 0xFF00_00FF, 0]);
    }

    #[test]
    fn programs_and_links_keep_their_icon() {
        for path in ["C:\\Users\\x\\Desktop\\photo.JPG", "\\\\nas\\films\\a.b.mp4", "D:\\report.pdf"] {
            assert!(may_have(path), "{path}");
        }
        for path in ["C:\\x\\Game.lnk", "C:\\x\\Setup.EXE", "C:\\x\\folder", "::{645FF040-5081-101B-9F08-00AA002F954E}", "C:\\a.b\\noending"] {
            assert!(!may_have(path), "{path}");
        }
    }

    #[test]
    fn old_ones_go_when_there_are_too_many() {
        let key = |n: i32| Key { path: "c:\\a.jpg".into(), stamp: 0, size: n };
        let ready = |bytes: usize| State::Ready(Arc::new(vec![0; bytes / 4]));
        let mut all = HashMap::from([(key(1), (ready(MOST), 100_000)), (key(2), (ready(4), 10_000)), (key(3), (State::Asked, 0))]);
        tidy(&mut all, 100_000);
        assert_eq!((all.contains_key(&key(1)), all.contains_key(&key(2)), all.contains_key(&key(3))), (true, false, true));
        all.insert(key(4), (ready(4), 0));
        all.remove(&key(1));
        tidy(&mut all, 100_000);
        assert!(all.contains_key(&key(4)), "there is room: nothing has to go");
    }
}

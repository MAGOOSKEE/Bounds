//! What is playing, for the custom widgets that were allowed to see it: the song or film that a program or a website
//! plays, with its cover, and buttons for it. Windows knows about these (it shows them on the lock screen); this asks for
//! the one that is in front. Nothing is kept or sent anywhere. A thread of its own waits for news, and ends when no widget
//! shows this any more.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bounds_core::script::{Value, COVER as COVER_NAME};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;

use super::*;

/// Something else is playing: draw the widgets that show it again.
pub(crate) const WM_PLAYING: u32 = WM_APP + 70;
/// The thread ends when nobody has drawn or looked at this for so long. (A widget says it is there once a minute.)
const UNUSED_MS: u64 = 150_000;
/// Between two songs many programs play nothing for a moment. So long the last one stays.
const BETWEEN: Duration = Duration::from_millis(1_800);
/// The cover of the next song often comes a moment after its title. So long the last song stays, so that both change at once.
const COVER_LATE: Duration = Duration::from_millis(400);
/// Covers are kept no larger than this.
const COVER: u32 = 512;

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Playing {
    title: String,
    artist: String,
    album: String,
    on: bool,
    /// Whether it can go back, be paused or played, and go on to the next one.
    can: [bool; 3],
    cover: Option<Arc<Cover>>,
}

/// A square picture.
#[derive(PartialEq)]
struct Cover {
    px: Vec<u32>,
    side: usize,
    /// Another one for each: custom widgets know it by this.
    number: u32,
}

/// How far it is, at what moment, and how long it takes, in seconds. `rate`: how much further it is a second later.
#[derive(Clone, Copy)]
struct Time {
    at: f64,
    long: f64,
    seen: Instant,
    rate: f64,
    /// What the program said: where it is, and when that was.
    said: (i64, i64),
}

impl Time {
    fn now(&self) -> f64 {
        (self.at + self.seen.elapsed().as_secs_f64() * self.rate).clamp(0.0, self.long)
    }

    /// It is paused, goes on or is somewhere else. Not every program says where when it is paused: if this is what it said
    /// before, it is where it has come to since. `ago`: how many seconds ago that was so.
    fn after(before: Option<Time>, said: (i64, i64), at: f64, long: f64, ago: f64, rate: f64) -> Time {
        let at = before.filter(|b| b.said == said && b.long == long).map_or(at + ago * rate, |b| b.now());
        Time { at, long, seen: Instant::now(), rate, said }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Look,
    /// Another program is in front, or none.
    Other,
    /// It is somewhere else in the song.
    Moved,
    Button(usize),
}

static NOW: Mutex<Option<Playing>> = Mutex::new(None);
static TO: Mutex<Option<Sender<Ask>>> = Mutex::new(None);
static USED: AtomicU64 = AtomicU64::new(0);
static TIME: Mutex<Option<Time>> = Mutex::new(None);

/// There is a widget that shows this: see to it that somebody listens.
pub(crate) fn wanted() {
    USED.store(now_ms(), Ordering::Relaxed);
    let Ok(mut to) = TO.lock() else { return };
    if to.is_none() {
        let (send, asked) = channel();
        let me = send.clone();
        *to = Some(send);
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            if listen(&asked, &me).is_none() {
                log("playing: Windows has no media controls");
                show(None);
                // (It is not asked again and again: that would not change until the next start.)
                while !unused() {
                    std::thread::sleep(Duration::from_secs(30));
                }
            }
            if let Ok(mut to) = TO.lock() {
                *to = None;
            }
            unsafe { CoUninitialize() };
        });
    }
}

fn unused() -> bool {
    now_ms().saturating_sub(USED.load(Ordering::Relaxed)) > UNUSED_MS
}

fn send(what: Ask) {
    if let Ok(to) = TO.lock() {
        if let Some(to) = to.as_ref() {
            let _ = to.send(what);
        }
    }
}

fn show(new: Option<Playing>) {
    let Ok(mut now) = NOW.lock() else { return };
    if *now != new {
        *now = new;
        post_ctl(WM_PLAYING, 0, LPARAM(0));
    }
}

/// Follow the program in front until nobody wants to know any more.
fn listen(asked: &Receiver<Ask>, me: &Sender<Ask>) -> Option<()> {
    let all = Manager::RequestAsync().ok()?.join().ok()?;
    let tell = me.clone();
    let other = all.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tell.send(Ask::Other);
        Ok(())
    }));
    let mut at: Option<(Session, [i64; 3])> = None;
    let mut next = Ask::Other;
    // Nothing is playing any more: when to say so.
    let mut quiet: Option<Instant> = None;
    // The next song has no cover yet: when to show it without one. (Never both.)
    let mut late: Option<(Instant, Playing)> = None;
    loop {
        match next {
            Ask::Other => {
                leave(at.take());
                at = all.GetCurrentSession().ok().map(|s| {
                    let (a, b, c) = (me.clone(), me.clone(), me.clone());
                    let song = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = a.send(Ask::Look);
                        Ok(())
                    }));
                    let state = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = b.send(Ask::Look);
                        Ok(())
                    }));
                    let moved = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = c.send(Ask::Moved);
                        Ok(())
                    }));
                    (s, [song.unwrap_or(0), state.unwrap_or(0), moved.unwrap_or(0)])
                });
            }
            Ask::Button(n) => {
                if let Some((s, _)) = &at {
                    let done = match n {
                        0 => s.TrySkipPreviousAsync(),
                        1 => s.TryTogglePlayPauseAsync(),
                        _ => s.TrySkipNextAsync(),
                    };
                    let _ = done.and_then(|d| d.join());
                }
            }
            Ask::Moved => {
                if let Some((s, _)) = &at {
                    set_time(s);
                }
            }
            Ask::Look => {}
        }
        if matches!(next, Ask::Look | Ask::Other) {
            match at.as_ref().and_then(|(s, _)| read(s)) {
                None if NOW.lock().is_ok_and(|n| n.is_some()) => {
                    late = None;
                    quiet = quiet.or(Some(Instant::now() + BETWEEN));
                }
                // (The same song would have kept its cover.)
                Some(new) if new.cover.is_none() && NOW.lock().is_ok_and(|n| n.as_ref().is_some_and(|n| n.cover.is_some())) => {
                    quiet = None;
                    late = Some((late.map_or_else(|| Instant::now() + COVER_LATE, |l| l.0), new));
                }
                now => {
                    (quiet, late) = (None, None);
                    show(now);
                }
            }
        }
        next = loop {
            let wait = quiet.or(late.as_ref().map(|l| l.0)).map_or(Duration::from_secs(60), |q| q.saturating_duration_since(Instant::now()));
            match asked.recv_timeout(wait) {
                Ok(mut n) => {
                    // A song that changes says so several times in a row: look once, when it is through.
                    if n == Ask::Look {
                        // (Looking tells how far it is, too.)
                        while let Ok(more) = asked.recv_timeout(Duration::from_millis(120)) {
                            if !matches!(more, Ask::Look | Ask::Moved) {
                                n = more;
                                break;
                            }
                        }
                    }
                    break n;
                }
                Err(RecvTimeoutError::Timeout) if quiet.is_some() => {
                    quiet = None;
                    show(None);
                }
                Err(RecvTimeoutError::Timeout) if late.is_some() => show(late.take().map(|l| l.1)),
                Err(RecvTimeoutError::Timeout) if !unused() => {}
                Err(_) => {
                    leave(at.take());
                    if let Ok(o) = other {
                        let _ = all.RemoveCurrentSessionChanged(o);
                    }
                    if let Ok(mut now) = NOW.lock() {
                        *now = None;
                    }
                    return Some(());
                }
            }
        };
    }
}

fn leave(at: Option<(Session, [i64; 3])>) {
    if let Some((s, [song, state, moved])) = at {
        let _ = s.RemoveMediaPropertiesChanged(song);
        let _ = s.RemovePlaybackInfoChanged(state);
        let _ = s.RemoveTimelinePropertiesChanged(moved);
    }
}

/// Note how far it is.
fn set_time(s: &Session) {
    let before = TIME.lock().ok().and_then(|t| *t);
    let new = || -> windows::core::Result<Option<Time>> {
        let (t, info) = (s.GetTimelineProperties()?, s.GetPlaybackInfo()?);
        let seconds = |ticks: i64| ticks as f64 / 1e7;
        let (from, to) = (t.StartTime()?.Duration, t.EndTime()?.Duration);
        let on = info.PlaybackStatus()? == Status::Playing;
        let rate = if on { info.PlaybackRate().and_then(|r| r.Value()).ok().filter(|r| (0.1..=16.0).contains(r)).unwrap_or(1.0) } else { 0.0 };
        // (Programs say it now and then, with the moment it was so: in ticks since 1601, 0 if they leave that out.)
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) + 11_644_473_600.0;
        let said = (t.Position()?.Duration, t.LastUpdatedTime()?.UniversalTime);
        let ago = Some(now - seconds(said.1)).filter(|a| (0.0..86_400.0).contains(a)).unwrap_or(0.0);
        Ok((to > from).then(|| Time::after(before, said, seconds(said.0 - from), seconds(to - from), ago, rate)))
    };
    let new = new().ok().flatten();
    if let Ok(mut time) = TIME.lock() {
        *time = new;
    }
}

fn read(s: &Session) -> Option<Playing> {
    let about = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let words = |t: windows::core::Result<windows::core::HSTRING>| t.map(|t| t.to_string().trim().to_string()).unwrap_or_default();
    let (title, mut artist, album) = (words(about.Title()), words(about.Artist()), words(about.AlbumTitle()));
    if artist.is_empty() {
        artist = album.clone();
    }
    let info = s.GetPlaybackInfo().ok()?;
    let on = info.PlaybackStatus().is_ok_and(|s| s == Status::Playing);
    let can = info.Controls().map_or([false; 3], |c| [c.IsPreviousEnabled().unwrap_or(false), c.IsPlayPauseToggleEnabled().unwrap_or(false) || c.IsPauseEnabled().unwrap_or(false) || c.IsPlayEnabled().unwrap_or(false), c.IsNextEnabled().unwrap_or(false)]);
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    set_time(s);
    // (The same song keeps its picture: it is only read again for another one.)
    let before = NOW.lock().ok().and_then(|n| n.clone()).filter(|n| n.title == title && n.artist == artist).and_then(|n| n.cover);
    let cover = before.or_else(|| cover(&about.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?).map(Arc::new));
    Some(Playing { title, artist, album, on, can, cover })
}

/// The middle of a picture as a square, no larger than `COVER`.
fn cover(from: &windows::Storage::Streams::IRandomAccessStreamWithContentType) -> Option<Cover> {
    unsafe {
        let from: IStream = CreateStreamOverRandomAccessStream(from).ok()?;
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = f.CreateDecoderFromStream(&from, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        let side = w.min(h);
        if side == 0 {
            return None;
        }
        let clip = f.CreateBitmapClipper().ok()?;
        clip.Initialize(&frame, &WICRect { X: ((w - side) / 2) as i32, Y: ((h - side) / 2) as i32, Width: side as i32, Height: side as i32 }).ok()?;
        let to = side.min(COVER);
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&clip, to, to, WICBitmapInterpolationModeFant).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u32; (to * to) as usize];
        let bytes = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4);
        conv.CopyPixels(std::ptr::null(), to * 4, bytes).ok()?;
        static COVERS: AtomicU32 = AtomicU32::new(1);
        Some(Cover { px, side: to as usize, number: COVERS.fetch_add(1, Ordering::Relaxed) })
    }
}

// ---------------------------------------------------------------- for the widgets

/// What a script gets to know (see `script::World::playing`).
pub(crate) fn for_script() -> Option<Vec<Value>> {
    wanted();
    let n = NOW.lock().ok()?.clone()?;
    let time = TIME.lock().ok().and_then(|t| *t);
    let (at, long) = time.map_or((Value::Nil, Value::Nil), |t| {
        let tenth = |s: f64| Value::Num((s * 10.0).round() / 10.0);
        (tenth(t.now()), tenth(t.long))
    });
    let cover = n.cover.as_ref().map_or(Value::Nil, |c| Value::Str(format!("{COVER_NAME}{}", c.number)));
    let [back, pause, next] = n.can.map(Value::Bool);
    Some(vec![Value::Str(n.title), Value::Str(n.artist), Value::Str(n.album), Value::Bool(n.on), back, pause, next, cover, at, long])
}

/// The cover that goes by this name, if it is still there.
fn cover_named(name: &str) -> Option<Arc<Cover>> {
    let number: u32 = name.strip_prefix(COVER_NAME)?.parse().ok()?;
    NOW.lock().ok()?.as_ref()?.cover.clone().filter(|c| c.number == number)
}

pub(crate) fn cover_size(name: &str) -> Option<(f32, f32)> {
    cover_named(name).map(|c| (c.side as f32, c.side as f32))
}

/// The cover, made to fill `w` x `h`.
pub(crate) fn cover_in(name: &str, w: i32, h: i32) -> Option<widget_pictures::Drawn> {
    let c = cover_named(name)?;
    widget_pictures::from_pixels(&c.px, c.side as u32, c.side as u32, w, h)
}

pub(crate) fn press(button: usize) {
    send(Ask::Button(button));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far a song is, with a program that says so only when the song begins.
    #[test]
    fn a_paused_song_stays_where_it_is() {
        let near = |t: &Time, s: f64| assert!((t.now() - s).abs() < 1.0, "{} is not {s}", t.now());
        let begun = Time::after(None, (0, 7), 0.0, 200.0, 40.0, 1.0);
        near(&begun, 40.0);
        let minute = Duration::from_secs(60);
        let Some(earlier) = Instant::now().checked_sub(minute) else { return };
        let begun = Time { seen: earlier, ..begun };
        near(&begun, 100.0);
        let paused = Time::after(Some(begun), (0, 7), 0.0, 200.0, 100.0, 0.0);
        near(&paused, 100.0);
        // A minute later it goes on from there.
        let on = Time::after(Some(Time { seen: earlier, ..paused }), (0, 7), 0.0, 200.0, 160.0, 1.0);
        near(&on, 100.0);
        // It is somewhere else, or something else plays.
        near(&Time::after(Some(on), (1500, 8), 150.0, 200.0, 0.0, 1.0), 150.0);
        near(&Time::after(Some(on), (0, 7), 0.0, 90.0, 2.0, 1.0), 2.0);
        near(&Time { seen: earlier, ..Time::after(None, (0, 9), 170.0, 200.0, 0.0, 1.0) }, 200.0);
    }
}

//! What is playing: the song or film that a program or a website plays, with its cover, and buttons for it. Windows
//! knows about these (it shows them on the lock screen); this asks for the one that is in front. Nothing is kept or
//! sent anywhere. A thread of its own waits for news, and ends when no bound shows this any more. Custom widgets that were
//! allowed to get the same.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bounds_core::script::{Value, COVER as COVER_NAME};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;

use super::widgets::{between, picture, Pen};
use super::*;

/// Something else is playing: draw the bounds that show it again.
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
/// Somebody wants to know how far it is. (Bounds' own widget does not show that.)
static TIMED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Where the buttons of each of these widgets are.
    static BUTTONS: RefCell<std::collections::HashMap<isize, [RECT; 3]>> = RefCell::new(std::collections::HashMap::new());
    /// The cover as it was last drawn: of which one, how large, and its pixels.
    static DRAWN: RefCell<Option<(Arc<Cover>, i32, Vec<u32>)>> = const { RefCell::new(None) };
}

/// There is a bound that shows this: see to it that somebody listens.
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
            TIMED.store(false, Ordering::Relaxed);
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
                    let moved = TIMED.load(Ordering::Relaxed).then(|| {
                        s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                            let _ = c.send(Ask::Moved);
                            Ok(())
                        }))
                    });
                    (s, [song.unwrap_or(0), state.unwrap_or(0), moved.and_then(|m| m.ok()).unwrap_or(0)])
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
        if moved != 0 {
            let _ = s.RemoveTimelinePropertiesChanged(moved);
        }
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

/// A picture in another size, each pixel the average of what it covers, with round corners.
fn scaled(from: &[u32], n: usize, side: usize, round: f32) -> Vec<u32> {
    let step = n as f32 / side as f32;
    // (Which pixels of the old one a new one covers, and how much of each.)
    let covers: Vec<Vec<(usize, f32)>> = (0..side)
        .map(|i| {
            let (a, b) = (i as f32 * step, (i as f32 + 1.0) * step);
            (a as usize..(b.ceil() as usize).min(n)).map(|p| (p, (b.min(p as f32 + 1.0) - a.max(p as f32)).max(0.0))).filter(|p| p.1 > 0.0).collect()
        })
        .collect();
    let mut to = vec![0u32; side * side];
    for (y, rows) in covers.iter().enumerate() {
        for (x, cols) in covers.iter().enumerate() {
            let mut sum = [0f32; 4];
            for (sy, wy) in rows {
                for (sx, wx) in cols {
                    let p = from[sy * n + sx];
                    for (i, s) in sum.iter_mut().enumerate() {
                        *s += (p >> (i * 8) & 255) as f32 * wx * wy;
                    }
                }
            }
            // How far outside the round corner the middle of this pixel is.
            let edge = |v: usize| (round - (v as f32 + 0.5)).max(v as f32 + 0.5 - (side as f32 - round)).max(0.0);
            let seen = (round.max(0.5) + 0.5 - edge(x).hypot(edge(y))).clamp(0.0, 1.0) / (step * step);
            to[y * side + x] = sum.iter().enumerate().fold(0, |all, (i, s)| all | ((s * seen + 0.5) as u32).min(255) << (i * 8));
        }
    }
    to
}

// ---------------------------------------------------------------- for custom widgets

/// What a script gets to know (see `script::World::playing`).
pub(crate) fn for_script() -> Option<Vec<Value>> {
    wanted();
    if !TIMED.swap(true, Ordering::Relaxed) {
        send(Ask::Other);
    }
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

/// What came in is drawn.
pub(crate) fn changed() {
    custom::playing_changed();
    let hs = app(|a| a.wins.iter().filter(|w| a.data.iter().any(|d| d.id == w.active && d.widget == "playing")).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in hs {
        invalidate(h);
    }
}

/// A click at (x, y): on a button?
pub(crate) fn clicked(hwnd: HWND, x: i32, y: i32) {
    if let Some(n) = button_at(hwnd, x, y) {
        send(Ask::Button(n));
    }
}

fn button_at(hwnd: HWND, x: i32, y: i32) -> Option<usize> {
    let can = NOW.lock().ok()?.as_ref()?.can;
    BUTTONS.with(|b| b.borrow().get(&(hwnd.0 as isize))?.iter().position(|r| pt_in(r, x, y))).filter(|n| can[*n])
}

/// The space bar: play or pause.
pub(crate) fn toggle() {
    send(Ask::Button(1));
}

pub(crate) fn spoken() -> String {
    match NOW.lock().ok().and_then(|n| n.clone()) {
        Some(n) => format!("{}: {}{}{}", if n.on { "Playing" } else { "Paused" }, n.title, if n.title.is_empty() || n.artist.is_empty() { "" } else { ", " }, n.artist),
        None => NOTHING.into(),
    }
}

const NOTHING: &str = "Nothing is playing";

pub(crate) fn draw(hwnd: HWND, p: &Pen, r: RECT) {
    wanted();
    let now = NOW.lock().ok().and_then(|n| n.clone());
    let (w, h, s) = (r.right - r.left, r.bottom - r.top, p.s);
    let Some(now) = now else {
        BUTTONS.with(|b| b.borrow_mut().remove(&(hwnd.0 as isize)));
        let px = p.fit(NOTHING, s * 13 / 96, w, false);
        let note = (h - px * 2).min(s * 34 / 96).min(w);
        if note < s * 14 / 96 {
            return p.text(NOTHING, r, px, false, DT_CENTER, p.st.dim);
        }
        let top = r.top + (h - note - px * 2) / 2;
        if let Some(i) = icons::named("music") {
            let x = r.left + (w - note) / 2;
            picture(p, i, RECT { left: x, top, right: x + note, bottom: top + note }, p.st.dim, p.st.sel_edge);
        }
        return p.text(NOTHING, RECT { top: top + note + px / 2, bottom: top + note + px * 2, ..r }, px, false, DT_CENTER, p.st.dim);
    };
    let place = arrange(w, h, s, !now.artist.is_empty());
    let at = |q: RECT| RECT { left: r.left + q.left, top: r.top + q.top, right: r.left + q.right, bottom: r.top + q.bottom };
    if let Some(c) = place.cover {
        let c = at(c);
        let side = c.right - c.left;
        match &now.cover {
            Some(pic) => DRAWN.with(|d| {
                let mut d = d.borrow_mut();
                if !d.as_ref().is_some_and(|d| Arc::ptr_eq(&d.0, pic) && d.1 == side) {
                    *d = Some((pic.clone(), side, scaled(&pic.px, pic.side, side as usize, (side as f32 * 0.07).max(3.0))));
                }
                if let Some((_, _, px)) = d.as_ref() {
                    icons::blit_argb(p.dc, c.left, c.top, side, side, px);
                }
            }),
            None => {
                round_fill(p.dc, &c, between(p.st.body, p.st.dim, 30), None, side * 14 / 100);
                if let Some(i) = icons::named("music") {
                    let m = side / 4;
                    picture(p, i, RECT { left: c.left + m, top: c.top + m, right: c.right - m, bottom: c.bottom - m }, p.st.text, p.st.sel_edge);
                }
            }
        }
    }
    let how = if place.middle { DT_CENTER } else { DT_LEFT } | DT_END_ELLIPSIS;
    // (A long title is made a little smaller before it is cut off.)
    let px = p.fit(&now.title, place.px, place.title.right - place.title.left, true).max(place.px * 78 / 100);
    p.text(&now.title, at(place.title), px, true, how, p.st.text);
    if let Some(a) = place.artist {
        p.text(&now.artist, at(a), place.px * 86 / 100, false, how, p.st.dim);
    }
    let buttons = place.buttons.map(at);
    for (i, b) in buttons.iter().enumerate() {
        let name = ["previous", if now.on { "pause" } else { "play" }, "next"][i];
        if let Some(icon) = icons::named(name) {
            let m = (b.right - b.left) * if i == 1 { 10 } else { 18 } / 100;
            let c = if now.can[i] { p.st.text } else { between(p.st.body, p.st.dim, 45) };
            picture(p, icon, RECT { left: b.left + m, top: b.top + m, right: b.right - m, bottom: b.bottom - m }, c, c);
        }
    }
    BUTTONS.with(|b| b.borrow_mut().insert(hwnd.0 as isize, buttons));
}

struct Places {
    cover: Option<RECT>,
    title: RECT,
    artist: Option<RECT>,
    buttons: [RECT; 3],
    px: i32,
    /// The words stand in the middle, under the cover.
    middle: bool,
}

/// Where everything goes in a room of `w` x `h`: beside the cover, or in a high bound under it. In a low one the
/// artist goes first, in a narrow one the cover.
fn arrange(w: i32, h: i32, s: i32, artist: bool) -> Places {
    let u = |n: i32| n * s / 96;
    let gap = u(12);
    let high = h > w * 3 / 4 && h >= u(150);
    // The words and buttons, as high as they like to be.
    let px = (if high { w / 14 } else { h / 6 }).clamp(u(11), u(20));
    let line = px * 145 / 100;
    let button = (px * 2).clamp(u(20), u(40));
    let two = artist && h >= line * 2 + button;
    let words = line * if two { 2 } else { 1 };
    let under = h >= words + button;
    let block = words + if under { button + u(4) } else { 0 };
    let (cover, left, top, room) = if high {
        let side = (h - block - gap).min(w).max(0);
        let top = (h - side - gap - block) / 2;
        (Some(RECT { left: (w - side) / 2, top, right: (w + side) / 2, bottom: top + side }), 0, top + side + gap, w)
    } else {
        let side = h.min(w * 2 / 5);
        let keep = w - side - gap >= u(110) && side >= u(24);
        let left = if keep { side + gap } else { 0 };
        (keep.then_some(RECT { left: 0, top: (h - side) / 2, right: side, bottom: (h + side) / 2 }), left, (h - block).max(0) / 2, w - left)
    };
    // (In a bound for one line, the buttons stand behind it.)
    let row = button * 3;
    let words_room = if under { room } else { (room - row - gap / 2).max(room / 3) };
    let title = RECT { left, top, right: left + words_room, bottom: top + line };
    let artist = two.then_some(RECT { top: top + line, bottom: top + line * 2, ..title });
    let (bx, by) = if !under { (left + room - row, (h - button) / 2) } else { (if high { (w - row) / 2 } else { left - button * 18 / 100 }, top + words + u(4)) };
    let buttons = [0, 1, 2].map(|i| RECT { left: bx + i * button, top: by, right: bx + (i + 1) * button, bottom: by + button });
    Places { cover, title, artist, buttons, px, middle: high }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In any bound it stays inside, and nothing lies over anything else.
    #[test]
    fn it_fits_into_every_bound() {
        for s in [96, 144, 240] {
            for w in (80..900).step_by(17) {
                for h in (24..700).step_by(13) {
                    let (w, h) = (w * s / 96, h * s / 96);
                    let p = arrange(w, h, s, true);
                    let mut all = vec![p.title];
                    all.extend(p.artist);
                    all.extend(p.cover);
                    for (i, a) in all.iter().enumerate() {
                        assert!(a.left >= 0 && a.right <= w && a.top >= 0 && (a.bottom <= h || h < a.bottom - a.top + 2), "{w}x{h}: {a:?}");
                        for b in &all[i + 1..] {
                            assert!(a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top, "{w}x{h}: {a:?} {b:?}");
                        }
                        for b in &p.buttons {
                            let small = w < 110 * s / 96;
                            assert!(small || a.right <= b.left + s / 12 || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top, "{w}x{h}: {a:?} button {b:?}");
                        }
                    }
                }
            }
        }
    }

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

    #[test]
    fn a_cover_keeps_its_colours_in_every_size() {
        let from = vec![0xFF20_4060u32; 100];
        for side in [3, 10, 17, 40] {
            let to = scaled(&from, 10, side, 0.0);
            assert_eq!(to.len(), side * side);
            for p in to {
                for i in 0..4 {
                    assert!((p >> (i * 8) & 255).abs_diff(from[0] >> (i * 8) & 255) <= 1, "{side}: {p:08x}");
                }
            }
        }
        // Round corners are see-through, the middle is not.
        let to = scaled(&from, 10, 40, 8.0);
        assert_eq!((to[0], to[39], to[40 * 40 - 1]), (0, 0, 0));
        assert!(to[20 * 40 + 20] >> 24 >= 254);
    }
}

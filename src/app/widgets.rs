//! Widgets: bounds that show the time, a calendar, a note or how busy the computer is, instead of icons.
//! They use the theme's own colours and fonts, need nothing from the internet, and without one of them on the
//! desktop nothing in here runs. (Those with a script of their own are in `custom.rs`.)
use super::*;
use windows::Win32::Globalization::*;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Looks whether a widget has to change.
pub(crate) const T_WIDGET: usize = 22;

pub(crate) struct Kind {
    pub(crate) name: &'static str,
    pub(crate) icon: &'static [u8],
    /// The size of one made from the tray menu (at 100% scaling).
    size: (i32, i32),
}

/// In the order of `model::WIDGETS`.
pub(crate) static KINDS: [Kind; 5] = [
    Kind { name: model::WIDGETS[0].1, icon: icons::CLOCK, size: (260, 150) },
    Kind { name: model::WIDGETS[1].1, icon: icons::CALENDAR, size: (260, 250) },
    Kind { name: model::WIDGETS[2].1, icon: icons::NOTE, size: (280, 220) },
    Kind { name: model::WIDGETS[3].1, icon: icons::SYSTEM, size: (280, 150) },
    Kind { name: model::WIDGETS[4].1, icon: icons::MUSIC, size: (300, 140) },
];
const SYSTEM_MS: u32 = 2000;
/// How long a calendar shows another month after it was last used.
const LEAF_MS: u64 = 180_000;

/// "notes 18c9" -> "notes" (the rest names the note's own file).
pub(crate) fn kind(widget: &str) -> &str {
    widget.split(' ').next().unwrap_or("")
}

#[derive(Clone, Default, PartialEq)]
struct Load {
    cpu: i32,
    mem: i32,
    mem_text: String,
    disk: i32,
    disk_text: String,
}

thread_local! {
    static LOAD: RefCell<Load> = RefCell::new(Load::default());
    static LAST_CPU: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    /// The minute each bound's widget was last drawn in.
    static DRAWN: RefCell<std::collections::HashMap<isize, u32>> = RefCell::new(std::collections::HashMap::new());
    /// The timer runs. Drawing a widget starts it again, so nothing else has to remember to.
    static ARMED: Cell<bool> = const { Cell::new(false) };
    /// The calendars that show another month: how many after this one, and when that was last changed.
    static LEAFED: RefCell<std::collections::HashMap<isize, (i32, u64)>> = RefCell::new(std::collections::HashMap::new());
    /// Where the arrows of each calendar are, and the name of its month between them.
    static ARROWS: RefCell<std::collections::HashMap<isize, [RECT; 3]>> = RefCell::new(std::collections::HashMap::new());
    /// What the timer last did, for the log.
    static SAID: Cell<(usize, u32)> = const { Cell::new((0, 0)) };
}

// ---------------------------------------------------------------- what they show

pub(crate) fn now() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

pub(crate) fn time_text(t: &SYSTEMTIME) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(t), PCWSTR::null(), Some(&mut b)) };
    String::from_utf16_lossy(&b[..(n - 1).max(0) as usize])
}

pub(crate) fn date_text(t: &SYSTEMTIME, picture: PCWSTR) -> String {
    let mut b = [0u16; 96];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(t), picture, Some(&mut b), PCWSTR::null()) };
    String::from_utf16_lossy(&b[..(n - 1).max(0) as usize])
}

/// Which weekday the user's weeks start on (0 = Monday).
fn first_weekday() -> i32 {
    let mut b = [0u16; 4];
    unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b)) };
    (b[0] as i32 - '0' as i32).clamp(0, 6)
}

fn days_in(y: i32, m: i32) -> i32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Where the 1st of a month goes (columns to leave empty before it) and how many weeks the month needs. `weekday` is
/// the weekday of the day `day`, and `first` the one weeks start on (0 = Monday).
fn month_grid(weekday: i32, day: i32, first: i32, days: i32) -> (i32, i32) {
    let lead = (weekday - (day - 1) - first).rem_euclid(7);
    (lead, (lead + days + 6) / 7)
}

/// The year and the month (1 to 12) that come `by` months later, or earlier.
fn months_on(year: i32, month: i32, by: i32) -> (i32, i32) {
    let n = year * 12 + month - 1 + by;
    (n.div_euclid(12), n.rem_euclid(12) + 1)
}

/// The weekday the 1st of a month falls on (0 = Monday).
fn first_of(year: i32, month: i32) -> i32 {
    // Counted from a March, so that a leap day is the last day of its year.
    let (y, m) = if month < 3 { (year - 1, month + 9) } else { (year, month - 3) };
    (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + 2).rem_euclid(7)
}

/// "3:49 PM" -> ("", "3:49", "PM"): the words beside the digits are drawn smaller.
fn time_parts(t: &str) -> (&str, &str, &str) {
    let from = t.find(char::is_numeric).unwrap_or(0);
    let to = t.char_indices().rev().find(|(_, c)| c.is_numeric()).map_or(t.len(), |(i, c)| i + c.len_utf8());
    (t[..from].trim(), &t[from..to], t[to..].trim())
}

/// The drive Windows is on: "C:".
fn system_drive() -> String {
    std::env::var("SystemDrive").ok().filter(|d| d.len() == 2).unwrap_or_else(|| "C:".into())
}

/// How busy the computer is: percentages, and sizes in GB.
#[derive(Default, Clone, Copy)]
pub(crate) struct Numbers {
    pub(crate) cpu: i32,
    pub(crate) mem: i32,
    pub(crate) mem_used: f64,
    pub(crate) mem_all: f64,
    pub(crate) disk: i32,
    pub(crate) disk_free: f64,
    pub(crate) disk_all: f64,
}

/// The processor's part is that since the last call with the same `last`.
pub(crate) fn measure(last: &Cell<(u64, u64)>) -> Numbers {
    let mut l = Numbers::default();
    let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
    unsafe {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let n = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            let (i, all) = (n(&idle), n(&kernel) + n(&user)); // the kernel's time includes the idle time
            let (i0, all0) = last.replace((i, all));
            if all0 != 0 && all > all0 {
                l.cpu = 100 - ((i - i0) * 100 / (all - all0)).min(100) as i32;
            }
        }
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            l.mem = m.dwMemoryLoad as i32;
            (l.mem_used, l.mem_all) = (gb(m.ullTotalPhys - m.ullAvailPhys), gb(m.ullTotalPhys));
        }
        let (mut free, mut total) = (0u64, 0u64);
        let root = wide(&format!("{}\\", system_drive()));
        if GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None).is_ok() && total > 0 {
            l.disk = ((total - free) * 100 / total) as i32;
            (l.disk_free, l.disk_all) = (gb(free), gb(total));
        }
    }
    l
}

fn read_load() -> Load {
    let n = LAST_CPU.with(measure);
    let mut l = Load { cpu: n.cpu, mem: n.mem, disk: n.disk, ..Default::default() };
    if n.mem_all > 0.0 {
        l.mem_text = format!("{:.1} of {:.0} GB", n.mem_used, n.mem_all);
    }
    if n.disk_all > 0.0 {
        l.disk_text = format!("{} GB free", n.disk_free as u64);
    }
    l
}

// ---------------------------------------------------------------- when they change

/// A number that is different every minute; divided by 1440, every day.
fn minute_of(t: &SYSTEMTIME) -> u32 {
    (((t.wYear as u32 * 12 + t.wMonth as u32) * 31 + t.wDay as u32) * 24 + t.wHour as u32) * 60 + t.wMinute as u32
}

/// Whether any of it can be seen, as far as nine points of it tell: windows may lie over it, or a full-screen game.
fn in_view(hwnd: HWND) -> bool {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
        let desktop = GetAncestor(hwnd, GA_ROOT);
        (1..=9).any(|i| {
            let p = POINT { x: r.left + (r.right - r.left) * ((i - 1) % 3 + 1) / 4, y: r.top + (r.bottom - r.top) * ((i - 1) / 3 + 1) / 4 };
            let w = WindowFromPoint(p);
            !w.is_invalid() && GetAncestor(w, GA_ROOT) == desktop
        })
    }
}

/// Look at the widgets that are open, redraw those that changed, and come back only when one of them needs it.
pub(crate) fn tick() {
    let ctl = CTL.with(|c| c.get());
    let open: Vec<(HWND, String, bool)> = app(|a| {
        if a.quick_hidden {
            return vec![];
        }
        a.wins.iter().filter_map(|w| a.data.iter().find(|d| d.id == w.active && !d.widget.is_empty()).map(|d| (w.hwnd, d.widget.clone(), w.reveal_to > 0.0))).collect()
    })
    .unwrap_or_default();
    // (Rolled up, nothing of it shows, unless it is opening just now.)
    let open: Vec<(HWND, String)> = open.into_iter().filter(|(h, _, opening)| *opening || client(*h).bottom > header96(*h) * dpi_of(*h) / 96 + 2).map(|(h, k, _)| (h, k)).collect();
    let t = now();
    let minute = minute_of(&t);
    let mut next = 0u32;
    let mut sooner = |ms: u32| next = if next == 0 { ms } else { next.min(ms) };
    let mut load_changed = None;
    for (h, k) in &open {
        match kind(k) {
            "clock" | "calendar" => {
                sooner(60_000 - (t.wSecond as u32 * 1000 + t.wMilliseconds as u32).min(59_999) + 30);
                let drawn = DRAWN.with(|d| d.borrow().get(&(h.0 as isize)).copied()).unwrap_or(0);
                // (A calendar goes back to this month when nobody looks through it any more.)
                let left_open = k == "calendar" && LEAFED.with(|l| l.borrow().get(&(h.0 as isize)).is_some_and(|l| now_ms().saturating_sub(l.1) > LEAF_MS)) && LEAFED.with(|l| l.borrow_mut().remove(&(h.0 as isize))).is_some();
                if left_open || if k == "clock" { drawn != minute } else { drawn / 1440 != minute / 1440 } {
                    invalidate(*h);
                }
            }
            "system" => {
                sooner(SYSTEM_MS);
                if in_view(*h) {
                    let changed = *load_changed.get_or_insert_with(|| {
                        let l = read_load();
                        LOAD.with(|o| o.replace(l.clone())) != l
                    });
                    if changed {
                        invalidate(*h);
                    }
                }
            }
            // (It hears by itself when something changes. This says that it is still there.)
            "playing" => {
                sooner(60_000);
                playing::wanted();
            }
            "custom" => {
                if let Some(ms) = custom::beat(*h, k, &t, || in_view(*h)) {
                    sooner(ms);
                }
            }
            _ => {}
        }
    }
    let said = (open.len(), if load_changed.is_some() { 2 } else { (next > 0) as u32 });
    if SAID.with(|s| s.replace(said)) != said {
        log(&format!("widgets: {} open, {}", said.0, ["asleep", "awake", "measuring"][said.1 as usize]));
    }
    ARMED.with(|a| a.set(next != 0));
    unsafe {
        if next == 0 {
            let _ = KillTimer(Some(ctl), T_WIDGET);
        } else {
            SetTimer(Some(ctl), T_WIDGET, next, None);
        }
    }
}

/// Something that matters to them happened (one was made or opened, the PC woke up, its clock was set): look now.
pub(crate) fn wake() {
    ARMED.with(|a| a.set(true));
    unsafe { SetTimer(Some(CTL.with(|c| c.get())), T_WIDGET, 30, None) };
}

/// Windows' own settings changed (12 or 24 hours, the language): draw them all again.
pub(crate) fn redraw() {
    custom::all_stale();
    let all = app(|a| a.wins.iter().filter(|w| a.data.iter().any(|d| d.id == w.active && !d.widget.is_empty())).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
    for h in all {
        invalidate(h);
    }
}

// ---------------------------------------------------------------- clicks

/// A click at (x, y) of the window of a widget that did not move it.
pub(crate) fn clicked(hwnd: HWND, x: i32, y: i32) {
    if shows(hwnd, "playing") {
        return playing::clicked(hwnd, x, y);
    }
    if !is_calendar(hwnd) {
        return custom::clicked(hwnd, x, y);
    }
    let Some(at) = ARROWS.with(|a| a.borrow().get(&(hwnd.0 as isize)).copied()) else { return };
    match at.iter().position(|r| pt_in(r, x, y)) {
        Some(0) => leaf(hwnd, -1),
        Some(1) => leaf(hwnd, 1),
        Some(_) => {
            LEAFED.with(|l| l.borrow_mut().remove(&(hwnd.0 as isize)));
            invalidate(hwnd);
        }
        None => {}
    }
}

/// The space bar on what is playing: pause it, or go on. False: this is something else.
pub(crate) fn press(hwnd: HWND) -> bool {
    let is = shows(hwnd, "playing");
    if is {
        playing::toggle();
    }
    is
}

/// The wheel over a calendar goes from month to month. False: this is no calendar.
pub(crate) fn wheel(hwnd: HWND, delta: i32) -> bool {
    let is = is_calendar(hwnd);
    if is {
        leaf(hwnd, -delta.signum());
    }
    is
}

fn is_calendar(hwnd: HWND) -> bool {
    shows(hwnd, "calendar")
}

/// Whether this widget is the one in front in this window.
fn shows(hwnd: HWND, widget: &str) -> bool {
    app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        Some(a.data.iter().any(|d| d.id == w.active && d.widget == widget))
    })
    .flatten()
    .unwrap_or(false)
}

/// Page Up and Page Down in a calendar: another month. False: this is no calendar.
pub(crate) fn turn(hwnd: HWND, by: i32) -> bool {
    let is = is_calendar(hwnd);
    if is {
        leaf(hwnd, by);
    }
    is
}

fn leaf(hwnd: HWND, by: i32) {
    LEAFED.with(|l| {
        let mut l = l.borrow_mut();
        let to = (l.get(&(hwnd.0 as isize)).map_or(0, |x| x.0) + by).clamp(-1200, 1200);
        if to == 0 {
            l.remove(&(hwnd.0 as isize));
        } else {
            l.insert(hwnd.0 as isize, (to, now_ms()));
        }
    });
    invalidate(hwnd);
}

// ---------------------------------------------------------------- creating one

pub(crate) fn add_widget(r: RECT, which: usize, drawn: bool) {
    let (Some(k), Some((id, _))) = (KINDS.get(which), model::WIDGETS.get(which)) else { return };
    // (Each note has its own file, named after the moment it was made.)
    let widget = if *id == "notes" { format!("notes {:x}", now_ms()) } else { id.to_string() };
    add(r, k.name, widget, k.size, drawn);
}

/// Put a widget at `r`: that large if it was drawn, else `size` (at 100% scaling).
pub(crate) fn add(r: RECT, name: &str, widget: String, size: (i32, i32), drawn: bool) {
    let mut p = POINT { x: r.left, y: r.top };
    unsafe {
        let _ = ScreenToClient(PARENT.with(|x| x.get()), &mut p);
    }
    let dpi = dpi_at(POINT { x: r.left, y: r.top });
    let (w, h) = if drawn { (r.right - r.left, r.bottom - r.top) } else { (size.0 * dpi / 96, size.1 * dpi / 96) };
    add_bound_as(p.x, p.y, w, h, None, Some((name, widget)));
    wake();
}

/// What a screen reader says for a widget.
pub(crate) fn spoken(widget: &str) -> String {
    let t = now();
    match kind(widget) {
        "clock" => format!("{}, {}", time_text(&t), date_text(&t, w!("dddd, d MMMM"))),
        "calendar" => format!("{}, today is {}", date_text(&t, w!("MMMM yyyy")), date_text(&t, w!("dddd, d MMMM"))),
        "notes" => Some(notes::shown(notes::note(widget).trim())).filter(|n| !n.is_empty()).unwrap_or_else(|| "Empty note".into()),
        "system" => {
            let l = LOAD.with(|l| l.borrow().clone());
            format!("Processor {}%, memory {}, {} {}", l.cpu, l.mem_text, system_drive(), l.disk_text)
        }
        "playing" => playing::spoken(),
        "custom" => custom::spoken(widget),
        _ => NEWER.into(),
    }
}

/// A line in a list of widgets to choose from.
pub(crate) struct Row {
    pub(crate) name: String,
    pub(crate) icon: &'static [u8],
    pub(crate) what: What,
}

pub(crate) enum What {
    Kind(usize),
    /// A script in the widgets folder, by its file name.
    Script(String),
    NewScript,
    /// There are more scripts than fit: show them from this one on.
    More(usize),
}

/// All there are: Bounds' own, those with a script, and a new one of those. If there are more scripts than
/// `most`, these are the ones from number `from` on.
pub(crate) fn rows(from: usize, most: usize) -> Vec<Row> {
    let mut v: Vec<Row> = KINDS.iter().enumerate().map(|(i, k)| Row { name: k.name.into(), icon: k.icon, what: What::Kind(i) }).collect();
    let scripts = bounds_core::script::list();
    let next = if from + most < scripts.len() { from + most } else { 0 };
    let more = scripts.len() > most;
    v.extend(scripts.into_iter().skip(from).take(most).map(|(file, h)| Row { name: h.name, icon: icons::named(h.icon).unwrap_or(icons::CUSTOM), what: What::Script(file) }));
    if more {
        v.push(Row { name: "More\u{2026}".into(), icon: icons::CHEVRON, what: What::More(next) });
    }
    v.push(Row { name: "New Custom Widget".into(), icon: icons::ADD, what: What::NewScript });
    v
}

pub(crate) fn place_row(r: RECT, row: &Row, drawn: bool) {
    match &row.what {
        What::Kind(i) => add_widget(r, *i, drawn),
        What::Script(file) => custom::place(r, file, drawn),
        What::NewScript => custom::place_new(r, drawn),
        What::More(_) => {}
    }
}

// ---------------------------------------------------------------- drawing

pub(crate) struct Pen<'a> {
    pub(crate) dc: HDC,
    pub(crate) st: &'a Style,
    pub(crate) base: HFONT,
    pub(crate) s: i32,
}

impl Pen<'_> {
    fn font(&self, px: i32, bold: bool) -> HFONT {
        custom_font(self.base, &self.st.title_font, px.max(8), bold, false, false, 72, "widget")
    }
    fn width(&self, t: &str, px: i32, bold: bool) -> i32 {
        unsafe { SelectObject(self.dc, self.font(px, bold).into()) };
        text_w(self.dc, t)
    }
    /// The largest size up to `px` at which the text is no wider than `room`.
    pub(crate) fn fit(&self, t: &str, px: i32, room: i32, bold: bool) -> i32 {
        let w = self.width(t, 100, bold).max(1);
        px.min(100 * room / w).max(8)
    }
    pub(crate) fn text(&self, t: &str, r: RECT, px: i32, bold: bool, how: DRAW_TEXT_FORMAT, c: COLORREF) {
        unsafe { SelectObject(self.dc, self.font(px, bold).into()) };
        let mut r = r;
        text_at(self.dc, t, &mut r, how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP, c, self.st.shadow);
    }
}

/// An icon in `r`, in a colour and one for its second parts.
pub(crate) fn picture(p: &Pen, icon: &[u8], r: RECT, color: COLORREF, second: COLORREF) {
    if p.st.shadow {
        icons::draw(p.dc, icon, &RECT { left: r.left + 1, top: r.top + 1, right: r.right + 1, bottom: r.bottom + 1 }, rgb(0, 0, 0), 100);
    }
    icons::draw_two(p.dc, icon, &r, color, second, 100);
}

const NEWER: &str = "This widget needs a newer version of Bounds";

/// The room a widget has inside the body `r` of its bound.
pub(crate) fn inside(r: RECT, s: i32) -> RECT {
    let pad = s * 12 / 96;
    RECT { left: r.left + pad, top: r.top + s * 6 / 96, right: r.right - pad, bottom: r.bottom - s * 8 / 96 }
}

/// Draw a widget into the body `r` of its bound. `place` is where a note goes, `scroll` how many lines it is
/// scrolled down.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(hwnd: HWND, dc: HDC, st: &Style, base: HFONT, r: RECT, s: i32, widget: &str, place: Option<&notes::Place>, rules: Option<(f32, i32)>, scroll: i32, hover: bool) {
    let p = Pen { dc, st, base, s };
    let r = inside(r, s);
    DRAWN.with(|d| d.borrow_mut().insert(hwnd.0 as isize, minute_of(&now())));
    if r.right - r.left < s / 3 || r.bottom - r.top < s / 6 {
        return;
    }
    if kind(widget) != "notes" && !ARMED.with(|a| a.get()) {
        wake();
    }
    match kind(widget) {
        "clock" => clock(&p, r),
        "calendar" => calendar(hwnd, &p, r, hover),
        "notes" => {
            if !place.is_some_and(|n| notes::draw(hwnd, dc, st, n, s, widget, scroll, hover)) {
                p.text("Click to write a note", r, s * 13 / 96, false, DT_CENTER, st.dim);
            }
        }
        "system" => system(&p, r),
        "playing" => playing::draw(hwnd, &p, r),
        "custom" => custom::draw(hwnd, &p, r, widget, rules),
        _ => p.text(NEWER, r, p.fit(NEWER, s * 13 / 96, r.right - r.left, false), false, DT_CENTER, st.dim),
    }
}

fn clock(p: &Pen, r: RECT) {
    let t = now();
    let (time, date) = (time_text(&t), date_text(&t, w!("dddd, d MMMM")));
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    // Time and date share the height about 3 to 1; in a low bound the date goes.
    let with_date = h >= p.s * 56 / 96;
    let (before, digits, after) = time_parts(&time);
    let parts = [(before, false), (digits, true), (after, false)];
    let size = |px: i32, main: bool| if main { px } else { px * 42 / 100 };
    let wide_at = |px: i32| parts.iter().filter(|x| !x.0.is_empty()).map(|x| p.width(x.0, size(px, x.1), true)).sum::<i32>() + if parts[0].0.is_empty() && parts[2].0.is_empty() { 0 } else { px * 14 / 100 };
    let big = (if with_date { h * 62 / 100 } else { h * 86 / 100 }).min(100 * w / wide_at(100).max(1)).max(8);
    let small = p.fit(&date, (big * 30 / 100).clamp(p.s * 12 / 96, p.s * 26 / 96), w, false);
    let block = if with_date { big * 105 / 100 + small * 140 / 100 } else { big };
    let top = r.top + (h - block) / 2;
    let mut x = r.left + (w - wide_at(big)) / 2;
    let base = top + big * 86 / 100;
    for (s, main) in parts.iter().filter(|x| !x.0.is_empty()) {
        let px = size(big, *main);
        let sw = p.width(s, px, true);
        // Placed by the baseline, which all sizes share.
        let mut tm = TEXTMETRICW::default();
        unsafe {
            let _ = GetTextMetricsW(p.dc, &mut tm);
        }
        let mut line = RECT { left: x, top: base - tm.tmAscent, right: x + sw + 4, bottom: base + tm.tmDescent };
        text_at(p.dc, s, &mut line, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP, if *main { p.st.text } else { p.st.dim }, p.st.shadow);
        x += sw + big * 14 / 100;
    }
    if with_date {
        p.text(&date, RECT { top: top + big * 105 / 100, bottom: top + block, ..r }, small, false, DT_CENTER, p.st.dim);
    }
}

/// What is seen of a text in the font of `dc`: counted from where it starts, and from the foot of its letters.
pub(crate) fn ink(dc: HDC, t: &str) -> Option<RECT> {
    let one = FIXED { fract: 0, value: 1 };
    let as_it_is = MAT2 { eM11: one, eM22: one, ..Default::default() };
    let (mut all, mut pen): (Option<RECT>, i32) = (None, 0);
    for c in t.encode_utf16() {
        let mut g = GLYPHMETRICS::default();
        if unsafe { GetGlyphOutlineW(dc, c as u32, GGO_METRICS, &mut g, 0, None, &as_it_is) } == GDI_ERROR as u32 {
            return None;
        }
        let (left, top) = (pen + g.gmptGlyphOrigin.x, -g.gmptGlyphOrigin.y);
        let r = RECT { left, top, right: left + g.gmBlackBoxX as i32, bottom: top + g.gmBlackBoxY as i32 };
        all = Some(all.map_or(r, |a| RECT { left: a.left.min(r.left), top: a.top.min(r.top), right: a.right.max(r.right), bottom: a.bottom.max(r.bottom) }));
        pen += g.gmCellIncX as i32;
    }
    all
}

fn calendar(hwnd: HWND, p: &Pen, r: RECT, hover: bool) {
    let t = now();
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let first = first_weekday();
    let away = LEAFED.with(|l| l.borrow().get(&(hwnd.0 as isize)).map_or(0, |x| x.0));
    let (year, month) = months_on(t.wYear as i32, t.wMonth as i32, away);
    let days = days_in(year, month);
    let (lead, rows) = month_grid(first_of(year, month), 1, first, days);
    // (The top line is as high for every month, so that the arrows stay where they are.)
    let head = (h * 2 / 15).min(p.s * 34 / 96);
    let cell_h = ((h - head) / (rows + 1)).min(p.s * 44 / 96);
    let cell_w = w / 7;
    let px = (cell_h * 56 / 100).min(cell_w * 50 / 100).clamp(8, p.s * 20 / 96);
    let left = r.left + (w - cell_w * 7) / 2;
    let top = RECT { bottom: r.top + head, ..r };
    let shown = SYSTEMTIME { wYear: year as u16, wMonth: month as u16, wDay: 1, ..Default::default() };
    let (title, big) = (date_text(&shown, w!("MMMM yyyy")), (head * 78 / 100).min(p.s * 22 / 96));
    p.text(&title, top, big, true, DT_CENTER, p.st.text);
    // The arrows, while the pointer is over it or it shows another month.
    let arrows = [RECT { right: r.left + cell_w, ..top }, RECT { left: r.right - cell_w, ..top }];
    if hover || away != 0 {
        for (r, name) in arrows.iter().zip(["left", "right"]) {
            if let Some(i) = icons::named(name) {
                let side = (big * 110 / 100).min(head);
                let (x, y) = ((r.left + r.right - side) / 2, (r.top + r.bottom - side) / 2);
                picture(p, i, RECT { left: x, top: y, right: x + side, bottom: y + side }, p.st.dim, p.st.dim);
            }
        }
    }
    ARROWS.with(|a| a.borrow_mut().insert(hwnd.0 as isize, [arrows[0], arrows[1], RECT { left: arrows[0].right, right: arrows[1].left, ..top }]));
    let at = |col: i32, row: i32| {
        let (x, y) = (left + col * cell_w, r.top + head + row * cell_h);
        RECT { left: x, top: y, right: x + cell_w, bottom: y + cell_h }
    };
    for c in 0..7 {
        // 2 January 2023 was a Monday: a known week to take the short day names from.
        let d = SYSTEMTIME { wYear: 2023, wMonth: 1, wDay: (2 + (c + first) % 7) as u16, ..Default::default() };
        p.text(&date_text(&d, w!("ddd")), at(c, 0), px * 80 / 100, false, DT_CENTER, p.st.dim);
    }
    // The digits stand in the middle of their row. (Text is otherwise centred with the room for letters like "g"
    // below it, which puts numbers too low.)
    let digit = |t: &str, bold: bool| {
        p.width(t, px, bold); // (selects the font)
        let mut tm = TEXTMETRICW::default();
        let _ = unsafe { GetTextMetricsW(p.dc, &mut tm) };
        let (ascent, wide) = (tm.tmAscent, text_w(p.dc, t));
        (ascent, wide, ink(p.dc, t).unwrap_or(RECT { left: 0, top: -ascent * 2 / 3, right: wide, bottom: 0 }))
    };
    let tall = -digit("0", false).2.top;
    for d in 1..=days {
        let i = lead + d - 1;
        let c = at(i % 7, i / 7 + 1);
        let now = away == 0 && d == t.wDay as i32;
        let n = d.to_string();
        let (ascent, wide, ink) = digit(&n, now);
        let (x, foot) = ((c.left + c.right - wide) / 2, (c.top + c.bottom + tall) / 2);
        if now {
            // The circle goes round what is seen of the number.
            let half = (cell_h.min(cell_w) / 2 - 1).max(4);
            let (dx, dy) = ((ink.left + ink.right) as f32 / 2.0, (ink.top + ink.bottom) as f32 / 2.0);
            let (mx, my) = (x + dx.floor() as i32, foot + dy.floor() as i32);
            round_fill_at(p.dc, &RECT { left: mx - half, top: my - half, right: mx + half, bottom: my + half }, (dx.fract().abs(), dy - dy.floor()), p.st.sel, Some(p.st.sel_edge), half * 2);
        }
        let mut at = RECT { left: x, top: foot - ascent, right: x + wide, bottom: foot };
        text_at(p.dc, &n, &mut at, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP, p.st.text, p.st.shadow);
    }
}

/// A colour `pct` percent of the way from one to the other.
pub(crate) fn between(a: COLORREF, b: COLORREF, pct: u32) -> COLORREF {
    let part = |s: u32| (((a.0 >> s) & 255) * (100 - pct) + ((b.0 >> s) & 255) * pct) / 100;
    COLORREF(part(0) | part(8) << 8 | part(16) << 16)
}

fn system(p: &Pen, r: RECT) {
    let l = LOAD.with(|l| l.borrow().clone());
    let drive = format!("Disk {}", system_drive());
    let rows = [("processor", "Processor", l.cpu, format!("{}%", l.cpu)), ("memory", "Memory", l.mem, l.mem_text), ("disk", drive.as_str(), l.disk, l.disk_text)];
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let fit = (h / (p.s * 26 / 96).max(1)).clamp(1, rows.len() as i32);
    let row = (h / fit).min(p.s * 48 / 96);
    let px = (row * 38 / 100).clamp(p.s * 10 / 96, p.s * 15 / 96);
    let bar = (row / 7).clamp(p.s * 3 / 96, p.s * 6 / 96);
    let top = r.top + (h - row * fit) / 2;
    // An icon as high as a line of words and its bar, if there is room beside them.
    let tall = px * 140 / 100 + p.s * 2 / 96 + bar;
    let side = tall.min(p.s * 24 / 96);
    let beside = if w >= p.s * 180 / 96 { side + p.s * 12 / 96 } else { 0 };
    for (i, (icon, name, pct, text)) in rows.iter().take(fit as usize).enumerate() {
        let y = top + row * i as i32;
        if let Some(i) = icons::named(icon).filter(|_| beside > 0) {
            let y = y + (tall - side) / 2;
            picture(p, i, RECT { left: r.left, top: y, right: r.left + side, bottom: y + side }, p.st.text, p.st.sel_edge);
        }
        let words = RECT { left: r.left + beside, top: y, right: r.right, bottom: y + px * 140 / 100 };
        p.text(name, words, px, false, DT_LEFT, p.st.text);
        p.text(text, words, px, false, DT_RIGHT, p.st.dim);
        let by = words.bottom + p.s * 2 / 96;
        let back = RECT { left: words.left, top: by, right: r.right, bottom: by + bar };
        round_fill(p.dc, &back, between(p.st.body, p.st.dim, 30), None, bar);
        let full = ((back.right - back.left) * pct / 100).max(bar);
        round_fill(p.dc, &RECT { right: back.left + full, ..back }, p.st.sel_edge, None, bar);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 1st of the month lands under the right weekday, and the month gets as many rows as it needs.
    #[test]
    fn months_are_laid_out_right() {
        // 25 December 2026 is a Friday (4), so the 1st was a Tuesday.
        assert_eq!(month_grid(4, 25, 0, 31), (1, 5)); // weeks from Monday
        assert_eq!(month_grid(4, 25, 6, 31), (2, 5)); // from Sunday
        assert_eq!(month_grid(0, 1, 0, 28), (0, 4)); // February 2027 starts on a Monday and is four weeks long
        assert_eq!(month_grid(6, 1, 0, 31), (6, 6)); // a Sunday 1st with weeks from Monday needs six rows
        assert_eq!((days_in(2024, 2), days_in(2026, 2), days_in(2100, 2), days_in(2000, 2)), (29, 28, 28, 29));
    }

    /// Leafing through a calendar: over the end of a year, and the right weekday for the 1st of each month.
    #[test]
    fn months_follow_each_other() {
        assert_eq!((months_on(2026, 12, 1), months_on(2026, 1, -1), months_on(2026, 12, 25), months_on(2026, 6, 0)), ((2027, 1), (2025, 12), (2029, 1), (2026, 6)));
        assert_eq!((first_of(2026, 12), first_of(2027, 2), first_of(2024, 2), first_of(2024, 3), first_of(2000, 1)), (1, 0, 3, 4, 5));
        for n in 0..2400 {
            let ((y, m), (y1, m1)) = (months_on(1900, 1, n), months_on(1900, 1, n + 1));
            assert_eq!((first_of(y, m) + days_in(y, m)) % 7, first_of(y1, m1), "{y}-{m}");
        }
    }

    #[test]
    fn the_time_is_split_at_its_digits() {
        assert_eq!(time_parts("3:49 PM"), ("", "3:49", "PM"));
        assert_eq!(time_parts("15:49"), ("", "15:49", ""));
        assert_eq!(time_parts("\u{4e0b}\u{5348} 3:49"), ("\u{4e0b}\u{5348}", "3:49", ""));
        assert_eq!(time_parts("\u{0663}:\u{0664}\u{0669} \u{0645}"), ("", "\u{0663}:\u{0664}\u{0669}", "\u{0645}"));
        assert_eq!(time_parts(""), ("", "", ""));
    }

    /// Midnight, the end of a month and the end of a year each count as a new day.
    #[test]
    fn every_day_is_a_new_one() {
        let at = |y, mo, d, h, mi| minute_of(&SYSTEMTIME { wYear: y, wMonth: mo, wDay: d, wHour: h, wMinute: mi, ..Default::default() });
        assert_eq!(at(2026, 12, 25, 0, 0) / 1440, at(2026, 12, 25, 23, 59) / 1440);
        for (a, b) in [(at(2026, 12, 25, 23, 59), at(2026, 12, 26, 0, 0)), (at(2026, 11, 30, 9, 0), at(2026, 12, 1, 9, 0)), (at(2026, 12, 31, 9, 0), at(2027, 1, 1, 9, 0)), (at(2026, 11, 25, 9, 0), at(2026, 12, 25, 9, 0))] {
            assert_ne!(a / 1440, b / 1440);
        }
    }
}

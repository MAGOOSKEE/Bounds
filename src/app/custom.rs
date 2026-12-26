//! Custom widgets on the desktop: running their scripts when it is time to, drawing what they ask for, and getting
//! in the background what the user has allowed them. What a script may do at all is decided in `script.rs`.
use super::*;
use bounds_core::integration::path_for_others;
use bounds_core::pack::{self, Form, Source};
use bounds_core::script::{self, Answers, Color, Fault, Header, Kind, Machine, Memory, Moment, Need, Shape, Stage, Value, World};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use widget_pictures::{Drawn, Key};
use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::SystemInformation::{GetSystemTime, GetTickCount64};
use windows::Win32::System::Time::{GetTimeZoneInformationForYear, SystemTimeToTzSpecificLocalTime, DYNAMIC_TIME_ZONE_INFORMATION, TIME_ZONE_INFORMATION};

/// Something a widget waited for has come.
pub(crate) const WM_WIDGET_DATA: u32 = WM_APP + 64;
/// The most text taken from a website, a file or a command.
const MOST_TEXT: u64 = 512 << 10;
const NO_WINDOW: u32 = 0x0800_0000;
/// How many things may be fetched at the same time, and how many a minute for one widget.
const MOST_AT_ONCE: usize = 6;
const MOST_A_MINUTE: usize = 12;

/// How a widget is drawn: its size in pixels, the scaling, the font of its theme, and the lines of the theme's paper
/// (how far down the first one is, and how far apart they are).
#[derive(Clone, PartialEq)]
struct Look {
    size: (i32, i32),
    s: i32,
    base: isize,
    family: String,
    paper: Option<(i32, i32)>,
}

enum State {
    Runs,
    /// It needs something the user has not been asked about.
    Asks,
    Stopped(String),
}

struct Run {
    hwnd: isize,
    id: String,
    file: String,
    head: Header,
    written: Written,
    allowed: bool,
    state: State,
    machine: Option<Machine>,
    text: String,
    memory: Memory,
    shapes: Vec<Shape>,
    /// What it wants to show next, while a picture for that is still on its way.
    next: Option<Vec<Shape>>,
    /// Its pictures in the sizes they are drawn in (None: Windows could not read it), and those it waits for.
    pictures: HashMap<Key, Option<Arc<Drawn>>>,
    asked: HashSet<Key>,
    known: Known,
    said: VecDeque<String>,
    look: Option<Look>,
    /// Where it was last drawn, in its window.
    area: RECT,
    /// It has to run again before it is drawn.
    stale: bool,
    beat: i64,
    /// What it asked for, so that it is drawn again when that comes; and whether something had to wait.
    uses: HashSet<(u8, String)>,
    waits: bool,
    starts: VecDeque<Instant>,
}

/// What is known of the files that come with a widget: how large its pictures are, and its texts.
#[derive(Default)]
struct Known {
    sizes: HashMap<String, Result<(f32, f32), String>>,
    texts: HashMap<String, Result<String, String>>,
}

#[derive(Default)]
struct Got {
    text: Option<String>,
    problem: Option<String>,
    at: Option<Instant>,
    busy: bool,
}

struct Done {
    id: String,
    kind: Kind,
    what: String,
    result: Result<String, String>,
}

thread_local! {
    static RUNS: RefCell<HashMap<String, Run>> = RefCell::new(HashMap::new());
    static GOT: RefCell<HashMap<(u8, String), Got>> = RefCell::new(HashMap::new());
    static LAST_CPU: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static LAST_NUMBERS: Cell<Option<(Instant, widgets::Numbers)>> = const { Cell::new(None) };
    /// When the network was last looked at, how many bytes had come in and gone out by then, and how fast (KB a second).
    static LAST_NETWORK: Cell<Option<Network>> = const { Cell::new(None) };
    /// A question is on the screen: one at a time.
    static ASKING: Cell<bool> = const { Cell::new(false) };
}
static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

type Written = Option<(std::time::SystemTime, u64)>;

/// Changes with the script and what comes with it. (Not with its texts if it writes files itself: one could be among them.)
fn written(file: &str, needs: &[Need]) -> Written {
    pack::stamp(&script::folder(), file, !needs.iter().any(|n| n.kind == Kind::Write))
}

/// Pictures that were put beside a script: which one, their names there, and what went wrong.
static ADDED: Mutex<Vec<(String, Vec<String>, Vec<String>)>> = Mutex::new(Vec::new());

fn memory_dir() -> PathBuf {
    model::data_dir().join("widget-data")
}

pub(crate) fn memory_path(id: &str) -> PathBuf {
    memory_dir().join(format!("{id}.txt"))
}

pub(crate) fn moment(t: &SYSTEMTIME) -> Moment {
    Moment { year: t.wYear as i64, month: t.wMonth as i64, day: t.wDay as i64, hour: t.wHour as i64, minute: t.wMinute as i64, second: t.wSecond as i64 }
}

// ---------------------------------------------------------------- what the program does for a script

struct Pc<'a> {
    dc: HDC,
    look: &'a Look,
    id: &'a str,
    file: &'a str,
    /// The file of the widget, once something in it was needed.
    source: Option<Source>,
    known: &'a mut Known,
    uses: &'a mut HashSet<(u8, String)>,
    waits: &'a mut bool,
    starts: &'a mut VecDeque<Instant>,
    /// Opened once the script is done.
    opens: Vec<String>,
}

fn font(look: &Look, size: f32, bold: bool) -> HFONT {
    custom_font(HFONT(look.base as *mut c_void), &look.family, (size * look.s as f32 / 96.0).round().max(3.0) as i32, bold, false, false, 72, "widget")
}

type Network = (Option<Instant>, (u64, u64), (f64, f64));

/// How many bytes have come in and gone out since Windows started, through all the real connections.
fn network_bytes() -> (u64, u64) {
    let mut sum = (0, 0);
    unsafe {
        let mut table = std::ptr::null_mut::<MIB_IF_TABLE2>();
        if GetIfTable2(&mut table).is_ok() && !table.is_null() {
            for row in std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) {
                // (The first bit is a real piece of hardware, the second a filter that counts another one's again.)
                if row.InterfaceAndOperStatusFlags._bitfield & 3 == 1 {
                    sum = (sum.0 + row.InOctets, sum.1 + row.OutOctets);
                }
            }
            FreeMibTable(table as *const c_void);
        }
    }
    sum
}

impl World for Pc<'_> {
    fn now(&mut self) -> Moment {
        moment(&widgets::now())
    }

    fn now_in(&mut self, zone: &str) -> Option<Moment> {
        // Windows' rules for that zone and this year, found by its name in English (such as "Tokyo Standard Time").
        let mut name = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let letters: Vec<u16> = zone.encode_utf16().collect();
        if letters.is_empty() || letters.len() >= name.TimeZoneKeyName.len() || zone.contains(['\\', '\0']) {
            return None;
        }
        name.TimeZoneKeyName[..letters.len()].copy_from_slice(&letters);
        let (mut rules, mut there) = (TIME_ZONE_INFORMATION::default(), SYSTEMTIME::default());
        unsafe {
            let now = GetSystemTime();
            GetTimeZoneInformationForYear(now.wYear, Some(&name), &mut rules).ok()?;
            SystemTimeToTzSpecificLocalTime(Some(&rules), &now, &mut there).ok()?;
        }
        Some(moment(&there))
    }

    fn time_text(&mut self, at: Option<(i64, i64)>) -> String {
        let now = widgets::now();
        widgets::time_text(&at.map_or(now, |(h, m)| SYSTEMTIME { wHour: h as u16, wMinute: m as u16, ..now }))
    }

    fn date_text(&mut self, format: &str, day: (i64, i64, i64)) -> String {
        let f = wide(&format.chars().take(80).collect::<String>());
        widgets::date_text(&SYSTEMTIME { wYear: day.0 as u16, wMonth: day.1 as u16, wDay: day.2 as u16, ..Default::default() }, PCWSTR(f.as_ptr()))
    }

    fn paper(&mut self) -> Option<(f32, f32)> {
        let k = 96.0 / self.look.s.max(1) as f32;
        self.look.paper.map(|(first, apart)| (first as f32 * k, apart as f32 * k))
    }

    fn system(&mut self) -> Vec<Value> {
        // (Asked for twice in a moment, by two widgets, it is the same: how busy the processor is needs some time to tell.)
        let old = LAST_NUMBERS.with(|l| l.get().filter(|(at, _)| at.elapsed() < Duration::from_millis(600)));
        let n = old.map_or_else(|| LAST_CPU.with(widgets::measure), |o| o.1);
        if old.is_none() {
            LAST_NUMBERS.with(|l| l.set(Some((Instant::now(), n))));
        }
        let mut p = SYSTEM_POWER_STATUS::default();
        let battery = unsafe { GetSystemPowerStatus(&mut p) }.is_ok() && p.BatteryLifePercent <= 100 && p.BatteryFlag & 128 == 0;
        let tenth = |x: f64| Value::Num((x * 10.0).round() / 10.0);
        vec![
            Value::Num(n.cpu as f64),
            Value::Num(n.mem as f64),
            tenth(n.mem_used),
            tenth(n.mem_all),
            Value::Num(n.disk as f64),
            tenth(n.disk_free),
            tenth(n.disk_all),
            if battery { Value::Num(p.BatteryLifePercent as f64) } else { Value::Nil },
            Value::Bool(p.ACLineStatus == 1),
            tenth(unsafe { GetTickCount64() } as f64 / 3_600_000.0),
        ]
    }

    fn network(&mut self) -> (f64, f64) {
        let (at, bytes, speed) = LAST_NETWORK.with(|l| l.get()).unwrap_or((None, (0, 0), (0.0, 0.0)));
        let gone = at.map_or(0.0, |t: Instant| t.elapsed().as_secs_f64());
        if at.is_some() && gone < 0.6 {
            return speed;
        }
        let new = network_bytes();
        let a_second = |new: u64, old: u64| if at.is_some() { (new.saturating_sub(old) as f64 / gone / 100.0).round() / 10.0 } else { 0.0 };
        let speed = (a_second(new.0, bytes.0), a_second(new.1, bytes.1));
        LAST_NETWORK.with(|l| l.set(Some((Some(Instant::now()), new, speed))));
        speed
    }

    fn width(&mut self, text: &str, size: f32, bold: bool) -> f32 {
        unsafe { SelectObject(self.dc, font(self.look, size, bold).into()) };
        text_w(self.dc, text) as f32 * 96.0 / self.look.s.max(1) as f32
    }

    fn get(&mut self, kind: Kind, what: &str, every: u32, at_once: bool) -> Result<Option<String>, String> {
        let key = (kind as u8, what.to_string());
        self.uses.insert(key.clone());
        GOT.with(|g| {
            let mut g = g.borrow_mut();
            let busy = g.values().filter(|x| x.busy).count();
            let one = g.entry(key).or_default();
            // (After a failure it is tried again within a minute.)
            let wait = if one.problem.is_some() { every.min(60) } else { every };
            let old = one.at.map(|t| t.elapsed().as_secs());
            let due = old.is_none_or(|s| s >= wait as u64 || (at_once && s >= if kind == Kind::Internet { 10 } else { 1 }));
            if due && !one.busy {
                while self.starts.front().is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
                    self.starts.pop_front();
                }
                if kind != Kind::Read && self.starts.len() >= MOST_A_MINUTE {
                    return if one.text.is_some() { Ok(one.text.clone()) } else { Err("too many requests in one minute".into()) };
                }
                if busy >= MOST_AT_ONCE {
                    *self.waits = true;
                } else {
                    if kind != Kind::Read {
                        self.starts.push_back(Instant::now());
                    }
                    one.busy = true;
                    let (id, what) = (self.id.to_string(), what.to_string());
                    std::thread::spawn(move || {
                        let result = match kind {
                            Kind::Internet => from_internet(&what),
                            Kind::Run => from_command(&what),
                            _ => from_file(&what),
                        };
                        finished(Done { id, kind, what, result });
                    });
                }
            }
            match (&one.text, &one.problem) {
                (Some(t), _) => Ok(Some(t.clone())),
                (None, Some(p)) => Err(p.clone()),
                _ => Ok(None),
            }
        })
    }

    fn write(&mut self, path: &str, text: &str) -> Result<(), String> {
        if text.len() as u64 > MOST_TEXT {
            return Err("this is too long for a file".into());
        }
        // One thread writes everything, in order: a slow drive must not hold up the desktop.
        static WRITER: std::sync::OnceLock<std::sync::mpsc::Sender<(String, String, String)>> = std::sync::OnceLock::new();
        let to = WRITER.get_or_init(|| {
            let (to, from) = std::sync::mpsc::channel::<(String, String, String)>();
            std::thread::spawn(move || {
                for (id, what, text) in from {
                    let result = std::fs::write(script::folder().join(&what), text).map(|_| String::new()).map_err(|e| e.to_string());
                    finished(Done { id, kind: Kind::Write, what, result });
                }
            });
            to
        });
        GOT.with(|g| {
            if let Some(one) = g.borrow_mut().get_mut(&(Kind::Read as u8, path.to_string())) {
                (one.text, one.problem, one.at) = (Some(text.to_string()), None, Some(Instant::now()));
            }
        });
        to.send((self.id.to_string(), path.to_string(), text.to_string())).map_err(|e| e.to_string())
    }

    fn open(&mut self, what: &str) {
        self.opens = vec![what.to_string()];
    }

    fn pictures(&mut self) -> Vec<String> {
        self.source().map(|s| s.pictures()).unwrap_or_default()
    }

    fn picture(&mut self, name: &str) -> Result<(f32, f32), String> {
        if name.starts_with(script::COVER) {
            return playing::cover_size(name).ok_or("This is not playing any more".into());
        }
        if let Some(r) = self.known.sizes.get(name) {
            return r.clone();
        }
        let r = self.source().ok_or(NO_FILES.to_string()).and_then(|s| s.picture(name)).map(|d| pack::about_picture(&d).map_or((1.0, 1.0), |(w, h, _)| (w as f32, h as f32)));
        keep(&mut self.known.sizes, name, r.clone(), 2000);
        r
    }

    fn included(&mut self, name: &str) -> Result<String, String> {
        if let Some(r) = self.known.texts.get(name) {
            return r.clone();
        }
        let r = self.source().ok_or(NO_FILES.to_string()).and_then(|s| s.text(name));
        keep(&mut self.known.texts, name, r.clone(), 20);
        r
    }

    fn playing(&mut self) -> Option<Vec<Value>> {
        self.uses.insert((Kind::Playing as u8, String::new()));
        playing::for_script()
    }

    fn player(&mut self, button: usize) {
        playing::press(button);
    }
}

const NO_FILES: &str = "The files of this widget cannot be read";

fn keep<T>(all: &mut HashMap<String, T>, name: &str, what: T, most: usize) {
    if all.len() >= most {
        all.clear();
    }
    all.insert(name.to_string(), what);
}

impl Pc<'_> {
    fn source(&mut self) -> Option<&Source> {
        if self.source.is_none() {
            self.source = Source::open(&script::folder(), self.file);
        }
        self.source.as_ref()
    }
}

fn finished(d: Done) {
    if let Ok(mut l) = DONE.lock() {
        l.push(d);
    }
    post_ctl(WM_WIDGET_DATA, 0, LPARAM(0));
}

/// Uses the `curl.exe` that comes with Windows, as the updates do. It does not follow the website to another one: the
/// user has allowed only this one.
fn from_internet(url: &str) -> Result<String, String> {
    let mut c = Command::new(bounds_core::link::curl());
    c.args(["-q", "-s", "-S", "-g", "--proto", "=http,https", "--max-time", "20", "--max-filesize", &MOST_TEXT.to_string(), "-H", "User-Agent: Bounds", "-w", "\n%{http_code}", "--url", url]);
    let o = c.stdin(Stdio::null()).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    if !o.status.success() {
        return Err(match o.status.code() {
            Some(5..=7) => "the website cannot be reached".into(),
            Some(28) => "the website did not answer in time".into(),
            Some(63) => "the answer is too long".into(),
            _ => String::from_utf8_lossy(&o.stderr).trim().to_string(),
        });
    }
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", &text));
    match code.trim().parse::<u32>().unwrap_or(0) {
        200..=299 if body.len() as u64 <= MOST_TEXT => Ok(body.to_string()),
        200..=299 => Err("the answer is too long".into()),
        300..=399 => Err("the website sends this address on to another one".into()),
        n => Err(format!("the website answered with error {n}")),
    }
}

fn from_file(path: &str) -> Result<String, String> {
    let p = script::folder().join(path);
    let m = std::fs::metadata(&p).map_err(|_| "there is no such file".to_string())?;
    if !m.is_file() || m.len() > MOST_TEXT {
        return Err("this file is too long".into());
    }
    std::fs::read(&p).map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string()).map_err(|e| e.to_string())
}

/// The program of a command line, and the rest of it as it stands there.
fn split_command(c: &str) -> (&str, &str) {
    match c.strip_prefix('"').and_then(|r| r.split_once('"')) {
        Some((p, rest)) => (p, rest.trim()),
        None => c.split_once(char::is_whitespace).map_or((c, ""), |(p, r)| (p, r.trim())),
    }
}

/// Run a command without a window and return what it prints.
fn from_command(line: &str) -> Result<String, String> {
    let (program, rest) = split_command(line);
    let mut c = Command::new(program);
    c.raw_arg(rest).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW);
    let dir = script::folder();
    if dir.is_dir() {
        c.current_dir(dir);
    }
    let mut child = c.spawn().map_err(|e| format!("{program} did not start ({e})"))?;
    let (to, from) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut b = vec![];
            let _ = out.take(MOST_TEXT).read_to_end(&mut b);
            let _ = to.send(b);
        });
    }
    let Ok(b) = from.recv_timeout(Duration::from_secs(20)) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{program} took too long"));
    };
    // (It has closed its output; most programs end right then.)
    let until = Instant::now() + Duration::from_secs(5);
    let code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code().unwrap_or(-1),
            _ if Instant::now() > until => {
                let _ = child.kill();
                let _ = child.wait();
                break -1;
            }
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let text = console_text(&b).trim_end().to_string();
    if text.is_empty() && code != 0 { Err(format!("{program} ended with error {code}")) } else { Ok(text) }
}

/// What a console program printed: UTF-8, or the letters of the user's old code page.
fn console_text(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    let mut w = vec![0u16; b.len()];
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w)) };
    String::from_utf16_lossy(&w[..n.max(0) as usize])
}

/// Take in what has come, and draw the widgets again that wait for it.
pub(crate) fn data_came() {
    let all = DONE.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default();
    let mut again = vec![];
    for (id, key, picture) in widget_pictures::came() {
        RUNS.with(|r| {
            if let Some(run) = r.borrow_mut().values_mut().find(|r| r.id == id) {
                if picture.is_none() && !widget_pictures::is_cover(&key) {
                    log(&format!("widget {}: the picture {} cannot be read", run.file, key.0));
                    run.said.push_back(format!("Windows cannot read the picture {}", key.0));
                }
                run.asked.remove(&key);
                run.pictures.insert(key, picture);
                again.push(HWND(run.hwnd as *mut c_void));
            }
        });
    }
    for d in all {
        let key = (d.kind as u8, d.what);
        let mut problem = None;
        let changed = if d.kind == Kind::Write {
            problem = d.result.err().map(|e| format!("Not written: {}: {e}", key.1));
            false
        } else {
            GOT.with(|g| {
                let mut g = g.borrow_mut();
                let one = g.entry(key.clone()).or_default();
                (one.busy, one.at) = (false, Some(Instant::now()));
                match d.result {
                    Ok(t) => {
                        let same = one.text.as_ref() == Some(&t);
                        (one.text, one.problem) = (Some(t), None);
                        !same
                    }
                    Err(e) => {
                        log(&format!("widget {}: {}: {e}", d.id, key.1));
                        let same = one.problem.as_ref() == Some(&e);
                        one.problem = Some(e);
                        !same
                    }
                }
            })
        };
        RUNS.with(|r| {
            for run in r.borrow_mut().values_mut() {
                if let Some(p) = problem.as_ref().filter(|_| run.id == d.id) {
                    run.said.push_back(p.clone());
                }
                if (changed && run.uses.contains(&key)) || std::mem::take(&mut run.waits) {
                    run.stale = true;
                    again.push(HWND(run.hwnd as *mut c_void));
                }
            }
        });
    }
    // Nothing is kept for widgets that are gone.
    let used: HashSet<(u8, String)> = RUNS.with(|r| r.borrow().values().flat_map(|r| r.uses.iter().cloned()).collect());
    GOT.with(|g| g.borrow_mut().retain(|k, v| v.busy || used.contains(k)));
    for h in again {
        invalidate(h);
    }
    for (file, names, problems) in ADDED.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default() {
        pictures_added(&file, &names, &problems);
    }
}

// ---------------------------------------------------------------- running

impl Run {
    fn open(widget: &str) -> Run {
        let (id, file) = script::parts(widget).unwrap_or(("", ""));
        let mut r = Run {
            hwnd: 0,
            id: id.to_string(),
            file: file.to_string(),
            head: Header::default(),
            written: None,
            allowed: false,
            state: State::Runs,
            machine: None,
            text: String::new(),
            memory: Memory::parse(&std::fs::read_to_string(memory_path(id)).unwrap_or_default()),
            shapes: vec![],
            next: None,
            pictures: HashMap::new(),
            asked: HashSet::new(),
            known: Known::default(),
            said: VecDeque::new(),
            look: None,
            area: RECT::default(),
            stale: true,
            beat: 0,
            uses: HashSet::new(),
            waits: false,
            starts: VecDeque::new(),
        };
        r.written = written(file, &[]);
        let Some(text) = script::read_script(file) else {
            r.state = State::Stopped(match pack::find(&script::folder(), file) {
                Some((Form::Package, p)) => {
                    let why = std::fs::read(p).map_err(|e| e.to_string()).and_then(pack::Package::read).and_then(|p| p.script()).err().unwrap_or_default();
                    format!("Its file “{file}.{}” cannot be used. {why}", pack::EXTENSION)
                }
                _ => format!("Its script “{file}.lua” is not in the widgets folder"),
            });
            return r;
        };
        let (head, fault) = Header::parse(&text);
        r.written = written(file, &head.needs);
        (r.head, r.text) = (head, text);
        if r.head.name.is_empty() {
            r.head.name = file.to_string();
        }
        if let Some(f) = fault {
            r.stop(f);
        } else if !r.head.needs.is_empty() {
            match Answers::load().of(file, &r.head.needs) {
                Some(yes) => r.allowed = yes,
                None => r.state = State::Asks,
            }
        }
        r
    }

    fn shows_playing(&self) -> bool {
        self.uses.contains(&(Kind::Playing as u8, String::new()))
    }

    fn stop(&mut self, f: Fault) {
        log(&format!("widget {} stopped: {f}", self.file));
        self.machine = None;
        self.state = State::Stopped(f.to_string());
    }

    /// Let the script do something: draw, or answer a click. Returns what it wants opened.
    fn act(&mut self, dc: HDC, click: Option<(f64, f64)>) -> Vec<String> {
        let Some(look) = self.look.clone() else { return vec![] };
        let t0 = Instant::now();
        let k = 96.0 / look.s.max(1) as f32;
        let mut pc = Pc { dc, look: &look, id: &self.id, file: &self.file, source: None, known: &mut self.known, uses: &mut self.uses, waits: &mut self.waits, starts: &mut self.starts, opens: vec![] };
        let mut stage = Stage::new(&mut pc, &self.head, self.allowed, &mut self.memory, (look.size.0 as f32 * k, look.size.1 as f32 * k));
        let mut result = Ok(());
        if self.machine.is_none() {
            match Machine::load(&self.text, &mut stage) {
                Ok(m) => self.machine = Some(m),
                Err(f) => result = Err(f),
            }
        }
        if let (Ok(()), Some(m)) = (&result, self.machine.as_mut()) {
            result = match click {
                Some((x, y)) => m.click(x, y, &mut stage),
                None => m.draw(&mut stage),
            };
        }
        let (shapes, said) = (std::mem::take(&mut stage.shapes), std::mem::take(&mut stage.said));
        let opens = pc.opens;
        if click.is_none() {
            self.next = Some(shapes);
        }
        self.said.extend(said);
        while self.said.len() > 30 {
            self.said.pop_front();
        }
        self.save();
        if let Err(f) = result {
            self.stop(f);
        }
        let ms = t0.elapsed().as_millis();
        if ms > 30 {
            log(&format!("widget {} took {ms} ms", self.file));
        }
        opens
    }

    /// Save what it remembers, if that changed.
    fn save(&mut self) {
        if !std::mem::take(&mut self.memory.changed) {
            return;
        }
        let p = memory_path(&self.id);
        let new = p.with_extension("new");
        let r = std::fs::create_dir_all(memory_dir()).and_then(|_| std::fs::write(&new, self.memory.text())).and_then(|_| std::fs::rename(&new, &p));
        if let Err(e) = r {
            log(&format!("widget {}: what it remembers could not be saved: {e}", self.file));
        }
    }
}

/// The pictures among these shapes, in the sizes they have on the screen.
fn pictures_in(shapes: &[Shape], s: i32) -> HashSet<Key> {
    shapes.iter().filter_map(|x| if let Shape::Picture { name, w, h, .. } = x { Some(picture_key(name, *w, *h, s)) } else { None }).collect()
}

fn picture_key(name: &str, w: f32, h: f32, s: i32) -> Key {
    let px = |x: f32| ((x * s as f32 / 96.0).round() as i32).clamp(1, 16_000);
    (name.to_string(), px(w), px(h))
}

impl Run {
    /// Show what the script drew last, once its pictures are there: until then what it drew before stays, so that nothing
    /// blinks. (`moved`: that would no longer fit in.)
    fn settle(&mut self, s: i32, moved: bool) {
        let next = self.next.as_ref().map(|n| pictures_in(n, s));
        if let Some(wanted) = &next {
            if moved || self.shapes.is_empty() || wanted.iter().all(|k| self.pictures.contains_key(k)) {
                self.shapes = self.next.take().unwrap_or_default();
            }
        }
        let shown = pictures_in(&self.shapes, s);
        let wanted: HashSet<Key> = shown.iter().cloned().chain(next.into_iter().flatten()).collect();
        let missing: HashSet<Key> = wanted.iter().filter(|k| !self.pictures.contains_key(k)).cloned().collect();
        // (One of another size does until the right one is there.)
        self.pictures.retain(|k, _| wanted.contains(k) || missing.iter().any(|m| m.0 == k.0));
        if missing != self.asked {
            widget_pictures::ask(&self.id, &self.file, missing.iter().cloned().collect());
            self.asked = missing;
        }
    }
}

/// Draw a custom widget into `r`, running its script first if it is time to.
pub(crate) fn draw(hwnd: HWND, p: &widgets::Pen, r: RECT, widget: &str, rules: Option<(f32, i32)>) {
    RUNS.with(|m| {
        let Ok(mut m) = m.try_borrow_mut() else { return };
        let run = m.entry(widget.to_string()).or_insert_with(|| Run::open(widget));
        (run.hwnd, run.area) = (hwnd.0 as isize, r);
        let paper = rules.map(|(first, apart)| (first.round() as i32 - r.top, apart));
        let look = Look { size: (r.right - r.left, r.bottom - r.top), s: p.s, base: p.base.0 as isize, family: p.st.title_font.clone(), paper };
        let moved = run.look.as_ref() != Some(&look);
        if moved {
            (run.look, run.stale) = (Some(look), true);
        }
        if std::mem::take(&mut run.stale) && matches!(run.state, State::Runs) {
            run.beat = beat_of(&run.head, &widgets::now());
            run.act(p.dc, None);
        }
        run.settle(p.s, moved);
        match &run.state {
            State::Runs => run.shapes.iter().for_each(|s| shape(p, &r, s, &run.pictures)),
            State::Asks => {
                let list: Vec<String> = run.head.needs.iter().map(|n| n.describe()).collect();
                message(p, &r, &format!("{} asks for permission", run.head.name), &format!("{}\n\nClick to answer", list.join("\n")));
            }
            State::Stopped(why) => message(p, &r, "This widget has stopped", why),
        }
    });
}

fn color(st: &Style, c: Color) -> COLORREF {
    match c {
        Color::Text => st.text,
        Color::Dim => st.dim,
        Color::Accent => st.sel_edge,
        Color::Back => widgets::between(st.body, st.dim, 30),
        Color::Is(c) => colorref(c),
    }
}

/// Blend a colour into the picture, as much at each pixel as `cover` says (0 to 1).
fn shade(dc: HDC, area: (f32, f32, f32, f32), c: COLORREF, cover: impl Fn(f32, f32) -> f32) {
    let ink = [c.0 >> 16 & 255, c.0 >> 8 & 255, c.0 & 255]; // blue, green, red: the order of the picture
    each_pixel(dc, area, |x, y, p| {
        let a = cover(x, y);
        if a <= 0.0 {
            return;
        }
        let mut v = *p & 0xFF00_0000;
        for (i, k) in ink.iter().enumerate() {
            let under = (*p >> (8 * i) & 255) as f32;
            v |= ((under + (*k as f32 - under) * a.min(1.0)).round() as u32) << (8 * i);
        }
        *p = v;
    });
}

/// Go through the pixels of a part of the picture that can be seen, with where the middle of each is.
pub(crate) fn each_pixel(dc: HDC, (l, t, r, b): (f32, f32, f32, f32), mut what: impl FnMut(f32, f32, &mut u32)) {
    unsafe {
        let Some((bits, w, h, stride)) = dib_pixels(dc) else { return };
        let mut clip = RECT::default();
        if GetClipBox(dc, &mut clip) == NULLREGION {
            return;
        }
        let (x0, y0) = ((l.floor() as i32).max(clip.left).max(0), (t.floor() as i32).max(clip.top).max(0));
        let (x1, y1) = ((r.ceil() as i32).min(clip.right).min(w), (b.ceil() as i32).min(clip.bottom).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                what(x as f32 + 0.5, y as f32 + 0.5, &mut *bits.add((y * stride + x) as usize));
            }
        }
    }
}

/// How much of a pixel is part of a ring from one angle to another (both in percent of the way round, from the top).
fn ring_cover(dx: f32, dy: f32, r: f32, thick: f32, from: f32, to: f32) -> f32 {
    let far = dx.hypot(dy);
    let band = (0.5 - ((far - (r - thick / 2.0)).abs() - thick / 2.0)).clamp(0.0, 1.0);
    if band <= 0.0 || to - from >= 100.0 {
        return band;
    }
    let round = std::f32::consts::TAU;
    let at = (dx.atan2(-dy) / round * 100.0 - from).rem_euclid(100.0);
    let part = to - from;
    // How far inside the two ends it is, along the ring, in pixels.
    let inside = if at <= part { at.min(part - at) } else { -(at - part).min(100.0 - at) };
    band * (0.5 + inside / 100.0 * round * far).clamp(0.0, 1.0)
}

/// How much of a pixel is part of a line with round ends.
fn line_cover(px: f32, py: f32, a: (f32, f32), b: (f32, f32), thick: f32) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len = vx * vx + vy * vy;
    let t = if len > 0.0 { (((px - a.0) * vx + (py - a.1) * vy) / len).clamp(0.0, 1.0) } else { 0.0 };
    let d = (px - a.0 - t * vx).hypot(py - a.1 - t * vy);
    // (A line thinner than a pixel is a pale one.)
    (0.5 + thick.max(1.0) / 2.0 - d).clamp(0.0, 1.0) * thick.min(1.0)
}

fn shape(p: &widgets::Pen, area: &RECT, what: &Shape, pictures: &HashMap<Key, Option<Arc<Drawn>>>) {
    let k = p.s as f32 / 96.0;
    let (ox, oy) = (area.left as f32, area.top as f32);
    let at = |x: f32, y: f32| (ox + x * k, oy + y * k);
    // Rounded boxes and circles, with the thin line round them if there is one.
    let round_box = |l: f32, t: f32, r: f32, b: f32, rad: f32, c: Color, edge: Option<Color>| {
        let (cx, cy, hw, hh) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        let rad = rad.clamp(0.0, hw.min(hh));
        let within = |x: f32, y: f32, less: f32| rr_coverage(x, y, cx, cy, hw - less, hh - less, (rad - less).max(0.0));
        let wide = k.round().max(1.0);
        let less = if edge.is_some() { wide } else { 0.0 };
        shade(p.dc, (l - 1.0, t - 1.0, r + 1.0, b + 1.0), color(p.st, c), |x, y| within(x, y, less));
        if let Some(e) = edge {
            shade(p.dc, (l - 1.0, t - 1.0, r + 1.0, b + 1.0), color(p.st, e), |x, y| within(x, y, 0.0) - within(x, y, wide));
        }
    };
    match what {
        Shape::Rect { x, y, w, h, round, color, edge } => {
            // On whole pixels, so that its sides are sharp.
            let ((l, t), (r, b)) = (at(*x, *y), at(x + w, y + h));
            let (l, t) = (l.round(), t.round());
            round_box(l, t, r.round().max(l + 1.0), b.round().max(t + 1.0), round * k, *color, *edge);
        }
        Shape::Circle { x, y, r, color, edge } => {
            let ((x, y), r) = (at(*x, *y), r * k);
            round_box(x - r, y - r, x + r, y + r, r, *color, *edge);
        }
        Shape::Ring { x, y, r, thick, from, to, color: c } => {
            let ((x, y), r, thick) = (at(*x, *y), r * k, thick * k);
            shade(p.dc, (x - r - 1.0, y - r - 1.0, x + r + 1.0, y + r + 1.0), color(p.st, *c), |px, py| ring_cover(px - x, py - y, r, thick, *from, *to));
        }
        Shape::Line { x1, y1, x2, y2, thick, color: c } => {
            let (a, b, thick) = (at(*x1, *y1), at(*x2, *y2), thick * k);
            let m = thick / 2.0 + 1.0;
            shade(p.dc, (a.0.min(b.0) - m, a.1.min(b.1) - m, a.0.max(b.0) + m, a.1.max(b.1) + m), color(p.st, *c), |x, y| line_cover(x, y, a, b, thick));
        }
        Shape::Area { corners, color: c } => {
            let corners: Vec<(f32, f32)> = corners.iter().map(|c| at(c.0, c.1)).collect();
            // (No more of it than the widget can show.)
            let side = |f: fn(&(f32, f32)) -> f32, from: i32, to: i32| {
                let low = corners.iter().map(f).fold(f32::MAX, f32::min).max(from as f32).floor();
                (low, corners.iter().map(f).fold(f32::MIN, f32::max).min(to as f32).ceil() - low)
            };
            let ((x, w), (y, h)) = (side(|c| c.0, area.left - p.s, area.right + p.s), side(|c| c.1, area.top - p.s, area.bottom + p.s));
            if w >= 1.0 && h >= 1.0 {
                let moved: Vec<(f32, f32)> = corners.iter().map(|c| (c.0 - x, c.1 - y)).collect();
                let part = icons::cover_shape(&moved, w as usize, h as usize);
                shade(p.dc, (x, y, x + w, y + h), color(p.st, *c), |px, py| part[(py - y) as usize * w as usize + (px - x) as usize]);
            }
        }
        Shape::Picture { name, x, y, w, h, round, turn, opacity } => {
            let key = picture_key(name, *w, *h, p.s);
            let (w, h) = (key.1, key.2);
            // (Until it is there in this size, one of another size does.)
            let Some(d) = pictures.get(&key).or_else(|| pictures.iter().find(|(k, d)| k.0 == *name && d.is_some()).map(|f| f.1)).and_then(|d| d.as_ref()) else { return };
            // On whole pixels, so that it is sharp.
            let (l, t) = at(*x, *y);
            d.draw(p.dc, (l.round() + w as f32 / 2.0, t.round() + h as f32 / 2.0), (w, h), round * k, *turn, *opacity);
        }
        Shape::Icon { name, x, y, size, color: c, second } => {
            let ((x, y), side) = (at(*x, *y), ((size * k).round() as i32).max(1));
            let (x, y) = (x.round() as i32, y.round() as i32);
            if let Some(i) = icons::named(name) {
                widgets::picture(p, i, RECT { left: x, top: y, right: x + side, bottom: y + side }, color(p.st, *c), color(p.st, *second));
            }
        }
        Shape::Text { s, x, y, size, bold, align, middle, color: c } => {
            let look = Look { size: (0, 0), s: p.s, base: p.base.0 as isize, family: p.st.title_font.clone(), paper: None };
            unsafe { SelectObject(p.dc, font(&look, *size, *bold).into()) };
            let mut tm = TEXTMETRICW::default();
            let _ = unsafe { GetTextMetricsW(p.dc, &mut tm) };
            let (w, (x, y)) = (text_w(p.dc, s), at(*x, *y));
            let left = x.round() as i32 - w * *align as i32 / 2;
            let top = if *middle {
                // The capital letters and digits have their middle at y.
                let tall = widgets::ink(p.dc, "H").map_or(tm.tmAscent * 7 / 10, |i| -i.top);
                (y + tall as f32 / 2.0).round() as i32 - tm.tmAscent
            } else {
                y.round() as i32
            };
            let mut r = RECT { left, top, right: left + w + 4, bottom: top + tm.tmHeight };
            text_at(p.dc, s, &mut r, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP, color(p.st, *c), p.st.shadow);
        }
    }
}

/// A few words in the middle of a widget that is not running.
fn message(p: &widgets::Pen, r: &RECT, title: &str, body: &str) {
    let look = Look { size: (0, 0), s: p.s, base: p.base.0 as isize, family: p.st.title_font.clone(), paper: None };
    let flags = DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX | DT_END_ELLIPSIS;
    let tall = |t: &str, size: f32, bold: bool| {
        let mut m = RECT { left: 0, top: 0, right: r.right - r.left, bottom: 0 };
        let mut w: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            SelectObject(p.dc, font(&look, size, bold).into());
            DrawTextW(p.dc, &mut w, &mut m, flags | DT_CALCRECT);
        }
        m.bottom
    };
    let (gap, a, b) = (p.s * 4 / 96, tall(title, 14.0, true), tall(body, 12.0, false));
    let top = r.top + ((r.bottom - r.top - a - gap - b) / 2).max(0);
    unsafe { SelectObject(p.dc, font(&look, 14.0, true).into()) };
    text_at(p.dc, title, &mut RECT { top, bottom: top + a, ..*r }, flags, p.st.text, p.st.shadow);
    unsafe { SelectObject(p.dc, font(&look, 12.0, false).into()) };
    text_at(p.dc, body, &mut RECT { top: top + a + gap, bottom: r.bottom, ..*r }, flags, p.st.dim, p.st.shadow);
}

// ---------------------------------------------------------------- when they run

fn beat_of(h: &Header, t: &SYSTEMTIME) -> i64 {
    if h.every == 0 { 0 } else { moment(t).seconds().div_euclid(h.every as i64) }
}

/// Look whether a widget has to run again. Returns in how many milliseconds to look the next time (None: not at all).
/// The beats go by the clock: every minute means when the minute changes.
pub(crate) fn beat(hwnd: HWND, widget: &str, t: &SYSTEMTIME, in_view: impl Fn() -> bool) -> Option<u32> {
    RUNS.with(|m| {
        let mut m = m.borrow_mut();
        let run = m.get_mut(widget)?;
        if !matches!(run.state, State::Runs) {
            return None;
        }
        // (One that shows what is playing hears of it by itself. This says that it is still there.)
        let plays = run.shows_playing();
        if plays {
            playing::wanted();
        }
        if run.head.every == 0 {
            return plays.then_some(60_000);
        }
        let every = run.head.every as i64;
        // (Those that change by the second rest while nothing of them can be seen.)
        if beat_of(&run.head, t) != run.beat && (every >= 60 || in_view()) {
            run.stale = true;
            invalidate(hwnd);
        }
        let into = moment(t).seconds().rem_euclid(every) * 1000 + t.wMilliseconds as i64;
        Some((every * 1000 - into).clamp(1, if plays { 60_000 } else { 3_600_000 }) as u32 + 15)
    })
}

/// Something else is playing: those that show it draw it.
pub(crate) fn playing_changed() {
    let hs: Vec<HWND> = RUNS.with(|m| m.borrow_mut().values_mut().filter(|r| r.shows_playing()).map(|r| (r.stale = true, HWND(r.hwnd as *mut c_void)).1).collect());
    hs.into_iter().for_each(invalidate);
}

/// Whether a widget shows what is playing (which it does only if it may).
pub(crate) fn plays(widget: &str) -> bool {
    RUNS.with(|m| m.borrow().get(widget).is_some_and(|r| r.shows_playing()))
}

/// Scripts that were changed start anew.
pub(crate) fn look_again() {
    let mut anew = vec![];
    RUNS.with(|m| {
        m.borrow_mut().retain(|widget, r| {
            let same = written(&r.file, &r.head.needs) == r.written;
            if !same {
                anew.push(widget.clone());
            }
            same
        })
    });
    let shown = |a: &App, w: &Win| a.data.iter().any(|d| d.id == w.active && anew.contains(&d.widget));
    for h in app(|a| a.wins.iter().filter(|w| shown(a, w)).map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default() {
        invalidate(h);
    }
}

/// Windows' own settings changed, such as 12 or 24 hours.
pub(crate) fn all_stale() {
    RUNS.with(|m| m.borrow_mut().values_mut().for_each(|r| r.stale = true));
}

/// A widget was deleted: what it remembered goes to the Recycle Bin.
pub(crate) fn forget(widget: &str, title: &str) {
    RUNS.with(|m| m.borrow_mut().remove(widget));
    if let Some((id, _)) = script::parts(widget) {
        notes::to_bin(memory_path(id), &memory_dir(), title);
    }
}

/// What a screen reader says: the words it shows.
pub(crate) fn spoken(widget: &str) -> String {
    RUNS.with(|m| {
        let m = m.borrow();
        let Some(r) = m.get(widget) else { return "Custom widget".into() };
        match &r.state {
            State::Runs => r.shapes.iter().filter_map(|s| if let Shape::Text { s, .. } = s { Some(s.trim()) } else { None }).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
            State::Asks => format!("{} asks for permission", r.head.name),
            State::Stopped(why) => format!("This widget has stopped. {why}"),
        }
    })
}

// ---------------------------------------------------------------- clicks and questions

/// The widget a window shows, if it is a custom one.
pub(crate) fn widget_of(hwnd: HWND) -> Option<String> {
    app(|a| {
        let w = &a.wins[win_index(a, hwnd)?];
        a.data.iter().find(|d| d.id == w.active && d.widget_kind() == "custom").map(|d| d.widget.clone())
    })
    .flatten()
}

/// A click at (x, y) of its window that did not move it.
pub(crate) fn clicked(hwnd: HWND, x: i32, y: i32) {
    let Some(widget) = widget_of(hwnd) else { return };
    let mut ask = false;
    let opens = RUNS.with(|m| {
        let mut m = m.borrow_mut();
        let Some(run) = m.get_mut(&widget) else { return vec![] };
        match run.state {
            State::Asks => ask = true,
            // Try again.
            State::Stopped(_) => {
                m.remove(&widget);
            }
            State::Runs => {
                let k = 96.0 / run.look.as_ref().map_or(96, |l| l.s.max(1)) as f64;
                let dc = unsafe { CreateCompatibleDC(None) };
                let opens = run.act(dc, Some(((x - run.area.left) as f64 * k, (y - run.area.top) as f64 * k)));
                let _ = unsafe { DeleteDC(dc) };
                run.stale = true;
                return opens;
            }
        }
        vec![]
    });
    if ask {
        ask_user(&widget);
    }
    invalidate(hwnd);
    for what in opens {
        log("a widget opens something after a click");
        let w = wide(&path_for_others(script::to_open(&what).unwrap_or_default().as_ref()).to_string_lossy());
        let dir = wide(&path_for_others(&script::folder()).to_string_lossy());
        // (Windows answers with 32 or less if it did not work.)
        if unsafe { ShellExecuteW(None, w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), PCWSTR(dir.as_ptr()), SW_SHOWNORMAL) }.0 as usize <= 32 {
            message_box(&format!("Windows could not open this for the widget:\n\n{what}"), "Bounds", MB_OK | MB_ICONWARNING);
        }
    }
}

/// Ask whether a script may do what it needs, and remember the answer.
pub(crate) fn ask_user(widget: &str) {
    let Some((_, file)) = script::parts(widget) else { return };
    let head = Header::parse(&script::read_script(file).unwrap_or_default()).0;
    if head.needs.is_empty() || ASKING.with(|a| a.replace(true)) {
        return;
    }
    let name = if head.name.is_empty() { file } else { &head.name };
    let list: String = head.needs.iter().map(|n| format!("•  {}\n", n.describe())).collect();
    let has = |k: Kind| head.needs.iter().any(|n| n.kind == k);
    let more = if has(Kind::Run) {
        "A command can do anything on this PC that you can. "
    } else if has(Kind::Read) && has(Kind::Internet) {
        "It could send what it reads to that website. "
    } else if has(Kind::Playing) && has(Kind::Internet) {
        "It could tell that website what you listen to. "
    } else {
        ""
    };
    let trust = format!("{more}Say yes only if you trust whoever wrote it.");
    let yes = match Answers::load().of(file, &head.needs) {
        None => {
            let ask = format!("Allow the widget “{name}” to do this?\n\n{list}\n{trust} You can change your answer later: right-click the widget and choose Permissions.");
            Some(message_box(&ask, "Bounds", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES)
        }
        // A second look: what was answered, and a way out that changes nothing.
        Some(now) => {
            let (is, button) = if now { ("allowed", MB_DEFBUTTON1) } else { ("not allowed", MB_DEFBUTTON2) };
            let ask = format!("The widget “{name}” is {is} to do this:\n\n{list}\n{trust}\n\nAllow it?");
            match message_box(&ask, "Permissions", MB_YESNOCANCEL | MB_ICONQUESTION | button) {
                IDYES => Some(true),
                IDNO => Some(false),
                _ => None,
            }
        }
    };
    ASKING.with(|a| a.set(false));
    let Some(yes) = yes else { return };
    if let Err(e) = Answers::answer(file, &head.needs, yes) {
        log(&format!("the answer could not be saved: {e}"));
    }
    log(&format!("widget {file}: {} needs {}", head.needs.len(), if yes { "allowed" } else { "refused" }));
    restart(file);
}

/// Start every widget of a script anew.
fn restart(file: &str) {
    let hs: Vec<HWND> = RUNS.with(|m| {
        let mut m = m.borrow_mut();
        let hs = m.values().filter(|r| r.file.eq_ignore_ascii_case(file)).map(|r| HWND(r.hwnd as *mut c_void)).collect();
        m.retain(|_, r| !r.file.eq_ignore_ascii_case(file));
        hs
    });
    hs.into_iter().for_each(invalidate);
}

// ---------------------------------------------------------------- the menu

pub(crate) const ID_EDIT: usize = 710;
pub(crate) const ID_FOLDER: usize = 711;
pub(crate) const ID_MAY: usize = 712;
pub(crate) const ID_SAID: usize = 713;
pub(crate) const ID_PICTURES: usize = 714;
pub(crate) const ID_SHARE: usize = 715;
/// The first of its options.
pub(crate) const ID_OPTION: usize = 720;

/// What can be turned on and off in it, and whether it is on. (One that was not on the screen yet is read for this.)
pub(crate) fn options(widget: &str) -> Vec<(String, bool)> {
    RUNS.with(|m| {
        let mut m = m.borrow_mut();
        let run = m.entry(widget.to_string()).or_insert_with(|| Run::open(widget));
        run.head.options.iter().map(|(name, usual)| (name.clone(), run.head.is_on(name, &run.memory).unwrap_or(*usual))).collect()
    })
}

pub(crate) fn option_chosen(widget: &str, n: usize) {
    let at = RUNS.with(|m| {
        let mut m = m.borrow_mut();
        let run = m.get_mut(widget)?;
        let name = run.head.options.get(n)?.0.clone();
        run.head.switch(&name, &mut run.memory);
        run.save();
        run.stale = true;
        Some(HWND(run.hwnd as *mut c_void))
    });
    if let Some(hwnd) = at.filter(|h| !h.is_invalid()) {
        invalidate(hwnd);
    }
}

/// Its own lines in the menu of the bound.
pub(crate) fn menu_lines(widget: &str) -> Vec<(usize, &'static str)> {
    let mut v = vec![(ID_EDIT, "Edit script"), (ID_PICTURES, "Add pictures…"), (ID_SHARE, "Save as a file to share…"), (ID_FOLDER, "Open widgets folder")];
    RUNS.with(|m| {
        if let Some(r) = m.borrow().get(widget) {
            if !r.head.needs.is_empty() {
                v.push((ID_MAY, "Permissions…"));
            }
            if !r.said.is_empty() {
                v.push((ID_SAID, "What the script printed…"));
            }
        }
    });
    v
}

pub(crate) fn menu_chosen(widget: &str, id: usize) {
    match id {
        ID_EDIT => {
            if let Some((_, file)) = script::parts(widget) {
                edit(file);
            }
        }
        ID_PICTURES | ID_SHARE => {
            if let Some((_, file)) = script::parts(widget) {
                if id == ID_SHARE { share(file) } else { add_pictures(file) }
            }
        }
        ID_FOLDER => open_folder(),
        ID_MAY => ask_user(widget),
        ID_SAID => {
            let said = RUNS.with(|m| m.borrow().get(widget).map(|r| r.said.iter().cloned().collect::<Vec<_>>().join("\n"))).unwrap_or_default();
            message_box(&said, "What the script printed", MB_OK);
        }
        _ => {}
    }
}

/// (In Notepad: on many PCs a `.lua` file has no program, and on some it would be run.)
fn edit(file: &str) {
    // What came as one file is put beside it first. From then on that is what runs, and the one file stays as it was.
    let dir = script::folder();
    if pack::find(&dir, file).is_some_and(|f| f.0 == Form::Package) {
        if let Err(e) = pack::unpack(&dir, file) {
            message_box(&format!("The widget could not be unpacked, so its script cannot be edited.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
            return;
        }
    }
    let p = wide(&format!("\"{}\"", path_for_others(&script::folder().join(format!("{file}.lua"))).display()));
    unsafe { ShellExecuteW(None, w!("open"), w!("notepad.exe"), PCWSTR(p.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL) };
}

pub(crate) fn open_folder() {
    let _ = std::fs::create_dir_all(script::folder());
    open_path(&script::folder());
}

/// Put pictures from this PC beside a script. (In the background: a large photo is made smaller first.)
fn add_pictures(file: &str) {
    let from = pick_files("Add pictures to the widget", ("Pictures", "*.png;*.jpg;*.jpeg;*.jfif;*.gif;*.bmp;*.webp;*.heic;*.heif;*.avif;*.tif;*.tiff"), true);
    if from.is_empty() {
        return;
    }
    let file = file.to_string();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (mut names, mut problems) = (vec![], vec![]);
        for p in from {
            match widget_pictures::prepared(&p).and_then(|(name, data)| pack::add_picture(&script::folder(), &file, &name, &data)) {
                Ok(n) => names.push(n),
                Err(e) => problems.push(e),
            }
        }
        unsafe { CoUninitialize() };
        if let Ok(mut l) = ADDED.lock() {
            l.push((file, names, problems));
        }
        post_ctl(WM_WIDGET_DATA, 0, LPARAM(0));
    });
}

fn pictures_added(file: &str, names: &[String], problems: &[String]) {
    log(&format!("widget {file}: {} pictures added, {} not", names.len(), problems.len()));
    if !names.is_empty() {
        restart(file);
    }
    if !problems.is_empty() {
        let some: Vec<&str> = problems.iter().take(8).map(|s| s.as_str()).collect();
        message_box(&format!("Not every picture could be added.\n\n{}", some.join("\n")), "Bounds", MB_OK | MB_ICONWARNING);
    }
    // A script that shows none yet: say how it can.
    let shows = script::read_script(file).is_some_and(|t| t.contains("picture"));
    if let Some(name) = names.first().filter(|_| !shows) {
        let what = if names.len() == 1 { format!("“{name}” now belongs to this widget") } else { format!("These pictures now belong to this widget: {}", names.iter().take(12).map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ")) };
        message_box(&format!("{what}. Its script does not show any yet. Choose Edit script, and put this line in the function draw:\n\npicture(\"{name}\", 0, 0, width, height)"), "Bounds", MB_OK | MB_ICONINFORMATION);
    }
}

/// Write a widget to a file for someone else: a script as it is, or with what belongs to it in one file.
fn share(file: &str) {
    let dir = script::folder();
    let packed = pack::has_files(&dir, file);
    let (kind, ending) = if packed { ("Bounds widget", pack::EXTENSION) } else { ("Script of a Bounds widget", "lua") };
    let Some(to) = pick_new_file("Save the widget", file, (kind, ending)) else { return };
    let data = if packed { pack::package(&dir, file) } else { std::fs::read(dir.join(format!("{file}.lua"))).map_err(|e| e.to_string()) };
    if let Err(e) = data.and_then(|d| std::fs::write(&to, d).map_err(|e| e.to_string())) {
        message_box(&format!("The widget could not be saved.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
    }
}

/// Add a widget someone sent, from wherever its file is.
pub(crate) fn add_from_file() {
    let kinds = format!("*.{};*.lua", pack::EXTENSION);
    let Some(from) = pick_files("Add a widget from a file", ("Bounds widgets", &kinds), false).pop() else { return };
    let read = || -> Result<String, String> {
        if std::fs::metadata(&from).map_err(|e| e.to_string())?.len() > pack::LARGEST {
            return Err("This file is too big.".into());
        }
        let data = std::fs::read(&from).map_err(|e| e.to_string())?;
        bounds_core::link::widget_head(&data)?;
        let name = from.file_stem().map(|n| n.to_string_lossy().into_owned()).filter(|n| script::is_name(n)).unwrap_or("Widget".into());
        bounds_core::link::save_widget(&name, &data)
    };
    match read() {
        Ok(file) => place(None, &file),
        Err(e) => {
            message_box(&format!("This widget could not be added.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
        }
    }
}

/// Put a widget of this script on the desktop, and ask for what it needs.
pub(crate) fn place(drawn: Option<RECT>, file: &str) {
    let head = script::read_script(file).map(|t| Header::parse(&t).0).unwrap_or_default();
    let name = if head.name.is_empty() { file.to_string() } else { head.name.clone() };
    let widget = format!("custom {:x} {file}", now_ms());
    widgets::add(drawn, &name, widget.clone(), head.size);
    if !head.needs.is_empty() && Answers::load().of(file, &head.needs).is_none() {
        ask_user(&widget);
    }
}

/// Write a small script to begin with, show it on the desktop and open it.
pub(crate) fn place_new(drawn: Option<RECT>) {
    const FIRST: &str = include_str!("../script/first.lua");
    let dir = script::folder();
    let _ = std::fs::create_dir_all(&dir);
    let Some(file) = (1..1000).map(|i| if i == 1 { "My widget".to_string() } else { format!("My widget {i}") }).find(|f| pack::is_free(&dir, f)) else { return };
    if let Err(e) = std::fs::write(dir.join(format!("{file}.lua")), FIRST.replace("My widget", &file).replace("\r\n", "\n").replace('\n', "\r\n")) {
        message_box(&format!("The script could not be written.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
        return;
    }
    place(drawn, &file);
    edit(&file);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_split_after_its_program() {
        assert_eq!(split_command("nvidia-smi --query a,b"), ("nvidia-smi", "--query a,b"));
        assert_eq!(split_command("\"C:\\Program Files\\x.exe\" \"a b\" c"), ("C:\\Program Files\\x.exe", "\"a b\" c"));
        assert_eq!(split_command("ver"), ("ver", ""));
    }

    #[test]
    fn a_command_gives_what_it_prints() {
        assert_eq!(from_command("cmd /c echo hello& echo there").unwrap(), "hello\r\nthere");
        assert!(from_command("cmd /c exit 3").unwrap_err().contains("error 3"));
        assert!(from_command("no-such-program-here x").unwrap_err().contains("did not start"));
    }

    #[test]
    fn rings_and_lines_cover_the_right_pixels() {
        // A quarter from the top to the right.
        let c = |x: f32, y: f32| ring_cover(x, y, 20.0, 6.0, 0.0, 25.0);
        assert_eq!((c(12.0, -12.0), c(-12.0, -12.0), c(12.0, 12.0), c(0.0, 0.0), c(30.0, -30.0)), (1.0, 0.0, 0.0, 0.0, 0.0));
        // Across the top, and all the way round.
        assert_eq!((ring_cover(-1.0, -17.0, 20.0, 6.0, 90.0, 110.0), ring_cover(1.0, -17.0, 20.0, 6.0, 90.0, 110.0), ring_cover(0.0, 17.0, 20.0, 6.0, 90.0, 110.0)), (1.0, 1.0, 0.0));
        assert_eq!(ring_cover(-12.0, 12.0, 20.0, 6.0, 0.0, 100.0), 1.0);
        let l = |x: f32, y: f32| line_cover(x, y, (0.0, 0.0), (10.0, 0.0), 4.0);
        assert_eq!((l(5.0, 1.0), l(5.0, 2.0), l(5.0, 3.0), l(11.0, 0.0), l(14.0, 0.0)), (1.0, 0.5, 0.0, 1.0, 0.0));
        assert_eq!(line_cover(0.0, 0.0, (0.0, 0.0), (0.0, 0.0), 2.0), 1.0);
    }
}

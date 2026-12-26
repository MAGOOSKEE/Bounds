//! Custom widgets: a script in Lua that draws itself, in the `widgets` folder beside the bounds file. Pictures and texts can
//! come with it (see `pack.rs`).
//!
//! A script can draw, read the clock and remember things. Anything else it has to ask for, in lines at its top
//! (`-- needs: internet api.example.com`), and gets only if the user said yes to exactly those lines. The parts of
//! Lua that reach files and programs are not built in (see `vendor/lua`), so `Stage::host` below is the only way out.
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::path::PathBuf;

use crate::pack;

/// What passes between a script and Bounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
}

// ---------------------------------------------------------------- the machine

#[repr(C)]
struct Raw {
    kind: c_int,
    number: f64,
    text: *const u8,
    len: usize,
}

#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn bounds_script_new(prelude: *const u8, len: usize, limit: usize) -> *mut Opaque;
    fn bounds_script_close(s: *mut Opaque);
    fn bounds_script_load(s: *mut Opaque, text: *const u8, len: usize, ctx: *mut c_void, ms: c_uint) -> c_int;
    fn bounds_script_call(s: *mut Opaque, name: *const c_char, args: *const Raw, n: c_int, ctx: *mut c_void, ms: c_uint) -> c_int;
    fn bounds_script_error(s: *const Opaque, len: *mut usize, line: *mut c_int) -> *const u8;
}

/// The most memory one script may use, and how long one run of it may take (in milliseconds).
const MEMORY: usize = 8 << 20;
const LOAD_MS: c_uint = 200;
const CALL_MS: c_uint = 100;
/// The longest script that is read.
pub const LONGEST: u64 = 512 << 10;

/// Why a script stopped.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub line: i32,
    pub text: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.line > 0 { write!(f, "Line {}: {}", self.line, self.text) } else { write!(f, "{}", self.text) }
    }
}

struct Ctx<'a, 'b> {
    stage: &'a mut Stage<'b>,
    /// The texts of the last answer: they are read right after the call returns.
    keep: Vec<Value>,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn bounds_script_host(ctx: *mut c_void, args: *const Raw, n: c_int, out: *mut Raw, room: c_int) -> c_int {
    let ctx = unsafe { &mut *(ctx as *mut Ctx) };
    let mut v: Vec<Value> = (0..n as usize)
        .map(|i| {
            let a = unsafe { &*args.add(i) };
            match a.kind {
                1 => Value::Bool(a.number != 0.0),
                2 => Value::Num(a.number),
                3 => Value::Str(String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(a.text, a.len) }).into_owned()),
                _ => Value::Nil,
            }
        })
        .collect();
    let name = if v.is_empty() { Value::Nil } else { v.remove(0) };
    let r = match name {
        Value::Str(name) => ctx.stage.host(&name, &v),
        _ => Err("?".into()),
    };
    let failed = r.is_err();
    ctx.keep = r.unwrap_or_else(|e| vec![Value::Str(e)]);
    ctx.keep.truncate(room.max(0) as usize);
    for (i, v) in ctx.keep.iter().enumerate() {
        let (kind, number, text) = match v {
            Value::Nil => (0, 0.0, ""),
            Value::Bool(b) => (1, *b as u8 as f64, ""),
            Value::Num(x) => (2, *x, ""),
            Value::Str(s) => (3, 0.0, s.as_str()),
        };
        unsafe { out.add(i).write(Raw { kind, number, text: text.as_ptr(), len: text.len() }) };
    }
    if failed { -1 } else { ctx.keep.len() as c_int }
}

/// One running script. What it keeps in its variables stays from one call to the next.
pub struct Machine(*mut Opaque);

impl Drop for Machine {
    fn drop(&mut self) {
        unsafe { bounds_script_close(self.0) }
    }
}

impl Machine {
    /// Read a script and run it once from top to bottom.
    pub fn load(text: &str, stage: &mut Stage) -> Result<Machine, Fault> {
        const PRELUDE: &str = include_str!("script/prelude.lua");
        let p = unsafe { bounds_script_new(PRELUDE.as_ptr(), PRELUDE.len(), MEMORY) };
        if p.is_null() {
            return Err(Fault { line: 0, text: "There is not enough memory for this widget".into() });
        }
        let m = Machine(p);
        let mut ctx = Ctx { stage, keep: vec![] };
        let r = unsafe { bounds_script_load(m.0, text.as_ptr(), text.len(), &mut ctx as *mut _ as *mut c_void, LOAD_MS) };
        if r == 0 { Ok(m) } else { Err(m.fault()) }
    }

    fn fault(&self) -> Fault {
        let (mut len, mut line) = (0usize, 0);
        let text = unsafe {
            let p = bounds_script_error(self.0, &mut len, &mut line);
            String::from_utf8_lossy(std::slice::from_raw_parts(p, len)).into_owned()
        };
        Fault { line, text }
    }

    fn call(&mut self, name: &std::ffi::CStr, args: &[f64], stage: &mut Stage) -> Result<(), Fault> {
        let raw: Vec<Raw> = args.iter().map(|x| Raw { kind: 2, number: *x, text: "".as_ptr(), len: 0 }).collect();
        let mut ctx = Ctx { stage, keep: vec![] };
        let r = unsafe { bounds_script_call(self.0, name.as_ptr(), raw.as_ptr(), raw.len() as c_int, &mut ctx as *mut _ as *mut c_void, CALL_MS) };
        if r == 1 { Err(self.fault()) } else { Ok(()) }
    }

    /// Have it draw itself; what it drew is then in `stage.shapes`.
    pub fn draw(&mut self, stage: &mut Stage) -> Result<(), Fault> {
        stage.shapes.clear();
        stage.painted = 0.0;
        let (w, h) = stage.size;
        self.call(c"bounds_draw", &[w.round() as f64, h.round() as f64], stage)
    }

    pub fn click(&mut self, x: f64, y: f64, stage: &mut Stage) -> Result<(), Fault> {
        stage.clicking = true;
        let r = self.call(c"bounds_click", &[x.round(), y.round()], stage);
        stage.clicking = false;
        r
    }
}

// ---------------------------------------------------------------- what it draws

/// A colour of the theme, or one of the script's own (0xRRGGBB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Color {
    Text,
    Dim,
    Accent,
    Back,
    Is(u32),
}

/// Everything in pixels at 100% scaling, counted from the top left of the widget.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// `align`: 0 starts at x, 1 has its middle there, 2 ends there. `middle`: y is the middle of the letters, not the top.
    Text { s: String, x: f32, y: f32, size: f32, bold: bool, align: u8, middle: bool, color: Color },
    Rect { x: f32, y: f32, w: f32, h: f32, round: f32, color: Color, edge: Option<Color> },
    Circle { x: f32, y: f32, r: f32, color: Color, edge: Option<Color> },
    /// From and to in percent of the way round, clockwise from the top.
    Ring { x: f32, y: f32, r: f32, thick: f32, from: f32, to: f32, color: Color },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, thick: f32, color: Color },
    /// One of `ICONS`, with its top left corner at x and y.
    Icon { name: &'static str, x: f32, y: f32, size: f32, color: Color, second: Color },
    /// What lies within a line from corner to corner and back to the first.
    Area { corners: Vec<(f32, f32)>, color: Color },
    /// One of the widget's own pictures, so large that it fills this place; what does not fit in is cut off. `round` is the
    /// radius of its corners, `turn` how far it is turned about its middle, in degrees, and `opacity` goes from 0 to 1.
    Picture { name: String, x: f32, y: f32, w: f32, h: f32, round: f32, turn: f32, opacity: f32 },
}

/// The names of the icons a script can draw, sorted. (The pictures are in assets/icons/widgets.)
pub const ICONS: &[&str] = include!(concat!(env!("OUT_DIR"), "/widget_icon_names.rs"));

const MOST_SHAPES: usize = 1000;
const MOST_CORNERS: usize = 500;
/// The widest and highest a picture can be drawn.
const LARGEST_SIDE: f32 = 4000.0;
/// How often a script may paint over its whole widget in one go.
const MOST_LAYERS: f32 = 40.0;

fn color(v: &Value, or: Color) -> Result<Color, String> {
    let Value::Str(s) = v else {
        return if *v == Value::Nil { Ok(or) } else { Err("A colour is written like \"accent\" or \"#FF8800\"".into()) };
    };
    Ok(match s.to_ascii_lowercase().as_str() {
        "text" => Color::Text,
        "dim" => Color::Dim,
        "accent" => Color::Accent,
        "back" => Color::Back,
        "white" => Color::Is(0xFFFFFF),
        "black" => Color::Is(0x000000),
        "red" => Color::Is(0xE5484D),
        "orange" => Color::Is(0xF2913D),
        "yellow" => Color::Is(0xF5CF45),
        "green" => Color::Is(0x46B46E),
        "blue" => Color::Is(0x4A8DF0),
        "purple" => Color::Is(0x9A6BE0),
        "pink" => Color::Is(0xE66AA8),
        t => match t.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()) {
            Some(c) => Color::Is(c),
            None => return Err(format!("There is no colour called \"{s}\". Use text, dim, accent, back, a plain name such as red, or a code such as #FF8800")),
        },
    })
}

fn number(v: Option<&Value>, what: &str) -> Result<f32, String> {
    match v {
        Some(Value::Num(x)) if x.is_finite() => Ok(x.clamp(-20_000.0, 20_000.0) as f32),
        Some(Value::Nil) | None => Err(format!("The number for {what} is missing")),
        _ => Err(format!("{what} has to be a number")),
    }
}

fn number_or(v: Option<&Value>, what: &str, or: f32) -> Result<f32, String> {
    if matches!(v, None | Some(Value::Nil)) { Ok(or) } else { number(v, what) }
}

fn words<'a>(v: Option<&'a Value>, what: &str) -> Result<&'a str, String> {
    match v {
        Some(Value::Str(s)) => Ok(s),
        _ => Err(format!("{what} has to be a text in quotes")),
    }
}

// ---------------------------------------------------------------- days

/// Days since 1 January 1970.
pub fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The day with that number: year, month, day.
pub fn day_of(n: i64) -> (i64, i64, i64) {
    let z = n + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// "10 minutes" in seconds; "never" is 0.
pub fn seconds_of(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_lowercase();
    if s == "never" {
        return Some(0);
    }
    let cut = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let n: u32 = if cut == 0 { 1 } else { s[..cut].parse().ok()? };
    let unit = match s[cut..].trim() {
        "s" | "second" | "seconds" => 1,
        "m" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86_400,
        _ => return None,
    };
    n.checked_mul(unit).filter(|n| (1..=31 * 86_400).contains(n))
}

// ---------------------------------------------------------------- what it must ask for

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Internet,
    Read,
    Write,
    Open,
    Run,
    /// What a program or website plays, and its buttons.
    Playing,
}

/// One `-- needs:` line: what for, and exactly which website, file or command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub kind: Kind,
    pub what: String,
}

const KINDS: [(&str, Kind); 6] = [("internet", Kind::Internet), ("read", Kind::Read), ("write", Kind::Write), ("open", Kind::Open), ("run", Kind::Run), ("playing", Kind::Playing)];
/// The cover of what is playing goes by this and a number, a new one for each cover. (No file can have such a name.)
pub const COVER: &str = "*cover ";
/// The kinds of files a widget can write: none that Windows would run.
const WRITES: [&str; 5] = ["txt", "md", "csv", "json", "log"];

/// The website (with the port, if one is given) a web address goes to. Only plain addresses: nothing that two
/// programs could read in two ways.
fn website(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    if url.len() > 4000 || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\' || c == '"') {
        return None;
    }
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    is_website(host).then(|| host.to_string())
}

fn is_website(host: &str) -> bool {
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && !name.starts_with(['-', '.'])
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
}

/// A path as it is compared: with its %VARIABLES% filled in and backslashes. Either on a drive, or a plain name in
/// the widgets folder. No other computers (Windows would sign in to them), no way up, no hidden streams.
fn plain_path(p: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = p.trim();
    while let Some(i) = rest.find('%') {
        let Some(j) = rest[i + 1..].find('%') else { break };
        out.push_str(&rest[..i]);
        out.push_str(&std::env::var(&rest[i + 1..i + 1 + j]).ok()?);
        rest = &rest[i + j + 2..];
    }
    out.push_str(rest);
    let p = out.replace('/', "\\");
    let on_drive = p.len() > 3 && p.as_bytes()[0].is_ascii_alphabetic() && p.get(1..3) == Some(":\\");
    let inside = if on_drive { &p[3..] } else { p.as_str() };
    let ok = !inside.is_empty() && !inside.starts_with('\\') && !inside.contains([':', '*', '?', '"', '<', '>', '|']) && !inside.chars().any(char::is_control);
    // (Windows drops dots and spaces at the end of a name: "a.txt.." is "a.txt".)
    let parts_ok = inside.trim_end_matches('\\').split('\\').all(|c| !c.is_empty() && !c.ends_with(['.', ' ']));
    (ok && parts_ok).then_some(p)
}

/// What Windows is asked to open: a web address as it stands, a path like the ones to read, and a plain name from the
/// widgets folder if it is there (otherwise it is a program Windows knows, such as `notepad`).
pub fn to_open(what: &str) -> Option<String> {
    if what.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))) {
        return Some(what.to_string());
    }
    let p = plain_path(what)?;
    let here = folder().join(&p);
    let name = !p.contains('\\') && !here.exists();
    Some(if name || p.get(1..3) == Some(":\\") { p } else { here.to_string_lossy().into_owned() })
}

fn may_write(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| WRITES.iter().any(|w| w.eq_ignore_ascii_case(e)))
}

/// Letters nobody sees, some of which make the ones around them stand in another order: the user has to be able to
/// trust what the question says.
pub fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

impl Need {
    /// Read what follows `-- needs:`.
    pub fn parse(s: &str) -> Result<Need, String> {
        let s = s.trim();
        let (word, what) = s.split_once(char::is_whitespace).map_or((s, ""), |(a, b)| (a, b.trim()));
        let Some((_, kind)) = KINDS.iter().find(|k| k.0.eq_ignore_ascii_case(word)) else {
            return Err(format!("This version of Bounds knows no need called \"{word}\" (internet, read, write, open, run, playing)"));
        };
        if *kind == Kind::Playing {
            return if what.is_empty() { Ok(Need { kind: *kind, what: String::new() }) } else { Err("Nothing goes after \"playing\"".into()) };
        }
        if what.is_empty() || what.chars().any(hidden) {
            return Err(format!("After \"{word}\" goes what exactly it is for"));
        }
        if what.chars().count() > 300 {
            return Err(format!("What goes after \"{word}\" can have 300 letters at most"));
        }
        let what = match kind {
            Kind::Internet => {
                let host = what.to_ascii_lowercase();
                if !is_website(&host) {
                    return Err("After \"internet\" goes only the name of the website, like api.example.com".into());
                }
                host
            }
            Kind::Read | Kind::Write => {
                let p = plain_path(what).ok_or("This is not a path a widget can use. Write a whole one like C:\\Lists\\todo.txt, or the name of a file in the widgets folder")?;
                if *kind == Kind::Write && !p.ends_with('\\') && !may_write(&p) {
                    return Err(format!("A widget can write only these kinds of files: {}", WRITES.join(", ")));
                }
                p
            }
            Kind::Open | Kind::Run if what.trim_start_matches('"').starts_with(['\\', '/']) || what.to_ascii_lowercase().starts_with("file:") => {
                return Err("Write a web address, or a whole path that starts with a drive like C:\\".into());
            }
            Kind::Open if to_open(what).is_none() => {
                return Err("Write a web address, a whole path like C:\\Lists\\todo.txt, or the name of a file in the widgets folder (nothing after it)".into());
            }
            _ => what.to_string(),
        };
        Ok(Need { kind: *kind, what })
    }

    /// Whether this line covers `what`.
    fn covers(&self, kind: Kind, what: &str) -> bool {
        if self.kind != kind {
            return false;
        }
        match kind {
            Kind::Internet => website(what).as_deref() == Some(self.what.as_str()),
            Kind::Read | Kind::Write => {
                let Some(p) = plain_path(what).map(|p| p.to_lowercase()) else { return false };
                let mine = self.what.to_lowercase();
                (kind == Kind::Read || may_write(&p)) && (if mine.ends_with('\\') { p.starts_with(&mine) && p.len() > mine.len() } else { p == mine })
            }
            // Of a website all pages below the one that is named; everything else exactly as it stands there.
            Kind::Open => what == self.what || (website(&self.what).is_some() && website(what).is_some() && what.strip_prefix(self.what.as_str()).is_some_and(|r| self.what.ends_with('/') || r.starts_with(['/', '?', '#']))),
            Kind::Run => what == self.what,
            Kind::Playing => true,
        }
    }

    /// As the user is asked about it.
    pub fn describe(&self) -> String {
        let w = &self.what;
        match self.kind {
            Kind::Internet => format!("Get data from the internet, from {w}"),
            Kind::Read if w.ends_with('\\') => format!("Read the files in {w}"),
            Kind::Read => format!("Read the file {w}"),
            Kind::Write if w.ends_with('\\') => format!("Write files in {w}"),
            Kind::Write => format!("Write the file {w}"),
            Kind::Open => format!("Open {w} when you click it"),
            Kind::Run => format!("Run this command: {w}"),
            Kind::Playing => "See what is playing, and pause or skip it when you click".into(),
        }
    }

    fn line(&self) -> String {
        format!("{} {}", KINDS.iter().find(|k| k.1 == self.kind).map_or("", |k| k.0), self.what).trim_end().to_string()
    }
}

/// The user's answers, one for each script: `allow` or `refuse`, its file name, and what it asked for (with tabs between).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answers(Vec<(bool, String, Vec<String>)>);

impl Answers {
    fn path() -> PathBuf {
        crate::model::data_dir().join("widget-permissions.txt")
    }

    pub fn load() -> Answers {
        Answers::parse(&std::fs::read_to_string(Self::path()).unwrap_or_default())
    }

    fn parse(s: &str) -> Answers {
        Answers(
            s.lines()
                .filter_map(|l| {
                    let mut p = l.split('\t');
                    let yes = match p.next()? {
                        "allow" => true,
                        "refuse" => false,
                        _ => return None,
                    };
                    Some((yes, p.next()?.to_string(), p.map(String::from).collect()))
                })
                .collect(),
        )
    }

    fn text(&self) -> String {
        self.0.iter().map(|(yes, file, needs)| format!("{}\t{file}\t{}\r\n", if *yes { "allow" } else { "refuse" }, needs.join("\t"))).collect()
    }

    /// The answer for a script, if the user was asked about all it needs now. A new need is a new question.
    pub fn of(&self, file: &str, needs: &[Need]) -> Option<bool> {
        let (yes, _, asked) = self.0.iter().find(|a| a.1.eq_ignore_ascii_case(file))?;
        needs.iter().all(|n| asked.contains(&n.line())).then_some(*yes)
    }

    fn set(&mut self, file: &str, needs: &[Need], yes: bool) {
        self.0.retain(|a| !a.1.eq_ignore_ascii_case(file));
        self.0.push((yes, file.to_string(), needs.iter().map(Need::line).collect()));
    }

    pub fn answer(file: &str, needs: &[Need], yes: bool) -> std::io::Result<()> {
        let mut a = Answers::load();
        a.set(file, needs, yes);
        a.save()
    }

    /// Another script comes under this name: what the last one was allowed is not for it.
    pub fn forget(file: &str) -> std::io::Result<()> {
        let mut a = Answers::load();
        let n = a.0.len();
        a.0.retain(|x| !x.1.eq_ignore_ascii_case(file));
        if a.0.len() == n { Ok(()) } else { a.save() }
    }

    fn save(&self) -> std::io::Result<()> {
        let p = Self::path();
        let new = p.with_extension("new");
        std::fs::write(&new, self.text()).and_then(|_| std::fs::rename(&new, &p))
    }
}

// ---------------------------------------------------------------- the lines at its top

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub name: String,
    /// One of `ICONS` for the list of widgets, or nothing.
    pub icon: &'static str,
    /// The size of a new one, at 100% scaling.
    pub size: (i32, i32),
    /// How often it is drawn again, in seconds (0: only when something happens).
    pub every: u32,
    pub needs: Vec<Need>,
    /// What the user can turn on and off in the widget's menu, and whether it is on at first.
    pub options: Vec<(String, bool)>,
}

impl Default for Header {
    fn default() -> Self {
        Header { name: String::new(), icon: "", size: (260, 150), every: 60, needs: vec![], options: vec![] }
    }
}

impl Header {
    /// Read the comment lines a script begins with. (What could be read is returned with an error too, for menus.)
    pub fn parse(text: &str) -> (Header, Option<Fault>) {
        let mut h = Header::default();
        let mut fault = None;
        for (i, l) in text.lines().enumerate() {
            let l = l.trim_start_matches('\u{feff}').trim();
            if l.is_empty() {
                continue;
            }
            let Some(l) = l.strip_prefix("--") else { break };
            let Some((key, v)) = l.split_once(':') else { continue };
            let v = v.trim();
            let mut wrong = |t: String| {
                fault.get_or_insert(Fault { line: i as i32 + 1, text: t });
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "name" => h.name = v.chars().filter(|c| !hidden(*c)).take(60).collect(),
                // (One that is not there is no fault: it may be known to a newer version.)
                "icon" => h.icon = ICONS.binary_search(&v).map_or("", |i| ICONS[i]),
                "size" => match v.to_ascii_lowercase().split_once('x').and_then(|(a, b)| Some((a.trim().parse::<i32>().ok()?, b.trim().parse::<i32>().ok()?))) {
                    Some((a, b)) => h.size = (a.clamp(120, 2000), b.clamp(80, 2000)),
                    None => wrong("The size is written like 260 x 150".into()),
                },
                "every" => match seconds_of(v) {
                    Some(n) => h.every = n,
                    None => wrong("How often is written like 1 second, 10 minutes, 1 hour or never".into()),
                },
                "needs" => match Need::parse(v) {
                    Ok(n) if h.needs.len() < 10 => h.needs.push(n),
                    Ok(_) => wrong("A widget can ask for 10 things at most".into()),
                    Err(e) => wrong(e),
                },
                "option" => {
                    // ("Seconds, off": a comma may stand in the name too.)
                    let (name, on) = match v.rsplit_once(',').map(|(n, on)| (n, on.trim().to_ascii_lowercase())) {
                        Some((n, on)) if on == "on" || on == "off" => (n.trim(), on == "on"),
                        _ => (v, true),
                    };
                    if name.is_empty() || name.chars().count() > 40 || name.chars().any(hidden) {
                        wrong("After \"option\" goes a name of up to 40 letters, and off if it is off at first: Seconds, off".into());
                    } else if h.option(name).is_some() {
                        wrong(format!("There are two options called \"{name}\""));
                    } else if h.options.len() >= 10 {
                        wrong("A widget can have 10 options at most".into());
                    } else {
                        h.options.push((name.to_string(), on));
                    }
                }
                _ => {}
            }
        }
        (h, fault)
    }

    /// The option of this name, and whether it is on at first.
    fn option(&self, name: &str) -> Option<&(String, bool)> {
        self.options.iter().find(|o| o.0.to_lowercase() == name.to_lowercase())
    }

    /// Whether the user has it on.
    pub fn is_on(&self, name: &str, memory: &Memory) -> Option<bool> {
        let (name, usual) = self.option(name)?;
        Some(if let Some(Value::Bool(on)) = memory.map.get(&format!("{OPTION}{name}")) { *on } else { *usual })
    }

    /// Turn it on or off. (Only what differs from the script is kept.)
    pub fn switch(&self, name: &str, memory: &mut Memory) {
        if let (Some((name, usual)), Some(on)) = (self.option(name), self.is_on(name, memory)) {
            let _ = memory.set(&format!("{OPTION}{name}"), &if on != *usual { Value::Nil } else { Value::Bool(!on) });
        }
    }
}

/// The user's choices are among what the widget remembers, under this and the name of the option.
const OPTION: &str = "*option ";

/// Where the scripts are.
pub fn folder() -> PathBuf {
    crate::model::data_dir().join("widgets")
}

/// Whether this can be the name of a script (without its `.lua`): the bounds file is no way to reach other files.
pub fn is_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 120 && !s.starts_with('.') && !s.ends_with(['.', ' ']) && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\t']) && !s.chars().any(char::is_control)
}

/// A script's text, whichever program wrote it.
pub fn read_script(file: &str) -> Option<String> {
    pack::Source::open(&folder(), file)?.script()
}

/// The widgets in the folder: the name of the file (without its ending) and what the top of the script says.
pub fn list() -> Vec<(String, Header)> {
    let mut v: Vec<(String, Header)> = pack::all(&folder())
        .into_iter()
        .filter_map(|file| {
            let mut h = Header::parse(&read_script(&file)?).0;
            if h.name.is_empty() {
                h.name = file.clone();
            }
            Some((file, h))
        })
        .collect();
    v.sort_by_key(|(_, h)| h.name.to_lowercase());
    v
}

/// What stands after `custom` in the bounds file: a number for this one widget, and its script's file name.
pub fn parts(widget: &str) -> Option<(&str, &str)> {
    let (id, file) = widget.strip_prefix("custom ")?.split_once(' ')?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) && is_name(file)).then_some((id, file))
}

// ---------------------------------------------------------------- what it remembers

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub map: BTreeMap<String, Value>,
    pub changed: bool,
}

const MOST_KEPT: usize = 256 << 10;

impl Memory {
    pub fn parse(s: &str) -> Memory {
        let plain = |s: &str| {
            let mut out = String::new();
            let mut it = s.chars();
            while let Some(c) = it.next() {
                out.push(if c != '\\' {
                    c
                } else {
                    match it.next() {
                        Some('n') => '\n',
                        Some('r') => '\r',
                        Some('e') => '=',
                        Some(c) => c,
                        None => '\\',
                    }
                });
            }
            out
        };
        let map = s
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once('=')?;
                let (kind, v) = v.split_at_checked(1)?;
                let v = match kind {
                    "n" => Value::Num(v.parse().ok()?),
                    "b" => Value::Bool(v == "1"),
                    "t" => Value::Str(plain(v)),
                    _ => return None,
                };
                Some((plain(k), v))
            })
            .collect();
        Memory { map, changed: false }
    }

    pub fn text(&self) -> String {
        let safe = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('=', "\\e");
        self.map
            .iter()
            .filter_map(|(k, v)| {
                let v = match v {
                    Value::Num(n) => format!("n{n}"),
                    Value::Bool(b) => format!("b{}", *b as u8),
                    Value::Str(s) => format!("t{}", safe(s)),
                    Value::Nil => return None,
                };
                Some(format!("{}={v}\n", safe(k)))
            })
            .collect()
    }

    fn set(&mut self, key: &str, v: &Value) -> Result<(), String> {
        let size = |v: &Value| if let Value::Str(s) = v { s.len() } else { 8 };
        if self.map.get(key).unwrap_or(&Value::Nil) == v {
            return Ok(());
        }
        let others: usize = self.map.iter().filter(|(k, _)| *k != key).map(|(k, v)| k.len() + size(v)).sum();
        if key.len() > 200 || others + key.len() + size(v) > MOST_KEPT {
            return Err("This is more than a widget can remember".into());
        }
        if *v == Value::Nil {
            self.map.remove(key);
        } else {
            self.map.insert(key.to_string(), v.clone());
        }
        self.changed = true;
        Ok(())
    }
}

// ---------------------------------------------------------------- the stage

/// The date and time where the user is. Weekdays count from 1, Monday.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl Moment {
    pub fn day_number(&self) -> i64 {
        day_number(self.year, self.month, self.day)
    }
    /// Seconds since 1970, by the clock on the wall.
    pub fn seconds(&self) -> i64 {
        self.day_number() * 86_400 + self.hour * 3600 + self.minute * 60 + self.second
    }
}

/// What the program itself does for a script. Nothing here is reached before `Stage::host` has checked it.
pub trait World {
    fn now(&mut self) -> Moment;
    /// What the clock shows in another time zone, by Windows' name for it. None: there is no such zone.
    fn now_in(&mut self, zone: &str) -> Option<Moment>;
    /// An hour and minute as Windows writes them (None: the time now).
    fn time_text(&mut self, at: Option<(i64, i64)>) -> String;
    fn date_text(&mut self, format: &str, day: (i64, i64, i64)) -> String;
    /// The lines of the theme's paper: where the first one is, and how far apart they are.
    fn paper(&mut self) -> Option<(f32, f32)>;
    /// Processor, memory (percent, GB used, GB in all), disk (percent, GB free, GB in all), battery, charging, hours since the start.
    fn system(&mut self) -> Vec<Value>;
    /// How much comes in from the network and goes out, in KB a second.
    fn network(&mut self) -> (f64, f64);
    fn width(&mut self, text: &str, size: f32, bold: bool) -> f32;
    /// What a website, command or file gave last. It is asked again in the background once that is `every` seconds
    /// old (or now, for a click), and the widget is drawn again when something new has come.
    fn get(&mut self, kind: Kind, what: &str, every: u32, at_once: bool) -> Result<Option<String>, String>;
    fn write(&mut self, path: &str, text: &str) -> Result<(), String>;
    fn open(&mut self, what: &str);
    /// The names of the widget's own pictures.
    fn pictures(&mut self) -> Vec<String>;
    /// How wide and high one of them is, or a cover.
    fn picture(&mut self, name: &str) -> Result<(f32, f32), String>;
    /// One of the widget's own texts.
    fn included(&mut self, name: &str) -> Result<String, String>;
    /// What is playing, if anything is: title, artist, album, whether it is on, whether it can go back, be paused and go to
    /// the next one, the name of its cover, how far it is and how long it takes (in seconds).
    fn playing(&mut self) -> Option<Vec<Value>>;
    /// Go back (0), pause or go on (1), or play the next one (2).
    fn player(&mut self, button: usize);
}

pub struct Stage<'a> {
    pub world: &'a mut dyn World,
    head: &'a Header,
    pub allowed: bool,
    pub memory: &'a mut Memory,
    pub size: (f32, f32),
    pub shapes: Vec<Shape>,
    pub said: Vec<String>,
    clicking: bool,
    painted: f32,
}

impl<'a> Stage<'a> {
    pub fn new(world: &'a mut dyn World, head: &'a Header, allowed: bool, memory: &'a mut Memory, size: (f32, f32)) -> Stage<'a> {
        Stage { world, head, allowed, memory, size, shapes: vec![], said: vec![], clicking: false, painted: 0.0 }
    }

    fn add(&mut self, s: Shape, w: f32, h: f32) -> Result<Vec<Value>, String> {
        let whole = (self.size.0 * self.size.1).max(1.0);
        self.painted += (w.abs().min(self.size.0) * h.abs().min(self.size.1) / whole).max(0.0);
        if self.shapes.len() >= MOST_SHAPES || self.painted > MOST_LAYERS {
            return Err("This draws too much for one widget".into());
        }
        self.shapes.push(s);
        Ok(vec![])
    }

    /// Ok(true): go on. Ok(false): the user said no. An error: the script never asked.
    fn may(&self, kind: Kind, what: &str) -> Result<bool, String> {
        let word = KINDS.iter().find(|k| k.1 == kind).map_or("", |k| k.0);
        let ask = match kind {
            Kind::Internet => website(what).ok_or(format!("\"{what}\" is not a web address a widget can use"))?,
            _ => what.to_string(),
        };
        if !self.head.needs.iter().any(|n| n.covers(kind, what)) {
            // (Say what is wrong with it, if it could not be asked for at all.)
            Need::parse(&format!("{word} {ask}"))?;
            return Err(format!("The script has to ask for this first, with this line at its top:\n-- needs: {}", format!("{word} {ask}").trim_end()));
        }
        Ok(self.allowed)
    }

    fn host(&mut self, name: &str, v: &[Value]) -> Result<Vec<Value>, String> {
        let nil = Value::Nil;
        let at = |i: usize| v.get(i);
        let any = |i: usize| v.get(i).unwrap_or(&nil);
        let n = |i: usize, what: &str| number(v.get(i), what);
        let refused = || Ok(vec![Value::Nil, Value::Str("not allowed".into())]);
        let one = |x: f64| Ok(vec![Value::Num(x)]);
        let edge = |i: usize| if *any(i) == Value::Nil { Ok(None) } else { color(any(i), Color::Text).map(Some) };
        match name {
            "text" => {
                let mut s: String = words(at(0), "What to write")?.chars().map(|c| if c.is_control() { ' ' } else { c }).take(2000).collect();
                let (x, y) = (n(1, "x")?, n(2, "y")?);
                let mut size = number_or(at(3), "size", 14.0)?.clamp(4.0, 600.0);
                let bold = *any(4) == Value::Bool(true);
                let color = color(any(5), Color::Text)?;
                let align = match any(6) {
                    Value::Nil => 0,
                    Value::Str(a) if a == "left" => 0,
                    Value::Str(a) if a == "center" || a == "centre" => 1,
                    Value::Str(a) if a == "right" => 2,
                    _ => return Err("align is \"left\", \"center\" or \"right\"".into()),
                };
                let middle = *any(7) == Value::Bool(true);
                let mut w = self.world.width(&s, size, bold);
                if *any(8) != Value::Nil {
                    let room = n(8, "fit")?.max(1.0);
                    // (More than once: letters come in whole pixels, so the first try can be a little too large.)
                    for _ in 0..6 {
                        if w <= room || size <= 4.0 {
                            break;
                        }
                        size = (size * room / w).min(size - 0.3).max(4.0);
                        w = self.world.width(&s, size, bold);
                    }
                }
                if *any(9) != Value::Nil {
                    let room = n(9, "cut")?.max(1.0);
                    if w > room {
                        let all: Vec<char> = s.chars().collect();
                        let first = |n: usize| all[..n].iter().collect::<String>().trim_end().to_string() + "\u{2026}";
                        let (mut fits, mut over) = (0, all.len());
                        while fits + 1 < over {
                            let half = (fits + over) / 2;
                            if self.world.width(&first(half), size, bold) <= room { fits = half } else { over = half }
                        }
                        s = first(fits);
                        w = self.world.width(&s, size, bold);
                    }
                }
                self.add(Shape::Text { s, x, y, size, bold, align, middle, color }, w, size)?;
                one(w as f64)
            }
            "text_width" => {
                let s = words(at(0), "What to measure")?;
                one(self.world.width(s, number_or(at(1), "size", 14.0)?.clamp(4.0, 600.0), *any(2) == Value::Bool(true)) as f64)
            }
            "rect" => {
                let (x, y, w, h) = (n(0, "x")?, n(1, "y")?, n(2, "the width")?, n(3, "the height")?);
                let (round, color, edge) = (number_or(at(4), "round", 0.0)?.max(0.0), color(any(5), Color::Accent)?, edge(6)?);
                if w <= 0.0 || h <= 0.0 { Ok(vec![]) } else { self.add(Shape::Rect { x, y, w, h, round, color, edge }, w, h) }
            }
            "circle" => {
                let (x, y, r) = (n(0, "x")?, n(1, "y")?, n(2, "the radius")?);
                let (color, edge) = (color(any(3), Color::Accent)?, edge(4)?);
                if r <= 0.0 { Ok(vec![]) } else { self.add(Shape::Circle { x, y, r, color, edge }, 2.0 * r, 2.0 * r) }
            }
            "ring" => {
                let (x, y, r) = (n(0, "x")?, n(1, "y")?, n(2, "the radius")?);
                let thick = number_or(at(3), "thick", 6.0)?.clamp(0.0, r.max(0.0));
                let (from, to) = (number_or(at(4), "from", 0.0)?, number_or(at(5), "to", 100.0)?);
                let color = color(any(6), Color::Accent)?;
                if r <= 0.0 || thick <= 0.0 || to <= from { Ok(vec![]) } else { self.add(Shape::Ring { x, y, r, thick, from, to: to.min(from + 100.0), color }, 2.0 * r, 2.0 * r) }
            }
            "line" => {
                let (x1, y1, x2, y2) = (n(0, "x1")?, n(1, "y1")?, n(2, "x2")?, n(3, "y2")?);
                let thick = number_or(at(4), "thick", 1.0)?.clamp(0.0, 200.0);
                let color = color(any(5), Color::Text)?;
                self.add(Shape::Line { x1, y1, x2, y2, thick, color }, (x2 - x1).abs() + thick, (y2 - y1).abs() + thick)
            }
            "bar" => {
                let (x, y, w, h) = (n(0, "x")?, n(1, "y")?, n(2, "the width")?, n(3, "the height")?);
                let pct = n(4, "the percentage")?.clamp(0.0, 100.0);
                let (full, back) = (color(any(5), Color::Accent)?, color(any(6), Color::Back)?);
                if w <= 0.0 || h <= 0.0 {
                    return Ok(vec![]);
                }
                let round = h.min(w) / 2.0;
                self.add(Shape::Rect { x, y, w, h, round, color: back, edge: None }, w, h)?;
                let part = (w * pct / 100.0).max(h.min(w));
                if pct > 0.0 { self.add(Shape::Rect { x, y, w: part, h, round, color: full, edge: None }, part, h) } else { Ok(vec![]) }
            }
            "icon" => {
                let name = words(at(0), "The name of the icon")?;
                let Ok(i) = ICONS.binary_search(&name) else {
                    return Err(format!("There is no icon called \"{name}\". The wiki shows them all"));
                };
                let (x, y, size) = (n(1, "x")?, n(2, "y")?, number_or(at(3), "the size", 24.0)?.clamp(0.0, 600.0));
                let first = color(any(4), Color::Text)?;
                let second = color(any(5), first)?;
                if size < 1.0 { Ok(vec![]) } else { self.add(Shape::Icon { name: ICONS[i], x, y, size, color: first, second }, size, size) }
            }
            "shape" => {
                let places: Option<Vec<f32>> = words(at(0), "The corners")?.split_ascii_whitespace().map(|s| s.parse().ok().filter(|n: &f32| n.is_finite()).map(|n| n.clamp(-20_000.0, 20_000.0))).collect();
                let places = places.filter(|p| p.len() % 2 == 0).ok_or("The corners of a shape are numbers, two for each: { x1, y1, x2, y2, x3, y3 }")?;
                if places.len() > 2 * MOST_CORNERS {
                    return Err(format!("A shape can have {MOST_CORNERS} corners at most"));
                }
                let color = color(any(1), Color::Accent)?;
                let corners: Vec<(f32, f32)> = places.chunks(2).map(|c| (c[0], c[1])).collect();
                if corners.len() < 3 {
                    return Ok(vec![]);
                }
                let long = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max) - corners.iter().map(f).fold(f32::MAX, f32::min);
                let (w, h) = (long(|c| c.0), long(|c| c.1));
                self.add(Shape::Area { corners, color }, w, h)
            }
            "picture" => {
                let name = words(at(0), "The name of the picture")?;
                let (x, y) = (number_or(at(1), "x", 0.0)?, number_or(at(2), "y", 0.0)?);
                let cover = name.starts_with(COVER);
                let (pw, ph) = match if cover && !self.may(Kind::Playing, "")? { Err(String::new()) } else { self.world.picture(name) } {
                    Ok(size) => size,
                    // (Something else is playing by now.)
                    Err(_) if cover => return Ok(vec![Value::Num(0.0), Value::Num(0.0)]),
                    Err(e) => return Err(e),
                };
                // Its place: as large as asked for, or in proportion if only one side is given.
                let (w, h) = match (any(3), any(4)) {
                    (Value::Nil, Value::Nil) => (pw, ph),
                    (Value::Nil, _) => (n(4, "the height")? * pw / ph, n(4, "the height")?),
                    (_, Value::Nil) => (n(3, "the width")?, n(3, "the width")? * ph / pw),
                    _ => (n(3, "the width")?, n(4, "the height")?),
                };
                let fill = *any(5) == Value::Bool(true);
                let (round, turn) = (number_or(at(6), "round", 0.0)?.max(0.0), number_or(at(7), "turn", 0.0)? % 360.0);
                let opacity = number_or(at(8), "opacity", 100.0)?.clamp(0.0, 100.0) / 100.0;
                if w < 1.0 || h < 1.0 {
                    return Ok(vec![Value::Num(0.0), Value::Num(0.0)]);
                }
                // All of it in the middle of that place, or the place filled and the rest of the picture cut off.
                let k = (w / pw).min(h / ph);
                let (nw, nh) = if fill { (w, h) } else { (pw * k, ph * k) };
                if nw > LARGEST_SIDE || nh > LARGEST_SIDE {
                    return Err(format!("A picture can be drawn {LARGEST_SIDE} wide and high at most"));
                }
                if opacity > 0.0 {
                    self.add(Shape::Picture { name: name.into(), x: x + (w - nw) / 2.0, y: y + (h - nh) / 2.0, w: nw, h: nh, round, turn, opacity }, nw, nh)?;
                }
                Ok(vec![Value::Num(nw as f64), Value::Num(nh as f64)])
            }
            "picture_size" => {
                let name = words(at(0), "The name of the picture")?;
                if name.starts_with(COVER) && !self.may(Kind::Playing, "")? {
                    return refused();
                }
                Ok(match self.world.picture(name) {
                    Ok((w, h)) => vec![Value::Num(w as f64), Value::Num(h as f64)],
                    Err(e) => vec![Value::Nil, Value::Str(e)],
                })
            }
            // (No name has the end of a line in it.)
            "pictures" => Ok(vec![Value::Str(self.world.pictures().iter().take(1000).map(|n| format!("{n}\n")).collect())]),
            "included" => Ok(match self.world.included(words(at(0), "The name of the text")?) {
                Ok(s) => vec![Value::Str(s)],
                Err(e) => vec![Value::Nil, Value::Str(e)],
            }),
            "now" => {
                let m = match any(0) {
                    Value::Nil => self.world.now(),
                    _ => match self.world.now_in(words(at(0), "The time zone")?) {
                        Some(m) => m,
                        None => return Ok(vec![Value::Nil]),
                    },
                };
                let day = m.day_number();
                Ok([m.year, m.month, m.day, m.hour, m.minute, m.second, (day + 3).rem_euclid(7) + 1, day - day_number(m.year, 1, 1) + 1].map(|x| Value::Num(x as f64)).to_vec())
            }
            "days" => {
                if *any(0) == Value::Nil {
                    return one(self.world.now().day_number() as f64);
                }
                let (y, m, d) = (n(0, "the year")? as i64, n(1, "the month")? as i64, n(2, "the day")? as i64);
                if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
                    return Err("A day is written days(year, month, day)".into());
                }
                one(day_number(y, m, d) as f64)
            }
            "seconds" => one(self.world.now().seconds() as f64),
            "time_text" => {
                let at = if *any(0) == Value::Nil { None } else { Some((n(0, "the hour")?.clamp(0.0, 23.0) as i64, number_or(at(1), "the minute", 0.0)?.clamp(0.0, 59.0) as i64)) };
                Ok(vec![Value::Str(self.world.time_text(at))])
            }
            "date_text" => {
                let format = if *any(0) == Value::Nil { "dddd, d MMMM" } else { words(at(0), "The form of the date")? };
                let day = match any(1) {
                    Value::Num(d) if d.is_finite() => (*d as i64).clamp(-134_000, 2_900_000), // (what Windows can write: 1601 to 9999)
                    _ => self.world.now().day_number(),
                };
                Ok(vec![Value::Str(self.world.date_text(format, day_of(day)))])
            }
            "paper" => Ok(match self.world.paper().filter(|p| p.1 >= 4.0) {
                Some((mut first, apart)) => {
                    // The first one with room for a line of text above it.
                    while first < apart * 0.75 {
                        first += apart;
                    }
                    vec![Value::Num(first as f64), Value::Num(apart as f64)]
                }
                None => vec![Value::Nil],
            }),
            "system" => Ok(self.world.system()),
            "network" => {
                let (down, up) = self.world.network();
                Ok(vec![Value::Num(down), Value::Num(up)])
            }
            "remember" => self.memory.set(words(at(0), "The name")?, any(1)).map(|_| vec![]),
            "recall" => Ok(vec![self.memory.map.get(words(at(0), "The name")?).cloned().unwrap_or(Value::Nil)]),
            "option" => {
                let name = words(at(0), "The name of the option")?;
                let on = self.head.is_on(name, self.memory).ok_or_else(|| format!("The script has to offer this first, with this line at its top:\n-- option: {name}"))?;
                Ok(vec![Value::Bool(on)])
            }
            "print" => {
                self.said.push(words(at(0), "What to print")?.chars().take(300).collect());
                let n = self.said.len().saturating_sub(30);
                self.said.drain(..n);
                Ok(vec![])
            }
            "allowed" => Ok(vec![Value::Bool(self.allowed || self.head.needs.is_empty())]),
            "fetch" | "run" | "read" => {
                let (kind, what, usual, least) = match name {
                    "fetch" => (Kind::Internet, words(at(0), "The web address")?, 900, 60),
                    "run" => (Kind::Run, words(at(0), "The command")?, 60, 5),
                    _ => (Kind::Read, words(at(0), "The path")?, 2, 2),
                };
                let every = match any(1) {
                    Value::Nil => usual,
                    Value::Num(s) if *s >= 1.0 => s.min(2e6) as u32,
                    Value::Str(s) => seconds_of(s).filter(|n| *n > 0).ok_or("every is written like \"10 minutes\"")?,
                    _ => return Err("every is written like \"10 minutes\"".into()),
                };
                if !self.may(kind, what)? {
                    return refused();
                }
                let what = if kind == Kind::Read { plain_path(what).unwrap_or_default() } else { what.to_string() };
                Ok(match self.world.get(kind, &what, every.max(least), self.clicking) {
                    Ok(Some(s)) => vec![Value::Str(s)],
                    Ok(None) => vec![Value::Nil, Value::Str("loading".into())],
                    Err(e) => vec![Value::Nil, Value::Str(e)],
                })
            }
            "write" => {
                let (path, text) = (words(at(0), "The path")?, words(at(1), "What to write")?);
                if !self.may(Kind::Write, path)? {
                    return refused();
                }
                Ok(match self.world.write(&plain_path(path).unwrap_or_default(), text) {
                    Ok(()) => vec![Value::Bool(true)],
                    Err(e) => vec![Value::Nil, Value::Str(e)],
                })
            }
            "open" => {
                let what = words(at(0), "What to open")?;
                if !self.may(Kind::Open, what)? {
                    return refused();
                }
                if !self.clicking {
                    return Err("open works only in the function click: nothing opens by itself".into());
                }
                self.world.open(what);
                Ok(vec![Value::Bool(true)])
            }
            "playing" => {
                if !self.may(Kind::Playing, "")? {
                    return refused();
                }
                Ok(self.world.playing().unwrap_or_else(|| vec![Value::Nil, Value::Str("nothing".into())]))
            }
            "player" => {
                let button = match words(at(0), "What to do")? {
                    "back" => 0,
                    "pause" => 1,
                    "next" => 2,
                    _ => return Err("player takes \"back\", \"pause\" or \"next\"".into()),
                };
                if !self.may(Kind::Playing, "")? {
                    return refused();
                }
                if !self.clicking {
                    return Err("player works only in the function click".into());
                }
                self.world.player(button);
                Ok(vec![Value::Bool(true)])
            }
            _ => Err(format!("Bounds knows nothing called {name}")),
        }
    }
}

#[cfg(test)]
mod tests;

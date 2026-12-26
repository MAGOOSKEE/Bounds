use super::*;
use std::time::Instant;

/// A made-up PC on Friday 25 December 2026, 17:21:30, which notes what it is asked to do.
#[derive(Default)]
struct Pc {
    did: Vec<String>,
    answers: Vec<(&'static str, &'static str)>,
}

impl World for Pc {
    fn now(&mut self) -> Moment {
        Moment { year: 2026, month: 12, day: 25, hour: 17, minute: 21, second: 30 }
    }
    fn now_in(&mut self, zone: &str) -> Option<Moment> {
        let hour = match zone {
            "UTC" => 6,
            z if z.ends_with("Time") => 23,
            _ => return None,
        };
        Some(Moment { hour, ..self.now() })
    }
    fn time_text(&mut self, at: Option<(i64, i64)>) -> String {
        let (h, m) = at.unwrap_or((17, 21));
        format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" })
    }
    fn network(&mut self) -> (f64, f64) {
        (1234.5, 56.7)
    }
    fn date_text(&mut self, format: &str, day: (i64, i64, i64)) -> String {
        // About as long as the real thing, for the test that looks whether texts fit.
        match format {
            "ddd" => "Wed".into(),
            _ => format!("{format} {}-{}-{}", day.0, day.1, day.2),
        }
    }
    /// Ruled paper, as long as there is something to read.
    fn paper(&mut self) -> Option<(f32, f32)> {
        (!self.answers.is_empty()).then_some((3.0, 22.0))
    }
    fn system(&mut self) -> Vec<Value> {
        vec![Value::Num(7.0), Value::Num(40.0), Value::Num(6.4), Value::Num(16.0), Value::Num(55.0), Value::Num(200.0), Value::Num(476.0), Value::Nil, Value::Bool(false), Value::Num(3.5)]
    }
    fn width(&mut self, text: &str, size: f32, _bold: bool) -> f32 {
        text.chars().count() as f32 * size * 0.55
    }
    fn get(&mut self, kind: Kind, what: &str, every: u32, at_once: bool) -> Result<Option<String>, String> {
        self.did.push(format!("{kind:?} {what} {every}{}", if at_once { " now" } else { "" }));
        Ok(self.answers.iter().find(|a| what.contains(a.0)).map(|a| a.1.to_string()))
    }
    fn write(&mut self, path: &str, text: &str) -> Result<(), String> {
        self.did.push(format!("write {path}: {text}"));
        Ok(())
    }
    fn open(&mut self, what: &str) {
        self.did.push(format!("open {what}"));
    }
    /// Two pictures and a text, as long as there is something to read.
    fn pictures(&mut self) -> Vec<String> {
        if self.answers.is_empty() { vec![] } else { vec!["beach.jpg".into(), "cat.png".into()] }
    }
    fn picture(&mut self, name: &str) -> Result<(f32, f32), String> {
        if name.starts_with(COVER) {
            return if name == "*cover 7" { Ok((512.0, 512.0)) } else { Err("gone".into()) };
        }
        if is_name(name) && name != "none.png" { Ok((400.0, 300.0)) } else { Err(format!("This widget has no picture called \"{name}\"")) }
    }
    fn included(&mut self, name: &str) -> Result<String, String> {
        if name == "none.txt" { Err("none".into()) } else { Ok("One\nTwo\nThree".into()) }
    }
    /// A song that says everything, a stream that says next to nothing, or nothing.
    fn playing(&mut self) -> Option<Vec<Value>> {
        let words = |s: &str| Value::Str(s.into());
        match self.answers.iter().find(|a| a.0 == "playing")?.1 {
            "song" => Some(vec![words("A song with a name that is far too long for any widget there is"), words("Somebody and the Others"), words("Album"), Value::Bool(true), Value::Bool(false), Value::Bool(true), Value::Bool(true), words("*cover 7"), Value::Num(83.4), Value::Num(3725.0)]),
            _ => Some(vec![words("Radio"), words(""), words(""), Value::Bool(false), Value::Bool(false), Value::Bool(false), Value::Bool(false), Value::Nil, Value::Nil, Value::Nil]),
        }
    }
    fn player(&mut self, button: usize) {
        self.did.push(format!("player {button}"));
    }
}

struct Run {
    pc: Pc,
    memory: Memory,
    shapes: Vec<Shape>,
    said: Vec<String>,
    result: Result<(), Fault>,
}

/// Load a script, draw it, click it in the middle and draw it again.
fn run_as(text: &str, allowed: bool, answers: &[(&'static str, &'static str)], size: (f32, f32)) -> Run {
    let (h, fault) = Header::parse(text);
    let (mut pc, mut memory) = (Pc { answers: answers.to_vec(), ..Default::default() }, Memory::default());
    if let Some(f) = fault {
        return Run { pc, memory, shapes: vec![], said: vec![], result: Err(f) };
    }
    let mut stage = Stage::new(&mut pc, &h, allowed, &mut memory, size);
    let result = Machine::load(text, &mut stage).and_then(|mut m| {
        m.draw(&mut stage)?;
        m.click(size.0 as f64 / 2.0, size.1 as f64 / 2.0, &mut stage)?;
        m.draw(&mut stage)
    });
    let (shapes, said) = (stage.shapes, stage.said);
    Run { pc, memory, shapes, said, result }
}

fn run(text: &str) -> Run {
    run_as(text, true, &[], (240.0, 130.0))
}

/// What a line of script prints.
fn prints(line: &str) -> String {
    let r = run(&format!("function draw() end\n{line}"));
    r.result.map(|_| r.said.join("|")).unwrap_or_else(|f| f.to_string())
}

fn fails(text: &str) -> String {
    run(text).result.err().map(|f| f.to_string()).unwrap_or_else(|| "it ran".into())
}

#[test]
fn a_script_draws_and_keeps_its_variables() {
    let r = run("n = 0\nfunction draw() n = n + 1 text('drawn '..n, width / 2, 10, { size = 20, align = 'center', color = 'accent' }) end");
    assert_eq!(r.result, Ok(()));
    assert_eq!(r.shapes, [Shape::Text { s: "drawn 2".into(), x: 120.0, y: 10.0, size: 20.0, bold: false, align: 1, middle: false, color: Color::Accent }]);
    // A text that is too wide is made smaller.
    let r = run("function draw() text(('x'):rep(100), 0, 0, { fit = width }) end");
    assert!(matches!(&r.shapes[0], Shape::Text { size, .. } if *size < 5.0), "{:?}", r.shapes);
    // Both spellings of colour, and nothing for a bar at 0.
    let r = run("function draw() rect(0, 0, 9, 9, { colour = '#ff8800' }) bar(0, 20, 100, 6, 0) ring(50, 50, 20, { from = 0, to = 25 }) end");
    assert!(matches!(r.shapes[0], Shape::Rect { color: Color::Is(0xFF8800), .. }) && r.shapes.len() == 3, "{:?}", r.shapes);
}

#[test]
fn errors_name_the_line_of_the_script() {
    assert_eq!(fails("function draw()\n  text('a', 1)\nend"), "Line 2: The number for y is missing");
    assert_eq!(fails("function draw()\n\n  foo.bar = 1\nend"), "Line 3: attempt to index a nil value (global 'foo')");
    assert_eq!(fails("function draw()\n  text('a', 1, 1, { sise = 3 })\nend"), "Line 2: There is no option called sise here");
    assert_eq!(fails("function draw()\n  text('a', 1, 1, 20)\nend"), "Line 2: Options go in curly brackets, like { size = 20 }");
    assert_eq!(fails("function draw()\n  rect(1, 1, 5, 5, { color = 'mauve' })\nend").split('.').next().unwrap(), "Line 2: There is no colour called \"mauve\"");
    assert_eq!(fails("function draw()\n  text('a', 1, {})\nend"), "Line 2: A table cannot be used here");
    assert_eq!(fails("function draw()\n  error('My own words')\nend"), "Line 2: My own words");
    assert_eq!(fails("x = 1"), "The script has no function called draw");
    assert!(fails("function draw(\n text('a'").starts_with("Line 2: "), "{}", fails("function draw(\n text('a'"));
}

/// Whatever a script does, it ends soon and Bounds goes on.
#[test]
fn nothing_goes_on_for_ever() {
    for s in [
        "while true do end",
        "while true do pcall(function() while true do end end) end",
        "local function f() pcall(f) pcall(f) end while true do pcall(f) end",
        "for i = 1, 1e18 do local s = ('x'):rep(100) end",
        "local s = ('a'):rep(50000) s:find('.-.-.-.-.-b')",
        "while true do pcall(function() (('a'):rep(50000)):find('.-.-.-.-.-b') end) end",
        "(('a'):rep(1500000)):find(('a'):rep(700000) .. 'b', 1, true)",
        "(''):rep(1e18)",
        "(''):rep(1e15, '')",
        "local s = ('a'):rep(1000000) while true do local t = s == ('a'):rep(999999) .. 'b' end",
        "local s = ('a'):rep(1000000) while true do s:upper() end",
        "while true do json('[1,[2,3]]') end",
    ] {
        let t = Instant::now();
        let e = fails(&format!("function draw() end\n{s}"));
        assert!(e.ends_with("This takes too long"), "{s}: {e}");
        assert!(t.elapsed().as_millis() < 2500, "{s}: {:?}", t.elapsed());
    }
    let t = Instant::now();
    for s in ["local t = {} for i = 1, 1e9 do t[i] = i end", "local s = 'x' while true do s = s .. s end", "s = ('x'):rep(1e9)", "local t = {} while true do t = { t } end", "table.concat({}, 'x', 1, 1e15)", "table.unpack({}, 1, 1e7)", "local function f() return f() + 1 end f()"] {
        let e = fails(&format!("function draw() end\n{s}"));
        assert!(e != "it ran" && t.elapsed().as_secs() < 5, "{s}: {e}");
    }
    assert_eq!(fails("function draw() end\nlocal t = {} while true do t = { t } end"), "This needs too much memory");
    assert!(fails("function draw() while true do rect(0, 0, 1, 1) end end").contains("too much for one widget"));
    assert!(fails("function draw() for i = 1, 100 do rect(0, 0, 9999, 9999) end end").contains("too much for one widget"));
}

/// The parts of Lua that reach the PC are not there, and neither is a way to them.
#[test]
fn there_is_no_way_out() {
    for g in ["io", "os", "debug", "package", "require", "dofile", "loadfile", "load", "loadstring", "coroutine", "collectgarbage", "setmetatable", "getmetatable", "rawset", "host", "warn", "table.move", "string.dump and pcall(string.dump, draw) and nil"] {
        assert_eq!(prints(&format!("print({g})")), "nil", "{g}");
    }
    // The program holds none of the code for files and programs either.
    let lua: Vec<String> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/vendor/lua")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(lua.len() > 40 && !lua.iter().any(|f| ["liolib.c", "loslib.c", "loadlib.c", "ldblib.c", "linit.c"].contains(&f.as_str())));
    // Ready-made machine code is not read, only text.
    let mut pc = Pc::default();
    let mut m = Memory::default();
    let r = Machine::load("\u{1b}Lua", &mut Stage::new(&mut pc, &Header::default(), true, &mut m, (9.0, 9.0)));
    assert!(r.is_err());
}

#[test]
fn nothing_happens_that_was_not_asked_for() {
    // Never asked: an error that says what to write.
    for (call, line) in [
        ("fetch('https://api.example.com/x')", "internet api.example.com"),
        ("read('C:/lists/todo.txt')", "read C:/lists/todo.txt"),
        ("write('todo.txt', 'x')", "write todo.txt"),
        ("run('nvidia-smi')", "run nvidia-smi"),
        ("open('https://example.com')", "open https://example.com"),
    ] {
        let r = run(&format!("function draw() {call} end"));
        assert!(r.result.clone().is_err_and(|f| f.text.ends_with(&format!("-- needs: {line}"))), "{:?}", r.result);
        assert_eq!(r.pc.did, [""; 0]);
        // Asked, and the user said no: the script goes on without it.
        let r = run_as(&format!("-- needs: {line}\nfunction draw() print(tostring(allowed()), {call}) end"), false, &[], (99.0, 99.0));
        assert_eq!((r.result, r.said[0].as_str(), r.pc.did.len()), (Ok(()), "false  nil  not allowed", 0), "{line}");
    }
    // Asked and allowed.
    let r = run_as("-- needs: internet api.example.com\nfunction draw() print(fetch('https://api.example.com/x', { every = '5 minutes' })) end", true, &[("/x", "hello")], (99.0, 99.0));
    assert_eq!((r.said[0].as_str(), r.pc.did[0].as_str()), ("hello  nil", "Internet https://api.example.com/x 300"));
    // Never more often than once a minute, but at once for a click.
    let r = run_as("-- needs: internet a.com\nfunction draw() end\nfunction click() print(fetch('https://a.com', { every = '1 second' })) end", true, &[], (99.0, 99.0));
    assert_eq!((r.said[0].as_str(), r.pc.did.as_slice()), ("nil  loading", ["Internet https://a.com 60 now".to_string()].as_slice()));
    // Something is opened only by a click.
    let r = run("-- needs: open https://example.com\nfunction draw() open('https://example.com') end");
    assert!(r.result.is_err() && r.pc.did.is_empty());
    let r = run("-- needs: open https://example.com\nfunction draw() end\nfunction click() open('https://example.com/a') end");
    assert_eq!((r.result, r.pc.did), (Ok(()), vec!["open https://example.com/a".to_string()]));
}

#[test]
fn a_need_covers_only_what_it_names() {
    let covers = |line: &str, what: &str| {
        let n = Need::parse(line).unwrap();
        n.covers(n.kind, what)
    };
    for (line, yes, no) in [
        ("internet api.example.com", vec!["https://api.example.com", "https://API.example.com/a?b=c#d", "http://api.example.com/"], vec!["https://example.com", "https://api.example.com.evil.com/", "https://api.example.com@evil.com/", "https://evil.com/?https://api.example.com", "https://api.example.com:8080/", "https://evil.com\\@api.example.com/", "https://api.example.com\\.evil.com", "ftp://api.example.com", "file://api.example.com/x", "api.example.com", "https://api.example.com /x", "https://", "-o https://api.example.com"]),
        ("internet home.local:8123", vec!["http://home.local:8123/api"], vec!["http://home.local/api", "http://home.local:81/"]),
        ("read C:\\Lists\\todo.txt", vec!["c:/lists/TODO.txt", "C:\\Lists\\todo.txt"], vec!["C:\\Lists\\todo.txt.exe", "C:\\Lists\\..\\Lists\\todo.txt", "C:\\Lists\\todo.txt:secret", "C:\\Lists", "C:\\Lists\\todo.txt.", "\\\\?\\C:\\Lists\\todo.txt"]),
        ("read C:\\Lists\\", vec!["C:\\Lists\\a.txt", "C:\\Lists\\sub\\a.txt"], vec!["C:\\Lists\\", "C:\\Lists\\..\\a.txt", "C:\\Lists\\ ..\\a.txt", "C:\\ListsB\\a.txt", "C:\\Lists\\.. \\a.txt"]),
        ("write C:\\Lists\\", vec!["C:\\Lists\\a.md"], vec!["C:\\Lists\\a.bat", "C:\\Lists\\a", "C:\\Lists\\a.txt.lnk", "C:\\Lists\\a.exe.", "C:\\Lists\\a.exe:b.txt"]),
        ("read notes.txt", vec!["notes.txt"], vec!["..\\notes.txt", "C:notes.txt", "sub\\..\\notes.txt"]),
        ("open https://example.com/mail", vec!["https://example.com/mail", "https://example.com/mail/1", "https://example.com/mail?x"], vec!["https://example.com/", "https://example.com/mailbox", "https://example.com/mail@evil.com"]),
        ("open C:\\Windows\\notepad.exe", vec!["C:\\Windows\\notepad.exe"], vec!["C:\\Windows\\notepad.exe /p", "C:\\Windows\\notepad.exe\\..\\cmd.exe"]),
        ("run nvidia-smi --query-gpu=temperature.gpu", vec!["nvidia-smi --query-gpu=temperature.gpu"], vec!["nvidia-smi", "nvidia-smi --query-gpu=temperature.gpu & calc"]),
    ] {
        yes.iter().for_each(|w| assert!(covers(line, w), "{line} should cover {w}"));
        no.iter().for_each(|w| assert!(!covers(line, w), "{line} must not cover {w}"));
    }
    // A need for one thing is none for another, and some cannot be asked for at all.
    assert!(!Need::parse("read a.txt").unwrap().covers(Kind::Write, "a.txt"));
    for bad in ["internet", "internet *", "internet https://a.com", "internet a.com/x", "read \\\\server\\share\\a.txt", "read //server/a.txt", "read C:\\", "read ..\\a.txt", "write C:\\a.bat", "write a.lua", "open \\\\server\\a.exe", "open file://server/a", "open ..\\a.txt", "run a \u{202e}exe.b", "read a\u{200b}.txt", "open C:\\a.exe /p", "open notes\\..\\..\\a.txt", "run \\\\server\\a.exe", "run \"\\\\server\\a.exe\"", "everything C:\\"] {
        assert!(Need::parse(bad).is_err(), "{bad}");
    }
    let me = std::env::var("USERNAME").unwrap_or_default();
    if !me.is_empty() {
        assert!(covers("read C:\\Users\\%USERNAME%\\a.txt", &format!("C:\\Users\\{me}\\a.txt")));
    }
}

#[test]
fn an_answer_holds_until_the_script_asks_for_more() {
    let needs = |s: &[&str]| s.iter().map(|s| Need::parse(s).unwrap()).collect::<Vec<_>>();
    let (one, two) = (needs(&["internet a.com"]), needs(&["internet a.com", "run cmd /c dir | find \"x\""]));
    let mut a = Answers::default();
    assert_eq!(a.of("Weather", &one), None);
    a.set("Weather", &two, true);
    a.set("Other", &one, false);
    let a = Answers::parse(&a.text());
    assert_eq!((a.of("weather", &two), a.of("Weather", &one), a.of("Other", &one), a.of("Other", &two)), (Some(true), Some(true), Some(false), None));
    let mut a = a;
    a.set("WEATHER", &one, false);
    assert_eq!((a.of("Weather", &one), a.of("Weather", &two)), (Some(false), None));
}

#[test]
fn the_top_of_a_script_is_read() {
    let (h, f) = Header::parse("\u{feff}-- name: My clock\n\n-- Made by: somebody\n-- size: 300 X 90\n-- every: 1 second\n-- needs: internet a.com\nx = 1\n-- every: 1 hour\n");
    assert_eq!((h.name.as_str(), h.size, h.every, h.needs.len(), f), ("My clock", (300, 90), 1, 1, None));
    assert_eq!(Header::parse("text()").0, Header::default());
    assert_eq!(Header::parse("-- size: 3\n-- every: now and then").1.unwrap().to_string(), "Line 1: The size is written like 260 x 150");
    assert_eq!(Header::parse("-- name: a\n-- needs: magic wand").1.unwrap().line, 2);
    assert_eq!(["1 second", "minute", "10 minutes", "2h", "never", "0 seconds", "soon", "-1 day", "99999 days"].map(seconds_of), [Some(1), Some(60), Some(600), Some(7200), Some(0), None, None, None, None]);
}

#[test]
fn scripts_have_plain_names() {
    assert_eq!(parts("custom 18c9 My clock"), Some(("18c9", "My clock")));
    for bad in ["custom 18c9 ..\\x", "custom 18c9 C:x", "custom 18c9", "custom", "clock", "custom .. x", "custom 1 .x", "custom 1 a."] {
        assert_eq!(parts(bad), None, "{bad}");
    }
}

#[test]
fn days_are_counted_right() {
    assert_eq!((day_number(1970, 1, 1), day_number(2026, 12, 25), day_of(20_812)), (0, 20_812, (2026, 12, 25)));
    for n in [-140_000, -1, 0, 59, 60, 11_016, 20_000, 2_900_000] {
        let (y, m, d) = day_of(n);
        assert_eq!(day_number(y, m, d), n);
    }
    assert_eq!(prints("print(days(2027, 1, 1) - days(), now().weekday, now().yearday, date_text('d', days() + 7))"), "7  5  359  d 2027-1-1");
}

#[test]
fn it_remembers() {
    let r = run("function draw() end\nfunction click() remember('n', recall('n', 41) + 1) remember('t', 'a=b\\n\\\\c') remember('b', true) remember('gone', 1) remember('gone', nil) end");
    assert_eq!(r.result, Ok(()));
    assert!(r.memory.changed);
    let back = Memory::parse(&r.memory.text());
    assert_eq!(back.map, r.memory.map);
    assert_eq!(back.map.get("t"), Some(&Value::Str("a=b\n\\c".into())));
    assert_eq!((back.map.get("n"), back.map.len()), (Some(&Value::Num(42.0)), 3));
    assert!(fails("function draw() end\nremember('x', ('y'):rep(300000))").contains("more than a widget can remember"));
}

#[test]
fn json_becomes_a_table() {
    assert_eq!(prints(r#"local t = json('{"a": [1, -2.5e1, true, null, "x\\u00e9\\ud83d\\ude00\\n"], "b": {"c": {}}}') print(t.a[1], t.a[2], t.a[3], t.a[4], t.a[5], #t.b.c)"#), "1  -25.0  true  nil  x\u{e9}\u{1f600}\n  0");
    for bad in ["{", "[1,]", "{a:1}", "[1 2]", "\"x", "nope", "", "[1] x", "\"\\q\""] {
        assert!(prints(&format!("print(json('{}'))", bad.replace('\\', "\\\\"))).starts_with("nil  This is not JSON"), "{bad}");
    }
    assert!(prints("print(json(('['):rep(5000)))").starts_with("nil  This is not JSON"));
    assert_eq!(prints("print(json(nil))"), "nil  There is no text to read");
}

const NEWS: &str = "<rss><channel><title>News</title><item><title><![CDATA[Bees &amp; honey]]></title><link>https://www.bbc.com/news/1</link></item><item ><title>It&#8217;s raining</title></item></channel></rss>";

#[test]
fn more_to_draw_and_to_know() {
    let r = run("function draw() shape({ 0, 0, 40, 0, 20, 30.5 }, { color = 'red' }) shape({}) shape({ 1, 2 }) end");
    assert!(matches!(&r.shapes[..], [Shape::Area { corners, .. }] if corners[..] == [(0.0, 0.0), (40.0, 0.0), (20.0, 30.5)]), "{:?}", r.shapes);
    for bad in ["shape({ 1, 2, 3 })", "shape({ 1, 2, 3, 4, 5, 'x' })", "shape({ 1, 2, 3, 4, 5, {} })", "shape({ 1, 2, 3, 4, 5, 1/0 })"] {
        assert!(fails(&format!("function draw() {bad} end")).contains("corners of a shape"), "{bad}");
    }
    assert!(fails("local t = {} for i = 1, 1002 do t[i] = i end function draw() shape(t) end").contains("500 corners"));
    assert!(fails("function draw() shape(5) end").contains("shape({ x1"));
    assert_eq!(prints("print(now('UTC').hour, now('Nowhere'), time_text(now('Tokyo Standard Time')), time_text({ hour = 0 }), time_text())"), "6  nil  11:21 PM  12:00 AM  5:21 PM");
    let r = run("function draw() text('a long line of words', 0, 0, { size = 10, cut = 50 }) text('short', 0, 0, { size = 10, cut = 50 }) text('a long line of words', 0, 0, { size = 10, fit = 50 }) end");
    let told: Vec<(String, bool)> = r.shapes.iter().map(|s| match s { Shape::Text { s, size, .. } => (s.clone(), s.chars().count() as f32 * size * 0.55 <= 50.01), _ => panic!() }).collect();
    assert_eq!(told, [("a long l\u{2026}".into(), true), ("short".into(), true), ("a long line of words".into(), true)]);
    assert_eq!(prints("print(table.concat(wrap('one two  three\\nfour', 60, { size = 10 }), '/'), #wrap('', 50))"), "one two/three four  0");
    assert!(fails("time_text('5')").contains("a time from now()"));
    assert_eq!(prints("local n = network() print(n.down, n.up)"), "1234.5  56.7");
    assert_eq!((Header::parse("-- icon: sun").0.icon, Header::parse("-- icon: unicorn")), ("sun", (Header::default(), None)));
}

/// Every widget in the wiki, and the one a new script begins as, runs: allowed and refused, small and large, with
/// answers and without. None of them writes outside its bound.
#[test]
fn the_widgets_of_the_wiki_run() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/site/wiki/files/widgets");
    let mut all: Vec<(String, String)> = std::fs::read_dir(dir).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(e.path()).unwrap())).collect();
    assert!(all.len() >= 6);
    // (And those with pictures.)
    let packages = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/site/packages")).unwrap().flatten();
    all.extend(packages.map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(e.path().join("widget.lua")).unwrap())));
    all.push(("first.lua".into(), include_str!("first.lua").into()));
    let weather = r#"{"current":{"temperature_2m":7.6,"weather_code":61},"daily":{"weather_code":[61,3,0,95],"temperature_2m_max":[9.1,8.0,6.5,-1.2],"temperature_2m_min":[4.0,3.1,0.4,-6.0]}}"#;
    let answers: [&[(&str, &str)]; 3] = [&[], &[("open-meteo", weather), ("todo.txt", "x Bread\r\nCall Mum\r\nWater the plants\r\n"), ("nvidia-smi", "46, 12, [N/A]"), ("rss", NEWS), ("playing", "song")], &[("open-meteo", "<html>"), ("todo.txt", ""), ("nvidia-smi", "failed"), ("rss", "<rss></rss>"), ("playing", "stream")]];
    for (name, text) in &all {
        let head = Header::parse(text).0;
        for (w, h) in [(head.size.0 as f32 - 24.0, head.size.1 as f32 - 40.0), (150.0, 70.0), (700.0, 500.0), (40.0, 20.0)] {
            for got in answers {
                for allowed in [true, false] {
                    let r = run_as(text, allowed, got, (w, h));
                    assert_eq!(r.result, Ok(()), "{name} at {w} x {h}, allowed: {allowed}");
                    assert!(!r.shapes.is_empty() || w < 100.0 || head.needs.iter().any(|n| n.kind == Kind::Read), "{name} draws nothing");
                    if w >= head.size.0 as f32 - 24.0 {
                        for s in &r.shapes {
                            if let Shape::Text { s, x, y, size, align, middle, .. } = s {
                                let long = s.chars().count() as f32 * size * 0.55;
                                let (left, top) = (x - long * *align as f32 / 2.0, if *middle { y - size / 2.0 } else { *y });
                                assert!(left >= -1.0 && left + long <= w + 1.0 && top >= -1.0 && top + size <= h + 4.0, "{name} at {w} x {h}: \"{s}\" at {left}, {top} ({long} x {size})");
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Paths and names a widget opens: the same rules as for reading, and letters of any language.
#[test]
fn what_is_opened() {
    let here = |s: &str| Some(folder().join(s).to_string_lossy().into_owned());
    for same in ["https://example.com/a?b=c", "ms-settings:display", "mailto:someone", "C:\\Windows\\notepad.exe", "notepad"] {
        assert_eq!(to_open(same).as_deref(), Some(same));
    }
    assert_eq!(to_open("notes\\"), here("notes\\"));
    assert_eq!(to_open("notes/a.txt"), here("notes\\a.txt"));
    assert_eq!(to_open("%WINDIR%\\win.ini"), Some(format!("{}\\win.ini", std::env::var("WINDIR").unwrap())));
    for bad in ["..\\a.txt", "\\\\server\\a", "a.txt /p", "C:a.txt", "", "%NOT THERE%\\a.txt"] {
        assert_eq!(to_open(bad), None, "{bad}");
    }
    for odd in ["a€b.txt", "€", "é", "a€", "日本語.txt", "C€\\a", "%", "%%", "%€%"] {
        let _ = (to_open(odd), plain_path(odd));
        for word in ["read", "write", "open", "run", "internet"] {
            let _ = Need::parse(&format!("{word} {odd}"));
        }
    }
    assert_eq!(plain_path("a€b.txt").as_deref(), Some("a€b.txt"));
}

/// Where a picture goes: 400 x 300 is what each of the made-up ones has.
#[test]
fn pictures_are_placed() {
    let first = |line: &str| {
        let r = run(&format!("function draw() {line} end"));
        r.result.unwrap();
        let Some(Shape::Picture { x, y, w, h, round, turn, opacity, .. }) = r.shapes.first().cloned() else { panic!("{line}") };
        ((x, y, w, h), (round, turn, opacity), r.said.first().cloned().unwrap_or_default())
    };
    // All of it in the middle of its place, or the place filled.
    assert_eq!(first("print(picture('cat.png', 10, 20, 300, 150))"), ((60.0, 20.0, 200.0, 150.0), (0.0, 0.0, 1.0), "200  150".into()));
    assert_eq!(first("picture('cat.png', 10, 20, 200, 100, { fill = true, round = 8, turn = -90, opacity = 50 })"), ((10.0, 20.0, 200.0, 100.0), (8.0, -90.0, 0.5), String::new()));
    // As high as its proportions make it, as large as it is, and at the top left.
    assert_eq!(first("picture('cat.png', 0, 0, 200, { round = 4 })").0, (0.0, 0.0, 200.0, 150.0));
    assert_eq!(first("picture('cat.png', 5, 6)").0, (5.0, 6.0, 400.0, 300.0));
    assert_eq!(first("picture('cat.png')").0, (0.0, 0.0, 400.0, 300.0));
    assert_eq!(first("picture('cat.png', 0, 0, nil, 150)").0, (0.0, 0.0, 200.0, 150.0));
    let draws = |line: &str| fails(&format!("function draw() {line} end"));
    assert!(draws("picture('none.png', 0, 0, 10, 10)").contains("no picture called"));
    assert!(draws("picture('cat.png', 0, 0, 5000, 5000)").contains("at most"));
    assert!(draws("picture('cat.png', 0, 0, 10, 10, { rund = 4 })").contains("no option called rund"));
    assert!(draws("picture('cat.png', 0, 0, 0/0, 10)").contains("width"));
    assert!(run("function draw() picture('cat.png', 0, 0, 0, 10) picture('cat.png', 0, 0, 10, 10, { opacity = 0 }) end").shapes.is_empty());
    assert_eq!(prints("print(picture_size('cat.png')) print(picture_size('none.png'))").split('|').map(|s| s.starts_with("400") || s.starts_with("nil")).collect::<Vec<_>>(), [true, true]);
    assert_eq!(prints("print(#pictures(), included('a.txt'), included('none.txt'))"), "0  One\nTwo\nThree  nil  none");
    assert_eq!(run_as("function draw() end\nprint(table.concat(pictures(), '+'))", true, &[("a", "b")], (240.0, 130.0)).said, ["beach.jpg+cat.png"]);
}

/// What is playing, its cover and its buttons: only for a script that asks for it, and only with a yes.
#[test]
fn what_is_playing() {
    let song: &[(&str, &str)] = &[("playing", "song")];
    let with = |line: &str, allowed: bool, got: &[(&'static str, &'static str)]| run_as(&format!("-- needs: playing\nfunction draw() {line} end\nfunction click() print(player('next')) end"), allowed, got, (240.0, 130.0));
    let r = with("local p = playing() print(p.title:sub(1, 6), p.artist, p.on, p.can_back, p.can_next, p.position, p.length) picture(p.cover, 0, 0, 50, 50)", true, song);
    assert_eq!((r.result, r.said[0].as_str(), r.said[1].as_str(), r.pc.did), (Ok(()), "A song  Somebody and the Others  true  false  true  83.4  3725", "true  nil", vec!["player 2".to_string()]));
    assert!(matches!(&r.shapes[..], [Shape::Picture { name, w, .. }] if name == "*cover 7" && *w == 50.0));
    // Nothing is playing, or the user said no. (Knowing what a cover is called does not help.)
    assert_eq!(with("print(playing())", true, &[]).said[0], "nil  nothing");
    let r = with("print(playing()) print(picture_size('*cover 7')) picture('*cover 7', 0, 0, 50, 50)", false, song);
    assert_eq!((r.result, r.shapes.len(), &r.said[..3], r.pc.did.len()), (Ok(()), 0, &["nil  not allowed".to_string(), "nil  not allowed".into(), "nil  not allowed".into()][..], 0));
    // The cover of the last song is no fault.
    let r = with("picture('*cover 6', 0, 0, 50, 50)", true, song);
    assert_eq!((r.result, r.shapes.len()), (Ok(()), 0));
    for line in ["playing()", "picture('*cover 7', 0, 0, 9, 9)", "player('next')"] {
        assert!(fails(&format!("function draw() {line} end")).ends_with("-- needs: playing"), "{line}");
    }
    assert!(with("player('next')", true, song).result.unwrap_err().text.contains("click"));
    assert!(with("player('stop')", true, song).result.unwrap_err().text.contains("\"pause\""));
    assert!(Need::parse("playing music").is_err());
    let asked = [Need::parse("playing").unwrap()];
    let mut a = Answers::default();
    a.set("now-playing", &asked, true);
    assert_eq!(Answers::parse(&a.text()).of("now-playing", &asked), Some(true));
}

/// What the user can turn on and off: as the script has it at first, then as it was chosen, also after a restart.
#[test]
fn options_are_kept() {
    let text = "-- option: Seconds, off\n-- option: Big, bold numbers\nfunction draw() print(option('Seconds'), option('big, BOLD numbers')) end";
    assert_eq!(run(text).said[0], "false  true");
    let (h, mut m) = (Header::parse(text).0, Memory::default());
    assert_eq!(h.options, [("Seconds".to_string(), false), ("Big, bold numbers".into(), true)]);
    let now = |m: &Memory| ["Seconds", "Big, bold numbers"].map(|n| h.is_on(n, m).unwrap());
    h.switch("Seconds", &mut m);
    h.switch("Big, bold numbers", &mut m);
    let mut m = Memory::parse(&m.text());
    assert_eq!((now(&m), m.map.len()), ([true, false], 2));
    // Back to what the script says: nothing has to be kept.
    h.switch("Seconds", &mut m);
    h.switch("Big, bold numbers", &mut m);
    assert_eq!((now(&m), m.text().as_str(), m.changed), ([false, true], "", true));
    h.switch("Nothing", &mut m);
    assert!(m.map.is_empty() && h.is_on("Nothing", &m).is_none());
    assert!(fails("function draw() option('Bar') end").ends_with("-- option: Bar"));
    assert!(fails("function draw() option() end").contains("quotes"));
    let wrong = |t: &str| Header::parse(t).1.map(|f| f.to_string()).unwrap_or_default();
    assert!(wrong("-- option:").contains("up to 40") && wrong("-- option: , off").contains("up to 40") && wrong(&format!("-- option: {}", "x".repeat(41))).contains("up to 40"));
    assert!(wrong("-- option: Bar\n-- option: bar, off").contains("two options"));
    assert!(wrong(&(0..11).map(|i| format!("-- option: Number {i}\n")).collect::<String>()).contains("10 options"));
}

/// The lines of the paper: the first one that text fits above, and none without ruled paper.
#[test]
fn lines_of_paper() {
    let text = "function draw() end\nprint(paper())";
    assert_eq!(run_as(text, true, &[], (240.0, 130.0)).said, ["nil  nil"]);
    assert_eq!(run_as(text, true, &[("a", "b")], (240.0, 130.0)).said, ["25  22"]);
}

/// What the wiki says is so: its samples run, every function in its reference exists, and none is missing there.
#[test]
fn the_wiki_is_right() {
    let page = |f: &str| std::fs::read_to_string(format!("{}/site/wiki/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap().replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    let guide = page("make-widgets.html");
    let samples: Vec<&str> = guide.split("<pre><code>").skip(1).map(|s| s.split("</code></pre>").next().unwrap()).collect();
    assert!(samples.len() >= 3);
    for s in samples {
        for allowed in [true, false] {
            assert_eq!(run_as(s, allowed, &[], (240.0, 130.0)).result, Ok(()), "{s}");
        }
    }
    for need in guide.split("<td><code>-- needs: ").skip(1).map(|s| s.split("</code>").next().unwrap()) {
        assert!(Need::parse(need).is_ok(), "{need}");
    }
    let reference = page("widget-reference.html");
    let named: Vec<&str> = reference.split("<td><code>").skip(1).filter_map(|s| s.split("</code>").next()?.split_once('(')).map(|(n, _)| n).filter(|n| !["draw", "click"].contains(n)).collect();
    for n in &named {
        assert_eq!(prints(&format!("print(type({n}))")), "function", "{n}");
    }
    let own: Vec<&str> = include_str!("prelude.lua").lines().filter_map(|l| l.strip_prefix("function ")?.split_once('(')).map(|(n, _)| n).filter(|n| !n.starts_with("bounds_")).collect();
    assert!(own.len() > 15);
    for n in own {
        assert!(reference.contains(&format!("<code>{n}(")), "{n} is not in the reference");
    }
}

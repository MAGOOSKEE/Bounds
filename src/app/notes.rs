//! Notes: the text of a notes widget, how it is laid out, and writing in it.
//!
//! A note is a plain text file. A line that starts with `* `, as in Markdown, is a dot point: the file keeps the
//! star, and on the desktop a dot is shown for it, also while writing.
use super::*;
use windows::Win32::UI::Controls::{EM_CHARFROMPOS, EM_GETFIRSTVISIBLELINE, EM_GETSEL, EM_LIMITTEXT, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINESCROLL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETRECT};

/// Keeps what is being typed in a note.
pub(crate) const T_NOTE: usize = 23;

thread_local! {
    /// Notes as last read, with the time of the file they came from.
    static NOTES: RefCell<std::collections::HashMap<String, (Option<std::time::SystemTime>, String)>> = RefCell::new(std::collections::HashMap::new());
    /// For each bound that shows a note: its lines, and how many of them fit.
    static LINES: RefCell<std::collections::HashMap<isize, (i32, i32)>> = RefCell::new(std::collections::HashMap::new());
    /// What lies behind the text box of a note being written: a piece of the theme's picture.
    static PAPER: RefCell<std::collections::HashMap<isize, HBRUSH>> = RefCell::new(std::collections::HashMap::new());
}

// ---------------------------------------------------------------- the file

fn notes_dir() -> PathBuf {
    model::data_dir().join("notes")
}

fn note_path(widget: &str) -> PathBuf {
    // (Only letters and digits: the bounds file is no way to reach other files.)
    let stem: String = widget.split(' ').nth(1).unwrap_or("0").chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    notes_dir().join(format!("{stem}.txt"))
}

/// Line ends as Windows' text boxes want them, whichever program wrote the file.
fn windows_lines(t: &str) -> String {
    t.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n")
}

/// The text of a note. Its file is read again when another program changed it.
pub(crate) fn note(widget: &str) -> String {
    let p = note_path(widget);
    let when = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    NOTES.with(|n| {
        let mut n = n.borrow_mut();
        match n.get(widget) {
            Some((w, t)) if *w == when => t.clone(),
            _ => {
                let t = std::fs::read(&p).map(|b| windows_lines(&String::from_utf8_lossy(&b))).unwrap_or_default();
                n.insert(widget.to_string(), (when, t.clone()));
                t
            }
        }
    })
}

/// Save a note. Written beside the old one and then swapped, so that a crash never leaves half a note.
fn set_note(widget: &str, text: &str) -> std::io::Result<()> {
    let p = note_path(widget);
    let r = std::fs::create_dir_all(notes_dir()).and_then(|_| {
        let new = p.with_extension("new");
        std::fs::write(&new, text)?;
        std::fs::rename(&new, &p)
    });
    // (If it could not be saved it is at least still shown.)
    let when = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    NOTES.with(|n| n.borrow_mut().insert(widget.to_string(), (when, text.to_string())));
    r
}

/// Save what is in a note's text box, if it is not what the note was.
pub(crate) fn keep(widget: &str, typed: &str) -> std::io::Result<()> {
    if typed == shown(&note(widget)) { Ok(()) } else { set_note(widget, &written(typed)) }
}

/// Keep what is being typed, without waiting for the end of it. False when no note is open.
pub(crate) fn save_open_notes() -> bool {
    let open: Vec<(HWND, String)> = app(|a| {
        a.wins
            .iter()
            .filter_map(|w| match w.edit {
                Some((e, EditKind::Note(id))) => a.data.iter().find(|d| d.id == id).map(|d| (e, d.widget.clone())),
                _ => None,
            })
            .collect()
    })
    .unwrap_or_default();
    for (e, w) in &open {
        let _ = keep(w, &edit_text(*e));
    }
    !open.is_empty()
}

/// The note's name as a file name.
fn file_name(title: &str) -> String {
    let t: String = title.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).take(60).collect();
    let t = t.trim().trim_end_matches('.').trim();
    if t.is_empty() { "Note".into() } else { t.into() }
}

/// The note was deleted: its text goes to the Recycle Bin, under the name it had on the desktop.
pub(crate) fn recycle_note(widget: &str, title: &str) {
    NOTES.with(|n| n.borrow_mut().remove(widget));
    to_bin(note_path(widget), &notes_dir(), title);
}

/// Put a file in the Recycle Bin, under a name that says what it was.
pub(crate) fn to_bin(from: PathBuf, dir: &std::path::Path, title: &str) {
    if !std::fs::metadata(&from).is_ok_and(|m| m.is_file()) {
        return;
    }
    // (Nothing in it: nothing to keep.)
    if std::fs::read(&from).is_ok_and(|b| b.iter().all(u8::is_ascii_whitespace)) {
        let _ = std::fs::remove_file(&from);
        return;
    }
    let name = file_name(title);
    let named = (1..100).map(|i| dir.join(if i == 1 { format!("{name}.txt") } else { format!("{name} ({i}).txt") })).find(|p| !p.exists());
    let p = named.filter(|p| std::fs::rename(&from, p).is_ok()).unwrap_or(from);
    let mut list: Vec<u16> = p.to_string_lossy().encode_utf16().collect();
    list.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(list.as_ptr()), fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0) as u16, ..Default::default() };
    let r = unsafe { SHFileOperationW(&mut op) };
    log(&format!("text of a widget to the Recycle Bin: {r}"));
}

// ---------------------------------------------------------------- dot points

const DOT: u16 = 0x2022; // "•"
const STAR: u16 = b'*' as u16;
const SPACE: u16 = b' ' as u16;

/// How much of a line is a dot point's beginning: the space before the mark, the mark and the space after it.
fn lead(line: &[u16], mark: u16) -> Option<usize> {
    let i = line.iter().position(|&c| c != SPACE && c != b'\t' as u16)?;
    (line[i] == mark && line.get(i + 1) == Some(&SPACE)).then_some(i + 2)
}

/// Where each line of a text starts and ends (without its line end).
fn lines_of(t: &[u16]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut from = 0;
    for i in 0..=t.len() {
        if i == t.len() || t[i] == b'\n' as u16 {
            let end = if i > from && t[i - 1] == b'\r' as u16 { i - 1 } else { i };
            v.push((from, end));
            from = i + 1;
        }
    }
    v
}

fn swap_marks(t: &str, from: u16, to: u16) -> String {
    let mut t: Vec<u16> = t.encode_utf16().collect();
    for (a, b) in lines_of(&t) {
        if let Some(n) = lead(&t[a..b], from) {
            t[a + n - 2] = to;
        }
    }
    String::from_utf16_lossy(&t)
}

/// A note as it is shown: a dot for each star that starts a line.
pub(crate) fn shown(t: &str) -> String {
    swap_marks(t, STAR, DOT)
}

/// The other way round, for its file.
fn written(t: &str) -> String {
    swap_marks(t, DOT, STAR)
}

// ---------------------------------------------------------------- layout

/// Where a note's text goes.
pub(crate) struct Place {
    pub(crate) r: RECT,
    pub(crate) font: HFONT,
    /// The height of a line of text.
    line: i32,
    /// The theme's paper has lines, and the text stands on them.
    ruled: bool,
}

impl Place {
    /// How far apart the lines of the paper have to be.
    pub(crate) fn rows(&self) -> Option<i32> {
        self.ruled.then_some(self.line)
    }
}

/// `size`: of the letters, or with a minus in front the height of a whole line.
fn font_of(st: &Style, base: HFONT, size: i32) -> HFONT {
    custom_font(base, &st.label_font, size, st.label_bold, st.label_italic, false, 72, "note")
}

fn with_font<R>(font: HFONT, f: impl FnOnce(HDC) -> R) -> R {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, font.into());
        let r = f(dc);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        r
    }
}

/// Height of a line, and how much of it is above the foot of the letters.
fn heights(font: HFONT) -> (i32, i32) {
    let mut tm = TEXTMETRICW::default();
    with_font(font, |dc| unsafe {
        let _ = GetTextMetricsW(dc, &mut tm);
    });
    (tm.tmHeight.max(1), tm.tmAscent)
}

/// As much of `r` as whole lines take, so that none is cut through at the bottom.
fn whole(r: RECT, line: i32) -> RECT {
    RECT { bottom: r.top + ((r.bottom - r.top) / line).max(1) * line, ..r }
}

/// `cr` is the bound with its title on top, `bar` tall; `top` rows of it are not part of the bound (a hidden
/// title bar).
pub(crate) fn place(hwnd: HWND, st: &Style, base: HFONT, cr: &RECT, bar: i32, s: i32, top: i32) -> Place {
    let r = widgets::inside(RECT { top: bar, ..*cr }, s);
    let font = font_of(st, base, s * 15 / 96);
    let line = heights(font).0;
    let rules = |rows: Option<i32>| border::rules(hwnd, st, cr, top, bar, rows);
    if let Some((_, apart)) = rules(None).filter(|(_, apart)| (line * 3 / 4..=line * 2).contains(apart)) {
        // The letters take their size from the paper. Not every font comes in every height, so the last pixel
        // is the paper's to give: its lines are drawn exactly as far apart as those of the text.
        // (Of two that are as near the larger one: Windows draws Segoe UI unevenly at the smaller.)
        let off = |f: &HFONT| heights(*f).0 - apart;
        let font = [apart, apart + 1].map(|h| font_of(st, base, -h)).into_iter().min_by_key(|f| (off(f).abs(), -off(f))).unwrap_or(font);
        let (line, above) = heights(font);
        if let Some((first, _)) = rules(Some(line)).filter(|_| (line - apart).abs() <= apart / 6) {
            let mut foot = first as i32 - (s / 96).max(1);
            while foot - above < bar + s * 2 / 96 {
                foot += line;
            }
            return Place { r: whole(RECT { top: foot - above, ..r }, line), font, line, ruled: true };
        }
    }
    Place { r: whole(r, line), font, line, ruled: false }
}

/// One line of the note's text, which may take several on the desktop.
struct Para {
    /// The dot and the space round it, drawn before the text; the text's further lines begin where the first does.
    lead: String,
    indent: i32,
    text: String,
    /// Its first line on the desktop, and how many it takes.
    row: i32,
    rows: i32,
}

const HOW: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_LEFT.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_EDITCONTROL.0 | DT_EXPANDTABS.0);

fn paras(dc: HDC, shown: &str, width: i32, line: i32) -> Vec<Para> {
    let t: Vec<u16> = shown.encode_utf16().collect();
    let mut row = 0;
    lines_of(&t)
        .into_iter()
        .map(|(a, b)| {
            let words = &t[a..b];
            let mut n = lead(words, DOT).unwrap_or(0);
            let mut indent = if n > 0 { unsafe { GetTabbedTextExtentW(dc, &words[..n], None) as i32 & 0xFFFF } } else { 0 };
            if indent > width / 2 {
                (n, indent) = (0, 0);
            }
            let mut r = RECT { right: width - indent, ..Default::default() };
            let mut rest = words[n..].to_vec();
            if !rest.is_empty() {
                unsafe { DrawTextW(dc, &mut rest, &mut r, HOW | DT_CALCRECT) };
            }
            let rows = ((r.bottom + line - 1) / line).max(1);
            row += rows;
            Para { lead: String::from_utf16_lossy(&words[..n]), indent, text: String::from_utf16_lossy(&words[n..]), row: row - rows, rows }
        })
        .collect()
}

/// How far down a note can be scrolled, in lines.
pub(crate) fn note_scroll_max(hwnd: HWND) -> i32 {
    LINES.with(|l| l.borrow().get(&(hwnd.0 as isize)).map_or(0, |(all, fit)| (all - fit).max(0)))
}

/// Draw a note. False when there is nothing in it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(hwnd: HWND, dc: HDC, st: &Style, p: &Place, s: i32, widget: &str, scroll: i32, hover: bool) -> bool {
    let t = note(widget);
    if t.trim().is_empty() {
        LINES.with(|l| l.borrow_mut().remove(&(hwnd.0 as isize)));
        return false;
    }
    let (r, line) = (p.r, p.line);
    unsafe { SelectObject(dc, p.font.into()) };
    let all = paras(dc, &shown(&t), r.right - r.left, line);
    let lines = all.last().map_or(0, |p| p.row + p.rows);
    let fit = ((r.bottom - r.top) / line).max(1);
    LINES.with(|l| l.borrow_mut().insert(hwnd.0 as isize, (lines, fit)));
    let bottom = r.bottom;
    let up = scroll.clamp(0, (lines - fit).max(0));
    unsafe {
        let _ = IntersectClipRect(dc, r.left, r.top, r.right, bottom);
    }
    for q in all.iter().filter(|q| q.row + q.rows > up && q.row < up + fit) {
        let top = r.top + (q.row - up) * line;
        let mut at = RECT { left: r.left, top, right: r.left + q.indent, bottom: top + line };
        text_at(dc, &q.lead, &mut at, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP | DT_EXPANDTABS, st.text, st.shadow);
        let mut at = RECT { left: r.left + q.indent, top, right: r.right, bottom: top + q.rows * line };
        text_at(dc, &q.text, &mut at, HOW, st.text, st.shadow);
    }
    if lines > fit && hover {
        // Where in the note this is: a thumb at the right edge, like the one beside icons.
        let (h, w) = (bottom - r.top, s * 5 / 96);
        let len = (h * fit / lines).max(s * 20 / 96).min(h);
        let top = r.top + (h - len) * up / (lines - fit).max(1);
        unsafe {
            SelectClipRgn(dc, None);
        }
        let x = r.right + s * 4 / 96;
        icons::pill(dc, &RECT { left: x, top, right: x + w, bottom: top + len }, st.dim, 150);
    }
    true
}

// ---------------------------------------------------------------- writing

fn send(edit: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { SendMessageW(edit, msg, Some(WPARAM(wp)), Some(LPARAM(lp))).0 }
}

fn units(edit: HWND) -> Vec<u16> {
    edit_text(edit).encode_utf16().collect()
}

fn selection(edit: HWND) -> (usize, usize) {
    let (mut a, mut b) = (0u32, 0u32);
    send(edit, EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
    (a as usize, b as usize)
}

/// Put `with` in place of the characters from `a` to `b`, as if it had been typed.
fn replace(edit: HWND, a: usize, b: usize, with: &[u16]) {
    let mut with = with.to_vec();
    with.push(0);
    send(edit, EM_SETSEL, a, b as isize);
    send(edit, EM_REPLACESEL, 1, with.as_ptr() as isize);
}

/// The text box for a note was made: the words stay where they were drawn, and the caret goes where the note was
/// clicked, or to its end.
pub(crate) fn begin(hwnd: HWND, edit: HWND, p: &Place, paper: Option<HBRUSH>, click: Option<(i32, i32)>) {
    if let Some(b) = paper {
        PAPER.with(|p| p.borrow_mut().insert(edit.0 as isize, b));
    }
    let (w, h) = (p.r.right - p.r.left, p.r.bottom - p.r.top);
    send(edit, EM_LIMITTEXT, 60_000, 0);
    let whole = RECT { left: 0, top: 0, right: w, bottom: h };
    send(edit, EM_SETRECT, 0, &whole as *const RECT as isize);
    let scroll = app(|a| win_index(a, hwnd).map(|wi| a.wins[wi].scroll)).flatten().unwrap_or(0).clamp(0, note_scroll_max(hwnd));
    let t = units(edit);
    let at = if let Some((x, y)) = click {
        // A dot point's further lines start further left here than they were drawn, and there can be fewer of
        // them: go by the line of the note that was clicked, not by its place alone.
        let (x, down) = ((x - p.r.left).clamp(0, w - 1), (y - p.r.top).clamp(0, h - 1) / p.line);
        let all = with_font(p.font, |dc| paras(dc, &String::from_utf16_lossy(&t), w, p.line));
        let i = all.iter().rposition(|q| q.row <= scroll + down).unwrap_or(0);
        let starts = lines_of(&t);
        let first = send(edit, EM_LINEFROMCHAR, starts[i].0, 0);
        let last = send(edit, EM_LINEFROMCHAR, starts[i].1, 0);
        let k = (scroll + down - all[i].row) as isize;
        let line = (first + k).min(last);
        send(edit, EM_LINESCROLL, 0, line - down as isize);
        let y = (line - send(edit, EM_GETFIRSTVISIBLELINE, 0, 0)) as i32 * p.line + p.line / 2;
        let x = if k > 0 { (x - all[i].indent).max(0) } else { x };
        if k > last - first { starts[i].1 } else { send(edit, EM_CHARFROMPOS, 0, ((y as isize) << 16) | x as isize) as usize & 0xFFFF }
    } else {
        t.len()
    };
    send(edit, EM_SETSEL, at, at as isize);
    send(edit, EM_SCROLLCARET, 0, 0);
    unsafe {
        SetTimer(Some(CTL.with(|c| c.get())), T_NOTE, 3000, None);
    }
}

/// The text box is about to close: how far the note has to be scrolled to stay where it is.
pub(crate) fn scroll_of(edit: HWND, p: &Place) -> i32 {
    let t = units(edit);
    let first = send(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
    let at = send(edit, EM_LINEINDEX, first as usize, 0).max(0) as usize;
    let starts = lines_of(&t);
    let i = starts.iter().rposition(|l| l.0 <= at).unwrap_or(0);
    let k = first - send(edit, EM_LINEFROMCHAR, starts[i].0, 0);
    let all = with_font(p.font, |dc| paras(dc, &String::from_utf16_lossy(&t), p.r.right - p.r.left, p.line));
    all[i].row + (k as i32).clamp(0, all[i].rows - 1)
}

pub(crate) fn drop_paper(edit: HWND) {
    if let Some(b) = PAPER.with(|p| p.borrow_mut().remove(&(edit.0 as isize))) {
        unsafe {
            let _ = DeleteObject(b.into());
        }
    }
}

pub(crate) fn paper(edit: HWND) -> Option<HBRUSH> {
    PAPER.with(|p| p.borrow().get(&(edit.0 as isize)).copied())
}

/// A key that means something more in a dot point. True when it has been dealt with.
fn key(edit: HWND, c: u16) -> bool {
    let (enter, back) = (c == VK_RETURN.0, c == VK_BACK.0);
    // (Shift+Enter is a new line without a new dot.)
    if !(enter && unsafe { GetKeyState(VK_SHIFT.0 as i32) } >= 0 || back) {
        return false;
    }
    let (t, (a, b)) = (units(edit), selection(edit));
    let Some(&(from, to)) = lines_of(&t).iter().rfind(|l| l.0 <= a) else { return false };
    let Some(n) = lead(&t[from..to], DOT).filter(|n| a >= from + n) else { return false };
    if back {
        // Right after the dot: it goes, with its space.
        if a != b || a != from + n {
            return false;
        }
        replace(edit, a - 2, a, &[]);
    } else if a == b && to == from + n {
        // Enter on an empty dot point ends the list.
        replace(edit, from, to, &[]);
    } else {
        let mut new = vec![b'\r' as u16, b'\n' as u16];
        new.extend(&t[from..from + n]);
        replace(edit, a, b, &new);
    }
    true
}

/// Turn each star that now starts a line into a dot.
fn dots(edit: HWND) {
    let t = units(edit);
    let stars: Vec<usize> = lines_of(&t).iter().filter_map(|&(a, b)| Some(a + lead(&t[a..b], STAR)? - 2)).collect();
    if !stars.is_empty() {
        let (a, b) = selection(edit);
        for i in stars {
            replace(edit, i, i + 1, &[DOT]);
        }
        send(edit, EM_SETSEL, a, b as isize);
    }
}

/// A message to a note's text box.
pub(crate) fn edit_message(edit: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pass = || unsafe { DefSubclassProc(edit, msg, wp, lp) };
    let c = wp.0 as u16;
    let r = match msg {
        // Ctrl+A: everything, which a text box of several lines does not do by itself.
        WM_CHAR if c == 1 => {
            send(edit, EM_SETSEL, 0, -1);
            LRESULT(0)
        }
        WM_CHAR if key(edit, c) => LRESULT(0),
        WM_CHAR | WM_PASTE => {
            let r = pass();
            // (Not after Ctrl+Z, which may just have taken a dot away.)
            if msg == WM_PASTE || c >= 32 || c == 22 {
                dots(edit);
            }
            r
        }
        // Over the theme's picture everything is drawn at once: a text box by itself would write new letters over
        // the old ones there.
        WM_ERASEBKGND if paper(edit).is_some() => return LRESULT(1),
        WM_PAINT if paper(edit).is_some() => {
            paint_edit(edit);
            return LRESULT(0);
        }
        _ => pass(),
    };
    let changed = match msg {
        WM_CHAR | WM_KEYDOWN | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO | WM_MOUSEWHEEL | WM_VSCROLL | WM_TIMER | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_SETFOCUS => true,
        WM_MOUSEMOVE => wp.0 & 1 != 0, // selecting
        _ => false,
    };
    if changed && paper(edit).is_some() {
        unsafe {
            let _ = RedrawWindow(Some(edit), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
        }
    }
    r
}

fn paint_edit(edit: HWND) {
    let r = client(edit);
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(edit, &mut ps);
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, r.right.max(1), r.bottom.max(1));
        let old = SelectObject(mem, bmp.into());
        if let Some(b) = paper(edit) {
            FillRect(mem, &r, b);
        }
        send(edit, WM_PRINTCLIENT, mem.0 as usize, PRF_CLIENT as isize);
        let _ = BitBlt(dc, 0, 0, r.right, r.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(edit, &ps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_lines_show() {
        let r = RECT { left: 3, top: 10, right: 90, bottom: 80 };
        assert_eq!((whole(r, 20).bottom, whole(r, 35).bottom, whole(r, 200).bottom), (70, 80, 210));
    }

    #[test]
    fn stars_are_dots() {
        assert_eq!(shown("* milk\r\n  * two\r\n\t* tab\r\n*bold* x\r\na * b\r\n*\r\n* "), "• milk\r\n  • two\r\n\t• tab\r\n*bold* x\r\na * b\r\n*\r\n• ");
        for t in ["", "\r\n", "* a", "x\r\n  * b\r\n", "** no\r\n5 * 3"] {
            assert_eq!(written(&shown(t)), t);
        }
    }

    #[test]
    fn lines_are_found() {
        let l = |t: &str| lines_of(&t.encode_utf16().collect::<Vec<_>>());
        assert_eq!(l(""), [(0, 0)]);
        assert_eq!(l("ab\r\n\r\nc"), [(0, 2), (4, 4), (6, 7)]);
        assert_eq!(l("a\r\n"), [(0, 1), (3, 3)]);
    }

    /// A note's file stays in the notes folder whatever the bounds file says, and its name can be a file name.
    #[test]
    fn notes_stay_in_their_folder() {
        for w in ["notes ../../secret", "notes C:\\x", "notes", "notes 18c9"] {
            let p = note_path(w);
            assert_eq!(p.parent(), Some(notes_dir().as_path()), "{w}");
        }
        assert_eq!(file_name("Shopping"), "Shopping");
        assert_eq!(file_name("a/b: c?"), "a b  c");
        assert_eq!((file_name("  "), file_name("..."), file_name("x.")), ("Note".to_string(), "Note".to_string(), "x".to_string()));
        assert_eq!(file_name(&"x".repeat(300)).len(), 60);
    }

    #[test]
    fn any_line_ends_will_do() {
        assert_eq!(windows_lines("a\nb\r\nc\rd"), "a\r\nb\r\nc\r\nd");
        assert_eq!(windows_lines("\u{feff}a"), "a");
    }
}

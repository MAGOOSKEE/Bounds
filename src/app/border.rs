//! A bound's picture border on the desktop. The part on the bound is drawn with the bound, under its
//! title and icons; the part sticking out lives in a window of its own just under it, as a few pieces
//! that only move while the bound rolls open or shut.
use super::*;
use bounds_core::frame::{Art, Pic, Placed, BOTTOM, LEFT, RIGHT, TOP};
use std::collections::HashMap;
use std::rc::Rc;

/// The overhang window of a bound.
struct Deco {
    win: HWND,
    art: Rc<Art>,
    /// Room round the bound inside that window: left, top, right, bottom.
    margin: [i32; 4],
    /// Size of the window.
    size: (i32, i32),
    /// What the pieces were drawn for: the art and width, and the height as well.
    drawn: (String, String),
    /// Where each piece belongs for a bound of no height (nothing there: None).
    at: [Option<Spot>; PIECES],
}

#[derive(Clone, Copy)]
struct Spot {
    x: i32,
    y: i32,
    h: i32,
}

const PIECES: usize = 6;
const LOW: usize = 2;
const LOW_ON: usize = 3;
const HIGH: usize = 4;
const HIGH_ON: usize = 5;

/// The part of a border lying on a bound, for one window: what it was made from, a DC and bitmap
/// holding it, and its pixels.
struct Inside {
    key: String,
    dc: HDC,
    bmp: HBITMAP,
    pic: Rc<Pic>,
}

thread_local! {
    /// Border pictures brought to their size on screen (None: the picture cannot be read).
    static ARTS: RefCell<HashMap<String, Option<Rc<Art>>>> = RefCell::new(HashMap::new());
    static INSIDE: RefCell<HashMap<isize, Inside>> = RefCell::new(HashMap::new());
    static DECO: RefCell<HashMap<isize, Deco>> = RefCell::new(HashMap::new());
}

/// `bare`: the bound's title bar is hidden. `rows`: how far apart the lines of ruled paper have to be.
fn art_of(st: &Style, dpi: i32, dropdown: bool, bw: i32, bare: bool, rows: Option<i32>) -> Option<(Rc<Art>, String)> {
    let b = st.border.as_ref()?;
    let key = b.key(dpi, dropdown);
    let keep = |key: &str, make: &dyn Fn() -> Option<Art>| {
        ARTS.with(|m| {
            if let Some(v) = m.borrow().get(key) {
                return v.clone();
            }
            let v = make().map(Rc::new);
            let mut m = m.borrow_mut();
            if m.len() > 24 {
                m.clear();
            }
            m.insert(key.to_string(), v.clone());
            v
        })
    };
    let mut key = key;
    let mut art = keep(&key, &|| b.art(&layouts::load_pixels(std::path::Path::new(b.picture(dropdown)))?, dpi, dropdown))?;
    if let std::borrow::Cow::Owned(_) = art.fitted(bw) {
        key = format!("{key}|{bw}");
        art = keep(&key, &|| Some(art.fitted(bw).into_owned()))?;
    }
    // A picture that is the title bar stays where it is while the bar is hidden: all of it above the bound.
    if bare && art.has_bar() {
        key = format!("{key}|bare");
        art = keep(&key, &|| Some(Art::clone(&art).above_body()))?;
    }
    if let Some(apart) = rows.filter(|&n| art.rules().is_some_and(|r| r.1 != n)) {
        key = format!("{key}|{apart} apart");
        art = keep(&key, &|| Some(art.with_rules(apart)))?;
    }
    Some((art, key))
}

/// Is the bound shown with its title at the bottom?
fn title_low(hwnd: HWND, cr: &RECT, bar: i32) -> bool {
    is_flipped(hwnd) && cr.bottom > bar + 2
}

/// The part of the border that lies on the bound, for the bound laid out with its title on top.
fn laid(art: &Art, w: i32, h: i32, top: i32, bar: i32, swapped: bool) -> Pic {
    let mut pic = Pic::blank(w, top + h);
    pic.lay(&art.inside(w, h), 0, top);
    if swapped { pic.rolled_up(-bar) } else { pic }
}

/// The lines of the theme's paper: how far down the first one is, and how far apart they are.
pub(crate) fn rules(hwnd: HWND, st: &Style, cr: &RECT, top: i32, bar: i32, rows: Option<i32>) -> Option<(f32, i32)> {
    let (first, apart) = art_of(st, dpi_of(hwnd), is_flipped(hwnd), cr.right, top > 0, rows)?.0.rules()?;
    Some((first + (top + if title_low(hwnd, cr, bar) { bar } else { 0 }) as f32, apart))
}

/// What the theme's picture looks like in the part `r` of a bound, as a brush. None if there is no picture there.
pub(crate) fn paper(hwnd: HWND, st: &Style, cr: &RECT, bar: i32, rows: Option<i32>, r: &RECT) -> Option<HBRUSH> {
    let (art, _) = art_of(st, dpi_of(hwnd), is_flipped(hwnd), cr.right, false, rows)?;
    let pic = laid(&art, cr.right, cr.bottom, 0, bar, title_low(hwnd, cr, bar));
    let mut pic = pic.part(r.left, r.top, r.right - r.left, r.bottom - r.top, r.right - r.left, r.bottom - r.top);
    if pic.px.iter().all(|p| p >> 24 == 0) {
        return None;
    }
    let c = st.body.0;
    let body = 0xFF00_0000 | (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF);
    for p in &mut pic.px {
        *p = bounds_core::frame::over(*p, body);
    }
    let (dc, bmp) = dc_with(&pic)?;
    unsafe {
        let _ = DeleteDC(dc); // (a brush cannot be made of a bitmap that is in use)
        let b = CreatePatternBrush(bmp);
        let _ = DeleteObject(bmp.into());
        (!b.is_invalid()).then_some(b)
    }
}

/// Draw the part of the border that lies on the bound. `top` rows at the top are not part of the bound
/// (a hidden title bar). The bound is laid out with its title on top, `bar` tall; `swapped` says it is
/// shown with the title at the bottom, and the border is for the bound as shown. `rows`: see `art_of`.
pub(crate) fn draw_inside(hwnd: HWND, mem: HDC, st: &Style, cr: &RECT, top: i32, bar: i32, rows: Option<i32>) {
    let (w, h) = (cr.right, cr.bottom - top);
    let key = hwnd.0 as isize;
    let Some((art, akey)) = (if w > 0 && h > 0 { art_of(st, dpi_of(hwnd), is_flipped(hwnd), w, top > 0, rows) } else { None }) else {
        forget_inside(key);
        return;
    };
    let swapped = title_low(hwnd, cr, bar);
    let want = format!("{akey}|{w}x{h}|{top}|{swapped}");
    if INSIDE.with(|m| m.borrow().get(&key).map(|i| i.key != want).unwrap_or(true)) {
        forget_inside(key);
        let pic = laid(&art, w, h, top, bar, swapped);
        let Some((dc, bmp)) = dc_with(&pic) else { return };
        INSIDE.with(|m| m.borrow_mut().insert(key, Inside { key: want, dc, bmp, pic: Rc::new(pic) }));
    }
    INSIDE.with(|m| {
        if let Some(i) = m.borrow().get(&key) {
            let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            unsafe {
                let _ = AlphaBlend(mem, 0, 0, w, cr.bottom, i.dc, 0, 0, w, cr.bottom, bf);
            }
        }
    });
}

/// The pixels `draw_inside` last drew for this window (they keep their own see-through parts).
pub(crate) fn inside_pixels(hwnd: HWND, w: i32, h: i32) -> Option<Rc<Pic>> {
    INSIDE.with(|m| m.borrow().get(&(hwnd.0 as isize)).filter(|i| (i.pic.w, i.pic.h) == (w, h)).map(|i| i.pic.clone()))
}

fn forget_inside(key: isize) {
    if let Some(i) = INSIDE.with(|m| m.borrow_mut().remove(&key)) {
        unsafe {
            let _ = DeleteDC(i.dc);
            let _ = DeleteObject(i.bmp.into());
        }
    }
}

/// A memory DC holding a picture.
fn dc_with(p: &Pic) -> Option<(HDC, HBITMAP)> {
    unsafe {
        let screen = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut::<c_void>();
        let bmp = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        let dc = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        let Ok(bmp) = bmp else {
            let _ = DeleteDC(dc);
            return None;
        };
        std::ptr::copy_nonoverlapping(p.px.as_ptr(), bits as *mut u32, p.px.len());
        SelectObject(dc, bmp.into());
        Some((dc, bmp))
    }
}

/// Forget every picture (the themes changed).
pub(crate) fn forget_pictures() {
    ARTS.with(|m| m.borrow_mut().clear());
    let keys: Vec<isize> = INSIDE.with(|m| m.borrow().keys().copied().collect());
    for k in keys {
        forget_inside(k);
    }
    DECO.with(|m| {
        for d in m.borrow_mut().values_mut() {
            d.drawn = Default::default();
        }
    });
}

/// The window with the part of a bound's border that sticks out.
pub(crate) fn deco_window(hwnd: HWND) -> Option<HWND> {
    DECO.with(|m| m.borrow().get(&(hwnd.0 as isize)).map(|d| d.win))
}

/// A row in two: the part round the bound, and the part on it (which shows only past the far edge of
/// a bound that is rolled up shorter than the row). `up`: the bound's bottom edge is the one in this row.
fn split(p: &Placed, bw: i32, from: i32, to: i32, up: bool, corner: i32) -> (Pic, Pic) {
    let mut round = p.pic.clone();
    round.clear(-p.x, from, -p.x + bw, to);
    round.fill_corners(&p.pic, -p.x, -p.x + bw, if up { to } else { from }, up, corner, from, to);
    let mut on = Pic::blank(bw, to - from);
    on.lay(&p.pic, p.x, -from);
    (round, on)
}

/// At least 64 more than `v`, changing only once in a while as `v` does.
fn roomy(v: i32) -> i32 {
    (v + 64 + 127) / 128 * 128
}

/// Keep a bound's overhang window in step with it: create, redraw, move or remove it.
pub(crate) fn deco_update(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let st = app(|a| {
        let wi = win_index(a, hwnd)?;
        let leader = a.data.iter().find(|d| d.id == a.wins[wi].group)?;
        Some(style_of(a, &leader.theme))
    })
    .flatten();
    let rb = rect_in_parent(hwnd);
    let top = shape_top(hwnd);
    let (bw, bh) = (rb.right - rb.left, rb.bottom - rb.top - top);
    let dpi = dpi_of(hwnd);
    let made = st.as_ref().filter(|_| bw > 0 && bh > 0).and_then(|st| art_of(st, dpi, is_flipped(hwnd), bw, top > 0, None));
    let bar = head_px(hwnd);
    // (Windows is given the width of the whole corner circle: see `round_corners`.)
    let corner = (st.as_ref().map(|st| st.radius).unwrap_or(0) * dpi / 96 + 1) / 2;
    let Some((art, akey)) = made.filter(|(a, _)| a.margins(bar).iter().any(|m| *m > 0)) else {
        deco_destroy(hwnd);
        return;
    };
    // One size for the whole time a rolled-up bound is open or on the move.
    let full = full_picture_height(hwnd).unwrap_or(0).max(bh);
    let margin = art.margins(bar).map(|m| m.max(0));
    let size = (bw + margin[LEFT] + margin[RIGHT], full + margin[TOP] + margin[BOTTOM]);
    // A window takes on a new size a frame after its picture does, which would slice the end off a border that
    // is growing. With composition the spare room shows nothing, so there is always some.
    let size = if use_comp() { (roomy(size.0), roomy(size.1)) } else { size };
    let old = DECO.with(|m| m.borrow_mut().remove(&key));
    let win = match &old {
        Some(d) => d.win,
        None => unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let d = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("BoundsDeco"), w!(""), WS_CHILD, rb.left - margin[LEFT], rb.top + top - margin[TOP], size.0, size.1, Some(PARENT.with(|p| p.get())), None, Some(hinst), None).unwrap_or_default();
            if d.is_invalid() {
                return;
            }
            if use_comp() {
                // Its own pixels are all the key colour, so the window itself shows nothing and lets
                // every click through; the picture is the composition visuals on top.
                let _ = SetLayeredWindowAttributes(d, COLORREF(0), 0, LWA_COLORKEY);
            }
            d
        },
    };
    let mut d = old.unwrap_or(Deco { win, art: art.clone(), margin, size, drawn: Default::default(), at: [None; PIECES] });
    let drawn = (format!("{akey}|{bw}|{corner}"), format!("{akey}|{bw}|{corner}|{full}"));
    if use_comp() {
        let mut new: Vec<(usize, Option<Pic>)> = vec![];
        let mut set = |i: usize, p: Option<(Pic, i32, i32)>, at: &mut [Option<Spot>; PIECES]| {
            at[i] = p.as_ref().map(|(p, x, y)| Spot { x: *x, y: *y, h: p.h });
            new.push((i, p.map(|p| p.0)));
        };
        if d.drawn.0 != drawn.0 {
            let low = art.row(BOTTOM, bw).map(|p| (split(&p, bw, 0, art.cut[BOTTOM] - art.out[BOTTOM], true, corner), p.x, p.y));
            let high = art.row(TOP, bw).map(|p| (split(&p, bw, art.out[TOP], art.cut[TOP], false, corner), p.x, p.y));
            let (low, low_on) = low.map(|((a, b), x, y)| ((a, x, y), (b, 0, y))).unzip();
            let (high, high_on) = high.map(|((a, b), x, y)| ((a, x, y), (b, 0, y + art.out[TOP]))).unzip();
            // (Only a row deeper than a rolled-up bound is tall ever shows past it.)
            let deep = |p: &(Pic, i32, i32)| p.0.h > bar;
            set(LOW, low, &mut d.at);
            set(LOW_ON, low_on.filter(deep), &mut d.at);
            set(HIGH, high, &mut d.at);
            set(HIGH_ON, high_on.filter(deep), &mut d.at);
        }
        if d.drawn.1 != drawn.1 {
            for i in [LEFT, RIGHT] {
                let side = art.side(i, bw, full).map(|mut p| {
                    let all = p.pic.clone();
                    p.pic.clear(-p.x, 0, bw - p.x, p.pic.h);
                    p.pic.fill_corners(&all, -p.x, bw - p.x, -p.y, false, corner, 0, all.h);
                    (p.pic, p.x, p.y)
                });
                // The two sides are pieces 0 and 1.
                set(usize::from(i == RIGHT), side.filter(|_| art.out[i] > 0), &mut d.at);
            }
        }
        if !new.is_empty() && !comp::pieces(win, PIECES, &new) {
            return;
        }
    }
    d.art = art;
    d.margin = margin;
    d.size = size;
    d.drawn = drawn;
    unsafe {
        // Just under the bound, so the bound always stays in front of it.
        let _ = SetWindowPos(win, Some(hwnd), rb.left - margin[LEFT], rb.top + top - margin[TOP], size.0, size.1, SWP_NOACTIVATE);
    }
    if use_comp() {
        arrange(&d, bh);
    } else {
        push_whole(&d, bw, bh, corner);
    }
    DECO.with(|m| m.borrow_mut().insert(key, d));
    unsafe {
        let _ = ShowWindow(win, if IsWindowVisible(hwnd).as_bool() { SW_SHOWNA } else { SW_HIDE });
    }
}

/// Put the pieces where they belong round a bound `bh` tall.
fn arrange(d: &Deco, bh: i32) {
    let (ml, mt) = (d.margin[LEFT], d.margin[TOP]);
    let lap_to = |s: &Spot| {
        let low = d.art.side(LEFT, 1, bh).or_else(|| d.art.side(RIGHT, 1, bh)).map(|p| p.pic.h).unwrap_or(0);
        (0, low.min(s.h))
    };
    let mut spots = vec![];
    for (i, s) in d.at.iter().enumerate() {
        let Some(s) = s else { continue };
        let (y, (from, to)) = match i {
            LOW => (bh + s.y, (0, s.h)),
            LOW_ON => (bh + s.y, (0, (-(bh + s.y)).clamp(0, s.h))),
            HIGH => (s.y, (0, s.h)),
            HIGH_ON => (s.y, ((bh - s.y).clamp(0, s.h), s.h)),
            _ => (s.y, lap_to(s)),
        };
        spots.push((i, ml + s.x, mt + y, from, to));
    }
    comp::arrange(d.win, &spots);
}

/// Where composition does not draw the bounds: the whole overhang as one layered picture.
fn push_whole(d: &Deco, bw: i32, bh: i32, corner: i32) {
    let mut p = Pic::blank(d.size.0, d.size.1);
    for q in d.art.pieces(bw, bh) {
        p.lay(&q.pic, q.x + d.margin[LEFT], q.y + d.margin[TOP]);
    }
    let (l, t) = (d.margin[LEFT], d.margin[TOP]);
    let all = p.clone();
    p.clear(l, t, l + bw, t + bh);
    p.fill_corners(&all, l, l + bw, t, false, corner, t, t + bh);
    p.fill_corners(&all, l, l + bw, t + bh, true, corner, t, t + bh);
    let Some((dc, bmp)) = dc_with(&p) else { return };
    push_surface(d.win, dc, p.w, p.h);
    drop_surface(d.win);
    SURF.with(|s| s.borrow_mut().insert(d.win.0 as isize, (dc, bmp, p.w, p.h)));
}

/// The bound moved, or its edge did while rolling: take the overhang along.
pub(crate) fn deco_follow(hwnd: HWND) {
    let rb = rect_in_parent(hwnd);
    let top = shape_top(hwnd);
    DECO.with(|m| {
        let m = m.borrow();
        let Some(d) = m.get(&(hwnd.0 as isize)) else { return };
        unsafe {
            let _ = SetWindowPos(d.win, Some(hwnd), rb.left - d.margin[LEFT], rb.top + top - d.margin[TOP], 0, 0, SWP_NOACTIVATE | SWP_NOSIZE);
        }
        if use_comp() {
            arrange(d, rb.bottom - rb.top - top);
        }
    });
}

pub(crate) fn deco_destroy(hwnd: HWND) {
    let key = hwnd.0 as isize;
    if let Some(d) = DECO.with(|m| m.borrow_mut().remove(&key)) {
        comp::drop_window(d.win);
        drop_surface(d.win);
        unsafe {
            let _ = DestroyWindow(d.win);
        }
    }
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        forget_inside(key);
    }
}

/// The graphics device was made again: every piece has to be drawn once more.
pub(crate) fn deco_redraw_all() {
    DECO.with(|m| {
        for d in m.borrow_mut().values_mut() {
            d.drawn = Default::default();
        }
    });
}

//! Moving several bounds at once. A box drawn on the desktop round two of them or more picks them (each gets a ring),
//! and dragging one takes the others along. A click anywhere else lets go of them.
use super::*;

thread_local! {
    static PICKED: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    /// While they are being moved: where each of them was before.
    static BEGAN: RefCell<Vec<(HWND, RECT)>> = const { RefCell::new(Vec::new()) };
}

/// Is this one of several that are picked?
pub(crate) fn has(hwnd: HWND) -> bool {
    PICKED.with(|p| p.borrow().contains(&hwnd))
}

/// Does a box on the desktop take in this bound? It does with half of it, so that one need not be exact.
fn takes_in(bx: &RECT, r: &RECT) -> bool {
    let area = |r: &RECT| (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64;
    let both = RECT { left: bx.left.max(r.left), top: bx.top.max(r.top), right: bx.right.min(r.right), bottom: bx.bottom.min(r.bottom) };
    area(r) > 0 && both.right > both.left && both.bottom > both.top && area(&both) * 2 >= area(r)
}

/// The rectangle round both.
fn round_both(a: RECT, b: RECT) -> RECT {
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

/// How far these can go (they lie in `all`) and stay in `room`. What is outside already need not come back.
fn stay_in(all: &RECT, room: &RECT, (dx, dy): (i32, i32)) -> (i32, i32) {
    (
        dx.clamp((room.left - all.left).min(0), (room.right - all.right).max(0)),
        dy.clamp((room.top - all.top).min(0), (room.bottom - all.bottom).max(0)),
    )
}

/// A box was drawn on the desktop. True: it picked bounds. (Locked ones stay where they are.)
pub(crate) fn pick(bx: &RECT) -> bool {
    let caught: Vec<HWND> = app(|a| {
        let free = |w: &&Win| a.data.iter().any(|d| d.id == w.group && !d.locked);
        a.wins
            .iter()
            .filter(free)
            .filter(|w| {
                let mut r = RECT::default();
                unsafe {
                    let _ = GetWindowRect(w.hwnd, &mut r);
                }
                r.top += bare_top(a, w.hwnd);
                unsafe { IsWindowVisible(w.hwnd).as_bool() && takes_in(bx, &r) }
            })
            .map(|w| w.hwnd)
            .collect()
    })
    .unwrap_or_default();
    if caught.len() < 2 {
        return false;
    }
    PICKED.with(|p| *p.borrow_mut() = caught.clone());
    for h in caught {
        invalidate(h);
    }
    true
}

pub(crate) fn let_go() {
    BEGAN.with(|b| b.borrow_mut().clear());
    for h in PICKED.with(|p| std::mem::take(&mut *p.borrow_mut())) {
        if alive(h) {
            invalidate(h);
        }
    }
}

/// The mouse was pressed here. Only one of the picked bounds keeps them picked.
pub(crate) fn pressed_at(p: POINT) {
    let on_one = PICKED.with(|l| {
        l.borrow().iter().any(|h| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(*h, &mut r).is_ok() && pt_in(&r, p.x, p.y) }
        })
    });
    if !on_one {
        let_go();
    }
}

/// All screens without their taskbars, as the desktop counts.
fn room() -> Option<RECT> {
    let mut o = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(PARENT.with(|p| p.get()), &mut o);
    }
    let all = layouts::monitors().into_iter().map(|m| m.work).reduce(round_both)?;
    Some(RECT { left: all.left - o.x, top: all.top - o.y, right: all.right - o.x, bottom: all.bottom - o.y })
}

/// One of them is about to be here: keep them all on the screens.
pub(crate) fn keep_in(hwnd: HWND, r: RECT) -> RECT {
    if !has(hwnd) {
        return r;
    }
    if BEGAN.with(|b| b.borrow().is_empty()) {
        let all: Vec<(HWND, RECT)> = PICKED.with(|p| p.borrow().iter().copied().filter(|h| alive(*h)).map(|h| (h, rect_in_parent(h))).collect());
        BEGAN.with(|b| *b.borrow_mut() = all);
    }
    let (from, all) = BEGAN.with(|b| {
        let b = b.borrow();
        let all = b.iter().map(|x| x.1).reduce(round_both);
        (b.iter().find(|x| x.0 == hwnd).map(|x| x.1), all)
    });
    let (Some(from), Some(all), Some(room)) = (from, all, room()) else { return r };
    let (dx, dy) = stay_in(&all, &room, (r.left - from.left, r.top - from.top));
    RECT { left: from.left + dx, top: from.top + dy, right: from.left + dx + r.right - r.left, bottom: from.top + dy + r.bottom - r.top }
}

/// That one is there now: the others go the same way.
pub(crate) fn along(hwnd: HWND) {
    let began = BEGAN.with(|b| b.borrow().clone());
    let Some(from) = began.iter().find(|x| x.0 == hwnd).map(|x| x.1) else { return };
    let now = rect_in_parent(hwnd);
    let (dx, dy) = (now.left - from.left, now.top - from.top);
    for (h, r) in began.into_iter().filter(|x| x.0 != hwnd && alive(x.0)) {
        app(|a| {
            // (A rolled-up one closes to where it rests.)
            let wi = win_index(a, h)?;
            let rest = &mut a.wins[wi].rest;
            *rest = RECT { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.top + dy + rest.bottom - rest.top };
            Some(())
        });
        unsafe {
            let _ = SetWindowPos(h, None, r.left + dx, r.top + dy, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
        }
    }
}

/// They were let go where they are now. True: these were several, and there is nothing else to do for the one that
/// was dragged (such as making a tab of it).
pub(crate) fn landed(hwnd: HWND) -> bool {
    if !has(hwnd) || BEGAN.with(|b| std::mem::take(&mut *b.borrow_mut())).is_empty() {
        return false;
    }
    for h in PICKED.with(|p| p.borrow().clone()) {
        if !alive(h) {
            continue;
        }
        // (Screens of different sizes leave corners that are on none of them.)
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() {
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut mi);
                let ((dx, dy), at) = (way_in(&r, &mi.rcWork), rect_in_parent(h));
                let _ = SetWindowPos(h, None, at.left + dx, at.top + dy, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
            }
        }
        check_dpi(h);
    }
    true
}

/// How far to move this so that it lies in `room` (with its left and top edge, if it is larger).
fn way_in(r: &RECT, room: &RECT) -> (i32, i32) {
    let one = |from: i32, to: i32, first: i32, last: i32| from.min(last - (to - from)).max(first) - from;
    (one(r.left, r.right, room.left, room.right), one(r.top, r.bottom, room.top, room.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_box_takes_in_what_it_covers_by_half() {
        let bx = r(100, 100, 500, 400);
        assert!(takes_in(&bx, &r(150, 150, 300, 300)));
        assert!(takes_in(&bx, &r(400, 100, 600, 200)) && !takes_in(&bx, &r(410, 100, 610, 200)));
        assert!(!takes_in(&bx, &r(0, 0, 1000, 1000)) && !takes_in(&bx, &r(600, 100, 700, 200)));
    }

    #[test]
    fn they_stay_on_the_screens() {
        let room = r(0, 0, 1000, 800);
        assert_eq!(stay_in(&r(100, 100, 400, 300), &room, (50, -40)), (50, -40));
        assert_eq!(stay_in(&r(100, 100, 400, 300), &room, (-500, 900)), (-100, 500));
        // One that is half outside is not pulled in, and does not go further out.
        assert_eq!(stay_in(&r(-60, 0, 400, 300), &room, (0, 0)), (0, 0));
        assert_eq!(stay_in(&r(-60, 0, 400, 300), &room, (-20, 0)), (0, 0));
        assert_eq!(way_in(&r(1200, -50, 1300, 20), &room), (-300, 50));
        assert_eq!(way_in(&r(-10, 0, 1500, 100), &room), (10, 0));
    }
}

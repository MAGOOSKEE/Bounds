//! Dragging items in and out of bounds.
use super::*;

// ---------------------------------------------------------------- drag and drop

#[implement(IDropTarget)]
pub(crate) struct BoundDrop {
    pub(crate) hwnd: HWND,
}

pub(crate) fn drop_paths(data: &IDataObject) -> Vec<String> {
    let fmt = FORMATETC { cfFormat: 15, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let mut out = vec![];
    unsafe {
        if let Ok(mut med) = data.GetData(&fmt) {
            let hdrop = HDROP(med.u.hGlobal.0);
            let n = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for i in 0..n {
                let mut buf = [0u16; 520];
                let len = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                out.push(String::from_utf16_lossy(&buf[..len]));
            }
            ReleaseStgMedium(&mut med);
        }
    }
    out
}

pub(crate) fn target_bound(hwnd: HWND, pt: &POINTL) -> Option<u32> {
    // Dropping on a tab targets that tab's bound; otherwise the active bound.
    let mut p = POINT { x: pt.x, y: pt.y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    p.y = int_y(hwnd, p.y);
    let cr = client(hwnd);
    let cell = native::spacing();
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let mem = members(a, w.group);
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        if mem.len() > 1 && tab_strip() && p.y < l.title_h {
            if let Some(i) = (0..mem.len()).find(|&i| pt_in(&tab_rect(&l, mem.len(), i), p.x, p.y)) {
                return Some(a.data[mem[i]].id);
            }
        }
        Some(w.active)
    })
    .flatten()
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for BoundDrop_Impl {
    fn DragEnter(&self, _data: windows::core::Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = if on_widget(self.hwnd, pt) { DROPEFFECT_NONE } else { DROPEFFECT_MOVE } };
        DRAG_OVER.store(self.hwnd.0 as isize, Ordering::Relaxed);
        hover_watch(); // a rolled-up one opens
        Ok(())
    }
    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = if on_widget(self.hwnd, pt) { DROPEFFECT_NONE } else { DROPEFFECT_MOVE } };
        // Icons dragged within their own bound: show where they would land.
        if drag_from_here(self.hwnd) {
            set_drop_marker(self.hwnd, insert_index(self.hwnd, pt));
        }
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        DRAG_OVER.store(0, Ordering::Relaxed);
        set_drop_marker(self.hwnd, None);
        Ok(())
    }
    fn Drop(&self, data: windows::core::Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        DRAG_OVER.store(0, Ordering::Relaxed);
        set_drop_marker(self.hwnd, None);
        if drag_from_here(self.hwnd) {
            if let Some(at) = insert_index(self.hwnd, pt) {
                let parses = DRAG_FROM.with(|d| d.borrow().as_ref().map(|(_, p)| p.clone())).unwrap_or_default();
                PENDING_REORDER.with(|p| p.borrow_mut().push((self.hwnd, parses, at)));
                unsafe {
                    *effect = DROPEFFECT_NONE; // nothing for the files themselves to do
                    let _ = PostMessageW(Some(CTL.with(|c| c.get())), WM_APP + 4, WPARAM(0), LPARAM(0));
                }
                return Ok(());
            }
        }
        if on_widget(self.hwnd, pt) {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        }
        let paths = data.as_ref().map(drop_paths).unwrap_or_default();
        let target = target_bound(self.hwnd, pt);
        unsafe { *effect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_MOVE } };
        if let (Some(id), false) = (target, paths.is_empty()) {
            // Handle after the drag loop returns, so the source's own cleanup runs first.
            let ctl = CTL.with(|c| c.get());
            PENDING_DROP.with(|p| p.borrow_mut().push((id, paths)));
            unsafe {
                let _ = PostMessageW(Some(ctl), WM_APP + 4, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }
}

thread_local! {
    pub(crate) static PENDING_DROP: RefCell<Vec<(u32, Vec<String>)>> = const { RefCell::new(Vec::new()) };
    /// The bound icons are being dragged from, and their parsing names (to rearrange within it).
    pub(crate) static DRAG_FROM: RefCell<Option<(HWND, Vec<String>)>> = const { RefCell::new(None) };
    pub(crate) static PENDING_REORDER: RefCell<Vec<(HWND, Vec<String>, usize)>> = const { RefCell::new(Vec::new()) };
}

/// Whether a drop here would land on a widget (or its tab): those take no icons.
fn on_widget(hwnd: HWND, pt: &POINTL) -> bool {
    let to = target_bound(hwnd, pt);
    app(|a| a.data.iter().any(|d| Some(d.id) == to && !d.widget.is_empty())).unwrap_or(false)
}

/// Where dropped icons would go in this bound: before the item at this index (or at the end).
pub(crate) fn insert_index(hwnd: HWND, pt: &POINTL) -> Option<usize> {
    let mut p = POINT { x: pt.x, y: pt.y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    p.y = int_y(hwnd, p.y);
    let cr = client(hwnd);
    let cell = native::spacing();
    app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        if !d.portal.is_empty() {
            return None; // a folder link keeps its own (name) order
        }
        let l = lay(hwnd, &cr, false, cell, a.icon_px);
        let cols = cols_of(&l, &cr);
        let col = ((p.x - l.pad + l.cw / 2) / l.cw.max(1)).clamp(0, cols);
        let row = ((p.y - l.title_h - l.pad) / l.ch.max(1)).max(0) + w.scroll;
        Some(((row * cols + col) as usize).min(w.items.len()))
    })
    .flatten()
}

pub(crate) fn drag_from_here(hwnd: HWND) -> bool {
    DRAG_FROM.with(|d| d.borrow().as_ref().is_some_and(|(h, _)| *h == hwnd))
}

pub(crate) fn set_drop_marker(hwnd: HWND, at: Option<usize>) {
    let changed = app(|a| {
        let wi = win_index(a, hwnd)?;
        let ch = a.wins[wi].drop_at != at;
        a.wins[wi].drop_at = at;
        Some(ch)
    })
    .flatten()
    .unwrap_or(false);
    if changed {
        invalidate(hwnd);
    }
}

/// Move icons to a new place within their own bound.
pub(crate) fn reorder_items(hwnd: HWND, parses: Vec<String>, at: usize) {
    app(|a| {
        let Some(wi) = win_index(a, hwnd) else { return };
        let shown: Vec<String> = a.wins[wi].items.iter().map(|i| i.parse.clone()).collect();
        // The first shown item from the insertion point on that is not itself moving.
        let before = shown.iter().skip(at).find(|p| !parses.iter().any(|m| m.eq_ignore_ascii_case(p))).cloned();
        let active = a.wins[wi].active;
        let Some(d) = a.data.iter_mut().find(|d| d.id == active) else { return };
        let moving: Vec<String> = d.items.iter().filter(|p| parses.iter().any(|m| m.eq_ignore_ascii_case(p))).cloned().collect();
        d.items.retain(|p| !parses.iter().any(|m| m.eq_ignore_ascii_case(p)));
        let pos = before.and_then(|b| d.items.iter().position(|p| p.eq_ignore_ascii_case(&b))).unwrap_or(d.items.len());
        for (k, m) in moving.into_iter().enumerate() {
            d.items.insert(pos + k, m);
        }
        rebuild_win_items(a, wi);
        let n = a.wins[wi].items.len();
        a.wins[wi].sel = (0..n).filter(|&i| parses.iter().any(|m| m.eq_ignore_ascii_case(&a.wins[wi].items[i].parse))).collect();
    });
    invalidate(hwnd);
    save_all();
}

#[implement(IDropSource)]
pub(crate) struct DragSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & 1 == 0 {
            // An icon from a normal bound released on the bare desktop is already a desktop file.
            // Let Explorer see a cancelled drag (otherwise it offers "same file name" copy/skip)
            // and place the icon ourselves.
            if DRAG_NORMAL.with(|d| d.get()) && over_desktop(cursor_pos()) {
                DESK_DROP.with(|d| d.set(true));
                DRAGDROP_S_CANCEL
            } else {
                DRAGDROP_S_DROP
            }
        } else {
            windows::Win32::Foundation::S_OK
        }
    }
    fn GiveFeedback(&self, _effect: DROPEFFECT) -> windows::core::HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

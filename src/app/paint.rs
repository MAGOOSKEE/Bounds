//! Drawing a bound.
use super::*;

// ---------------------------------------------------------------- painting

pub(crate) fn fill(dc: HDC, r: &RECT, c: COLORREF) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        let _ = DeleteObject(b.into());
    }
}

/// The pixels behind a device context whose bitmap is a 32-bit top-down DIB section: (first pixel,
/// width, height, pixels per row). None for any other kind of bitmap.
pub(crate) unsafe fn dib_pixels(dc: HDC) -> Option<(*mut u32, i32, i32, i32)> {
    unsafe {
        let hb = GetCurrentObject(dc, OBJ_BITMAP);
        if hb.is_invalid() {
            return None;
        }
        let mut bm = BITMAP::default();
        if GetObjectW(hb, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 || bm.bmBits.is_null() || bm.bmBitsPixel != 32 {
            return None;
        }
        Some((bm.bmBits as *mut u32, bm.bmWidth, bm.bmHeight, bm.bmWidthBytes / 4))
    }
}

/// How much of the pixel centred at (px, py) lies inside a rounded rectangle (0..1, smooth at the edge).
pub(crate) fn rr_coverage(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, rad: f32) -> f32 {
    let (qx, qy) = ((px - cx).abs() - (hw - rad), (py - cy).abs() - (hh - rad));
    let d = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt() + qx.max(qy).min(0.0) - rad;
    (0.5 - d).clamp(0.0, 1.0)
}

/// A rounded rectangle with smooth (anti-aliased) edges, drawn straight into the picture. `radius`
/// is the corner diameter, as for `RoundRect`. Falls back to GDI where the picture is not a DIB.
pub(crate) fn round_fill(dc: HDC, r: &RECT, fillc: COLORREF, edge: Option<COLORREF>, radius: i32) {
    unsafe {
        if let Some((bits, w, h, stride)) = dib_pixels(dc) {
            let mut clip = RECT::default();
            if GetClipBox(dc, &mut clip) == NULLREGION {
                return;
            }
            let (x0, y0) = (r.left.max(clip.left).max(0), r.top.max(clip.top).max(0));
            let (x1, y1) = (r.right.min(clip.right).min(w), r.bottom.min(clip.bottom).min(h));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let (cx, cy) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
            let (hw, hh) = ((r.right - r.left) as f32 / 2.0, (r.bottom - r.top) as f32 / 2.0);
            let rad = (radius as f32 / 2.0).clamp(0.0, hw.min(hh));
            let ch = |c: COLORREF| (c.0 & 0xFF, (c.0 >> 8) & 0xFF, (c.0 >> 16) & 0xFF);
            let (fr, fg, fb) = ch(fillc);
            let (er, eg, eb) = edge.map(ch).unwrap_or((0, 0, 0));
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let outer = rr_coverage(px, py, cx, cy, hw, hh, rad);
                    if outer <= 0.0 {
                        continue;
                    }
                    // Inside the one-pixel line (if any): the fill; on the line: the edge colour.
                    let inner = if edge.is_some() { rr_coverage(px, py, cx, cy, hw - 1.0, hh - 1.0, (rad - 1.0).max(0.0)) } else { outer };
                    let ring = outer - inner;
                    let p = bits.add((y * stride + x) as usize);
                    let bg = *p;
                    let mix = |sh: u32, f: u32, e: u32| -> u32 {
                        let b = ((bg >> sh) & 0xFF) as f32;
                        let v = b * (1.0 - outer) + f as f32 * inner + e as f32 * ring;
                        (v.round().clamp(0.0, 255.0)) as u32
                    };
                    *p = (bg & 0xFF00_0000) | (mix(16, fr, er) << 16) | (mix(8, fg, eg) << 8) | mix(0, fb, eb);
                }
            }
            return;
        }
        let b = CreateSolidBrush(fillc);
        let pen = match edge {
            Some(e) => CreatePen(PS_SOLID, 1, e),
            None => HPEN(GetStockObject(NULL_PEN).0),
        };
        let (ob, op) = (SelectObject(dc, b.into()), SelectObject(dc, pen.into()));
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        let _ = DeleteObject(b.into());
        if edge.is_some() {
            let _ = DeleteObject(pen.into());
        }
    }
}

/// Shorten `t` with an ellipsis so it fits `avail` pixels.
pub(crate) fn ellipsize(dc: HDC, t: &str, avail: i32) -> String {
    if text_w(dc, t) <= avail {
        return t.to_string();
    }
    let mut v: Vec<char> = t.chars().collect();
    while !v.is_empty() {
        v.pop();
        let c: String = v.iter().collect::<String>() + "\u{2026}";
        if text_w(dc, &c) <= avail {
            return c;
        }
    }
    "\u{2026}".into()
}

/// An icon's name the way the desktop shows it: wrapped at spaces onto at most `max` lines; a word
/// too long for a line (or text that runs past the last line) ends in an ellipsis.
/// The icons selected in this bound are the ones whose names show in full now (and no other bound's).
pub(crate) fn sync_expand(hwnd: HWND) {
    let names: Vec<String> = app(|a| {
        let wi = win_index(a, hwnd)?;
        let w = &a.wins[wi];
        Some(w.sel.iter().filter_map(|&i| w.items.get(i).map(|it| it.name.clone())).collect::<Vec<_>>())
    })
    .flatten()
    .unwrap_or_default();
    if names.is_empty() {
        return;
    }
    let before = EXPAND.with(|e| e.borrow().iter().map(|(h, _)| *h).collect::<std::collections::HashSet<_>>());
    EXPAND.with(|e| *e.borrow_mut() = names.into_iter().map(|n| (hwnd.0 as isize, n)).collect());
    for h in before {
        if h != hwnd.0 as isize {
            invalidate(HWND(h as *mut c_void));
        }
    }
}

pub(crate) fn label_lines(dc: HDC, name: &str, avail: i32, max: usize) -> Vec<String> {
    // More than two lines means the whole name is wanted (a selected icon): a word too long for
    // the line is broken where it runs out of room, instead of cut short.
    let full = max > 2;
    let mut words: Vec<String> = name.split_whitespace().map(String::from).collect();
    let mut lines: Vec<String> = vec![];
    let mut cur = String::new();
    let mut i = 0;
    while i < words.len() {
        let try_ = if cur.is_empty() { words[i].clone() } else { format!("{cur} {}", words[i]) };
        if text_w(dc, &try_) <= avail {
            cur = try_;
            i += 1;
        } else if cur.is_empty() {
            if full {
                let chars: Vec<char> = words[i].chars().collect();
                let mut n = chars.len();
                while n > 1 && text_w(dc, &chars[..n].iter().collect::<String>()) > avail {
                    n -= 1;
                }
                lines.push(chars[..n].iter().collect());
                words[i] = chars[n..].iter().collect();
                if words[i].is_empty() {
                    i += 1;
                }
            } else {
                // One word wider than the line: show its start and an ellipsis, then go on to the next line.
                lines.push(ellipsize(dc, &words[i], avail));
                i += 1;
            }
            if lines.len() == max {
                return lines;
            }
        } else {
            lines.push(std::mem::take(&mut cur));
            if lines.len() == max - 1 {
                // Everything left goes on the last line.
                let rest = words[i..].join(" ");
                lines.push(if full { rest } else { ellipsize(dc, &rest, avail) });
                return lines;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines.truncate(max);
    lines
}

/// The top and bottom to give a single line of vertically centred text so that its capital letters (of
/// the font now selected) are centred at `middle_x2 / 2`. Centring the line itself leaves them off centre
/// by an amount that depends on the font.
fn optical_box(dc: HDC, middle_x2: i32) -> (i32, i32) {
    let mut tm = TEXTMETRICW::default();
    let mut gm = GLYPHMETRICS::default();
    let identity = MAT2 { eM11: FIXED { fract: 0, value: 1 }, eM12: FIXED::default(), eM21: FIXED::default(), eM22: FIXED { fract: 0, value: 1 } };
    let cap = unsafe {
        let _ = GetTextMetricsW(dc, &mut tm);
        let got = GetGlyphOutlineW(dc, u32::from('H'), GGO_METRICS, &mut gm, 0, None, &identity);
        // (A picture font has no outline to measure: go by its ascent instead.)
        if got == u32::MAX || gm.gmptGlyphOrigin.y <= 0 { tm.tmAscent - tm.tmInternalLeading } else { gm.gmptGlyphOrigin.y }
    };
    // The capitals run from the baseline up: put the baseline half their height below the middle.
    let baseline = (middle_x2 + cap + 1) / 2;
    let top = baseline - tm.tmAscent;
    (top, top + tm.tmHeight)
}

pub(crate) fn text_at(dc: HDC, s: &str, r: &mut RECT, fmt: DRAW_TEXT_FORMAT, color: COLORREF, shadow: bool) {
    let mut wv: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        if shadow {
            SetTextColor(dc, rgb(0, 0, 0));
            let mut sr = RECT { left: r.left + 1, top: r.top + 1, right: r.right + 1, bottom: r.bottom + 1 };
            DrawTextW(dc, &mut wv, &mut sr, fmt);
        }
        SetTextColor(dc, color);
        DrawTextW(dc, &mut wv, r, fmt);
    }
}

pub(crate) fn glyph_ham(dc: HDC, r: &RECT, c: COLORREF, _s: i32) {
    icons::draw(dc, icons::MENU, r, c, 82);
}

pub(crate) fn glyph_x(dc: HDC, r: &RECT, c: COLORREF, _s: i32) {
    icons::draw(dc, icons::CLOSE, r, c, 78);
}

pub(crate) fn glyph_up(dc: HDC, r: &RECT, c: COLORREF, _s: i32) {
    icons::draw(dc, icons::UP, r, c, 82);
}

pub(crate) fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let _ = BeginPaint(hwnd, &mut ps);
        let _ = EndPaint(hwnd, &ps);
    }
    if !picture_current(hwnd) {
        present(hwnd);
    }
}

/// Draw one bound into any device context (used for painting and for layout previews).
pub(crate) unsafe fn render(hwnd: HWND, mem: HDC, cr_in: &RECT) {
    unsafe {
        SetBkMode(mem, TRANSPARENT);
    }
    let cell = native::spacing();
    let cr = *cr_in;
    let _ = APP.with(|a| {
        let a = a.try_borrow().ok()?;
        let a = a.as_ref()?;
        let wi = win_index_ro(a, hwnd)?;
        let w = &a.wins[wi];
        let d = a.data.iter().find(|d| d.id == w.active)?;
        let leader = a.data.iter().find(|x| x.id == w.group).unwrap_or(d);
        let st = style_of(a, &leader.theme);
        let portal = !d.portal.is_empty();
        let explore = portal && d.explore;
        let l = lay(hwnd, &cr, explore, cell, a.icon_px);
        let rolled = cr.bottom <= l.title_h + 2;
        let (title_font, label_font) = style_fonts(a, &st, l.s);
        let mem_ids = members_ro(a, w.group);

        match st.gradient {
            Some((c2, horizontal)) => gradient_fill(mem, &cr, st.body, c2, horizontal),
            None => fill(mem, &cr, st.body),
        }
        // Title band, visually separate from the body.
        // A theme can keep the pointer-over look all the time (readable over pictures).
        let hov = w.hover_win || st.keep_hover;
        let show_band = !st.band_on_hover || hov;
        // (A rolled-up bound that is open under the pointer keeps its title bar too: it is the way to roll it back.)
        let header_on = header_shown(w.hover_win, w.edit.is_some(), rolled || leader.rolled || is_flipped(hwnd));
        if show_band && header_on {
            fill(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: l.title_h }, st.band);
            if !rolled {
                // The line between the title bar and the body: on the body's side, so for a drop-down (its
                // label at the bottom) it is the top of the label.
                if is_flipped(hwnd) && cr.bottom > l.title_h + 2 {
                    fill(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: 1 }, st.rule);
                } else {
                    fill(mem, &RECT { left: 0, top: l.title_h - 1, right: cr.right, bottom: l.title_h }, st.rule);
                }
            }
        }
        // Pictures sit on the background. One picture used for both parts spreads across them.
        if !st.image.is_empty() && st.image == st.header_image && st.image_fit == st.header_fit {
            theme_image(mem, &cr, &st.image, st.image_fit, st.image_opacity);
        } else {
            if !st.image.is_empty() && cr.bottom > l.title_h {
                theme_image(mem, &RECT { left: 0, top: l.title_h, right: cr.right, bottom: cr.bottom }, &st.image, st.image_fit, st.image_opacity);
            }
            if !st.header_image.is_empty() && header_on {
                theme_image(mem, &RECT { left: 0, top: 0, right: cr.right, bottom: l.title_h }, &st.header_image, st.header_fit, st.header_opacity);
            }
        }
        // Item highlights go in both pictures (so the shadow of the names shows on them too); the
        // full picture draws them once more further down, over any decorative top.
        let draw_highlights = |mem: HDC| {
            if rolled {
                return;
            }
            let clip = CreateRectRgn(0, l.title_h, cr.right, cr.bottom);
            SelectClipRgn(mem, Some(clip));
            SelectObject(mem, label_font.into());
            let line_h = {
                let mut tm = TEXTMETRICW::default();
                let _ = GetTextMetricsW(mem, &mut tm);
                tm.tmHeight
            };
            let expanded: Vec<String> = EXPAND.with(|e| e.borrow().iter().filter(|(h, _)| *h == hwnd.0 as isize).map(|(_, n)| n.clone()).collect());
            for (i, it) in w.items.iter().enumerate() {
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                let mut rr = RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 };
                if w.sel.contains(&i) {
                    // A name shown in full reaches below the cell: the highlight goes round all of it.
                    if expanded.contains(&it.name) && !matches!(w.edit, Some((_, EditKind::Item(k))) if k == i) {
                        let lines = label_lines(mem, &it.name, (r.right - r.left - 4).max(10), 10);
                        let bottom = r.top + (l.s * 4 / 96) + l.icon + 2 + lines.len() as i32 * line_h + 2;
                        rr.bottom = rr.bottom.max(bottom);
                    }
                    round_fill(mem, &rr, st.sel, Some(st.sel_edge), 8);
                    HL_RECTS.with(|j| j.borrow_mut().push(rr));
                } else if w.hover_item == Some(i) && w.drag.is_none() && w.marquee.is_none() {
                    // The pointer is over it: a lighter version of the selection.
                    let hr = RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 };
                    icons::fill_alpha(mem, &hr, st.sel_edge, 46);
                    HL_RECTS.with(|j| j.borrow_mut().push(hr));
                }
            }
            SelectClipRgn(mem, None);
            let _ = DeleteObject(clip.into());
        };
        if BG_ONLY.with(|b| b.get()) {
            draw_highlights(mem);
            return Some(());
        }
        // The part of the decorative top that lies on the bound, under the title and the icons.
        if !st.top_image.is_empty() || !st.top_image_alt.is_empty() {
            let (th, over, side) = (st.top_height * l.s / 96, st.top_over * l.s / 96, st.top_side * l.s / 96);
            if th > over {
                let dropdown = is_flipped(hwnd);
                let (_, at_bottom, _) = top_variant(&st, dropdown);
                if let Some(tdc) = texture(&st, cr.right + 2 * side, th, dropdown) {
                    let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
                    let n = (th - over).min(cr.bottom);
                    // Where it shows (rows of the window as seen) and which rows of the picture; the
                    // window is laid out with the title bar on top, so for a drop-down the rows
                    // shown are looked up in that layout, a piece at a time.
                    let (yd0, src0) = if at_bottom { (cr.bottom - n, 0) } else { (0, over) };
                    let swapped = dropdown && cr.bottom > l.title_h + 2;
                    let mut k = 0;
                    while k < n {
                        let yd = yd0 + k;
                        let iy = int_y(hwnd, yd);
                        let run = if swapped && yd < cr.bottom - l.title_h { (cr.bottom - l.title_h - yd).min(n - k) } else { n - k };
                        let _ = AlphaBlend(mem, 0, iy, cr.right, run, tdc, side, src0 + k, cr.right, run, bf);
                        k += run;
                    }
                }
            }
        }
        SelectObject(mem, title_font.into());
        // With the title bar hidden everything below still works out where it would go (so the
        // pointer can find it), but an empty clip keeps it from showing.
        let hide_rgn = if header_on { None } else { Some(CreateRectRgn(0, 0, 0, 0)) };
        if let Some(r) = hide_rgn {
            SelectClipRgn(mem, Some(r));
        }
        // The menu and close buttons have their own "keep" option.
        let btn = (w.hover_win || st.keep_buttons) && st.buttons;
        let ctl_c = if btn { st.text } else { st.dim };
        if st.keep_buttons && st.buttons && !w.hover_win {
            // A backing behind the buttons, so they read over a picture.
            round_fill(mem, &l.ham, st.tab, None, 6);
            round_fill(mem, &l.close, st.tab, None, 6);
            if explore {
                round_fill(mem, &l.up, st.tab, None, 6);
            }
        }
        if btn {
            if w.hover == Hit::Ham {
                round_fill(mem, &l.ham, st.tab, None, 6);
            }
            glyph_ham(mem, &l.ham, ctl_c, l.s);
            if explore {
                if w.hover == Hit::Up {
                    round_fill(mem, &l.up, st.tab, None, 6);
                }
                glyph_up(mem, &l.up, if w.nav.is_empty() { st.dim } else { st.text }, l.s);
            }
            if leader.locked {
                let lr = RECT { left: l.close.left - (l.close.right - l.close.left), right: l.close.left, ..l.close };
                icons::draw(mem, icons::LOCK, &lr, st.dim, 70);
            }
            if w.hover == Hit::Close {
                round_fill(mem, &l.close, rgb(0xc0, 0x3a, 0x34), None, 6);
                glyph_x(mem, &l.close, rgb(255, 255, 255), l.s);
            } else {
                glyph_x(mem, &l.close, ctl_c, l.s);
            }
        }
        if mem_ids.len() > 1 && tab_strip() {
            let n = mem_ids.len();
            let style = TAB_STYLE.load(Ordering::Relaxed);
            let sc = |v: i32| v * l.s / 96;
            // The lit tab slides to a newly chosen one.
            let now = TAB_NOW.with(|c| c.get());
            let now = if now == 0 { now_ms() } else { now };
            let act_idx = mem_ids.iter().position(|mi| a.data[*mi].id == w.active).unwrap_or(0);
            let ar = tab_rect(&l, n, act_idx);
            let (hl_l, hl_r, busy) = TAB_ANIM.with(|m| {
                let mut m = m.borrow_mut();
                let e = m.entry(hwnd.0 as isize).or_insert((w.active, (ar.left, ar.right), (ar.left, ar.right), 0));
                let at = |e: &(u32, (i32, i32), (i32, i32), u64)| -> (i32, i32, bool) {
                    if e.3 == 0 {
                        return (e.2 .0, e.2 .1, false);
                    }
                    let t = (now.saturating_sub(e.3) as f32 / TAB_ANIM_LEN.load(Ordering::Relaxed) as f32).clamp(0.0, 1.0);
                    let k = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
                    ((e.1 .0 as f32 + (e.2 .0 - e.1 .0) as f32 * k).round() as i32, (e.1 .1 as f32 + (e.2 .1 - e.1 .1) as f32 * k).round() as i32, t < 1.0)
                };
                if e.0 != w.active {
                    let cur = at(e);
                    e.0 = w.active;
                    e.1 = (cur.0, cur.1);
                    e.2 = (ar.left, ar.right);
                    e.3 = now;
                } else if e.3 == 0 || now.saturating_sub(e.3) >= TAB_ANIM_LEN.load(Ordering::Relaxed) {
                    e.2 = (ar.left, ar.right);
                }
                at(e)
            });
            if busy {
                unsafe {
                    SetTimer(Some(CTL.with(|c| c.get())), T_TABANIM, 15, None);
                }
            }
            let lit_rect = |tr: &RECT| RECT { left: hl_l, right: hl_r, ..*tr };
            if style == 2 {
                // Segmented: one joined control, darker than the bar, with a thin edge.
                let (first, last) = (tab_rect(&l, n, 0), tab_rect(&l, n, n - 1));
                round_fill(mem, &RECT { left: first.left, top: first.top, right: last.right, bottom: first.bottom }, seg_back(&st), Some(st.rule), first.bottom - first.top);
            }
            for (i, mi) in mem_ids.iter().enumerate() {
                let td = &a.data[*mi];
                let tr = tab_rect(&l, n, i);
                let active = td.id == w.active;
                let hovered = w.hover == Hit::Tab(i);
                match style {
                    1 => {
                        // Flat: square tabs the full height of the bar, the active one lit with an underline.
                        if active {
                            let lr = lit_rect(&tr);
                            fill(mem, &lr, st.tab);
                            let u = sc(2).max(2);
                            if is_flipped(hwnd) && cr.bottom > l.title_h + 2 {
                                fill(mem, &RECT { left: lr.left, top: lr.top, right: lr.right, bottom: lr.top + u }, st.sel_edge);
                            } else {
                                fill(mem, &RECT { left: lr.left, top: lr.bottom - u, right: lr.right, bottom: lr.bottom }, st.sel_edge);
                            }
                        } else if hovered {
                            fill(mem, &tr, st.rule);
                        }
                        if i > 0 {
                            fill(mem, &RECT { left: tr.left, top: tr.top + sc(6), right: tr.left + 1, bottom: tr.bottom - sc(6) }, st.rule);
                        }
                    }
                    2 => {
                        // Segmented: the lit segment is raised inside the control.
                        let inset = |r: RECT| RECT { left: r.left + sc(2), top: r.top + sc(2), right: r.right - sc(2), bottom: r.bottom - sc(2) };
                        let seg = inset(tr);
                        let pill = seg.bottom - seg.top;
                        if active {
                            round_fill(mem, &inset(lit_rect(&tr)), st.tab, None, pill);
                        } else if hovered {
                            round_fill(mem, &seg, st.rule, None, pill);
                        }
                        let prev_active = i > 0 && a.data[mem_ids[i - 1]].id == w.active;
                        if i > 0 && !active && !prev_active {
                            fill(mem, &RECT { left: tr.left, top: tr.top + sc(5), right: tr.left + 1, bottom: tr.bottom - sc(5) }, st.rule);
                        }
                    }
                    _ => {
                        // Rounded: separate rounded tabs.
                        let pill = tr.bottom - tr.top;
                        if active {
                            round_fill(mem, &lit_rect(&tr), st.tab, None, pill);
                        } else if hovered {
                            round_fill(mem, &tr, st.rule, None, pill);
                        }
                    }
                }
                // Names sit a little in from the ends (more in a pill, whose ends curve away), centred on
                // the whole bar so a short tab never cuts them off.
                let room = ((tr.right - tr.left) - text_w(mem, &td.title)) / 2;
                let inset = if style == 1 { sc(8) } else { room.clamp(sc(4), sc(12)) };
                // Segmented names are centred on a box a little short of the bar. Flat and rounded ones are
                // placed by the height of their capital letters, in the middle of what the eye takes as the
                // tab: the pill, or the room above a flat tab's underline (below it for a drop-down).
                let (top, bottom) = match style {
                    2 => (0, l.title_h - sc(4).max(3)),
                    1 if is_flipped(hwnd) && cr.bottom > l.title_h + 2 => optical_box(mem, tr.top + sc(2).max(2) + tr.bottom),
                    1 => optical_box(mem, tr.top + tr.bottom - sc(2).max(2)),
                    _ => optical_box(mem, tr.top + tr.bottom),
                };
                let mut t = RECT { left: tr.left + inset, right: tr.right - inset, top, bottom };
                let lit = active || hovered;
                text_at(mem, &td.title, &mut t, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX | DT_NOCLIP, if lit { st.text } else { st.dim }, false);
            }
        } else {
            // Title: [folder icon for portals] name [> subfolder > subfolder]. It uses all the room
            // it has, centred, so a name is only shortened when it truly cannot fit.
            let mut segs: Vec<String> = vec![d.title.clone()];
            if explore {
                for p in &w.nav {
                    segs.push(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                }
            }
            let ico = l.s * 18 / 96;
            let gap = l.s * 6 / 96;
            let chev = l.s * 16 / 96;
            let seg_pad = l.s * 8 / 96;
            let icon_part = if portal { ico + gap } else { 0 };
            let mut widths: Vec<i32> = segs.iter().map(|t| text_w(mem, t) + 2 * seg_pad).collect();
            let chev_total = chev * (segs.len() as i32 - 1);
            let avail = (l.strip.right - l.strip.left - 8).max(20);
            let natural = icon_part + widths.iter().sum::<i32>() + chev_total;
            if natural > avail {
                let room = (avail - icon_part - chev_total).max(20) as f32;
                let f = room / widths.iter().sum::<i32>().max(1) as f32;
                for x in widths.iter_mut() {
                    *x = ((*x as f32) * f) as i32;
                }
            }
            let total = icon_part + widths.iter().sum::<i32>() + chev_total;
            let mid = (l.strip.left + l.strip.right) / 2;
            let mut x = (mid - total / 2).max(l.strip.left + 4);
            let (ty0, ty1) = (l.title_h / 2 - l.s * 11 / 96, l.title_h / 2 + l.s * 11 / 96);
            if st.keep_hover && w.edit.is_none() {
                // A backing behind the whole title.
                round_fill(mem, &RECT { left: x - l.s * 4 / 96, top: ty0, right: (x + total + l.s * 4 / 96).min(l.strip.right), bottom: ty1 }, st.tab, None, 8);
            }
            if portal {
                let ir = RECT { left: x, top: l.title_h / 2 - ico / 2, right: x + ico, bottom: l.title_h / 2 + ico / 2 };
                icons::draw(mem, icons::FOLDER, &ir, st.dim, 100);
                x += ico + gap;
            }
            let mut rects: Vec<RECT> = vec![];
            for (i, t) in segs.iter().enumerate() {
                let sr = RECT { left: x, top: ty0, right: x + widths[i], bottom: ty1 };
                let hovered = (w.hover == Hit::Title && i == 0) || w.hover == Hit::Seg(i);
                if hovered && w.edit.is_none() {
                    round_fill(mem, &sr, st.tab, None, 8);
                }
                let editing = i == 0 && w.edit.is_some();
                if !editing {
                    let mut tr = RECT { left: sr.left + seg_pad, right: sr.right - seg_pad, ..sr };
                    let last = i + 1 == segs.len();
                    text_at(mem, t, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX, if last { st.text } else { st.dim }, st.shadow);
                }
                rects.push(sr);
                x += widths[i];
                if i + 1 < segs.len() {
                    let cr_ = RECT { left: x, top: l.title_h / 2 - chev / 2, right: x + chev, bottom: l.title_h / 2 + chev / 2 };
                    icons::draw(mem, icons::CHEVRON, &cr_, st.dim, 100);
                    x += chev;
                }
            }
            w.title_rect.set(rects[0]);
            *w.seg_rects.borrow_mut() = rects;
        }
        if let Some(r) = hide_rgn {
            SelectClipRgn(mem, None);
            let _ = DeleteObject(r.into());
        }

        if !rolled {
            let clip = CreateRectRgn(0, l.title_h, cr.right, cr.bottom);
            SelectClipRgn(mem, Some(clip));
            SelectObject(mem, label_font.into());
            let line_h = {
                let mut tm = TEXTMETRICW::default();
                let _ = GetTextMetricsW(mem, &mut tm);
                tm.tmHeight
            };
            let expanded: Vec<String> = EXPAND.with(|e| e.borrow().iter().filter(|(h, _)| *h == hwnd.0 as isize).map(|(_, n)| n.clone()).collect());
            for (i, it) in w.items.iter().enumerate() {
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                if w.sel.contains(&i) {
                    round_fill(mem, &RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 }, st.sel, Some(st.sel_edge), 8);
                } else if w.hover_item == Some(i) && w.drag.is_none() && w.marquee.is_none() {
                    icons::fill_alpha(mem, &RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 }, st.sel_edge, 46);
                }
                let ix = r.left + (l.cw - l.icon) / 2;
                let iy = r.top + (l.s * 4 / 96);
                ICON_JOBS.with(|j| j.borrow_mut().push((it.icon.0 as isize, ix, iy, l.icon)));
                let editing = matches!(w.edit, Some((_, EditKind::Item(k))) if k == i);
                if !editing && !expanded.contains(&it.name) {
                    let avail = (r.right - r.left - 4).max(10);
                    let mut y = iy + l.icon + 2;
                    for ln in label_lines(mem, &it.name, avail, 2) {
                        let mut lr = RECT { left: r.left + 2, top: y, right: r.right - 2, bottom: y + line_h };
                        let fmt = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                        if st.shadow {
                            LABEL_JOBS.with(|j| j.borrow_mut().push((ln.clone(), lr, fmt.0, label_font.0 as isize)));
                        }
                        text_at(mem, &ln, &mut lr, fmt, st.text, false);
                        y += line_h;
                    }
                }
            }
            // Names shown in full go last, over whatever is below them.
            for (i, it) in w.items.iter().enumerate() {
                if !expanded.contains(&it.name) || matches!(w.edit, Some((_, EditKind::Item(k))) if k == i) {
                    continue;
                }
                let r = item_rect(&l, &cr, w.scroll, i);
                if r.bottom < l.title_h || r.top > cr.bottom {
                    continue;
                }
                let avail = (r.right - r.left - 4).max(10);
                let lines = label_lines(mem, &it.name, avail, 10);
                let mut y = r.top + (l.s * 4 / 96) + l.icon + 2;
                let bottom = y + lines.len() as i32 * line_h + 2;
                if w.sel.contains(&i) && bottom > r.bottom - 2 {
                    // The highlight goes round the whole name.
                    round_fill(mem, &RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom }, st.sel, Some(st.sel_edge), 8);
                }
                for ln in lines {
                    let mut lr = RECT { left: r.left + 2, top: y, right: r.right - 2, bottom: y + line_h };
                    let fmt = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                    if st.shadow {
                        LABEL_JOBS.with(|j| j.borrow_mut().push((ln.clone(), lr, fmt.0, label_font.0 as isize)));
                    }
                    text_at(mem, &ln, &mut lr, fmt, st.text, false);
                    y += line_h;
                }
            }
            if let Some(at) = w.drop_at {
                // Where dragged icons will land: a bar at the front of that spot.
                let r = item_rect(&l, &cr, w.scroll, at);
                let bar = RECT { left: r.left - l.s * 2 / 96, top: r.top + l.s * 4 / 96, right: r.left + l.s * 2 / 96, bottom: r.bottom - l.s * 4 / 96 };
                round_fill(mem, &bar, st.sel_edge, None, 3);
            }
            if let Some((a0, b0)) = w.marquee {
                let mr = RECT { left: a0.x.min(b0.x), top: a0.y.min(b0.y), right: a0.x.max(b0.x), bottom: a0.y.max(b0.y) };
                icons::fill_alpha(mem, &mr, st.sel_edge, 50);
                let edge = CreateSolidBrush(st.sel_edge);
                FrameRect(mem, &mr, edge);
                let _ = DeleteObject(edge.into());
            }
            SelectClipRgn(mem, None);
            let _ = DeleteObject(clip.into());
            // The scrollbar appears while the pointer is over the bound (or being dragged).
            if w.hover_win || w.sb_drag.is_some() {
                if let Some((_, thumb, _)) = scrollbar(&l, &cr, w.scroll, w.items.len()) {
                    let grip = l.s * 6 / 96;
                    let left = thumb.left + (thumb.right - thumb.left - grip) / 2;
                    let pr = RECT { left, top: thumb.top, right: left + grip, bottom: thumb.bottom };
                    let hot = w.hover == Hit::Scroll || w.sb_drag.is_some();
                    icons::pill(mem, &pr, if hot { st.text } else { st.dim }, if hot { 230 } else { 150 });
                }
            }
            // (A demo recording can ask for the empty-bound hint to be left out.)
            if w.items.is_empty() && std::env::var_os("BOUNDS_DEMO_NOHINT").is_none() {
                let mut r = RECT { top: l.title_h, ..cr };
                let msg = if portal { "This folder is empty" } else { "Drag icons here" };
                text_at(mem, msg, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE, st.dim, false);
            }
        }
        if let Some((c, wpx)) = st.outline {
            // All the way round the bound as it shows: with the title bar hidden, from the top of the
            // body (the strip above it is empty), and never under a clip left over from drawing the title.
            SelectClipRgn(mem, None);
            let bt = body_top_a(a, hwnd, &cr);
            let wpx = (wpx * l.s / 96).max(1);
            let pen = CreatePen(PS_SOLID, wpx, c);
            let (op, ob) = (SelectObject(mem, pen.into()), SelectObject(mem, GetStockObject(NULL_BRUSH)));
            let rr = st.radius * l.s / 96;
            let half = wpx / 2;
            if is_flipped(hwnd) && cr.bottom > l.title_h + 2 {
                // A drop-down is shown with its title bar and body swapped, so the outline is drawn in
                // two clipped pieces that join up once they are.
                let (th, h) = (l.title_h, cr.bottom);
                let body = CreateRectRgn(0, th, cr.right, h);
                SelectClipRgn(mem, Some(body));
                let _ = RoundRect(mem, half, th + half, cr.right - half, th + h - half, rr, rr);
                let head = CreateRectRgn(0, 0, cr.right, th);
                SelectClipRgn(mem, Some(head));
                let _ = RoundRect(mem, half, -(h - th) + half, cr.right - half, th - half, rr, rr);
                SelectClipRgn(mem, None);
                let _ = DeleteObject(body.into());
                let _ = DeleteObject(head.into());
            } else {
                let _ = RoundRect(mem, half, bt + half, cr.right - half, cr.bottom - half, rr, rr);
            }
            SelectObject(mem, op);
            SelectObject(mem, ob);
            let _ = DeleteObject(pen.into());
        }
        Some(())
    });
}

pub(crate) fn win_index_ro(a: &App, hwnd: HWND) -> Option<usize> {
    a.wins.iter().position(|w| w.hwnd == hwnd)
}
pub(crate) fn members_ro(a: &App, group: u32) -> Vec<usize> {
    members(a, group)
}

pub(crate) fn round_corners(hwnd: HWND) {
    let radius = app(|a| {
        let wi = win_index(a, hwnd)?;
        let g = a.wins[wi].group;
        a.data.iter().find(|d| d.id == g).map(|d| style_of(a, &d.theme).radius)
    })
    .flatten()
    .unwrap_or(12);
    unsafe {
        let cr = client(hwnd);
        let r = radius * dpi_of(hwnd) / 96;
        let bt = app(|a| body_top_a(a, hwnd, &cr)).unwrap_or(0);
        let rgn = CreateRoundRectRgn(0, bt, cr.right + 1, cr.bottom + 1, r, r);
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

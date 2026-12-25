//! A theme's border: one picture cut in nine. The four corners keep their shape, the edges between
//! them stretch or repeat, and any side may stick out of the bound (a hedge along the top, papers out
//! of the right side). Everything here works on plain pixels (premultiplied BGRA), so the desktop, the
//! previews in the settings window and the tests all draw the very same thing.

/// How an edge between two corners is filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fill {
    #[default]
    Stretch,
    /// Whole tiles, each made a little wider or narrower so they come out even. Where that would change
    /// them by more than a third (a short edge) they keep their size and one of them is cut.
    Fit,
    /// Tiles at their own size; the last one is cut where the corner starts.
    Repeat,
}

impl Fill {
    pub fn from_number(n: i32) -> Fill {
        match n {
            1 => Fill::Fit,
            2 => Fill::Repeat,
            _ => Fill::Stretch,
        }
    }
}

/// A border as a theme describes it. All lengths are pixels of the picture.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Frame {
    pub image: String,
    /// Where the picture is cut: this much from the left, top, right and bottom are the corners' size.
    pub slice: [i32; 4],
    /// How much of the left, top, right and bottom lies outside the bound.
    pub out: [i32; 4],
    /// Size on screen, in percent of the picture's own (at 100% display scaling).
    pub size: i32,
    pub across: Fill,
    pub down: Fill,
    /// How far the corners lie over the edges next to them, across and down (their soft side hides the join).
    pub lap: [i32; 2],
    /// Cover the inside of the bound with the middle of the picture, repeated (ruled paper, a grid).
    pub middle: bool,
    /// This many rows of the picture, from the bound's top edge down, are the title bar: they are made exactly
    /// as tall as it is, whatever its height. 0: the picture leaves the title bar alone.
    pub bar: i32,
    /// For ruled paper: the row of the picture, in its repeated middle, on which a line is. Notes are written on
    /// these lines. 0: there are none.
    pub rule: i32,
}

impl Frame {
    /// A first guess at how to cut a picture someone chose, for the editor to start from. A see-through hole in
    /// the middle is where the bound goes; a long, low picture lies along the top; any other is a background
    /// with its middle repeated.
    pub fn suggest(image: &str, p: &Pic) -> Frame {
        let (w, h) = (p.w, p.h);
        let base = Frame { image: image.to_string(), size: 100, across: Fill::Fit, down: Fill::Fit, ..Default::default() };
        if p.is_empty() {
            return base;
        }
        // Shown about this thick at 100% display scaling.
        let size = |thick: i32| (64 * 100 / thick.max(1)).clamp(5, 100);
        let hole = p.widest_hole();
        // A long, low picture with nothing above it but sky is a top, not a border without one.
        let low = w * 2 >= h * 5;
        let (x0, y0, x1, y1) = match hole {
            Some(r) if !(low && r.1 == 0) => r,
            _ if low => return Frame { slice: [w / 4, h, w / 4, 0], out: [0, h * 7 / 10, 0, 0], size: size(h), ..base },
            _ => return Frame { slice: [w / 3, h / 3, w / 3, h / 3], size: size(w.max(h) / 3), middle: true, ..base },
        };
        let side = [x0, y0, w - x1, h - y1];
        // Something at the end of the top or bottom that stands out from the rest of it (a tower) belongs to the
        // corner: go in from the side until the outline is like the middle's.
        let line = |x: i32, up: bool| {
            let solid = |y: &i32| p.px[(y * w + x) as usize] >> 24 > 40;
            if up { (0..y0).find(solid).unwrap_or(y0) } else { h - 1 - (y1..h).rev().find(solid).unwrap_or(y1 - 1) }
        };
        let (mut left, mut right) = (x0, w - x1);
        for up in [true, false] {
            let third = (x1 - x0) / 3;
            let mid = (x0 + third..=x1 - 1 - third).map(|x| line(x, up));
            let (lo, hi) = mid.fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)));
            let odd = |x: &i32| !(lo - 3..=hi + 3).contains(&line(*x, up));
            left = left.max((x0..x0 + third).rev().find(odd).map_or(0, |x| x + 1));
            right = right.max((x1 - third..x1).find(odd).map_or(0, |x| w - x));
        }
        // With nothing down a side, the ends of the top and bottom still need corners.
        let end = |v: i32| if v > 0 { v } else { w / 3 };
        Frame { slice: [end(left), side[TOP], end(right), side[BOTTOM]], out: side.map(|v| v * 9 / 10), size: size(side.into_iter().max().unwrap_or(1)), ..base }
    }
}

/// A picture: `w` x `h` premultiplied BGRA pixels, top row first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pic {
    pub px: Vec<u32>,
    pub w: i32,
    pub h: i32,
}

/// One premultiplied pixel over another.
pub fn over(s: u32, d: u32) -> u32 {
    let a = s >> 24;
    if a == 0 {
        return d;
    }
    if a == 255 || d == 0 {
        return s;
    }
    let k = 255 - a;
    let part = |v: u32| {
        let t = v * k + 0x0080_0080;
        ((t + ((t >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
    };
    s + (part(d & 0x00FF_00FF) | part((d >> 8) & 0x00FF_00FF) << 8)
}

impl Pic {
    pub fn blank(w: i32, h: i32) -> Pic {
        let (w, h) = (w.max(0), h.max(0));
        Pic { px: vec![0; (w * h) as usize], w, h }
    }

    /// The largest see-through rectangle (x0, y0, x1, y1) that crosses the middle of the picture from side to
    /// side, when it is big enough to be the place for a bound.
    fn widest_hole(&self) -> Option<(i32, i32, i32, i32)> {
        let (w, h) = (self.w, self.h);
        // How many see-through pixels lie above each column, this row included.
        let mut run = vec![0; w as usize];
        let (mut best, mut most) = (None, w as i64 * h as i64 / 12);
        for y in 0..h {
            for x in 0..w {
                let clear = self.px[(y * w + x) as usize] >> 24 <= 40;
                run[x as usize] = if clear { run[x as usize] + 1 } else { 0 };
            }
            // Widen from the middle, always over the side that costs the least height.
            let (mut x0, mut x1) = (w / 2, w / 2 + 1);
            let mut tall = run[x0 as usize];
            while tall > 0 {
                let l = if x0 > 0 { run[x0 as usize - 1] } else { 0 };
                let r = if x1 < w { run[x1 as usize] } else { 0 };
                if l.max(r) < tall {
                    let area = tall as i64 * (x1 - x0) as i64;
                    if area > most {
                        (best, most) = (Some((x0, y + 1 - tall, x1, y + 1)), area);
                    }
                    tall = l.max(r);
                }
                if tall > 0 {
                    if l >= r { x0 -= 1 } else { x1 += 1 }
                }
            }
        }
        best
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Lay `s` over this picture with its top left corner at (x, y); what falls outside is left out.
    pub fn lay(&mut self, s: &Pic, x: i32, y: i32) {
        let (x0, x1) = (x.max(0), (x + s.w).min(self.w));
        let (y0, y1) = (y.max(0), (y + s.h).min(self.h));
        if x0 >= x1 {
            return;
        }
        for dy in y0..y1 {
            let d = (dy * self.w + x0) as usize;
            let f = ((dy - y) * s.w + (x0 - x)) as usize;
            let n = (x1 - x0) as usize;
            for (dp, sp) in self.px[d..d + n].iter_mut().zip(&s.px[f..f + n]) {
                *dp = over(*sp, *dp);
            }
        }
    }

    /// Make a rectangle of it see-through.
    pub fn clear(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (x0, x1) = (x0.clamp(0, self.w), x1.clamp(0, self.w));
        for y in y0.clamp(0, self.h)..y1.clamp(0, self.h) {
            if x0 < x1 {
                self.px[(y * self.w + x0) as usize..(y * self.w + x1) as usize].fill(0);
            }
        }
    }

    /// Take back from `whole` what a rounded corner of the bound leaves bare, in rows `y0` to `y1`. The bound
    /// spans `x0` to `x1`; its top (or, when `up`, bottom) edge is at row `edge`, and its corners have radius `r`.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_corners(&mut self, whole: &Pic, x0: i32, x1: i32, edge: i32, up: bool, r: i32, y0: i32, y1: i32) {
        let far = |v: i32| (r - v) as f32 - 0.5;
        for i in 0..r {
            let y = if up { edge - 1 - i } else { edge + i };
            if y < y0.max(0) || y >= y1.min(self.h) {
                continue;
            }
            for j in (0..r.min(x1 - x0)).filter(|j| far(i).hypot(far(*j)) > r as f32 - 1.0) {
                for x in [x0 + j, x1 - 1 - j] {
                    if (0..self.w).contains(&x) {
                        self.px[(y * self.w + x) as usize] = whole.px[(y * self.w + x) as usize];
                    }
                }
            }
        }
    }

    pub fn upside_down(&self) -> Pic {
        let w = self.w.max(1) as usize;
        Pic { px: self.px.chunks(w).rev().flatten().copied().collect(), w: self.w, h: self.h }
    }

    /// The rows moved up by `n`, the ones pushed out at the top coming back at the bottom.
    pub fn rolled_up(mut self, n: i32) -> Pic {
        if !self.is_empty() {
            let len = self.px.len();
            self.px.rotate_left((n.rem_euclid(self.h) * self.w) as usize % len.max(1));
        }
        self
    }

    /// The part (x, y, w, h) of the picture drawn `dw` x `dh`. Smooth both ways: every source pixel
    /// counts when it gets smaller, and nothing outside the part bleeds in.
    pub fn part(&self, x: i32, y: i32, w: i32, h: i32, dw: i32, dh: i32) -> Pic {
        let (x, y) = (x.clamp(0, self.w), y.clamp(0, self.h));
        let (w, h) = (w.min(self.w - x), h.min(self.h - y));
        if w <= 0 || h <= 0 || dw <= 0 || dh <= 0 {
            return Pic::default();
        }
        if (w, h) == (dw, dh) {
            let px = (y..y + h).flat_map(|r| self.px[(r * self.w + x) as usize..(r * self.w + x + w) as usize].iter().copied()).collect();
            return Pic { px, w, h };
        }
        let (wx, wy) = (weights(w, dw), weights(h, dh));
        let split = |p: u32| [(p & 255) as f32, (p >> 8 & 255) as f32, (p >> 16 & 255) as f32, (p >> 24) as f32];
        // Across first, into rows of the source's height.
        let mut mid = vec![[0f32; 4]; (dw * h) as usize];
        for r in 0..h {
            let row = &self.px[((y + r) * self.w + x) as usize..];
            for (c, (from, ws)) in wx.iter().enumerate() {
                let m = &mut mid[(r * dw) as usize + c];
                for (k, wt) in ws.iter().enumerate() {
                    let p = split(row[from + k]);
                    for i in 0..4 {
                        m[i] += p[i] * wt;
                    }
                }
            }
        }
        let mut out = Vec::with_capacity((dw * dh) as usize);
        for (from, ws) in &wy {
            for c in 0..dw as usize {
                let mut m = [0f32; 4];
                for (k, wt) in ws.iter().enumerate() {
                    let p = mid[(from + k) * dw as usize + c];
                    for i in 0..4 {
                        m[i] += p[i] * wt;
                    }
                }
                let a = m[3].clamp(0.0, 255.0).round();
                let ch = |v: f32| v.clamp(0.0, a).round() as u32;
                out.push((a as u32) << 24 | ch(m[2]) << 16 | ch(m[1]) << 8 | ch(m[0]));
            }
        }
        Pic { px: out, w: dw, h: dh }
    }
}

/// For each of `to` pixels: the first of the `from` pixels it is made of, and how much each counts
/// (a Catmull-Rom curve, widened when the picture gets smaller).
fn weights(from: i32, to: i32) -> Vec<(usize, Vec<f32>)> {
    let ratio = from as f32 / to as f32;
    let wide = ratio.max(1.0);
    let curve = |x: f32| {
        let x = x.abs();
        if x < 1.0 {
            1.5 * x * x * x - 2.5 * x * x + 1.0
        } else if x < 2.0 {
            -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
        } else {
            0.0
        }
    };
    (0..to)
        .map(|i| {
            let at = (i as f32 + 0.5) * ratio - 0.5;
            let a = ((at - 2.0 * wide).ceil() as i32).max(0);
            let b = ((at + 2.0 * wide).floor() as i32).min(from - 1);
            let mut ws: Vec<f32> = (a..=b).map(|k| curve((k as f32 - at) / wide)).collect();
            let sum: f32 = ws.iter().sum();
            for w in &mut ws {
                *w /= sum;
            }
            (a as usize, ws)
        })
        .collect()
}

/// A border's picture brought to its size on screen and cut up, ready to lay round a bound.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    /// Corners: top left, top right, bottom left, bottom right.
    corner: [Pic; 4],
    /// Edges: left, top, right, bottom.
    edge: [Pic; 4],
    /// Size of the left, top, right and bottom parts on screen.
    pub cut: [i32; 4],
    /// How much of each lies outside the bound.
    pub out: [i32; 4],
    lap: [i32; 2],
    across: Fill,
    down: Fill,
    middle: Option<Pic>,
    /// Where in the middle the line of ruled paper is.
    rule: Option<f32>,
    /// Height of the part that is the title bar, 0 for none. It lies next to the part outside the bound: along
    /// the top, or along the bottom when `bar_low` is set.
    bar: i32,
    bar_low: bool,
}

/// A piece of a border and where its top left corner goes, counted from the bound's.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub pic: Pic,
    pub x: i32,
    pub y: i32,
}

pub const LEFT: usize = 0;
pub const TOP: usize = 1;
pub const RIGHT: usize = 2;
pub const BOTTOM: usize = 3;

impl Art {
    /// `k` is screen pixels for each pixel of the picture.
    pub fn new(src: &Pic, f: &Frame, k: f32) -> Option<Art> {
        if src.is_empty() || k <= 0.0 {
            return None;
        }
        // The cuts leave at least a pixel between them for the edges.
        let s = |a: i32, b: i32, whole: i32| {
            let a = a.clamp(0, whole - 1);
            (a, b.clamp(0, whole - 1 - a))
        };
        let (sl, sr) = s(f.slice[LEFT], f.slice[RIGHT], src.w);
        // (A picture that is all top has no rows left over for the sides, and needs none.)
        let (st, sb) = if f.slice[TOP] >= src.h { (src.h, 0) } else { s(f.slice[TOP], f.slice[BOTTOM], src.h) };
        let px = |v: i32| (v as f32 * k).round() as i32;
        let keep = |v: i32| if v > 0 { px(v).max(1) } else { 0 };
        let cut = [keep(sl), keep(st), keep(sr), keep(sb)];
        let (mw, mh) = (src.w - sl - sr, src.h - st - sb);
        let (tw, th) = (px(mw).max(1), px(mh).max(1));
        let (rx, by) = (src.w - sr, src.h - sb);
        Some(Art {
            corner: [src.part(0, 0, sl, st, cut[LEFT], cut[TOP]), src.part(rx, 0, sr, st, cut[RIGHT], cut[TOP]), src.part(0, by, sl, sb, cut[LEFT], cut[BOTTOM]), src.part(rx, by, sr, sb, cut[RIGHT], cut[BOTTOM])],
            edge: [src.part(0, st, sl, mh, cut[LEFT], th), src.part(sl, 0, mw, st, tw, cut[TOP]), src.part(rx, st, sr, mh, cut[RIGHT], th), src.part(sl, by, mw, sb, tw, cut[BOTTOM])],
            cut,
            out: f.out.map(|v| px(v.max(0))),
            lap: f.lap.map(|v| px(v.max(0))),
            across: f.across,
            down: f.down,
            rule: (f.middle && f.rule > st && f.rule < by).then(|| (f.rule - st) as f32 * th as f32 / mh as f32),
            middle: (f.middle && mh > 0).then(|| src.part(sl, st, mw, mh, tw, th)),
            bar: 0,
            bar_low: false,
        })
    }

    /// Make `rows` of the border, next to the part outside the bound, exactly `bar` tall: they are its title bar.
    /// `low`: they are along the bottom.
    pub fn with_bar(mut self, rows: i32, bar: i32, low: bool) -> Art {
        let side = if low { BOTTOM } else { TOP };
        let have = rows.min(self.cut[side] - self.out[side]);
        if have <= 0 || bar <= 0 {
            return self;
        }
        if have != bar {
            let h = self.cut[side];
            let at = if low { h - self.out[BOTTOM] - have } else { self.out[TOP] };
            let sized = |p: &Pic| {
                if p.is_empty() {
                    return Pic::default();
                }
                let mut o = Pic::blank(p.w, h + bar - have);
                o.lay(&p.part(0, 0, p.w, at, p.w, at), 0, 0);
                o.lay(&p.part(0, at, p.w, have, p.w, bar), 0, at);
                o.lay(&p.part(0, at + have, p.w, h - at - have, p.w, h - at - have), 0, at + bar);
                o
            };
            let (a, b) = if low { (2, 3) } else { (0, 1) };
            self.corner[a] = sized(&self.corner[a]);
            self.corner[b] = sized(&self.corner[b]);
            self.edge[side] = sized(&self.edge[side]);
            self.cut[side] += bar - have;
        }
        (self.bar, self.bar_low) = (bar, low);
        self
    }

    /// Does part of it take the title bar's place?
    pub fn has_bar(&self) -> bool {
        self.bar > 0
    }

    /// For a bound whose title bar is hidden: that part of the picture stays where it is, above the body.
    pub fn above_body(mut self) -> Art {
        if !self.bar_low {
            self.out[TOP] += std::mem::take(&mut self.bar);
        }
        self
    }

    /// For a drop-down, whose title is at the bottom: the title bar's part of the top goes there, the right way
    /// up, and what stood on it is left out. A border that goes all the way round keeps its corners.
    pub fn bar_below(mut self) -> Art {
        let (bar, top, below) = (self.bar, self.out[TOP], self.out[BOTTOM]);
        let on = self.cut[BOTTOM] - below;
        let round = self.cut[BOTTOM] > 0;
        let made = |high: &Pic, low: &Pic| {
            let mut p = Pic::blank(high.w.max(low.w), bar + below);
            p.lay(&high.part(0, top, high.w, bar, high.w, bar), 0, 0);
            p.lay(low, 0, bar - on);
            p
        };
        let [c0, c1, c2, c3] = &self.corner;
        self.corner = if round { [Pic::default(), Pic::default(), made(c0, c2), made(c1, c3)] } else { Default::default() };
        self.edge[BOTTOM] = made(&self.edge[TOP], &self.edge[BOTTOM]);
        self.edge[TOP] = Pic::default();
        self.cut[TOP] = 0;
        self.out[TOP] = 0;
        self.cut[BOTTOM] = bar + below;
        self.bar_low = true;
        self
    }

    /// The same border upside down: what was along the top hangs from the bottom.
    pub fn upside_down(&self) -> Art {
        let c = &self.corner;
        let e = &self.edge;
        let swap = |v: [i32; 4]| [v[LEFT], v[BOTTOM], v[RIGHT], v[TOP]];
        Art {
            corner: [c[2].upside_down(), c[3].upside_down(), c[0].upside_down(), c[1].upside_down()],
            edge: [e[LEFT].upside_down(), e[BOTTOM].upside_down(), e[RIGHT].upside_down(), e[TOP].upside_down()],
            cut: swap(self.cut),
            out: swap(self.out),
            middle: self.middle.as_ref().map(|m| m.upside_down()),
            rule: self.rule.zip(self.middle.as_ref()).map(|(r, m)| m.h as f32 - r),
            bar_low: !self.bar_low,
            ..self.clone()
        }
    }

    /// The top part moved to the bottom as it is (a picture made for hanging below).
    pub fn at_bottom(&self) -> Art {
        let mut a = self.upside_down();
        for p in a.corner.iter_mut().chain(a.edge.iter_mut()).chain(a.middle.iter_mut()) {
            *p = p.upside_down();
        }
        a.rule = self.rule;
        a
    }

    /// The border for a bound `bw` wide: the whole of it made smaller when both ends do not fit.
    pub fn fitted(&self, bw: i32) -> std::borrow::Cow<'_, Art> {
        let need = (self.cut[LEFT] - self.out[LEFT]).max(0) + (self.cut[RIGHT] - self.out[RIGHT]).max(0);
        if need <= bw || bw <= 0 {
            return std::borrow::Cow::Borrowed(self);
        }
        let s = bw as f32 / need as f32;
        let small = |p: &Pic| if p.is_empty() { Pic::default() } else { p.part(0, 0, p.w, p.h, ((p.w as f32 * s) as i32).max(1), ((p.h as f32 * s).round() as i32).max(1)) };
        let corner = self.corner.each_ref().map(small);
        let edge = self.edge.each_ref().map(small);
        let len = |v: i32| if v > 0 { ((v as f32 * s).round() as i32).max(1) } else { 0 };
        let wide = |v: i32| if v > 0 { ((v as f32 * s) as i32).max(1) } else { 0 };
        let small = Art {
            corner,
            edge,
            cut: [wide(self.cut[LEFT]), len(self.cut[TOP]), wide(self.cut[RIGHT]), len(self.cut[BOTTOM])],
            out: [wide(self.out[LEFT]), len(self.out[TOP]), wide(self.out[RIGHT]), len(self.out[BOTTOM])],
            lap: self.lap.map(|v| (v as f32 * s) as i32),
            across: self.across,
            down: self.down,
            middle: self.middle.clone(),
            rule: self.rule,
            bar: 0,
            bar_low: false,
        };
        // (The title bar does not get smaller with it.)
        std::borrow::Cow::Owned(small.with_bar(len(self.bar), self.bar, self.bar_low))
    }

    /// The whole top (or bottom) of the border for a bound `bw` wide.
    pub fn row(&self, side: usize, bw: i32) -> Option<Placed> {
        let h = self.cut[side];
        let w = bw + self.out[LEFT] + self.out[RIGHT];
        if h <= 0 || w <= 0 {
            return None;
        }
        let (a, b) = if side == TOP { (&self.corner[0], &self.corner[1]) } else { (&self.corner[2], &self.corner[3]) };
        let mut pic = Pic::blank(w, h);
        let from = if a.w > 0 { a.w - self.lap[0] } else { 0 };
        let to = if b.w > 0 { w - b.w + self.lap[0] } else { w };
        run(&mut pic, &self.edge[side], from, to - from, self.lap[0], self.across, true);
        pic.lay(a, 0, 0);
        pic.lay(b, w - b.w, 0);
        Some(Placed { pic, x: -self.out[LEFT], y: if side == TOP { -self.out[TOP] } else { -(h - self.out[BOTTOM]) } })
    }

    /// The left (or right) edge between the corners of a bound `bh` tall.
    pub fn side(&self, side: usize, bw: i32, bh: i32) -> Option<Placed> {
        let w = self.cut[side];
        let from = if self.cut[TOP] > 0 { self.cut[TOP] - self.out[TOP] - self.lap[1] } else { 0 };
        let to = if self.cut[BOTTOM] > 0 { bh - (self.cut[BOTTOM] - self.out[BOTTOM]) + self.lap[1] } else { bh };
        if w <= 0 || to <= from {
            return None;
        }
        let mut pic = Pic::blank(w, to - from);
        run(&mut pic, &self.edge[side], 0, to - from, self.lap[1], self.down, false);
        Some(Placed { pic, x: if side == LEFT { -self.out[LEFT] } else { bw + self.out[RIGHT] - w }, y: from })
    }

    /// Every piece round a bound `bw` x `bh`, in the order they are drawn.
    pub fn pieces(&self, bw: i32, bh: i32) -> Vec<Placed> {
        let low = |mut p: Placed| {
            p.y += bh;
            p
        };
        [self.side(LEFT, bw, bh), self.side(RIGHT, bw, bh), self.row(BOTTOM, bw).map(low), self.row(TOP, bw)].into_iter().flatten().collect()
    }

    /// The part of the border that lies on the bound.
    pub fn inside(&self, bw: i32, bh: i32) -> Pic {
        let art = self.fitted(bw);
        let mut p = Pic::blank(bw, bh);
        art.lay_middle(&mut p, 0, 0, bw, bh);
        for q in art.pieces(bw, bh) {
            p.lay(&q.pic, q.x, q.y);
        }
        p
    }

    /// The repeated middle, between the edges of a bound lying at (x, y) in `p`.
    fn lay_middle(&self, p: &mut Pic, x: i32, y: i32, bw: i32, bh: i32) {
        let Some(m) = &self.middle else { return };
        let on = |i: usize| (self.cut[i] - self.out[i]).max(0);
        let (x1, y1) = (bw - on(RIGHT), bh - on(BOTTOM));
        let mut oy = on(TOP);
        while oy < y1 {
            let mut ox = on(LEFT);
            while ox < x1 {
                let (w, h) = (m.w.min(x1 - ox), m.h.min(y1 - oy));
                if (w, h) == (m.w, m.h) {
                    p.lay(m, x + ox, y + oy);
                } else {
                    p.lay(&m.part(0, 0, w, h, w, h), x + ox, y + oy);
                }
                ox += m.w;
            }
            oy += m.h;
        }
    }

    /// The lines of ruled paper: how far below the bound's top edge the first one is, and how far apart they are.
    pub fn rules(&self) -> Option<(f32, i32)> {
        Some(((self.cut[TOP] - self.out[TOP]).max(0) as f32 + self.rule?, self.middle.as_ref()?.h))
    }

    /// The same paper with its lines `apart` from each other.
    pub fn with_rules(&self, apart: i32) -> Art {
        let mut a = self.clone();
        if let Some(m) = self.middle.as_ref().filter(|m| m.h > 0 && apart > 0) {
            a.rule = self.rule.map(|r| r * apart as f32 / m.h as f32);
            a.middle = Some(m.part(0, 0, m.w, m.h, m.w, apart));
            // (The lines go on to the edge of the paper, which is in the side pieces.)
            for i in [LEFT, RIGHT] {
                let e = &self.edge[i];
                a.edge[i] = e.part(0, 0, e.w, e.h, e.w, apart);
            }
        }
        a
    }

    /// Room the border needs round a bound at least `min_h` tall: left, top, right, bottom.
    pub fn margins(&self, min_h: i32) -> [i32; 4] {
        [
            self.out[LEFT],
            self.out[TOP].max(self.cut[BOTTOM] - self.out[BOTTOM] - min_h),
            self.out[RIGHT],
            self.out[BOTTOM].max(self.cut[TOP] - self.out[TOP] - min_h),
        ]
    }

    /// The whole border in one picture, and where the bound's top left corner is in it.
    pub fn whole(&self, bw: i32, bh: i32) -> (Pic, i32, i32) {
        let art = self.fitted(bw);
        let m = art.margins(bh);
        let mut p = Pic::blank(bw + m[LEFT] + m[RIGHT], bh + m[TOP] + m[BOTTOM]);
        art.lay_middle(&mut p, m[LEFT], m[TOP], bw, bh);
        for q in art.pieces(bw, bh) {
            p.lay(&q.pic, q.x + m[LEFT], q.y + m[TOP]);
        }
        (p, m[LEFT], m[TOP])
    }
}

/// Fill `len` pixels of `dst` from `at` on with an edge's tile, going across or down. `soft`: how far the
/// corners lie over it.
fn run(dst: &mut Pic, tile: &Pic, at: i32, len: i32, soft: i32, fill: Fill, across: bool) {
    if tile.is_empty() || len <= 0 {
        return;
    }
    let size = if across { tile.w } else { tile.h };
    let sized = |n: i32| if across { tile.part(0, 0, tile.w, tile.h, n, tile.h) } else { tile.part(0, 0, tile.w, tile.h, tile.w, n) };
    let put = |dst: &mut Pic, p: &Pic, o: i32| if across { dst.lay(p, o, 0) } else { dst.lay(p, 0, o) };
    // As many whole tiles as change their size the least.
    let off = |n: i32| (len - n * size).abs() as f32 / (n * size) as f32;
    let low = (len / size).max(1);
    let whole = if off(low + 1) < off(low) { low + 1 } else { low };
    match fill {
        Fill::Stretch => put(dst, &sized(len), at),
        Fill::Fit if off(whole) < 0.34 => {
            let mut last: Option<Pic> = None;
            for i in 0..whole {
                let (a, b) = (len * i / whole, len * (i + 1) / whole);
                let have = last.as_ref().map(|p| if across { p.w } else { p.h });
                if have != Some(b - a) {
                    last = Some(sized(b - a));
                }
                if let Some(p) = &last {
                    put(dst, p, at + a);
                }
            }
        }
        Fill::Fit if soft > 0 => {
            // Each corner's side carries on from it, and the two meet softly half way.
            let strip = |first: i32| {
                let mut p = if across { Pic::blank(len, tile.h) } else { Pic::blank(tile.w, len) };
                let mut o = first;
                while o < len {
                    put(&mut p, tile, o);
                    o += size;
                }
                p
            };
            let (mut a, b) = (strip(0), strip((len % size) - size));
            let half = (soft * 2).min(len / 2).max(1);
            for y in 0..a.h {
                for x in 0..a.w {
                    let t = (((if across { x } else { y }) - (len / 2 - half)) as f32 / (2 * half) as f32).clamp(0.0, 1.0);
                    let i = (y * a.w + x) as usize;
                    a.px[i] = mix(a.px[i], b.px[i], t * t * (3.0 - 2.0 * t));
                }
            }
            put(dst, &a, at);
        }
        Fill::Fit | Fill::Repeat => {
            let mut o = 0;
            while o < len {
                if o + size > len {
                    let n = len - o;
                    let cut = if across { tile.part(0, 0, n, tile.h, n, tile.h) } else { tile.part(0, 0, tile.w, n, tile.w, n) };
                    put(dst, &cut, at + o);
                } else {
                    put(dst, tile, at + o);
                }
                o += size;
            }
        }
    }
}

/// `t` of the way from one premultiplied colour to another.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    (0..4).fold(0, |v, i| {
        let (p, q) = ((a >> (i * 8) & 0xFF) as f32, (b >> (i * 8) & 0xFF) as f32);
        v | ((p + (q - p) * t).round() as u32) << (i * 8)
    })
}

/// A soft shade for words that lie on a picture, made of the picture itself: `px` (opaque, `w` x `h`) smoothed, and
/// as dark as light words need or as light as dark ones do. The colours stay the picture's own.
pub fn shaded(px: &[u32], w: i32, h: i32, blur: i32, light_words: bool) -> Vec<u32> {
    let (wu, hu) = (w.max(0) as usize, h.max(0) as usize);
    if wu == 0 || hu == 0 || px.len() < wu * hu {
        return vec![];
    }
    let mut c: Vec<[f32; 3]> = px[..wu * hu].iter().map(|p| [16, 8, 0].map(|s| ((p >> s) & 0xFF) as f32)).collect();
    // Two rounds of averaging, along the rows and down the columns.
    let b = blur.max(0) as usize;
    for round in 0..4 {
        let (len, lines, step, line) = if round % 2 == 0 { (wu, hu, 1, wu) } else { (hu, wu, wu, 1) };
        for l in 0..lines {
            let old: Vec<[f32; 3]> = (0..len).map(|i| c[l * line + i * step]).collect();
            for i in 0..len {
                let part = &old[i.saturating_sub(b)..(i + b + 1).min(len)];
                c[l * line + i * step] = [0, 1, 2].map(|k| part.iter().map(|p| p[k]).sum::<f32>() / part.len() as f32);
            }
        }
    }
    c.iter()
        .zip(px)
        .map(|(c, p)| {
            // A little of its grain stays, so it does not look like a patch.
            let v = [0, 1, 2].map(|k| c[k] * 0.85 + ((p >> (16 - 8 * k as u32)) & 0xFF) as f32 * 0.15);
            let bright = v[0] * 0.299 + v[1] * 0.587 + v[2] * 0.114;
            let v = if light_words {
                let f = (SHADE_DARK / bright.max(1.0)).min(0.85);
                v.map(|x| x * f)
            } else {
                let f = ((255.0 - SHADE_LIGHT) / (255.0 - bright).max(1.0)).min(0.85);
                v.map(|x| 255.0 - (255.0 - x) * f)
            };
            let [r, g, b] = v.map(|x| x.round().clamp(0.0, 255.0) as u32);
            0xFF00_0000 | (r << 16) | (g << 8) | b
        })
        .collect()
}

/// The average colour of some pixels, as 0xRRGGBB.
pub fn average(px: impl Iterator<Item = u32>) -> u32 {
    let (mut s, mut n) = ([0u64; 3], 0u64);
    for p in px {
        for (k, v) in s.iter_mut().enumerate() {
            *v += ((p >> (16 - 8 * k as u32)) & 0xFF) as u64;
        }
        n += 1;
    }
    s.iter().fold(0, |c, v| (c << 8) | (v / n.max(1)) as u32)
}

fn bright(c: u32) -> f32 {
    ((c >> 16) & 0xFF) as f32 * 0.299 + ((c >> 8) & 0xFF) as f32 * 0.587 + (c & 0xFF) as f32 * 0.114
}

/// The colours for words, and for quieter ones, on a picture of about the colour `on`: the theme's `text` and `dim`,
/// or its `body` where that needs less of a shade behind it. (All 0xRRGGBB.) And whether it is the body's.
pub fn words_on(on: u32, text: u32, dim: u32, body: u32) -> (u32, u32, bool) {
    let needs = |c: u32| if bright(c) > 128.0 { bright(on) - SHADE_DARK } else { SHADE_LIGHT - bright(on) }.max(0.0);
    if needs(body) >= needs(text) {
        return (text, dim, false);
    }
    let quiet = [16, 8, 0].iter().fold(0, |c, s| (c << 8) | (((body >> s) & 0xFF) * 4 + ((on >> s) & 0xFF)) / 5);
    (body, quiet, true)
}

/// The colour of a shade under `words` on a picture of about the colour `on`, where one colour has to do.
pub fn shade_of(on: u32, words: u32) -> u32 {
    shaded(&[on], 1, 1, 0, bright(words) > 128.0)[0] & 0x00FF_FFFF
}

/// How bright a shade is at most under light words, and at least under dark ones (0..255).
const SHADE_DARK: f32 = 70.0;
const SHADE_LIGHT: f32 = 196.0;

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF0000;
    const GREEN: u32 = 0xFF00FF00;
    const BLUE: u32 = 0xFF0000FF;

    /// 30 x 30: red corners 10 x 10, green edges, blue middle.
    fn nine() -> (Pic, Frame) {
        let mut p = Pic::blank(30, 30);
        for y in 0..30 {
            for x in 0..30 {
                let (ex, ey) = (!(10..20).contains(&x), !(10..20).contains(&y));
                p.px[y * 30 + x] = if ex && ey { RED } else if ex || ey { GREEN } else { BLUE };
            }
        }
        (p, Frame { image: "x".into(), slice: [10; 4], out: [6; 4], size: 100, ..Default::default() })
    }

    #[test]
    fn a_shade_is_the_picture_made_readable() {
        let pic: Vec<u32> = (0..40 * 20).map(|i| if i % 7 == 0 { 0xFFF0F0F0 } else { 0xFF3C9A3C }).collect();
        for light in [true, false] {
            let s = shaded(&pic, 40, 20, 8, light);
            assert_eq!(s.len(), pic.len());
            for p in &s {
                let b = bright(*p);
                assert!(if light { b < SHADE_DARK + 25.0 } else { b > SHADE_LIGHT - 25.0 }, "{light}: {b}");
                // Still green.
                assert!((p >> 8) & 0xFF > (p >> 16) & 0xFF && (p >> 8) & 0xFF > p & 0xFF);
            }
        }
        assert!(shaded(&pic, 0, 20, 8, true).is_empty() && shaded(&pic[..5], 40, 20, 8, true).is_empty());
    }

    #[test]
    fn words_on_a_picture_take_the_tone_that_stands_out() {
        let (cream, grey, slate) = (0xF6F3EA, 0xBDB8AA, 0x24262C);
        // Pale stone: the dark one, with a quieter one a little towards the stone.
        let (ink, dim, other) = words_on(0xC8B99B, cream, grey, slate);
        assert!(ink == slate && other && bright(dim) > bright(slate) && bright(dim) < 100.0);
        // Dark wood: the theme's own.
        assert_eq!(words_on(0x5A3A20, cream, grey, slate), (cream, grey, false));
        // A light theme on leaves: light words.
        assert_eq!(words_on(0x46822C, 0x1F3319, 0x5B7350, 0xF1F5E6).0, 0xF1F5E6);
        assert!(bright(shade_of(0x46822C, 0xF1F5E6)) <= SHADE_DARK + 1.0 && bright(shade_of(0xC8B99B, slate)) >= SHADE_LIGHT - 1.0);
        assert_eq!(average([0xFF102030, 0xFF304050].into_iter()), 0x203040);
        assert_eq!(average(std::iter::empty()), 0);
    }

    #[test]
    fn corners_keep_their_size_whatever_the_bound() {
        let (p, f) = nine();
        for fill in [Fill::Stretch, Fill::Fit, Fill::Repeat] {
            let art = Art::new(&p, &Frame { across: fill, down: fill, ..f.clone() }, 1.0).unwrap();
            for (bw, bh) in [(40, 40), (333, 57), (91, 700)] {
                let (w, ox, oy) = art.whole(bw, bh);
                assert_eq!((w.w, w.h, ox, oy), (bw + 12, bh + 12, 6, 6));
                let at = |x: i32, y: i32| w.px[(y * w.w + x) as usize];
                assert_eq!((at(0, 0), at(9, 9), at(w.w - 1, 0), at(w.w - 10, 9), at(9, w.h - 1), at(w.w - 10, w.h - 10)), (RED, RED, RED, RED, RED, RED));
                assert_eq!((at(10, 0), at(w.w - 11, 9), at(0, 10), at(w.w - 1, w.h - 11)), (GREEN, GREEN, GREEN, GREEN));
                // The middle is the bound's own: nothing of the border lies there.
                assert_eq!((at(10, 10), at(w.w / 2, w.h / 2)), (0, 0));
                // On the bound itself: what is left of the corners after the part outside.
                let i = art.inside(bw, bh);
                assert_eq!((i.px[0], i.px[3], i.px[4], i.px[(5 * bw + 5) as usize]), (RED, RED, GREEN, 0));
            }
        }
    }

    #[test]
    fn the_middle_repeats_between_the_edges() {
        let (p, f) = nine();
        let art = Art::new(&p, &Frame { middle: true, ..f }, 1.0).unwrap();
        let i = art.inside(57, 43);
        assert!(i.px.iter().all(|p| p >> 24 == 255));
        assert_eq!((i.px[(4 * 57 + 4) as usize], i.px[(38 * 57 + 52) as usize], i.px[(38 * 57 + 53) as usize]), (BLUE, BLUE, GREEN));
        // Rolled up to its title bar there is no room for a middle, and that is fine.
        assert_eq!(art.inside(57, 8).h, 8);
    }

    #[test]
    fn a_narrow_bound_gets_a_smaller_border_not_a_squeezed_one() {
        let (p, f) = nine();
        let art = Art::new(&p, &Frame { out: [0; 4], ..f }, 1.0).unwrap();
        let small = art.fitted(10);
        assert_eq!(small.cut, [5, 5, 5, 5]);
        assert_eq!(art.whole(10, 40).0.w, 10);
        assert!(matches!(art.fitted(20), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn whole_tiles_come_out_even() {
        // A tile of ten: nine pixels blue, one red. Fitted, every red line stays inside the run.
        let mut tile = Pic::blank(10, 1);
        tile.px.fill(BLUE);
        tile.px[0] = RED;
        for len in [7, 10, 24, 26, 101] {
            let mut d = Pic::blank(len, 1);
            run(&mut d, &tile, 0, len, 0, Fill::Fit, true);
            assert!(d.px.iter().all(|p| p >> 24 == 255), "gap at {len}");
            assert!(d.px[0] & 0xFF0000 > 0x800000);
        }
        let mut d = Pic::blank(25, 1);
        run(&mut d, &tile, 0, 25, 0, Fill::Repeat, true);
        assert_eq!((d.px[0], d.px[10], d.px[20], d.px[24]), (RED, RED, RED, BLUE));
        // Half a tile's room is not a tile squeezed to half its width: it is cut.
        let mut d = Pic::blank(5, 1);
        run(&mut d, &tile, 0, 5, 0, Fill::Fit, true);
        assert_eq!(d.px, [RED, BLUE, BLUE, BLUE, BLUE]);
        // One and a half tiles' room is two narrower ones, not one and a cut one.
        let mut d = Pic::blank(15, 1);
        run(&mut d, &tile, 0, 15, 0, Fill::Fit, true);
        let red = |i: usize| d.px[i] & 0xFF0000 > 0x800000;
        assert!(red(0) && (red(7) || red(8)) && !red(4) && !red(12), "{:x?}", d.px);
        // With soft corners both ends carry on from their corner: it starts like a tile and ends like one.
        for len in [5, 6] {
            let mut d = Pic::blank(len, 1);
            tile.px[9] = GREEN;
            run(&mut d, &tile, 0, len, 1, Fill::Fit, true);
            assert_eq!((d.px[0], d.px[len as usize - 1]), (RED, GREEN));
            assert!(d.px.iter().all(|p| p >> 24 == 255));
        }
    }

    #[test]
    fn rounded_corners_leave_no_gap() {
        // A bound from 5 to 35 across with its top at row 6: cut out, then its corners filled again.
        let whole = Pic { px: vec![RED; 40 * 20], w: 40, h: 20 };
        let mut p = whole.clone();
        p.clear(5, 6, 35, 20);
        p.fill_corners(&whole, 5, 35, 6, false, 2, 6, 20);
        let at = |p: &Pic, x: i32, y: i32| p.px[(y * 40 + x) as usize] != 0;
        assert!(at(&p, 5, 6) && at(&p, 6, 6) && at(&p, 5, 7) && at(&p, 34, 6) && at(&p, 33, 6) && at(&p, 34, 7));
        assert!(!at(&p, 6, 7) && !at(&p, 7, 6) && !at(&p, 5, 8) && !at(&p, 33, 7) && !at(&p, 20, 6));
        // The same at the bottom; square corners need nothing.
        let mut q = whole.clone();
        q.clear(5, 0, 35, 12);
        let square = q.clone();
        q.fill_corners(&whole, 5, 35, 12, true, 0, 0, 12);
        assert_eq!(q, square);
        q.fill_corners(&whole, 5, 35, 12, true, 2, 0, 12);
        assert!(at(&q, 5, 11) && at(&q, 6, 11) && at(&q, 5, 10) && !at(&q, 6, 10) && !at(&q, 5, 9));
        // Bigger than the picture: no harm done.
        q.fill_corners(&whole, -9, 60, 3, true, 30, -5, 50);
    }

    #[test]
    fn a_chosen_picture_gets_sensible_cuts() {
        // A ring: 20 thick on the left, 30 on top, 10 on the right, none at the bottom.
        let mut p = Pic::blank(200, 160);
        for y in 0..160 {
            for x in 0..200 {
                if x < 20 || x >= 190 || y < 30 {
                    p.px[(y * 200 + x) as usize] = RED;
                }
            }
        }
        let f = Frame::suggest("a.png", &p);
        assert_eq!((f.slice, f.out, f.middle), ([20, 30, 10, 0], [18, 27, 9, 0], false));
        assert!(Art::new(&p, &f, f.size as f32 / 100.0).is_some());
        // Only a top: it still has ends.
        let mut top = Pic::blank(90, 80);
        top.px[..90 * 20].fill(RED);
        assert_eq!(Frame::suggest("a.png", &top).slice, [30, 20, 30, 0]);
        // A full picture is a background, a long low one goes along the top.
        let full = |w: i32, h: i32| Frame::suggest("a.png", &Pic { px: vec![RED; (w * h) as usize], w, h });
        assert!(full(300, 300).middle && full(300, 300).slice == [100; 4] && full(300, 300).out == [0; 4]);
        assert_eq!((full(400, 80).slice, full(400, 80).out), ([100, 80, 100, 0], [0, 56, 0, 0]));
        // The opening need not be in the centre, and what stands up at the ends belongs to the corners.
        let mut castle = Pic::blank(200, 200);
        for y in 0..200 {
            for x in 0..200 {
                let tower = y < 120 && !(40..160).contains(&x);
                if tower || (50..120).contains(&y) || !(20..180).contains(&x) || y >= 190 {
                    castle.px[(y * 200 + x) as usize] = RED;
                }
            }
        }
        let f = Frame::suggest("a.png", &castle);
        assert_eq!((f.slice, f.out, f.middle), ([40, 120, 40, 10], [18, 108, 18, 9], false));
        // Nothing at all, or a single pixel: no harm done.
        assert_eq!(Frame::suggest("a.png", &Pic::default()).slice, [0; 4]);
        for (w, h) in [(1, 1), (2, 5), (50, 50)] {
            let e = Pic::blank(w, h);
            let _ = Art::new(&e, &Frame::suggest("a.png", &e), 1.0).map(|a| a.whole(60, 40));
        }
    }

    #[test]
    fn upside_down_swaps_top_and_bottom() {
        let (p, f) = nine();
        let art = Art::new(&p, &Frame { slice: [10, 10, 10, 5], out: [6, 7, 6, 1], ..f }, 1.0).unwrap();
        let u = art.upside_down();
        assert_eq!((u.cut, u.out), ([10, 5, 10, 10], [6, 1, 6, 7]));
        assert_eq!(u.upside_down(), art);
        assert_eq!(art.at_bottom().cut, u.cut);
    }

    #[test]
    fn a_picture_that_is_all_top_has_no_sides() {
        let (p, f) = nine();
        let art = Art::new(&p, &Frame { slice: [10, 30, 10, 0], out: [2, 20, 2, 0], ..f }, 0.5).unwrap();
        assert_eq!(art.cut, [5, 15, 5, 0]);
        assert_eq!(art.pieces(100, 60).len(), 3, "the sides reach down from the top row");
        assert!(art.row(BOTTOM, 100).is_none());
        assert_eq!(art.margins(3), [1, 10, 1, 2]);
    }

    #[test]
    fn making_a_picture_smaller_keeps_its_colour_and_edges() {
        let p = Pic { px: vec![0x80402010; 64 * 64], w: 64, h: 64 };
        let q = p.part(0, 0, 64, 64, 23, 11);
        assert!(q.px.iter().all(|c| *c == 0x80402010), "{:08x}", q.px[0]);
        // A colour never gets stronger than its own opacity.
        let mut hard = Pic::blank(40, 40);
        for (i, c) in hard.px.iter_mut().enumerate() {
            *c = if (i / 3) % 2 == 0 { 0xFFFFFFFF } else { 0 };
        }
        for c in hard.part(0, 0, 40, 40, 90, 17).px {
            assert!((c & 255) <= c >> 24 && (c >> 8 & 255) <= c >> 24 && (c >> 16 & 255) <= c >> 24);
        }
    }

    #[test]
    fn laying_over_is_clipped_and_blended() {
        let mut d = Pic { px: vec![RED; 9], w: 3, h: 3 };
        d.lay(&Pic { px: vec![0x80000080; 4], w: 2, h: 2 }, 2, 2);
        assert_eq!(d.px[..8], [RED; 8]);
        assert_eq!(d.px[8] >> 24, 255);
        assert!((0x7D..=0x80).contains(&(d.px[8] >> 16 & 255)));
        assert_eq!(over(0, 0x12345678), 0x12345678);
    }

    /// The line of ruled paper is where it is in the picture, at any size, and moves with the paper.
    #[test]
    fn lines_of_paper_are_found() {
        let p = Pic::blank(240, 285);
        let f = Frame { slice: [50, 115, 100, 115], out: [25, 70, 45, 80], size: 40, middle: true, rule: 145, ..Default::default() };
        let art = Art::new(&p, &f, 0.4).unwrap();
        let near = |a: Option<(f32, i32)>, first: f32, apart: i32| a.is_some_and(|a| (a.0 - first).abs() < 0.01 && a.1 == apart);
        assert!(near(art.rules(), 18.0 + 12.0, 22), "{:?}", art.rules());
        assert!(near(art.with_rules(21).rules(), 18.0 + 12.0 * 21.0 / 22.0, 21));
        assert!(near(art.at_bottom().rules().map(|r| (r.0 - (46 - 32) as f32, r.1)), 12.0, 22), "{:?}", art.at_bottom().rules());
        for f in [Frame { rule: 0, ..f.clone() }, Frame { rule: 115, ..f.clone() }, Frame { rule: 170, ..f.clone() }, Frame { middle: false, ..f.clone() }] {
            assert_eq!(Art::new(&p, &f, 0.4).unwrap().rules(), None);
        }
    }
}

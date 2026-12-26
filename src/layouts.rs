//! Saved layouts: the bounds, the loose icon positions and the monitor set-up, with a preview
//! image. Manual saves are kept until you delete them; automatic (daily) saves are pruned to a
//! set number. Layouts made on one monitor set can be restored onto another.
use std::path::{Path, PathBuf};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

use crate::model::{self, data_dir, BoundData};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Manual,
    Auto,
}

#[derive(Clone, Debug)]
pub struct Mon {
    pub device: String,
    pub rect: RECT,
    /// The part of the monitor not taken by the taskbar (the whole monitor where it is not known).
    pub work: RECT,
    pub primary: bool,
    pub dpi: u32,
}

#[derive(Clone, Debug)]
pub struct Meta {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub created: u64,
    pub signature: String,
    pub origin: (i32, i32),
    pub bounds: usize,
    pub mons: Vec<Mon>,
}

pub struct Loaded {
    pub meta: Meta,
    pub bounds: Vec<BoundData>,
    pub icons: Vec<(String, i32, i32)>,
}

pub fn root() -> PathBuf {
    let d = data_dir().join("layouts");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn preview_path(id: &str) -> PathBuf {
    let d = root().join(id);
    let j = d.join("preview.jpg");
    if j.exists() { j } else { d.join("preview.png") }
}

// ---------------------------------------------------------------- monitors

unsafe extern "system" fn mon_cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> windows::core::BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<Mon>) };
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        if GetMonitorInfoW(h, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            v.push(Mon { device: String::from_utf16_lossy(&mi.szDevice[..n]), rect: mi.monitorInfo.rcMonitor, work: mi.monitorInfo.rcWork, primary: mi.monitorInfo.dwFlags & 1 != 0, dpi: dx.max(96) });
        }
    }
    true.into()
}

pub fn monitors() -> Vec<Mon> {
    let mut v: Vec<Mon> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_cb), LPARAM(&mut v as *mut Vec<Mon> as isize));
    }
    v.sort_by(|a, b| a.device.cmp(&b.device));
    v
}

pub fn signature(m: &[Mon]) -> String {
    m.iter().map(|m| format!("{}@{},{},{},{}", m.device, m.rect.left, m.rect.top, m.rect.right, m.rect.bottom)).collect::<Vec<_>>().join(";")
}

fn sig_hash(sig: &str) -> String {
    // FNV-1a: stable, no dependency.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in sig.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn virtual_origin(m: &[Mon]) -> (i32, i32) {
    (m.iter().map(|m| m.rect.left).min().unwrap_or(0), m.iter().map(|m| m.rect.top).min().unwrap_or(0))
}

// ---------------------------------------------------------------- per monitor-set layouts

/// Names a monitor set by where its monitors are, not by what Windows calls them: Windows can number
/// the same two monitors the other way round after a restart, and that is still the same set-up.
/// Monitors are listed left to right; `*` marks the primary one, `@` is the display scale (a different
/// scale is a different set-up: everything is sized differently).
pub fn geom_key(m: &[Mon]) -> String {
    let mut v: Vec<&Mon> = m.iter().collect();
    v.sort_by_key(|x| (x.rect.left, x.rect.top, x.rect.right, x.rect.bottom));
    v.iter().map(|x| format!("{},{},{},{}{}@{}", x.rect.left, x.rect.top, x.rect.right, x.rect.bottom, if x.primary { "*" } else { "" }, x.dpi)).collect::<Vec<_>>().join(";")
}

/// The same monitor set-up (by geometry)?
pub fn same_geometry(a: &[Mon], b: &[Mon]) -> bool {
    geom_key(a) == geom_key(b)
}

fn config_path_for(key_or_sig: &str) -> PathBuf {
    let d = data_dir().join("configs");
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("{}.ini", sig_hash(key_or_sig)))
}

fn mon_line(m: &Mon) -> String {
    format!("mon={}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}", m.device, m.rect.left, m.rect.top, m.rect.right, m.rect.bottom, m.primary as i32, m.dpi, m.work.left, m.work.top, m.work.right, m.work.bottom)
}

fn parse_mon_line(v: &str) -> Option<Mon> {
    let p: Vec<&str> = v.split('|').collect();
    if p.len() < 6 {
        return None;
    }
    let n = |i: usize| p[i].parse::<i32>().unwrap_or(0);
    let rect = RECT { left: n(1), top: n(2), right: n(3), bottom: n(4) };
    let work = if p.len() >= 11 { RECT { left: n(7), top: n(8), right: n(9), bottom: n(10) } } else { rect };
    Some(Mon { device: p[0].to_string(), rect, work, primary: p[5] == "1", dpi: p.get(6).and_then(|d| d.parse().ok()).unwrap_or(96) })
}

/// The monitors a saved bounds file was made for (its header lines), if it says.
pub fn header_mons(text: &str) -> Vec<Mon> {
    text.lines().take_while(|l| !l.starts_with("[bound ")).filter_map(|l| l.strip_prefix("mon=")).filter_map(parse_mon_line).collect()
}

/// Bounds all stacked on one spot: what an older version left when it started while the monitors were
/// still being set up. Never worth remembering.
pub fn degenerate(bounds: &[BoundData]) -> bool {
    bounds.len() >= 2 && bounds.iter().all(|b| (b.x, b.y) == (bounds[0].x, bounds[0].y))
}

/// A bound that was saved after its window was gone: in the corner, and no larger than the smallest window there is
/// (80 x 56, which is what the next start makes of it). Up to 0.4.1 that happened when Explorer stopped.
fn lost(b: &BoundData) -> bool {
    let dpi = if b.dpi > 0 { b.dpi } else { 96 };
    (b.x, b.y) == (0, 0) && b.w * 96 / dpi <= 80 && (b.rolled || b.h * 96 / dpi <= 60)
}

/// Give lost bounds their place and size back from an older layout (`older`: the newest first), or put them at `free`
/// if none knows them. How many there were.
pub fn mend(bounds: &mut [BoundData], older: impl Iterator<Item = Vec<BoundData>>, free: (i32, i32)) -> usize {
    let n = bounds.iter().filter(|b| lost(b)).count();
    if n == 0 {
        return 0;
    }
    for old in older {
        for b in bounds.iter_mut().filter(|b| lost(b)) {
            if let Some(o) = old.iter().find(|o| o.id == b.id && o.widget == b.widget && !lost(o)) {
                (b.x, b.y, b.w, b.h, b.dpi, b.cell_w, b.cell_h) = (o.x, o.y, o.w, o.h, o.dpi, o.cell_w, o.cell_h);
            }
        }
        if !bounds.iter().any(lost) {
            return n;
        }
    }
    for (i, b) in bounds.iter_mut().filter(|b| lost(b)).enumerate() {
        let step = 30 * i as i32;
        (b.x, b.y, b.w, b.h, b.dpi) = (free.0 + step, free.1 + step, 300, 220, 96);
    }
    n
}

/// Bounds measured at a scaling that none of these monitors has get the size they have at the scaling of theirs.
/// Up to 0.4.1 a change of the scaling was saved half-way: the new sizes with the monitors of before. (One that lies
/// across two monitors may be measured at the scaling of the other: that is not such a case.)
pub fn at_own_scale(bounds: &mut [BoundData], mons: &[Mon]) {
    let (ox, oy) = virtual_origin(mons);
    for d in bounds.iter_mut().filter(|d| d.dpi > 0 && !mons.iter().any(|m| m.dpi as i32 == d.dpi)) {
        let (cx, cy) = (d.x + ox + d.w / 2, d.y + oy + 20);
        let on = |m: &&Mon| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom;
        let Some(m) = mons.iter().find(on).or(mons.iter().find(|m| m.primary)).or(mons.first()) else { return };
        let dpi = m.dpi as i32;
        (d.w, d.h, d.dpi) = (d.w * dpi / d.dpi, d.h * dpi / d.dpi, dpi);
    }
}

/// The text of a bounds file with the monitor set-up it belongs to at the top. `derived`: the layout
/// was worked out from another set-up's and has not been touched since (a poorer starting point).
pub fn with_header(mons: &[Mon], bounds: &[BoundData], derived: bool) -> String {
    let mut s = String::new();
    for m in mons {
        s.push_str(&mon_line(m));
        s.push('\n');
    }
    if derived {
        s.push_str("derived=1\n");
    }
    // (Its bounds are the ones every set-up has. Up to 0.4.1 each had its own: see `bring_along`.)
    s.push_str("shared=1\n");
    s + &model::to_text(bounds)
}

/// The newest layout remembered for this monitor set-up (written on every save).
pub fn write_config(mons: &[Mon], bounds: &[BoundData], derived: bool) {
    if degenerate(bounds) {
        return;
    }
    let _ = std::fs::write(config_path_for(&geom_key(mons)), with_header(mons, bounds, derived));
}

/// The layout remembered for exactly this monitor set-up. (Files an older version kept, named by Windows'
/// device names, are not used: they were often left half-way through a display change, and the bounds
/// file the older version wrote last is the better starting point.)
pub fn config_for(mons: &[Mon]) -> Option<Config> {
    let c = parse_config(&std::fs::read_to_string(config_path_for(&geom_key(mons))).ok()?);
    (!degenerate(&c.bounds)).then_some(c)
}

fn parse_config(t: &str) -> Config {
    let says = |what: &str| t.lines().take_while(|l| !l.starts_with("[bound ")).any(|l| l.trim() == what);
    let (mons, mut bounds) = (header_mons(t), model::parse(t));
    at_own_scale(&mut bounds, &mons);
    Config { mons, bounds, derived: says("derived=1"), shared: says("shared=1") }
}

/// Where the loose desktop icons were for this monitor set-up: Windows shuffles them when monitors
/// come and go (and a profile switcher makes that happen at every sign-in), so they are kept here.
pub fn read_icons(mons: &[Mon]) -> Vec<(String, i32, i32)> {
    let p = config_path_for(&geom_key(mons)).with_extension("icons");
    std::fs::read_to_string(p).map(|t| parse_icons(&t)).unwrap_or_default()
}

/// Desktop icons and their places, one to a line: name, x, y.
pub fn parse_icons(t: &str) -> Vec<(String, i32, i32)> {
    t.lines()
        .filter_map(|l| {
            let mut it = l.rsplitn(3, '\t');
            let (y, x, n) = (it.next()?, it.next()?, it.next()?);
            Some((n.to_string(), x.parse().ok()?, y.parse().ok()?))
        })
        .collect()
}

pub fn write_icons(mons: &[Mon], icons: &[(String, i32, i32)]) {
    let text: String = icons.iter().map(|(n, x, y)| format!("{}\t{x}\t{y}\n", n.replace(['\t', '\n', '\r'], " "))).collect();
    let _ = std::fs::write(config_path_for(&geom_key(mons)).with_extension("icons"), text);
}

/// A remembered layout: its monitors and its bounds.
pub struct Config {
    pub mons: Vec<Mon>,
    pub bounds: Vec<BoundData>,
    /// Only worked out from another set-up's, and not placed by the person.
    pub derived: bool,
    /// Saved since every set-up has the same bounds (0.5.0). Before that, each had its own.
    pub shared: bool,
}

/// Every remembered layout together with the monitors it was made for.
pub fn configs() -> Vec<Config> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(data_dir().join("configs")) {
        for e in rd.flatten() {
            if let Ok(t) = std::fs::read_to_string(e.path()) {
                let c = parse_config(&t);
                if !c.mons.is_empty() && !degenerate(&c.bounds) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Which part of a saved layout's picture goes on which monitor of the set-up in use now, for the
/// preview: (the current monitor, the saved monitor shown on it). A single-screen layout (or the main
/// screen of a dual one) goes on the main display; further monitors get the saved monitors that match
/// them in order, and a monitor with nothing saved for it shows nothing.
pub fn preview_pairs<'a>(saved: &'a [Mon], now: &'a [Mon]) -> Vec<(&'a Mon, &'a Mon)> {
    let Some(sp) = saved.iter().find(|m| m.primary).or(saved.first()) else { return vec![] };
    let mut others_saved: Vec<&Mon> = saved.iter().filter(|m| !std::ptr::eq(*m, sp)).collect();
    others_saved.sort_by_key(|m| m.rect.left);
    let mut others_now: Vec<&Mon> = now.iter().filter(|m| !m.primary).collect();
    others_now.sort_by_key(|m| m.rect.left);
    let mut out = vec![];
    for m in now.iter().filter(|m| m.primary) {
        out.push((m, sp));
    }
    for (n, m) in others_now.iter().enumerate() {
        if let Some(s) = others_saved.get(n) {
            out.push((*m, *s));
        }
    }
    out
}

/// Does showing a saved layout on the monitors in use mean a different size or scale anywhere (so the
/// preview can only be an approximation)?
pub fn preview_differs(saved: &[Mon], now: &[Mon]) -> bool {
    if saved.len() != now.len() {
        return true;
    }
    preview_pairs(saved, now).iter().any(|(n, s)| (n.rect.right - n.rect.left, n.rect.bottom - n.rect.top, n.dpi) != (s.rect.right - s.rect.left, s.rect.bottom - s.rect.top, s.dpi))
}

/// How different two monitor set-ups are (0 = the same): the monitors are matched largest first.
fn set_distance(a: &[Mon], b: &[Mon]) -> f64 {
    let area = |m: &Mon| ((m.rect.right - m.rect.left).max(1) as f64) * ((m.rect.bottom - m.rect.top).max(1) as f64);
    let mut xs: Vec<f64> = a.iter().map(area).collect();
    let mut ys: Vec<f64> = b.iter().map(area).collect();
    xs.sort_by(|p, q| q.total_cmp(p));
    ys.sort_by(|p, q| q.total_cmp(p));
    let mut d = (xs.len() as f64 - ys.len() as f64).abs() * 1.0;
    // A different display scale counts a little (same pixels, but everything is sized differently).
    let scale = |m: &[Mon]| m.iter().find(|x| x.primary).or(m.first()).map(|x| x.dpi).unwrap_or(96);
    d += (scale(a) as f64 - scale(b) as f64).abs() / 400.0;
    for i in 0..xs.len().max(ys.len()) {
        let (x, y) = (xs.get(i).copied().unwrap_or(0.0), ys.get(i).copied().unwrap_or(0.0));
        d += (x - y).abs() / x.max(y).max(1.0);
    }
    d
}

/// The remembered layout made for the monitor set-up most like `now` (to carry over to it when it has
/// never been seen), with the monitors it was made for.
pub fn closest_config(now: &[Mon], also: Option<Config>) -> Option<(Vec<Mon>, Vec<BoundData>)> {
    let mut all = configs();
    all.extend(also.filter(|c| !degenerate(&c.bounds)));
    let usable: Vec<Config> = all.into_iter().filter(|c| !c.bounds.is_empty() && !c.mons.is_empty() && !same_geometry(&c.mons, now)).collect();
    // Layouts somebody actually placed are the better starting point; derived ones only if nothing else is left.
    let pool: Vec<&Config> = if usable.iter().any(|c| !c.derived) { usable.iter().filter(|c| !c.derived).collect() } else { usable.iter().collect() };
    pool.into_iter().min_by(|x, y| set_distance(&x.mons, now).total_cmp(&set_distance(&y.mons, now))).map(|c| (c.mons.clone(), c.bounds.clone()))
}

// ---------------------------------------------------------------- the same bounds on every set-up

fn group_of(d: &BoundData) -> u32 {
    if d.tab == 0 { d.id } else { d.tab }
}

/// The bounds as they are now, in the places `places` has for them. Which bounds there are, their names, looks and
/// contents are the same on every monitor set-up; where each one is, how large, and whether it is rolled up belongs
/// to the set-up. `here` is the same bounds carried over to that set-up's monitors: one it has no place for (made
/// somewhere else since) goes there, or to the nearest spot that is free. Nothing else moves by a pixel.
pub fn at_places(here: &[BoundData], places: &[BoundData], mons: &[Mon], deco: Deco) -> Vec<BoundData> {
    let mut out = here.to_vec();
    let mut groups: Vec<u32> = vec![];
    for g in out.iter().map(group_of) {
        if !groups.contains(&g) {
            groups.push(g);
        }
    }
    let (mut taken, mut new) = (vec![], vec![]);
    for &g in &groups {
        // (A tab group is one place: its first bound's, or that of the first one that has any.)
        let mut ids: Vec<&BoundData> = out.iter().filter(|d| group_of(d) == g).collect();
        ids.sort_by_key(|d| d.id != g);
        let known = ids.iter().find_map(|d| places.iter().find(|p| p.id == d.id && p.widget == d.widget && p.portal.is_empty() == d.portal.is_empty() && !lost(p) && !taken.contains(&group_of(p))));
        let Some(p) = known else {
            new.push(g);
            continue;
        };
        taken.push(group_of(p));
        for d in out.iter_mut().filter(|d| group_of(d) == g) {
            (d.x, d.y, d.w, d.h, d.dpi, d.cell_w, d.cell_h, d.rolled, d.keep_open) = (p.x, p.y, p.w, p.h, p.dpi, p.cell_w, p.cell_h, p.rolled, p.keep_open);
        }
    }
    while !new.is_empty() {
        let g = new.remove(0);
        if let Some((x, y)) = free_spot(&out, g, &new, mons, deco) {
            for d in out.iter_mut().filter(|d| group_of(d) == g) {
                (d.x, d.y) = (x, y);
            }
        }
    }
    out
}

/// The place nearest to where the bound (or tab group) `g` is that covers no other bound. `not_yet`: groups that have
/// no place of their own yet, and do not count.
fn free_spot(bounds: &[BoundData], g: u32, not_yet: &[u32], mons: &[Mon], deco: Deco) -> Option<(i32, i32)> {
    const GAP: i32 = 8;
    let origin = virtual_origin(mons);
    let d = bounds.iter().find(|d| d.id == g).or(bounds.iter().find(|d| group_of(d) == g))?;
    let (cx, cy) = (d.x + origin.0 + d.w / 2, d.y + origin.1 + 20);
    let wk = mons.iter().find(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom).or(mons.first())?.work;
    // What a bound at this place covers, its decoration included.
    let covers = |d: &BoundData, x: i32, y: i32| {
        let (side, over, bar) = deco(d);
        (x - side, y - over, x + d.w + side, y + shown_h(d, bar))
    };
    let others: Vec<(i32, i32, i32, i32)> = bounds.iter().filter(|o| group_of(o) != g && !not_yet.contains(&group_of(o))).map(|o| covers(o, o.x, o.y)).collect();
    let (side, over, bar) = deco(d);
    let tall = shown_h(d, bar);
    // The nearest free place is where it is, or right beside, above or below another bound.
    let (mut xs, mut ys) = (vec![d.x], vec![d.y]);
    for o in &others {
        xs.extend([o.2 + GAP + side, o.0 - GAP - side - d.w]);
        ys.extend([o.3 + GAP + over, o.1 - GAP - tall]);
    }
    let fits = |x: i32, y: i32| x + origin.0 >= wk.left && x + d.w + origin.0 <= wk.right && y + origin.1 >= wk.top + over.min(0) && y + tall + origin.1 <= wk.bottom;
    let free = |x: i32, y: i32| {
        let r = covers(d, x, y);
        !others.iter().any(|o| r.0 < o.2 && o.0 < r.2 && r.1 < o.3 && o.1 < r.3)
    };
    if free(d.x, d.y) {
        return None;
    }
    let far = |x: i32, y: i32| ((x - d.x) as i64).pow(2) + ((y - d.y) as i64).pow(2);
    xs.iter().flat_map(|&x| ys.iter().map(move |&y| (x, y))).filter(|&(x, y)| fits(x, y) && free(x, y)).min_by_key(|&(x, y)| far(x, y))
}

/// Up to 0.4.1 every monitor set-up had bounds of its own, so one that was made while a second monitor was plugged in
/// was only there with that monitor. The first time such a set-up comes back, the bounds that only it has (`old`) join
/// the ones there are now, so that none is lost. One whose folder, widget or icons are in a bound already stays away.
pub fn bring_along(now: &mut Vec<BoundData>, old: &mut [BoundData]) {
    let mut next = now.iter().chain(old.iter()).map(|b| b.id).max().unwrap_or(0) + 1;
    let mut joined: Vec<BoundData> = vec![];
    let mut renamed: Vec<(u32, u32)> = vec![];
    for o in old.iter_mut() {
        let twin = now.iter().find(|n| n.id == o.id);
        let same = twin.is_some_and(|n| {
            n.widget == o.widget && n.portal.is_empty() == o.portal.is_empty() && (n.title == o.title || !o.widget.is_empty() || !o.portal.is_empty() || n.items.iter().any(|i| o.items.contains(i)))
        });
        if same {
            continue;
        }
        let had = !o.items.is_empty();
        let left: Vec<String> = o.items.iter().filter(|i| !now.iter().any(|n| n.items.contains(i))).cloned().collect();
        let elsewhere = (had && left.is_empty()) || now.iter().any(|n| (!o.portal.is_empty() && n.portal.eq_ignore_ascii_case(&o.portal)) || (!o.widget.is_empty() && n.widget == o.widget));
        if twin.is_some() {
            // (Another bound has its number now.)
            renamed.push((o.id, next));
            o.id = next;
            next += 1;
        }
        if !elsewhere {
            joined.push(BoundData { items: left, ..o.clone() });
        }
    }
    for b in old.iter_mut().chain(joined.iter_mut()) {
        if let Some((_, to)) = renamed.iter().find(|(from, _)| *from == b.tab) {
            b.tab = *to;
        }
    }
    now.extend(joined);
    model::regroup(now);
}

// ---------------------------------------------------------------- files

fn kind_str(k: Kind) -> &'static str {
    if k == Kind::Auto { "auto" } else { "manual" }
}

fn meta_text(m: &Meta) -> String {
    let mut s = format!("name={}\nkind={}\ncreated={}\nsignature={}\norigin={},{}\nbounds={}\n", m.name.replace('\n', " "), kind_str(m.kind), m.created, m.signature, m.origin.0, m.origin.1, m.bounds);
    for mo in &m.mons {
        s.push_str(&mon_line(mo));
        s.push('\n');
    }
    s
}

fn parse_meta(id: &str, t: &str) -> Meta {
    let mut m = Meta { id: id.to_string(), name: id.to_string(), kind: Kind::Manual, created: 0, signature: String::new(), origin: (0, 0), bounds: 0, mons: vec![] };
    for l in t.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        match k {
            "name" => m.name = v.to_string(),
            "kind" => m.kind = if v == "auto" { Kind::Auto } else { Kind::Manual },
            "created" => m.created = v.parse().unwrap_or(0),
            "signature" => m.signature = v.to_string(),
            "origin" => {
                if let Some((a, b)) = v.split_once(',') {
                    m.origin = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
                }
            }
            "bounds" => m.bounds = v.parse().unwrap_or(0),
            "mon" => {
                // (Up to 0.4.0 the display scaling was left out: 0 until `load_meta` works it out.)
                let old = v.split('|').count() == 6;
                m.mons.extend(parse_mon_line(v).map(|mo| if old { Mon { dpi: 0, ..mo } } else { mo }));
            }
            _ => {}
        }
    }
    m
}

/// A layout's details. One saved by 0.4.0 or older does not say how its monitors were scaled, but its bounds
/// do: without that, bounds saved at 150% came back half as big again on the very same monitor.
fn load_meta(id: &str) -> Option<Meta> {
    let dir = root().join(id);
    let mut m = parse_meta(id, &std::fs::read_to_string(dir.join("meta.ini")).ok()?);
    if m.mons.iter().any(|mo| mo.dpi == 0) {
        let bounds = std::fs::read_to_string(dir.join("bounds.ini")).map(|t| model::parse(&t)).unwrap_or_default();
        scales_from_bounds(&mut m, &bounds);
    }
    Some(m)
}

fn scales_from_bounds(m: &mut Meta, bounds: &[BoundData]) {
    let (ox, oy) = m.origin;
    let known: Vec<(i32, i32, u32)> = bounds.iter().filter(|b| b.dpi > 0).map(|b| (b.x + ox + b.w / 2, b.y + oy + 20, b.dpi as u32)).collect();
    for mo in m.mons.iter_mut().filter(|mo| mo.dpi == 0) {
        let r = mo.rect;
        let on = known.iter().find(|(x, y, _)| *x >= r.left && *x < r.right && *y >= r.top && *y < r.bottom);
        mo.dpi = on.or(known.first()).map(|k| k.2).unwrap_or(96);
    }
}

/// Write a layout folder. `preview` is a bitmap to store as `preview.png`.
pub fn write(meta: &Meta, bounds: &[BoundData], icons: &[(String, i32, i32)], preview: Option<HBITMAP>) -> bool {
    let dir = root().join(&meta.id);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut ic = String::new();
    for (n, x, y) in icons {
        ic.push_str(&format!("{n}\t{x}\t{y}\n"));
    }
    let ok = std::fs::write(dir.join("meta.ini"), meta_text(meta)).is_ok()
        && std::fs::write(dir.join("bounds.ini"), model::to_text(bounds)).is_ok()
        && std::fs::write(dir.join("icons.txt"), ic).is_ok();
    if let Some(bmp) = preview {
        save_image(bmp, &dir.join("preview.jpg"), true);
    }
    ok
}

pub fn read(id: &str) -> Option<Loaded> {
    let dir = root().join(id);
    let meta = load_meta(id)?;
    let bounds = model::parse(&std::fs::read_to_string(dir.join("bounds.ini")).ok()?);
    let mut icons = vec![];
    if let Ok(t) = std::fs::read_to_string(dir.join("icons.txt")) {
        for l in t.lines() {
            let p: Vec<&str> = l.split('\t').collect();
            if p.len() == 3 {
                if let (Ok(x), Ok(y)) = (p[1].parse(), p[2].parse()) {
                    icons.push((p[0].to_string(), x, y));
                }
            }
        }
    }
    Some(Loaded { meta, bounds, icons })
}

/// All saved layouts, newest first.
pub fn list() -> Vec<Meta> {
    let mut v: Vec<Meta> = vec![];
    if let Ok(rd) = std::fs::read_dir(root()) {
        for e in rd.flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let id = e.file_name().to_string_lossy().into_owned();
            v.extend(load_meta(&id));
        }
    }
    v.sort_by_key(|m| std::cmp::Reverse(m.created));
    v
}

pub fn delete(id: &str) {
    if !id.is_empty() && !id.contains(['/', '\\', '.']) {
        let _ = std::fs::remove_dir_all(root().join(id));
    }
}

/// Keep only the newest `keep` automatic layouts. Manual layouts are never touched.
pub fn prune(keep: usize) -> usize {
    let autos: Vec<Meta> = list().into_iter().filter(|m| m.kind == Kind::Auto).collect();
    let mut n = 0;
    for m in autos.iter().skip(keep) {
        delete(&m.id);
        n += 1;
    }
    n
}

// ---------------------------------------------------------------- restoring onto other monitors

/// Move bounds saved on `saved` monitors so they land sensibly on the `now` monitors:
/// each bound keeps its monitor (matched by device name, then by position in the list, else the
/// primary) and its proportional position on it.
pub fn remap(bounds: &mut [BoundData], meta: &Meta, now: &[Mon], uniform: bool, deco: Deco) {
    if now.is_empty() || meta.mons.is_empty() || same_geometry(&meta.mons, now) {
        return;
    }
    fit(bounds, &meta.mons, meta.origin, now, uniform, deco);
}

/// How tall a bound is on the desktop: a rolled-up one shows only its bar.
fn shown_h(d: &BoundData, bar: i32) -> i32 {
    if d.rolled { bar.min(d.h).max(1) } else { d.h }
}

/// What a bound needs beyond its window: (decoration each side, decoration above, title bar height). A
/// theme's decorative top sticks out; a rolled-up bound is only its title bar tall.
pub type Deco<'a> = &'a dyn Fn(&BoundData) -> (i32, i32, i32);

/// Make a set of bounds fit its monitors: each lies inside the monitor it is mostly on, and ones that
/// overlap (decorations included) are pushed apart (down first, then up, then right), keeping the gap
/// they had where they can. Bounds in one tab group share a place and are never counted against each other.
pub fn tidy(bounds: &mut [BoundData], mons: &[Mon], deco: Deco) {
    if mons.is_empty() {
        return;
    }
    let origin = virtual_origin(mons);
    let group = |d: &BoundData| if d.tab == 0 { d.id } else { d.tab };
    // Inside a monitor.
    for d in bounds.iter_mut() {
        let (cx, cy) = (d.x + origin.0 + d.w / 2, d.y + origin.1 + 20);
        let m = mons.iter().find(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom).unwrap_or(&mons[0]);
        // (Within the work area: not under the taskbar.)
        let wk = m.work;
        let (mw, mh) = (wk.right - wk.left, wk.bottom - wk.top);
        d.w = d.w.min(mw - 20).max(80.min(mw));
        if !d.rolled {
            d.h = d.h.min(mh - 20).max(56.min(mh));
        }
        let sh = shown_h(d, deco(d).2);
        d.x = (d.x + origin.0).clamp(wk.left, (wk.right - d.w).max(wk.left)) - origin.0;
        let top = wk.top + deco(d).1.min(0);
        d.y = (d.y + origin.1).clamp(top, (wk.bottom - sh).max(top)) - origin.1;
    }
    // Bounds resting on the bottom (or top) edge of a monitor are a row: they are set side by side, left to
    // right, so each stays on the edge (they are never lifted off it to make room).
    for m in mons {
        for bottom in [true, false] {
            let mut row: Vec<usize> = (0..bounds.len())
                .filter(|&i| {
                    let d = &bounds[i];
                    let (cx, cy) = (d.x + origin.0 + d.w / 2, d.y + origin.1 + 20);
                    let on = cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom;
                    let (y0, y1) = (d.y + origin.1, d.y + origin.1 + shown_h(d, deco(d).2));
                    on && if bottom { y1 >= m.work.bottom - 2 } else { y0 <= m.work.top + 2 }
                })
                .collect();
            // (A tab group is one place.)
            row.sort_by_key(|&i| (bounds[i].x, bounds[i].id));
            let mut prev_right: Option<i32> = None;
            let mut placed: Vec<usize> = vec![];
            for &i in &row {
                if placed.iter().any(|&k| group(&bounds[k]) == group(&bounds[i])) {
                    continue;
                }
                let side = deco(&bounds[i]).0;
                if let Some(pr) = prev_right {
                    let min_x = pr + 8 + side;
                    if bounds[i].x < min_x {
                        bounds[i].x = min_x;
                    }
                }
                prev_right = Some(bounds[i].x + bounds[i].w + side);
                placed.push(i);
            }
            // Pushed past the right edge: pull the row back from its right end.
            let limit = m.work.right - origin.0;
            let mut next_left = limit;
            for &i in placed.iter().rev() {
                let side = deco(&bounds[i]).0;
                if bounds[i].x + bounds[i].w + side > next_left {
                    bounds[i].x = (next_left - side - bounds[i].w).max(m.work.left - origin.0);
                }
                next_left = bounds[i].x - 8 - side;
            }
        }
    }
    // What each bound covers: its window and the decoration around it.
    let rect = |d: &BoundData| {
        let (side, over, bar) = deco(d);
        (d.x - side, d.y - over, d.x + d.w + side, d.y + shown_h(d, bar))
    };
    for _ in 0..(bounds.len() * 4).max(1) {
        let mut order: Vec<usize> = (0..bounds.len()).collect();
        order.sort_by_key(|&i| (bounds[i].y - deco(&bounds[i]).1, bounds[i].x));
        let mut moved = false;
        'scan: for oi in 0..order.len() {
            for oj in oi + 1..order.len() {
                let (i, j) = (order[oi], order[oj]);
                if group(&bounds[i]) == group(&bounds[j]) {
                    continue;
                }
                let (a, b) = (rect(&bounds[i]), rect(&bounds[j]));
                if !(a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3) {
                    continue;
                }
                let m = mons.iter().find(|m| b.0 + origin.0 >= m.rect.left && b.0 + origin.0 < m.rect.right && b.1 + origin.1 >= m.rect.top && b.1 + origin.1 < m.rect.bottom).unwrap_or(&mons[0]);
                let (bh, ah) = (b.3 - b.1, a.3 - a.1);
                // Would a bound covering this rectangle run into any other (not its own tab group)?
                let free = |idx: usize, r: (i32, i32, i32, i32)| {
                    !bounds.iter().enumerate().any(|(k, o)| {
                        let q = rect(o);
                        k != idx && group(o) != group(&bounds[idx]) && r.0 < q.2 && q.0 < r.2 && r.1 < q.3 && q.1 < r.3
                    })
                };
                let down = (b.0, a.3 + 8, b.2, a.3 + 8 + bh);
                let up = (a.0, b.1 - 8 - ah, a.2, b.1 - 8);
                let right = (a.2 + 8, b.1, a.2 + 8 + (b.2 - b.0), b.3);
                // (The window itself must stay inside the work area; its decoration may hang over the edge.)
                let (oj_over, oi_over) = (deco(&bounds[j]).1, deco(&bounds[i]).1);
                let left = (b.0 - 8 - (a.2 - a.0), a.1, b.0 - 8, a.3);
                let down_fits = down.3 + origin.1 <= m.work.bottom;
                let up_fits = up.1 + oi_over + origin.1 >= m.work.top;
                let right_fits = right.2 + origin.0 <= m.work.right;
                let left_fits = left.0 + origin.0 >= m.work.left;
                let _ = oj_over;
                // Two bounds resting on the bottom of the screen are set side by side, so both stay on it.
                let on_bottom = |r: (i32, i32, i32, i32)| r.3 + origin.1 >= m.work.bottom - 2;
                if on_bottom(a) && on_bottom(b) && right_fits && free(j, right) {
                    bounds[j].x += right.0 - b.0;
                } else if on_bottom(a) && on_bottom(b) && left_fits && free(i, left) {
                    bounds[i].x += left.0 - a.0;
                } else if on_bottom(b) && !on_bottom(a) && up_fits && free(i, up) {
                    // The one on the edge stays; the one above it moves up.
                    bounds[i].y += up.1 - a.1;
                } else if down_fits && free(j, down) {
                    bounds[j].y += down.1 - b.1;
                } else if up_fits && free(i, up) {
                    bounds[i].y += up.1 - a.1;
                } else if right_fits && free(j, right) {
                    bounds[j].x += right.0 - b.0;
                } else if down_fits {
                    bounds[j].y += down.1 - b.1;
                } else if up_fits {
                    bounds[i].y += up.1 - a.1;
                } else if right_fits {
                    bounds[j].x += right.0 - b.0;
                } else {
                    continue;
                }
                moved = true;
                break 'scan;
            }
        }
        if !moved {
            break;
        }
    }
}

fn center_of(r: &RECT) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

/// The monitor of the new set-up that stands for old monitor `sm` (number `si` of `old`): the same
/// place if there is one, else one of the same size, else the same role (primary, or the same
/// position in the row), else the nearest.
fn counterpart<'a>(sm: &Mon, si: usize, old: &[Mon], now: &'a [Mon]) -> &'a Mon {
    let size = |m: &Mon| (m.rect.right - m.rect.left, m.rect.bottom - m.rect.top);
    if let Some(m) = now.iter().find(|m| m.rect.left == sm.rect.left && m.rect.top == sm.rect.top && size(m) == size(sm)) {
        return m;
    }
    if let Some(m) = now.iter().find(|m| size(m) == size(sm) && m.primary == sm.primary) {
        return m;
    }
    if sm.primary {
        if let Some(m) = now.iter().find(|m| m.primary) {
            return m;
        }
    } else {
        // The n-th monitor of the old row (not counting the primary) is the n-th of the new one.
        let mut order_old: Vec<usize> = (0..old.len()).filter(|&i| !old[i].primary).collect();
        order_old.sort_by_key(|&i| old[i].rect.left);
        let mut order_new: Vec<&Mon> = now.iter().filter(|m| !m.primary).collect();
        order_new.sort_by_key(|m| m.rect.left);
        if let Some(n) = order_old.iter().position(|&i| i == si) {
            if let Some(m) = order_new.get(n) {
                return m;
            }
        }
    }
    let (cx, cy) = center_of(&sm.rect);
    now.iter().min_by_key(|m| {
        let (mx, my) = center_of(&m.rect);
        ((mx - cx) as i64).pow(2) + ((my - cy) as i64).pow(2)
    }).unwrap_or(&now[0])
}

/// Carry bounds from one monitor set-up to another. A bound keeps its monitor (matched by place and
/// size, never by Windows' name for it) and its edge: one against the bottom (on the taskbar), top,
/// left or right stays against it; any other keeps its proportional place. Its size does not change
/// (it is a number of icon cells; the contents keep their size) except to fit the monitor.
pub fn fit(bounds: &mut [BoundData], old: &[Mon], old_origin: (i32, i32), now: &[Mon], uniform: bool, deco: Deco) {
    if now.is_empty() || old.is_empty() {
        return;
    }
    if uniform {
        fit_uniform(bounds, old, old_origin, now);
    } else {
        fit_best(bounds, old, old_origin, now, deco);
    }
    tidy(bounds, now, deco);
}

/// Scale the whole arrangement with the resolution: every bound keeps its relative place on its
/// monitor and is sized by the same factor as the monitor (one factor, so shapes are not stretched).
fn fit_uniform(bounds: &mut [BoundData], old: &[Mon], old_origin: (i32, i32), now: &[Mon]) {
    let cur_origin = virtual_origin(now);
    for d in bounds.iter_mut() {
        let (sx, sy) = (d.x + old_origin.0, d.y + old_origin.1);
        let (cx, cy) = (sx + d.w / 2, sy + 20);
        let si = old.iter().position(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom).unwrap_or_else(|| {
            old.iter().enumerate().min_by_key(|(_, m)| { let (mx, my) = center_of(&m.rect); ((mx - cx) as i64).pow(2) + ((my - cy) as i64).pow(2) }).map(|(i, _)| i).unwrap_or(0)
        });
        let sm = &old[si];
        let cm = counterpart(sm, si, old, now);
        let (sw, sh) = ((sm.rect.right - sm.rect.left).max(1), (sm.rect.bottom - sm.rect.top).max(1));
        let (cw, ch) = ((cm.rect.right - cm.rect.left).max(1), (cm.rect.bottom - cm.rect.top).max(1));
        let f = (cw as f64 / sw as f64).min(ch as f64 / sh as f64);
        d.w = ((d.w as f64 * f).round() as i32).max(80);
        d.h = ((d.h as f64 * f).round() as i32).max(56);
        d.dpi = cm.dpi as i32; // (sized for this monitor already: no second scaling for its display scale)
        d.x = cm.rect.left + ((sx - sm.rect.left) as i64 * cw as i64 / sw as i64) as i32 - cur_origin.0;
        d.y = cm.rect.top + ((sy - sm.rect.top) as i64 * ch as i64 / sh as i64) as i32 - cur_origin.1;
    }
}

fn fit_best(bounds: &mut [BoundData], old: &[Mon], old_origin: (i32, i32), now: &[Mon], deco: Deco) {
    let cur_origin = virtual_origin(now);
    // "Against an edge of the screen" is judged on the work area (the taskbar is not part of it): a bound
    // within a snap's reach of an edge is against it, and stays against it (at the same distance).
    const NEAR: i32 = 24;
    for d in bounds.iter_mut() {
        let (sx, sy) = (d.x + old_origin.0, d.y + old_origin.1);
        let (cx, cy) = (sx + d.w / 2, sy + 20);
        let si = old.iter().position(|m| cx >= m.rect.left && cx < m.rect.right && cy >= m.rect.top && cy < m.rect.bottom).unwrap_or_else(|| {
            old.iter().enumerate().min_by_key(|(_, m)| { let (mx, my) = center_of(&m.rect); ((mx - cx) as i64).pow(2) + ((my - cy) as i64).pow(2) }).map(|(i, _)| i).unwrap_or(0)
        });
        let sm = &old[si];
        let cm = counterpart(sm, si, old, now);
        let (sw, sh) = ((sm.rect.right - sm.rect.left).max(1), (sm.rect.bottom - sm.rect.top).max(1));
        let (cw, ch) = ((cm.rect.right - cm.rect.left).max(1), (cm.rect.bottom - cm.rect.top).max(1));
        // A rolled-up bound shows only its title bar: that is where its bottom edge is (before and after).
        let bar_old = deco(d).2;
        // (Rows at the top that are empty may be above the screen.)
        let above = deco(d).1.min(0);
        let same_scale = sm.dpi == cm.dpi;
        if sm.rect.left - old_origin.0 == cm.rect.left - cur_origin.0 && sm.rect.top - old_origin.1 == cm.rect.top - cur_origin.1 && sw == cw && sh == ch && same_scale {
            // The same monitor in the same place at the same scale: nothing to do.
            continue;
        }
        // Size: it is a number of icon cells, and a cell is as many pixels as the display scale makes it.
        if !same_scale {
            d.w = d.w * cm.dpi as i32 / sm.dpi.max(1) as i32;
            d.h = d.h * cm.dpi as i32 / sm.dpi.max(1) as i32;
        }
        d.dpi = cm.dpi as i32;
        d.w = d.w.min(cm.work.right - cm.work.left - 20).max(80);
        d.h = d.h.min(cm.work.bottom - cm.work.top - 20).max(56);
        let eff_h_old = shown_h(&BoundData { dpi: sm.dpi as i32, ..d.clone() }, bar_old);
        let eff_h = if same_scale { eff_h_old } else { shown_h(d, bar_old * cm.dpi as i32 / sm.dpi.max(1) as i32) };
        // Edges of the old and new work areas (the whole monitor where the work area is not known).
        let (ow, nw) = (sm.work, cm.work);
        let legacy = ow.left == sm.rect.left && ow.top == sm.rect.top && ow.right == sm.rect.right && ow.bottom == sm.rect.bottom;
        let near_bottom = if legacy { 96 } else { NEAR };
        // Horizontal: against the left or right edge, else in proportion by the middle.
        let (lg, rg) = (sx - ow.left, ow.right - (sx + d.w));
        let mut nx = if rg < lg && rg <= NEAR {
            nw.right - rg.max(0) - d.w
        } else if lg <= NEAR {
            nw.left + lg.max(0)
        } else {
            let mid = (sx + d.w / 2 - sm.rect.left) as i64 * cw as i64 / sw as i64;
            cm.rect.left + mid as i32 - d.w / 2
        };
        // Vertical: the same, with the bar's height for a rolled-up bound.
        let (tg, bg) = (sy - ow.top, ow.bottom - (sy + eff_h_old));
        let mut ny = if bg < tg && bg <= near_bottom {
            nw.bottom - bg.max(0) - eff_h
        } else if tg <= NEAR {
            nw.top + tg.max(above)
        } else {
            let mid = (sy + eff_h / 2 - sm.rect.top) as i64 * ch as i64 / sh as i64;
            cm.rect.top + mid as i32 - eff_h / 2
        };
        nx = nx.clamp(nw.left, (nw.right - d.w).max(nw.left));
        ny = ny.clamp(nw.top + above, (nw.bottom - eff_h).max(nw.top + above));
        d.x = nx - cur_origin.0;
        d.y = ny - cur_origin.1;
    }
}

// ---------------------------------------------------------------- images

fn factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

/// Encode a bitmap as a JPEG (previews) or PNG.
pub fn save_image(bmp: HBITMAP, path: &Path, jpeg: bool) -> bool {
    let Some(f) = factory() else { return false };
    let wp: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let run = || -> windows::core::Result<()> {
            let src = f.CreateBitmapFromHBITMAP(bmp, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
            let stream = f.CreateStream()?;
            stream.InitializeFromFilename(PCWSTR(wp.as_ptr()), 0x4000_0000)?; // GENERIC_WRITE
            let enc = f.CreateEncoder(if jpeg { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng }, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame: Option<IWICBitmapFrameEncode> = None;
            enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(windows::core::Error::empty)?;
            frame.Initialize(None)?;
            frame.WriteSource(&src, std::ptr::null())?;
            frame.Commit()?;
            enc.Commit()?;
            Ok(())
        };
        run().is_ok()
    }
}

/// The desktop wallpaper scaled to cover `w` x `h` (centre-cropped), as a 32-bit bitmap.
pub fn wallpaper(dc: HDC, w: i32, h: i32) -> Option<HBITMAP> {
    let mut path = [0u16; 520];
    unsafe {
        SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
    }
    if path[0] == 0 || w < 4 || h < 4 {
        return None;
    }
    let f = factory()?;
    unsafe {
        let dec = f.CreateDecoderFromFilename(PCWSTR(path.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?; // GENERIC_READ
        let frame = dec.GetFrame(0).ok()?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih).ok()?;
        let s = (w as f32 / iw as f32).max(h as f32 / ih as f32);
        let (sw, sh) = (((iw as f32 * s).ceil() as u32).max(w as u32), ((ih as f32 * s).ceil() as u32).max(h as u32));
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeFant).ok()?;
        let clip = f.CreateBitmapClipper().ok()?;
        let rect = WICRect { X: ((sw as i32 - w) / 2).max(0), Y: ((sh as i32 - h) / 2).max(0), Width: w, Height: h };
        clip.Initialize(&scaler, &rect).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&clip, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        if conv.CopyPixels(std::ptr::null(), (w * 4) as u32, buf).is_err() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let _ = Interface::as_raw(&conv);
        Some(bmp)
    }
}

/// "2026-12-15 19:54" in local time from a unix timestamp.
pub fn format_local(secs: u64) -> String {
    use windows::Win32::System::Time::{SystemTimeToTzSpecificLocalTime, FileTimeToSystemTime};
    let ticks = (secs + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (Default::default(), Default::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute)
}

/// Change a layout's display name.
pub fn rename(id: &str, name: &str) {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return;
    }
    let p = root().join(id).join("meta.ini");
    if let Ok(t) = std::fs::read_to_string(&p) {
        let name = name.replace(['\r', '\n'], " ");
        let mut out = String::new();
        for l in t.lines() {
            if l.starts_with("name=") {
                out.push_str(&format!("name={name}\n"));
            } else {
                out.push_str(l);
                out.push('\n');
            }
        }
        let _ = std::fs::write(p, out);
    }
}

/// Load an image file as a 32-bit bitmap: (bitmap, width, height).
pub fn load_bitmap(path: &Path) -> Option<(HBITMAP, i32, i32)> {
    load_with(path, &GUID_WICPixelFormat32bppBGR)
}

/// A picture with its transparency kept (premultiplied BGRA), for textures that overhang a bound.
pub fn load_bitmap_alpha(path: &Path) -> Option<(HBITMAP, i32, i32)> {
    load_with(path, &GUID_WICPixelFormat32bppPBGRA)
}

/// A picture's pixels with their transparency (premultiplied BGRA).
pub fn load_pixels(path: &Path) -> Option<crate::frame::Pic> {
    let (bmp, w, h) = load_bitmap_alpha(path)?;
    pixels_of(bmp, w, h)
}

/// The desktop wallpaper scaled to cover `w` x `h`. Without one it is the desktop's own colour.
pub fn wallpaper_pixels(w: i32, h: i32) -> crate::frame::Pic {
    let bmp = unsafe {
        let dc = GetDC(None);
        let bmp = wallpaper(dc, w, h);
        ReleaseDC(None, dc);
        bmp
    };
    bmp.and_then(|b| pixels_of(b, w, h)).unwrap_or_else(|| {
        // (Windows gives it as blue, green, red.)
        let c = unsafe { GetSysColor(COLOR_BACKGROUND) };
        crate::frame::Pic { px: vec![(c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF); (w * h).max(0) as usize], w, h }
    })
}

/// A bitmap's pixels. The bitmap is gone afterwards.
fn pixels_of(bmp: HBITMAP, w: i32, h: i32) -> Option<crate::frame::Pic> {
    let mut px = vec![0u32; (w * h) as usize];
    unsafe {
        let dc = GetDC(None);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let rows = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        (rows == h).then_some(crate::frame::Pic { px, w, h })
    }
}

fn load_with(path: &Path, format: &windows::core::GUID) -> Option<(HBITMAP, i32, i32)> {
    let f = factory()?;
    let wp: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let dec = f.CreateDecoderFromFilename(PCWSTR(wp.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let dc = GetDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, dc);
        let bmp = bmp.ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        if conv.CopyPixels(std::ptr::null(), w * 4, buf).is_err() {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        Some((bmp, w as i32, h as i32))
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    fn mon_at(dev: &str, l: i32, w: i32, h: i32, primary: bool) -> Mon {
        let rect = RECT { left: l, top: 0, right: l + w, bottom: h };
        Mon { device: dev.into(), rect, work: rect, primary, dpi: 96 }
    }
    fn mon(w: i32, h: i32) -> Mon {
        mon_at("\\\\.\\DISPLAY1", 0, w, h, true)
    }
    /// Bars are 34 px tall at 96 dpi, in proportion at other scales; nothing hangs over the edge.
    fn bar34(d: &BoundData) -> (i32, i32, i32) {
        (0, 0, 34 * if d.dpi > 0 { d.dpi } else { 96 } / 96)
    }
    fn bound(x: i32, y: i32, w: i32, h: i32, rolled: bool) -> BoundData {
        let mut b = BoundData::new(1, "A", x, y);
        b.w = w;
        b.h = h;
        b.rolled = rolled;
        b
    }

    #[test]
    fn a_new_resolution_keeps_the_size_and_the_proportional_place() {
        let mut b = vec![bound(1000, 400, 400, 300, false)];
        fit(&mut b, &[mon(2560, 1440)], (0, 0), &[mon(1280, 720)], false, &bar34);
        // The middle of the bound stays at the same fraction of the screen; its size stays.
        assert_eq!((b[0].w, b[0].h), (400, 300));
        assert_eq!((b[0].x + b[0].w / 2, b[0].y + b[0].h / 2), ((1200 * 1280 / 2560), (550 * 720 / 1440)));
    }

    #[test]
    fn a_bound_on_the_bottom_stays_on_the_bottom() {
        // A rolled-up bar resting on the taskbar of a 1440 high screen is on the taskbar of a 1080 one.
        let mut b = vec![bound(1109, 1366, 312, 121, true)];
        fit(&mut b, &[mon(2560, 1440)], (0, 0), &[mon(1920, 1080)], false, &bar34);
        assert_eq!(1440 - (1366 + 34), 1080 - (b[0].y + 34));
    }

    #[test]
    fn the_same_monitors_with_swapped_names_change_nothing() {
        let a = [mon_at("\\\\.\\DISPLAY1", 2560, 2560, 1440, false), mon_at("\\\\.\\DISPLAY2", 0, 2560, 1440, true)];
        let b = [mon_at("\\\\.\\DISPLAY2", 2560, 2560, 1440, false), mon_at("\\\\.\\DISPLAY1", 0, 2560, 1440, true)];
        assert_eq!(geom_key(&a), geom_key(&b));
        let mut bs = vec![bound(100, 100, 300, 200, false), bound(3000, 500, 300, 200, false)];
        let before: Vec<(i32, i32)> = bs.iter().map(|d| (d.x, d.y)).collect();
        fit(&mut bs, &a, (0, 0), &b, false, &bar34);
        assert_eq!(before, bs.iter().map(|d| (d.x, d.y)).collect::<Vec<_>>());
    }

    #[test]
    fn losing_a_monitor_brings_its_bounds_onto_the_one_left() {
        let two = [mon_at("a", 0, 2560, 1440, true), mon_at("b", 2560, 2560, 1440, false)];
        let one = [mon(2560, 1440)];
        let mut bs = vec![bound(3000, 500, 300, 200, false)];
        fit(&mut bs, &two, (0, 0), &one, false, &bar34);
        assert!(bs[0].x >= 0 && bs[0].x + bs[0].w <= 2560, "{}", bs[0].x);
    }

    #[test]
    fn the_closest_remembered_set_up_is_picked() {
        let big = [mon(3840, 2160)];
        let mid = [mon(2560, 1440)];
        let want = [mon(2560, 1400)];
        assert!(set_distance(&mid, &want) < set_distance(&big, &want));
    }

    fn named(id: u32, title: &str, x: i32, y: i32) -> BoundData {
        BoundData { id, title: title.into(), theme: "dark".into(), ..bound(x, y, 300, 200, false) }
    }

    #[test]
    fn another_set_up_has_the_same_bounds_in_its_own_places() {
        let two = [mon_at("a", 0, 2560, 1440, true), mon_at("b", 2560, 2560, 1440, false)];
        // At the desk: Work on the second monitor, Home on the first, Old in the middle.
        let desk = vec![named(1, "Work", 3000, 500), BoundData { rolled: true, ..named(2, "Home", 100, 100) }, named(3, "Old", 1000, 700)];
        // On the way since: Work has a new name and look, Old is gone, and there is a new one.
        let mut now = vec![named(1, "Office", 40, 40), named(2, "Home", 400, 40), named(4, "Trip", 1500, 100)];
        now[0].theme = "forest".into();
        now[0].items = vec!["a file".into()];
        let back = at_places(&now, &desk, &two, &bar34);
        let brief: Vec<(&str, &str, i32, i32, bool)> = back.iter().map(|b| (b.title.as_str(), b.theme.as_str(), b.x, b.y, b.rolled)).collect();
        assert_eq!(brief, [("Office", "forest", 3000, 500, false), ("Home", "dark", 100, 100, true), ("Trip", "dark", 1500, 100, false)]);
        assert_eq!(back[0].items, ["a file"]);
    }

    #[test]
    fn a_new_bound_goes_to_the_nearest_free_spot() {
        let one = [mon(1920, 1080)];
        // The new one was made where this set-up has another bound: it goes beside it, and that one stays.
        let places = vec![named(1, "Here", 500, 400), named(2, "Under", 500, 610)];
        let now = vec![named(1, "Here", 0, 0), named(2, "Under", 0, 300), named(3, "New", 520, 410)];
        let b = at_places(&now, &places, &one, &bar34);
        assert_eq!(((b[0].x, b[0].y), (b[1].x, b[1].y)), ((500, 400), (500, 610)));
        assert_eq!((b[2].x, b[2].y), (520, 192), "above, with a gap of 8");
        // Two new ones do not land on each other either.
        let b = at_places(&[now[0].clone(), now[2].clone(), named(4, "Newer", 520, 410)], &places[..1], &one, &bar34);
        let hit = |a: &BoundData, b: &BoundData| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        assert!(!hit(&b[0], &b[1]) && !hit(&b[0], &b[2]) && !hit(&b[1], &b[2]));
    }

    #[test]
    fn tab_groups_are_as_they_are_now_on_every_set_up() {
        let one = [mon(1920, 1080)];
        let tab = |b: BoundData, tab| BoundData { tab, ..b };
        // There, 1 and 2 were tabs of one bound and 3 was alone. Now 2 stands alone and 3 is a tab of 1.
        let places = vec![named(1, "a", 100, 100), tab(named(2, "b", 100, 100), 1), named(3, "c", 900, 500)];
        let now = vec![named(1, "a", 10, 10), named(2, "b", 600, 10), tab(named(3, "c", 10, 10), 1)];
        let b = at_places(&now, &places, &one, &bar34);
        assert_eq!(((b[0].x, b[0].y), (b[2].x, b[2].y), b[2].tab), ((100, 100), (100, 100), 1));
        assert_eq!((b[1].x, b[1].y), (600, 10), "its place went to the first: it is where it was carried over to");
    }

    #[test]
    fn bounds_only_an_old_set_up_has_come_along_once() {
        let with = |b: BoundData, items: &[&str]| BoundData { items: items.iter().map(|i| i.to_string()).collect(), ..b };
        let mut now = vec![with(named(1, "Work", 0, 0), &["x", "y"]), with(named(3, "Docs", 400, 0), &["d"]), BoundData { portal: "C:\\Pictures".into(), ..named(4, "Pictures", 800, 0) }];
        let mut old = vec![
            with(named(1, "Work", 5, 5), &["x"]),
            with(named(3, "Games", 9, 9), &["g", "x"]),
            with(BoundData { tab: 3, ..named(5, "More games", 9, 9) }, &["h"]),
            BoundData { portal: "c:\\pictures".into(), ..named(6, "Photos", 7, 7) },
            with(named(7, "Only y", 8, 8), &["y"]),
        ];
        bring_along(&mut now, &mut old);
        let brief: Vec<(u32, &str, u32, usize)> = now.iter().map(|b| (b.id, b.title.as_str(), b.tab, b.items.len())).collect();
        // Games had the number Docs has: it gets another one, with its tab, and leaves the icon Work has by now.
        assert_eq!(brief, [(1, "Work", 0, 2), (3, "Docs", 0, 1), (4, "Pictures", 0, 0), (8, "Games", 0, 1), (5, "More games", 8, 1)]);
        assert_eq!((old[1].id, old[2].tab), (8, 8), "its place is found by the new number");
        // A file saved from now on says that this is done.
        let c = parse_config(&with_header(&[mon(1920, 1080)], &now, false));
        assert!(c.shared && !c.derived && c.bounds.len() == 5);
    }

    #[test]
    fn a_change_of_scaling_saved_half_way_is_put_right() {
        let at = |dpi: u32, m: Mon| Mon { dpi, ..m };
        let sized = |x: i32, w: i32, h: i32, dpi: i32| BoundData { dpi, ..bound(x, 300, w, h, false) };
        // Six columns at 200%, saved with their size at 100%: read back, they are six columns at 200% again.
        let text = with_header(&[at(192, mon(2560, 1440))], &[sized(326, 462, 149, 96)], false);
        let c = parse_config(&text);
        assert_eq!((c.bounds[0].w, c.bounds[0].h, c.bounds[0].dpi), (924, 298, 192));
        // Carried over to 100%, that is halved once and not twice.
        let (from, to) = ([at(192, mon(2560, 1440))], [mon(2560, 1440)]);
        let mut b = c.bounds.clone();
        fit(&mut b, &from, (0, 0), &to, false, &bar34);
        assert_eq!((b[0].w, b[0].h, b[0].dpi), (462, 149, 96));
        // Right as they are: at the scaling of their monitor, of the one beside it, or of nobody knows which.
        let two = [at(192, mon_at("a", 0, 2560, 1440, true)), mon_at("b", 2560, 1920, 1080, false)];
        let mut b = vec![sized(100, 924, 298, 192), sized(2400, 462, 149, 96), sized(100, 300, 200, 0)];
        at_own_scale(&mut b, &two);
        assert_eq!(b.iter().map(|d| (d.w, d.h, d.dpi)).collect::<Vec<_>>(), [(924, 298, 192), (462, 149, 96), (300, 200, 0)]);
    }

    #[test]
    fn a_saved_file_remembers_its_monitors() {
        let mons = [mon_at("a", 0, 2560, 1440, true), mon_at("b", 2560, 1920, 1080, false)];
        let text = with_header(&mons, &[bound(5, 6, 300, 200, false)], false);
        let back = header_mons(&text);
        assert_eq!(geom_key(&back), geom_key(&mons));
        assert_eq!(model::parse(&text).len(), 1);
    }

    #[test]
    fn scaling_uniformly_keeps_the_relative_place_and_scales_the_size() {
        let mut b = vec![bound(1000, 400, 400, 300, false)];
        fit(&mut b, &[mon(2560, 1440)], (0, 0), &[mon(1280, 720)], true, &bar34);
        assert_eq!((b[0].x, b[0].y, b[0].w, b[0].h), (500, 200, 200, 150));
    }

    #[test]
    fn overlapping_bounds_are_pushed_apart_and_kept_on_screen() {
        let mut bs = vec![bound(100, 100, 300, 200, false), bound(150, 150, 300, 200, false)];
        bs[1].id = 2;
        tidy(&mut bs, &[mon(1920, 1080)], &bar34);
        assert!(bs[1].y >= bs[0].y + bs[0].h, "{} {}", bs[1].y, bs[0].y);
        // Bounds of one tab group are on one spot on purpose.
        let mut tabs = vec![bound(100, 100, 300, 200, false), bound(100, 100, 300, 200, false)];
        tabs[0].tab = 1;
        tabs[1].id = 2;
        tabs[1].tab = 1;
        tidy(&mut tabs, &[mon(1920, 1080)], &bar34);
        assert_eq!((tabs[1].x, tabs[1].y), (100, 100));
    }

    #[test]
    fn the_empty_strip_of_a_bound_without_a_title_bar_does_not_count() {
        // The second one never shows its title bar: 34 empty rows at its top, 8 pixels of gap to be seen.
        let never = |d: &BoundData| (0, if d.id == 2 { -34 } else { 0 }, 34);
        let mut bs = vec![bound(100, 100, 300, 200, false), bound(100, 274, 300, 200, false), bound(500, -34, 300, 200, false)];
        (bs[1].id, bs[2].id) = (2, 3);
        tidy(&mut bs, &[mon(1920, 1080)], &never);
        assert_eq!((bs[0].y, bs[1].y), (100, 274));
        // One with a title bar is kept on the screen, one without may reach above it by its empty rows.
        assert_eq!(bs[2].y, 0);
        bs[2].y = -34;
        tidy(&mut bs, &[mon(1920, 1080)], &|_| (0, -34, 34));
        assert_eq!(bs[2].y, -34);
        // On a larger screen it is still against the top.
        fit(&mut bs, &[mon(1920, 1080)], (0, 0), &[mon(2560, 1440)], false, &|_| (0, -34, 34));
        assert_eq!(bs[2].y, -34);
    }

    #[test]
    fn a_crowded_column_against_the_taskbar_ends_up_with_no_overlaps() {
        // What a 2560x1440 arrangement became on a 1280x720 screen with a 48 px taskbar.
        let mut m = mon(1280, 720);
        m.work.bottom = 672;
        let mut bs = vec![bound(476, 399, 312, 128, false), bound(476, 502, 312, 128, false), bound(476, 638, 312, 121, true), bound(668, 638, 612, 700, true)];
        for (i, b) in bs.iter_mut().enumerate() {
            b.id = i as u32 + 1;
        }
        tidy(&mut bs, &[m], &bar34);
        let r: Vec<(i32, i32, i32, i32)> = bs.iter().map(|d| (d.x, d.y, d.x + d.w, d.y + if d.rolled { 34 } else { d.h })).collect();
        eprintln!("{r:?}");
        for i in 0..r.len() {
            assert!(r[i].3 <= 672, "{i}: {:?}", r[i]);
            for j in i + 1..r.len() {
                let (a, b) = (r[i], r[j]);
                assert!(!(a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3), "{i} and {j} overlap: {a:?} {b:?}");
            }
        }
    }

    fn mon_dpi(w: i32, h: i32, dpi: u32, taskbar: i32) -> Mon {
        let rect = RECT { left: 0, top: 0, right: w, bottom: h };
        Mon { device: "d".into(), rect, work: RECT { left: 0, top: 0, right: w, bottom: h - taskbar }, primary: true, dpi }
    }

    #[test]
    fn a_bound_against_the_right_edge_stays_against_it_on_a_smaller_screen() {
        // 1440p to 1080p, 100% scale: a bound touching the right edge and one touching the left edge.
        let old = mon_dpi(2560, 1440, 96, 40);
        let new = mon_dpi(1920, 1080, 96, 40);
        let mut bs = vec![bound(2560 - 312 - 10, 400, 312, 128, false), bound(8, 700, 312, 128, false)];
        bs[1].id = 2;
        fit(&mut bs, &[old], (0, 0), &[new], false, &bar34);
        assert_eq!(1920 - (bs[0].x + bs[0].w), 10, "right gap kept");
        assert_eq!(bs[1].x, 8, "left gap kept");
    }

    #[test]
    fn a_bound_resting_on_the_taskbar_stays_on_it_from_2160_to_1080() {
        // 4K at 200% (taskbar 80 px) to 1080p at 100% (taskbar 40 px): sizes halve with the display scale.
        let old = mon_dpi(3840, 2160, 192, 80);
        let new = mon_dpi(1920, 1080, 96, 40);
        let mut b = vec![bound(1800, 2160 - 80 - 68, 624, 242, true)];
        b[0].dpi = 192;
        fit(&mut b, &[old], (0, 0), &[new], false, &bar34);
        assert_eq!(b[0].dpi, 96);
        assert_eq!(b[0].w, 312, "the width follows the display scale");
        assert_eq!(b[0].y + 34, 1080 - 40, "still resting on the taskbar");
    }

    #[test]
    fn best_fit_never_leaves_overlaps_from_1440_to_1080() {
        let old = mon_dpi(2560, 1440, 96, 40);
        let new = mon_dpi(1920, 1080, 96, 40);
        let mut bs = vec![bound(1109, 863, 312, 128, false), bound(1109, 1001, 312, 128, false), bound(1109, 1373, 312, 121, true), bound(1672, 1366, 612, 1370, true)];
        for (i, b) in bs.iter_mut().enumerate() {
            b.id = i as u32 + 1;
        }
        fit(&mut bs, &[old], (0, 0), &[new], false, &bar34);
        let r: Vec<(i32, i32, i32, i32)> = bs.iter().map(|d| (d.x, d.y, d.x + d.w, d.y + if d.rolled { 34 } else { d.h })).collect();
        for i in 0..r.len() {
            assert!(r[i].3 <= 1040, "{i} under the taskbar {:?}", r[i]);
            for j in i + 1..r.len() {
                let (a, b) = (r[i], r[j]);
                assert!(!(a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3), "{i} and {j} overlap {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_decorative_top_counts_when_looking_for_overlaps() {
        // The lower bound hangs a 40 px decoration above itself: it may not cover the one above.
        let mut bs = vec![bound(100, 100, 300, 120, false), bound(100, 240, 300, 120, false)];
        bs[1].id = 2;
        tidy(&mut bs, &[mon(1920, 1080)], &|d: &BoundData| if d.id == 2 { (0, 40, 34) } else { (0, 0, 34) });
        assert!(bs[1].y - 40 >= bs[0].y + bs[0].h, "{} vs {}", bs[1].y, bs[0].y + bs[0].h);
    }

    #[test]
    fn a_single_screen_layout_previews_on_the_main_display_only() {
        let saved = [mon_at("a", 0, 1920, 1080, true)];
        let now = [mon_at("x", 0, 2560, 1440, true), mon_at("y", 2560, 2560, 1440, false)];
        let pairs = preview_pairs(&saved, &now);
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0].0.primary);
        assert!(preview_differs(&saved, &now));
    }

    #[test]
    fn a_dual_layout_on_one_monitor_previews_the_main_screen_only() {
        let saved = [mon_at("a", 0, 2560, 1440, true), mon_at("b", 2560, 2560, 1440, false)];
        let now = [mon_at("x", 0, 1920, 1080, true)];
        let pairs = preview_pairs(&saved, &now);
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].1.rect.left, 0, "the saved main screen");
        assert!(preview_differs(&saved, &now));
    }

    #[test]
    fn the_same_set_up_previews_without_a_disclaimer() {
        let m = [mon_at("a", 0, 2560, 1440, true), mon_at("b", 2560, 2560, 1440, false)];
        assert!(!preview_differs(&m, &m));
        assert!(preview_differs(&m[..1], &[Mon { dpi: 144, ..m[0].clone() }]), "another scale is a difference too");
    }

    #[test]
    fn two_bars_on_the_bottom_stay_on_it_side_by_side_at_150_percent() {
        // Two rolled-up bars resting on the taskbar that grew into each other with the display scale.
        let mut m = mon_dpi(1920, 1080, 144, 72);
        m.work.bottom = 1008;
        let mut bs = vec![bound(792, 957, 462, 193, true), bound(990, 957, 906, 200, true)];
        bs[1].id = 2;
        bs[0].dpi = 144;
        bs[1].dpi = 144;
        tidy(&mut bs, &[m], &bar34);
        for b in &bs {
            assert_eq!(b.y + 34 * 144 / 96, 1008 - 0, "{} {}", b.x, b.y);
        }
        let (a, b) = (&bs[0], &bs[1]);
        assert!(a.x + a.w <= b.x || b.x + b.w <= a.x, "side by side: {} {} / {} {}", a.x, a.w, b.x, b.w);
    }

    #[test]
    fn the_host_layout_at_4k_200_percent_keeps_both_bars_on_the_bottom() {
        let mk = |dpi: u32, taskbar: i32| {
            let rect = RECT { left: 0, top: 0, right: 3840, bottom: 2160 };
            Mon { device: "d".into(), rect, work: RECT { left: 0, top: 0, right: 3840, bottom: 2160 - taskbar }, primary: true, dpi }
        };
        let (old, new) = (mk(96, 48), mk(192, 96));
        let bar = |d: &BoundData| {
            let k = if d.dpi > 0 { d.dpi as i32 } else { 96 };
            // The fourth bound has the hedge theme: a decoration hangs over its top and sides.
            if d.id == 4 { (14 * k / 96, 34 * k / 96, 27 * k / 96) } else { (0, 0, 27 * k / 96) }
        };
        let mut bs = vec![bound(1741, 1326, 312, 128, false), bound(1741, 1533, 312, 128, false), bound(1741, 2085, 312, 121, true), bound(2661, 2085, 612, 1370, true)];
        for (i, b) in bs.iter_mut().enumerate() {
            b.id = i as u32 + 1;
            b.dpi = 96;
        }
        fit(&mut bs, &[old], (0, 0), &[new], false, &bar);
        eprintln!("{:?}", bs.iter().map(|d| (d.x, d.y, d.w, d.h, d.rolled)).collect::<Vec<_>>());
        for b in bs.iter().filter(|b| b.rolled) {
            assert_eq!(b.y + 54, 2064, "bar at {},{} is not on the bottom", b.x, b.y);
        }
        let (a, b) = (&bs[2], &bs[3]);
        assert!(a.x + a.w <= b.x || b.x + b.w <= a.x, "the two bars overlap");
    }

    #[test]
    fn the_host_dual_layout_on_a_4k_200_percent_single_screen_keeps_both_bars_on_the_bottom() {
        let m = |l, t, r, b, wb, primary, dpi| Mon { device: "d".into(), rect: RECT { left: l, top: t, right: r, bottom: b }, work: RECT { left: l, top: t, right: r, bottom: wb }, primary, dpi };
        let old = [m(0, 0, 2560, 1440, 1392, true, 96), m(2560, 0, 5120, 1375, 1375, false, 96)];
        let new = [m(0, 0, 3840, 2160, 2064, true, 192)];
        let bar = |d: &BoundData| {
            let k = if d.dpi > 0 { d.dpi as i32 } else { 96 };
            if d.id == 4 { (14 * k / 96, 34 * k / 96, 27 * k / 96) } else { (0, 0, 27 * k / 96) }
        };
        let mut bs = vec![bound(1109, 863, 312, 128, false), bound(1109, 1001, 312, 128, false), bound(1109, 1365, 312, 27, true), bound(1672, 1365, 612, 27, true)];
        for (i, b) in bs.iter_mut().enumerate() {
            b.id = i as u32 + 1;
            b.dpi = 96;
        }
        fit(&mut bs, &old, (0, 0), &new, false, &bar);
        eprintln!("{:?}", bs.iter().map(|d| (d.x, d.y, d.w, d.h, d.rolled)).collect::<Vec<_>>());
        for b in bs.iter().filter(|b| b.rolled) {
            assert_eq!(b.y + 54, 2064, "bar at {},{} is not on the bottom", b.x, b.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What 0.4.1 saved when Explorer stopped is put right; everything else is left alone.
    #[test]
    fn lost_bounds_get_their_place_back() {
        let gone = |id| BoundData { x: 0, y: 0, w: 63, h: 54, dpi: 96, ..BoundData::new(id, "Work", 0, 0) };
        let place = |b: &BoundData| (b.x, b.y, b.w, b.h);
        let good = BoundData { w: 500, h: 260, dpi: 96, ..BoundData::new(1, "Work", 900, 80) };

        // The newest layout was saved after it happened; the one before that knows the place.
        let mut now = [gone(1)];
        assert_eq!(mend(&mut now, [vec![gone(1)], vec![good.clone()]].into_iter(), (60, 60)), 1);
        assert_eq!(place(&now[0]), (900, 80, 500, 260));

        // Rolled up, only its width gives it away. The file can also say zero for all four.
        let mut now = [BoundData { h: 301, rolled: true, ..gone(1) }, BoundData { w: 0, h: 0, ..gone(2) }];
        assert_eq!(mend(&mut now, std::iter::once(vec![good.clone()]), (60, 60)), 2);
        assert_eq!(place(&now[0]), (900, 80, 500, 260));
        assert_eq!(place(&now[1]), (60, 60, 300, 220));

        // After another start of 0.4.1 it has the smallest size a window can have.
        let mut now = [BoundData { w: 80, h: 56, ..gone(1) }];
        assert_eq!(mend(&mut now, std::iter::once(vec![good.clone()]), (60, 60)), 1);
        assert_eq!(place(&now[0]), (900, 80, 500, 260));

        // A real bound in the corner, a small one elsewhere: not touched.
        let mut now = [BoundData { x: 0, y: 0, ..good.clone() }, BoundData { x: 400, y: 0, ..gone(2) }];
        let before: Vec<_> = now.iter().map(place).collect();
        assert_eq!(mend(&mut now, std::iter::once(vec![good]), (60, 60)), 0);
        assert_eq!(now.iter().map(place).collect::<Vec<_>>(), before);
    }

    /// A layout comes back at the size it was saved at, on a display at any scaling.
    #[test]
    fn a_layout_comes_back_the_same_on_a_scaled_display() {
        let rect = RECT { left: 0, top: 0, right: 2880, bottom: 1800 };
        for dpi in [96, 120, 144, 192] {
            let now = [Mon { device: "\\\\.\\DISPLAY1".into(), rect, work: RECT { bottom: 1728, ..rect }, primary: true, dpi }];
            let bound = BoundData { w: 600, h: 420, dpi: dpi as i32, ..BoundData::new(1, "Work", 300, 200) };
            let meta = Meta { id: "1-manual".into(), name: "x".into(), kind: Kind::Manual, created: 1, signature: signature(&now), origin: (0, 0), bounds: 1, mons: now.to_vec() };
            let text = meta_text(&meta);
            // Up to 0.4.0 a monitor's line ended after its sixth part.
            let old: String = text.lines().map(|l| if l.starts_with("mon=") { l.split('|').take(6).collect::<Vec<_>>().join("|") } else { l.to_string() } + "\n").collect();
            for t in [text, old] {
                let mut m = parse_meta("1-manual", &t);
                let mut b = vec![bound.clone()];
                scales_from_bounds(&mut m, &b);
                assert!(same_geometry(&m.mons, &now) && !preview_differs(&m.mons, &now), "{dpi}: {t}");
                remap(&mut b, &m, &now, false, &|_| (0, 0, 30));
                assert_eq!((b[0].x, b[0].y, b[0].w, b[0].h), (300, 200, 600, 420), "{dpi}: {t}");
            }
        }
    }
}

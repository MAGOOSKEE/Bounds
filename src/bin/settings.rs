//! The Bounds settings window. A separate program so the always-running app stays tiny; it is
//! only loaded while the window is open. It edits the same files and asks the running Bounds
//! (through `ipc`) to apply anything that needs the live bounds.
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use bounds_core::frame::{Fill, Frame, Pic};
use bounds_core::order::ORDERS;
use bounds_core::scale::scaled;
use bounds_core::theme::{self, Border, Theme};
use bounds_core::{credits, find, integration, ipc, layouts, link, look, model, reel::Reel, settings, setup, sort, store, update};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, EnumFontFamiliesExW, GetDC, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, TEXTMETRICW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, EnumThreadWindows, FindWindowW, GetCursorPos, IsWindowVisible, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONWARNING, MB_OK, SW_RESTORE, SW_SHOWNORMAL};
use windows::Win32::UI::Shell::ShellExecuteW;

slint::include_modules!();

fn bounds_exe() -> PathBuf {
    std::env::current_exe().map(|p| p.with_file_name("bounds.exe")).unwrap_or_else(|_| PathBuf::from("bounds.exe"))
}

fn bound_rows() -> Vec<BoundRow> {
    let themes = theme::load_all();
    model::load()
        .iter()
        .map(|d| {
            let portal = !d.portal.is_empty();
            let n = d.items.len();
            let mut detail = if portal { d.portal.clone() } else { format!("{n} item{}  ·  {}×{}", if n == 1 { "" } else { "s" }, d.w, d.h) };
            let widget = model::WIDGETS.iter().find(|w| w.0 == d.widget_kind()).map(|w| w.1);
            if let Some(name) = widget.or(bounds_core::script::parts(&d.widget).map(|p| p.1)) {
                detail = format!("{name}  ·  {}×{}", d.w, d.h);
            }
            if d.tab != 0 {
                detail.push_str("  ·  in a tab group");
            }
            BoundRow { id: d.id as i32, title: d.title.clone().into(), kind: if portal { 1 } else { i32::from(!d.widget.is_empty()) * 2 }, detail: detail.into(), theme_index: themes.iter().position(|t| t.id == d.theme).unwrap_or(0) as i32, locked: d.locked, bar: d.bar as i32, explore: d.explore, order: ORDERS.iter().position(|o| o.0 == d.order).unwrap_or(0) as i32 }
        })
        .collect()
}

/// The bounds a file type can be sent to, with names that tell same-named ones apart.
fn sort_targets() -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = vec![];
    for d in model::load().iter().filter(|d| d.takes_icons()) {
        let mut name = d.title.clone();
        let mut n = 1;
        while out.iter().any(|(_, t)| *t == name) {
            n += 1;
            name = format!("{} ({n})", d.title);
        }
        out.push((d.id, name));
    }
    out
}

fn sort_to_ui(ui: &SettingsWindow) {
    let targets = sort_targets();
    let rules = sort::parse(&settings::load().sort_rules);
    let index = |key: &str| rules.iter().find(|(k, _)| k == key).and_then(|(_, id)| targets.iter().position(|t| t.0 == *id)).map_or(0, |i| i as i32 + 1);
    let names: Vec<SharedString> = std::iter::once("Leave on the desktop".into()).chain(targets.iter().map(|t| SharedString::from(t.1.as_str()))).collect();
    let kinds: Vec<SortRow> = sort::KINDS.iter().map(|k| SortRow { key: k.key.into(), label: k.label.into(), hint: k.examples.into(), target: index(k.key) }).collect();
    let custom: Vec<SortRow> = rules.iter().filter(|(k, _)| k.starts_with('.') && index(k) > 0).map(|(k, _)| SortRow { key: k.as_str().into(), label: k.as_str().into(), hint: SharedString::new(), target: index(k) }).collect();
    let named: Vec<SortRow> = rules.iter().filter(|(k, _)| index(k) > 0).filter_map(|(k, _)| Some(SortRow { key: k.as_str().into(), label: format!("“{}”", sort::words_of(k)?).into(), hint: SharedString::new(), target: index(k) })).collect();
    ui.set_sort_named(ModelRc::from(Rc::new(VecModel::from(named))));
    let add: Vec<SharedString> = std::iter::once("Choose a bound".into()).chain(names.iter().skip(1).cloned()).collect();
    ui.set_sort_add_targets(ModelRc::from(Rc::new(VecModel::from(add))));
    ui.set_sort_targets(ModelRc::from(Rc::new(VecModel::from(names))));
    ui.set_sort_rows(ModelRc::from(Rc::new(VecModel::from(kinds))));
    ui.set_sort_custom(ModelRc::from(Rc::new(VecModel::from(custom))));
}

/// Send `key` to the bound at `index` of the list (0: back to leaving it on the desktop).
fn sort_set(key: &str, index: i32) {
    let bound = usize::try_from(index - 1).ok().and_then(|i| sort_targets().get(i).map(|t| t.0));
    settings::update(|s| s.sort_rules = sort::set(&s.sort_rules, key, bound));
    ipc::send("reload-settings");
}

fn layout_rows() -> Vec<LayoutRow> {
    layouts::list()
        .into_iter()
        .map(|m| {
            let img = slint::Image::load_from_path(&layouts::preview_path(&m.id));
            let mons = m.mons.len();
            LayoutRow {
                id: m.id.clone().into(),
                name: m.name.clone().into(),
                auto: m.kind == layouts::Kind::Auto,
                when: layouts::format_local(m.created).into(),
                detail: format!("{mons} monitor{}  ·  {} bound{}", if mons == 1 { "" } else { "s" }, m.bounds, if m.bounds == 1 { "" } else { "s" }).into(),
                has_preview: img.is_ok(),
                preview: img.unwrap_or_default(),
            }
        })
        .collect()
}

// ---- themes ----

const SLOTS: [(&str, &str); 10] = [
    ("body", "Body"),
    ("band", "Title bar"),
    ("rule", "Divider line"),
    ("text", "Text"),
    ("dim", "Dim text"),
    ("sel", "Selection"),
    ("sel_edge", "Selection edge"),
    ("tab", "Tab and hover"),
    ("outline", "Outline"),
    ("body2", "Gradient end"),
];

fn to_color(c: u32) -> slint::Color {
    slint::Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn from_color(c: slint::Color) -> u32 {
    (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32
}

fn hex_of(c: u32) -> String {
    format!("#{c:06X}")
}

fn parse_hex(t: &str) -> Option<u32> {
    let t = t.trim().trim_start_matches('#');
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        3 => {
            let v = u32::from_str_radix(t, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
            Some((r * 17) << 16 | (g * 17) << 8 | (b * 17))
        }
        _ => None,
    }
}

fn theme_color(t: &Theme, i: usize) -> u32 {
    [t.body, t.band, t.rule, t.text, t.dim, t.sel, t.sel_edge, t.tab, t.outline_color, t.body2][i]
}

fn set_theme_color(t: &mut Theme, i: usize, c: u32) {
    match i {
        0 => t.body = c,
        1 => t.band = c,
        2 => t.rule = c,
        3 => t.text = c,
        4 => t.dim = c,
        5 => t.sel = c,
        6 => t.sel_edge = c,
        7 => t.tab = c,
        8 => t.outline_color = c,
        _ => t.body2 = c,
    }
}

fn color_slots(t: &Theme) -> Vec<ColorSlot> {
    SLOTS.iter().enumerate().map(|(i, (k, l))| ColorSlot { key: (*k).into(), label: (*l).into(), value: to_color(theme_color(t, i)), hex: hex_of(theme_color(t, i)).into(), opacity: t.opac[i] as f32 }).collect()
}

/// A picture file for the window: PNG and JPEG are read here, anything else (BMP, GIF) by Windows.
fn picture(path: &str) -> Option<slint::Image> {
    let path = std::path::Path::new(path);
    if path.as_os_str().is_empty() {
        return None;
    }
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    if ["png", "jpg", "jpeg"].iter().any(|e| ext == *e) {
        if let Ok(img) = slint::Image::load_from_path(path) {
            return Some(img);
        }
    }
    let pic = layouts::load_pixels(path)?;
    Some(image_of(&pic, true))
}

/// A picture's pixels, premultiplied as the borders want them.
fn pixels(path: &str) -> Option<Pic> {
    let src = picture(path)?.to_rgba8()?;
    let pre = |v: u8, a: u8| (v as u32 * a as u32 + 127) / 255;
    let px = src.as_slice().iter().map(|p| (p.a as u32) << 24 | pre(p.r, p.a) << 16 | pre(p.g, p.a) << 8 | pre(p.b, p.a)).collect();
    Some(Pic { px, w: src.width() as i32, h: src.height() as i32 })
}

/// A border as the previews show it: a picture `w` x `h` with it, and how far the bound lies from each side.
#[derive(Clone)]
struct Framed {
    image: slint::Image,
    room: [f32; 4],
    /// The picture's average colour where it is the title bar.
    bar: Option<u32>,
}

/// The colours of the name, of the buttons and of what is behind the name in a preview: as the desktop has them.
fn title_colours(bar: Option<u32>, text: u32, dim: u32, body: u32, tab: u32) -> [slint::Color; 3] {
    let Some(on) = bar else { return [text, dim, tab].map(to_color) };
    let (ink, quiet, _) = bounds_core::frame::words_on(on, text, dim, body);
    [ink, quiet, bounds_core::frame::shade_of(on, ink)].map(to_color)
}

/// The bound a preview shows its border round.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sample {
    /// Its size (0: as big as fits).
    w: i32,
    h: i32,
    /// A drop-down at the top of the screen.
    dropdown: bool,
}

/// When a picture was last changed (0: it is not there), so an edited one is read again.
fn changed_at(path: &str) -> u64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `border` drawn at `zoom` round a bound in a picture of `w` x `h`, for a display scaling of `scale`.
/// The desktop draws it with the same code.
fn framed(border: &Border, sample: Sample, w: i32, h: i32, zoom: f32, scale: f32) -> Option<Framed> {
    thread_local! {
        static DONE: RefCell<std::collections::HashMap<String, Option<Framed>>> = RefCell::default();
        static SOURCE: RefCell<Option<(String, Rc<Pic>)>> = const { RefCell::new(None) };
    }
    let dpi = (96.0 * zoom * scale).round() as i32;
    let path = border.picture(sample.dropdown);
    let stamp = format!("{path}|{}", changed_at(path));
    let key = format!("{}|{stamp}|{sample:?}|{w}x{h}|{scale}", border.key(dpi, sample.dropdown));
    if let Some(done) = DONE.with(|m| m.borrow().get(&key).cloned()) {
        return done;
    }
    let make = || {
        let src = SOURCE.with(|s| {
            let mut s = s.borrow_mut();
            if s.as_ref().map(|(p, _)| *p != stamp).unwrap_or(true) {
                *s = Some((stamp.clone(), Rc::new(pixels(path)?)));
            }
            s.as_ref().map(|(_, p)| p.clone())
        })?;
        let art = border.art(&src, dpi, sample.dropdown)?;
        let (full_w, full_h) = ((w as f32 * scale) as i32, (h as f32 * scale) as i32);
        let (most_w, most_h) = ((full_w - art.out[0] - art.out[2]).max(40), (full_h - art.out[1] - art.out[3]).max(20));
        let size = |v: i32, most: i32| if v > 0 { ((v as f32 * zoom * scale) as i32).min(most) } else { most };
        let (bw, bh) = (size(sample.w, most_w), size(sample.h, most_h));
        let (pic, l, t) = art.whole(bw, bh);
        let (x, y) = ((full_w - pic.w) / 2, if sample.h > 0 { (full_h - pic.h) / 2 } else { (full_h - pic.h).max(0) });
        let mut all = Pic::blank(full_w, full_h);
        all.lay(&pic, x, y);
        let room = [x + l, y + t, full_w - x - l - bw, full_h - y - t - bh].map(|v| v as f32 / scale);
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(full_w as u32, full_h as u32);
        for (o, p) in buf.make_mut_slice().iter_mut().zip(&all.px) {
            *o = slint::Rgba8Pixel { r: (p >> 16) as u8, g: (p >> 8) as u8, b: *p as u8, a: (p >> 24) as u8 };
        }
        let tall = border.bar_height(dpi).min(bh);
        let bar = (tall > 0).then(|| {
            let y0 = y + t + if sample.dropdown { bh - tall } else { 0 };
            let across = x + l + bw / 5..x + l + bw * 4 / 5;
            bounds_core::frame::average((y0..y0 + tall).flat_map(|r| across.clone().map(move |c| (r * full_w + c) as usize)).filter_map(|i| all.px.get(i).copied()))
        });
        Some(Framed { image: slint::Image::from_rgba8_premultiplied(buf), room, bar })
    };
    let done = make();
    DONE.with(|m| {
        let mut m = m.borrow_mut();
        // (Dragging a slider in the editor leaves many behind.)
        if m.len() > 120 {
            m.clear();
        }
        m.insert(key, done.clone());
    });
    done
}

fn theme_detail(t: &Theme) -> String {
    let font = if t.title_font.is_empty() { "Windows font".to_string() } else { t.title_font.clone() };
    let mut extra = vec![];
    if t.gradient {
        extra.push("gradient");
    }
    if t.outline {
        extra.push("outline");
    }
    if !t.image.is_empty() || !t.header_image.is_empty() {
        extra.push("picture");
    }
    if t.band_on_hover {
        extra.push("bar on hover");
    }
    format!(
        "{}{}\nOpacity {}%  Corners {}  Header {}px\nTitle font: {}{}{}\n{}",
        t.name,
        if t.author.is_empty() { String::new() } else { format!(" by {}", t.author) },
        t.alpha as u32 * 100 / 255,
        t.radius,
        t.header_h,
        font,
        if t.title_bold { ", bold" } else { "" },
        if t.title_italic { ", italic" } else { "" },
        extra.join(", ")
    )
}

fn settings_to_ui(ui: &SettingsWindow, st: &settings::Settings) {
    ui.set_create_buttons(st.create_buttons as i32);
    ui.set_snap(st.snap);
    ui.set_open_on(st.open_on as i32);
    ui.set_roll_ms(st.roll_ms as f32);
    ui.set_diagnostics(st.diagnostics);
    ui.set_hide_mode(st.hide_mode as i32);
    ui.set_dblclick_roll(st.dblclick_roll);
    ui.set_tab_hover(st.tab_hover);
    ui.set_snap_cells(st.snap_cells);
    ui.set_tab_style(st.tab_style as i32);
    ui.set_titlebar(st.titlebar as i32);
    ui.set_menu_mode(st.menu_mode as i32);
    ui.set_resolution_scale(st.resolution_scale as i32);
    ui.set_dblclick_hide(st.dblclick_hide);
    ui.set_autosave(st.autosave);
    ui.set_keep_autosaves(st.max_autosaves as i32);
    ui.set_auto_update(st.auto_update);
    ui.set_update_repo(if st.update_repo.is_empty() { update::DEFAULT_REPO.to_string() } else { st.update_repo.clone() }.into());
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let i = h6.floor();
    let f = h6 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    c(r) << 16 | c(g) << 8 | c(b)
}

fn rgb_to_hsv(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = (((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d <= 0.0 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if mx <= 0.0 { 0.0 } else { d / mx }, mx)
}

/// A picture of the Store in the size it is shown in.
fn small(p: &slint::SharedPixelBuffer<slint::Rgb8Pixel>, (w, h): (u32, u32)) -> slint::Image {
    let px = scaled(p.as_bytes(), 3, (p.width(), p.height()), (w, h));
    if px.is_empty() { slint::Image::from_rgb8(p.clone()) } else { slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(&px, w, h)) }
}

/// Bring the picker's colours and code in line with its hue, saturation and brightness.
fn sync_picker(u: &SettingsWindow) {
    let (h, s, v) = (u.get_pk_h(), u.get_pk_s(), u.get_pk_v());
    let rgb = hsv_to_rgb(h, s, v);
    u.set_pk_colour(to_color(rgb));
    u.set_pk_hue_colour(to_color(hsv_to_rgb(h, 1.0, 1.0)));
    u.set_pk_hex(format!("#{rgb:06X}").into());
}

/// The ids of the themes some bound uses right now.
fn themes_in_use() -> std::collections::HashSet<String> {
    model::load().into_iter().map(|b| b.theme).collect()
}

/// Where a favourite's second card is filed: the group at the top of the library.
const FAVOURITES: i32 = theme::CATEGORIES as i32;

/// The line under a theme's name: its own description, or else where it comes from.
fn theme_about(t: &Theme) -> String {
    match () {
        _ if !t.description.is_empty() => t.description.clone(),
        _ if t.builtin => "Built in".into(),
        _ if theme::category(t) == 3 => "Imported".into(),
        _ if t.author.is_empty() => "Yours".into(),
        _ => t.author.clone(),
    }
}

fn theme_cards(all: &[Theme], scale: f32) -> Vec<ThemeCard> {
    let mut cards = own_cards(all, scale);
    let top: Vec<ThemeCard> = cards.iter().filter(|c| c.favourite).enumerate().map(|(i, c)| ThemeCard { cat: FAVOURITES, slot: i as i32, ..c.clone() }).collect();
    cards.extend(top);
    cards
}

fn see_through(c: u32, alpha: u8) -> slint::Color {
    slint::Color::from_argb_u8(alpha, (c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Every theme's card in its own group.
fn own_cards(all: &[Theme], scale: f32) -> Vec<ThemeCard> {
    let used = themes_in_use();
    let st = settings::load();
    let mut seen = [0i32; theme::CATEGORIES];
    all.iter()
        .map(|t| {
            let cat = theme::category(t);
            let slot = seen[cat];
            seen[cat] += 1;
            (t, cat as i32, slot)
        })
        .map(|(t, cat, slot)| (t, cat, slot, t.border().and_then(|b| framed(&b, Sample::default(), 211, 132, 0.6, scale))))
        .map(|(t, cat, slot, top)| (t, cat, slot, top.as_ref().map(|f| f.room).unwrap_or_default(), top))
        .map(|(t, cat, slot, room, top)| (t, cat, slot, room, title_colours(top.as_ref().and_then(|f| f.bar), t.text, t.dim, t.body, t.tab), top))
        .map(|(t, cat, slot, room, [ink, _, shade], top)| ThemeCard { soft: top.as_ref().is_some_and(|f| f.bar.is_some()), ink, cat, slot, id: t.id.clone().into(), name: t.name.clone().into(), author: t.author.clone().into(), builtin: t.builtin, body: see_through(t.body, t.alpha), band: to_color(t.band), text: to_color(t.text), sel: to_color(t.sel), radius: t.radius, gradient: t.gradient, body2: see_through(t.body2, t.alpha), header: t.header_h, dim: to_color(t.dim), detail: theme_detail(t).into(), has_top: top.is_some(), top: top.map(|f| f.image).unwrap_or_default(), room_l: room[0], room_t: room[1], room_r: room[2], room_b: room[3], title_font: t.title_font.clone().into(), title_size: t.title_size, title_bold: t.title_bold, title_italic: t.title_italic, title_underline: t.title_underline, label_font: t.label_font.clone().into(), label_size: t.label_size, label_bold: t.label_bold, label_italic: t.label_italic, label_underline: t.label_underline, in_use: used.contains(&t.id), has_picture: !t.image.is_empty(), picture: back_of(t, scale).unwrap_or_default(), about: theme_about(t).into(), favourite: st.is_favourite(&t.id), plate: t.keep_hover || t.border().is_some_and(|b| b.covers_bar()), tab: shade })
        .collect()
}

unsafe extern "system" fn font_cb(lf: *const LOGFONTW, _tm: *const TEXTMETRICW, _ty: u32, lp: LPARAM) -> i32 {
    let list = unsafe { &mut *(lp.0 as *mut Vec<String>) };
    let lf = unsafe { &*lf };
    let n = lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(0);
    let name = String::from_utf16_lossy(&lf.lfFaceName[..n]);
    // Symbol fonts (Wingdings and the like) cannot show their own name, so they stay out.
    if !name.starts_with('@') && lf.lfCharSet.0 != 2 && !list.contains(&name) {
        list.push(name);
    }
    1
}

/// Installed font families, sorted, with "Windows font" first.
fn installed_fonts() -> Vec<String> {
    let mut v: Vec<String> = vec![];
    unsafe {
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
        EnumFontFamiliesExW(mem, &lf, Some(font_cb), LPARAM(&mut v as *mut Vec<String> as isize), 0);
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
    }
    v.sort_by_key(|n| n.to_lowercase());
    let mut out = vec!["Windows font".to_string()];
    out.extend(v);
    out
}

/// Show a theme in the editor.
fn theme_to_ui(ui: &SettingsWindow, t: &Theme, _fonts: &[String]) {
    ui.set_edit_id(t.id.clone().into());
    ui.set_edit_builtin(t.builtin);
    ui.set_edit_name(t.name.clone().into());
    ui.set_edit_author(t.author.clone().into());
    ui.set_edit_description(t.description.clone().into());
    ui.set_edit_in_l(t.buttons_in[0] as f32);
    ui.set_edit_in_r(t.buttons_in[1] as f32);
    ui.set_edit_colors(ModelRc::from(Rc::new(VecModel::from(color_slots(t)))));
    ui.set_edit_alpha(t.alpha as f32);
    ui.set_edit_radius(t.radius as f32);
    ui.set_edit_shadow(t.shadow);
    ui.set_edit_band_hover(t.band_on_hover);
    ui.set_edit_keep_hover(t.keep_hover);
    ui.set_edit_keep_buttons(t.keep_buttons);
    ui.set_edit_buttons(t.buttons);
    ui.set_edit_outline(t.outline);
    ui.set_edit_outline_w(t.outline_width as f32);
    ui.set_edit_gradient(t.gradient);
    ui.set_edit_grad_h(t.gradient_horizontal);
    ui.set_edit_title_font(t.title_font.clone().into());
    ui.set_edit_label_font(t.label_font.clone().into());
    ui.set_edit_title_size(t.title_size);
    ui.set_edit_label_size(t.label_size);
    ui.set_edit_title_bold(t.title_bold);
    ui.set_edit_image(t.image.clone().into());
    ui.set_edit_header_image(t.header_image.clone().into());
    ui.set_edit_deco(if !t.frame.image.is_empty() { 2 } else { i32::from(!t.top_image.is_empty() || !t.top_image_alt.is_empty()) });
    frame_to_ui(ui, &t.frame);
    ui.set_edit_top_image(t.top_image.clone().into());
    ui.set_edit_top_height(t.top_height as f32);
    ui.set_edit_top_over(t.top_over as f32);
    ui.set_edit_top_mode(t.top_mode as i32);
    ui.set_edit_top_flip(t.top_flip as i32);
    ui.set_edit_top_alt(t.top_image_alt.clone().into());
    ui.set_edit_top_cap(t.top_cap as f32);
    ui.set_edit_top_side(t.top_side as f32);
    ui.set_edit_top_cap_r(t.top_cap_r as f32);
    ui.set_edit_header_fit(t.header_fit as i32);
    ui.set_edit_header_opacity(t.header_opacity as f32);
    ui.set_edit_header_h(t.header_h as f32);
    ui.set_edit_title_italic(t.title_italic);
    ui.set_edit_title_underline(t.title_underline);
    ui.set_edit_label_bold(t.label_bold);
    ui.set_edit_label_italic(t.label_italic);
    ui.set_edit_label_underline(t.label_underline);
    ui.set_edit_image_fit(t.image_fit as i32);
    ui.set_edit_image_opacity(t.image_opacity as f32);
    load_preview_image(ui);
    load_header_preview(ui);
    load_top_preview(ui);
    ui.set_picker_reset(ui.get_picker_reset() + 1);
}

/// Put a border's picture and cuts on the editor's controls.
fn frame_to_ui(ui: &SettingsWindow, f: &Frame) {
    ui.set_edit_frame_image(f.image.clone().into());
    load_frame_picture(ui);
    ui.set_edit_cut_l(f.slice[0]);
    ui.set_edit_cut_t(f.slice[1]);
    ui.set_edit_cut_r(f.slice[2]);
    ui.set_edit_cut_b(f.slice[3]);
    ui.set_edit_out_l(f.out[0]);
    ui.set_edit_out_t(f.out[1]);
    ui.set_edit_out_r(f.out[2]);
    ui.set_edit_out_b(f.out[3]);
    ui.set_edit_frame_size(if f.image.is_empty() { 100.0 } else { f.size as f32 });
    ui.set_edit_fill_across(f.across as i32);
    ui.set_edit_fill_down(f.down as i32);
    ui.set_edit_lap_across(f.lap[0] as f32);
    ui.set_edit_lap_down(f.lap[1] as f32);
    ui.set_edit_frame_middle(f.middle);
    ui.set_edit_frame_bar(f.bar as f32);
    ui.set_edit_frame_rule(f.rule);
}

/// The border as the editor's controls stand (none without a picture).
fn frame_from_ui(ui: &SettingsWindow) -> Frame {
    let image = ui.get_edit_frame_image().to_string();
    if image.is_empty() {
        return Frame::default();
    }
    Frame {
        image,
        slice: [ui.get_edit_cut_l(), ui.get_edit_cut_t(), ui.get_edit_cut_r(), ui.get_edit_cut_b()].map(|v| v.max(0)),
        out: [ui.get_edit_out_l(), ui.get_edit_out_t(), ui.get_edit_out_r(), ui.get_edit_out_b()].map(|v| v.max(0)),
        size: ui.get_edit_frame_size().round().clamp(2.0, 800.0) as i32,
        across: Fill::from_number(ui.get_edit_fill_across()),
        down: Fill::from_number(ui.get_edit_fill_down()),
        lap: [ui.get_edit_lap_across(), ui.get_edit_lap_down()].map(|v| v.round().max(0.0) as i32),
        middle: ui.get_edit_frame_middle(),
        bar: ui.get_edit_frame_bar().round().max(0.0) as i32,
        rule: ui.get_edit_frame_rule(),
    }
}

/// Show the border's picture in the cut editor.
fn load_frame_picture(ui: &SettingsWindow) {
    let path = ui.get_edit_frame_image().to_string();
    let img = picture(&path);
    let size = img.as_ref().map(|i| i.size()).unwrap_or_default();
    ui.set_edit_frame_preview(img.unwrap_or_default());
    ui.set_edit_pic_w(size.width as i32);
    ui.set_edit_pic_h(size.height as i32);
}

/// The border or decorative top in the editor, as its controls stand.
fn border_from_ui(ui: &SettingsWindow, t: &mut Theme) {
    let deco = ui.get_edit_deco();
    t.frame = if deco == 2 { frame_from_ui(ui) } else { Frame::default() };
    t.top_image = ui.get_edit_top_image().to_string();
    t.top_height = ui.get_edit_top_height().round().clamp(4.0, 400.0) as i32;
    t.top_over = ui.get_edit_top_over().round().clamp(0.0, 300.0) as i32;
    t.top_mode = ui.get_edit_top_mode().clamp(0, 3) as u8;
    t.top_flip = ui.get_edit_top_flip().clamp(0, 2) as u8;
    t.top_image_alt = ui.get_edit_top_alt().to_string();
    t.top_cap = ui.get_edit_top_cap().round().max(0.0) as i32;
    t.top_side = ui.get_edit_top_side().round().clamp(0.0, 300.0) as i32;
    t.top_cap_r = ui.get_edit_top_cap_r().round().max(0.0) as i32;
    if deco == 0 {
        t.top_image.clear();
        t.top_image_alt.clear();
    }
    // A border's own drop-down picture is kept with it; the top's picture is not used beside one.
    if deco == 2 {
        t.top_image.clear();
        if t.frame.image.is_empty() {
            t.top_image_alt.clear();
        }
    }
}

/// The sample bound the editor's preview shows, for each of its buttons.
fn sample_of(shape: i32, header_h: i32) -> Sample {
    match shape {
        1 => Sample { w: 170, h: 120, dropdown: false },
        2 => Sample { w: 170, h: 0, dropdown: false },
        3 => Sample { w: 0, h: header_h, dropdown: false },
        4 => Sample { w: 0, h: 170, dropdown: true },
        _ => Sample::default(),
    }
}

/// Lay the border out round the editor's sample bound, exactly as the desktop draws it.
fn load_top_preview(ui: &SettingsWindow) {
    let mut t = Theme::blank("");
    t.header_h = ui.get_edit_header_h().round().clamp(16.0, 90.0) as i32;
    border_from_ui(ui, &mut t);
    let sample = sample_of(ui.get_edit_shape(), ui.get_edit_header_h().round() as i32);
    let art = t.border().filter(|b| !b.picture(sample.dropdown).is_empty()).and_then(|b| framed(&b, sample, 360, 280, 1.0, ui.window().scale_factor()));
    let room = art.as_ref().map(|f| f.room).unwrap_or_else(|| {
        // Nothing round it: the bound alone, in the middle.
        let gap = |v: i32, most: i32, all: i32| (all - if v > 0 { v.min(most) } else { most }) as f32 / 2.0;
        let (x, y) = (gap(sample.w, 328, 360), gap(sample.h, 264, 280));
        [x, y, x, y]
    });
    ui.set_edit_room_l(room[0]);
    ui.set_edit_room_t(room[1]);
    ui.set_edit_room_r(room[2]);
    ui.set_edit_room_b(room[3]);
    ui.set_edit_top_has(art.is_some());
    let bar = art.as_ref().and_then(|f| f.bar);
    ui.set_edit_soft(bar.is_some());
    ui.set_edit_bar_tone(to_color(bar.unwrap_or(0)));
    title_colours_to_ui(ui);
    if let Some(f) = art {
        ui.set_edit_top_preview(f.image);
    }
}

/// The preview's title bar colours, from the editor's colours and the picture that is there.
fn title_colours_to_ui(ui: &SettingsWindow) {
    let slots = ui.get_edit_colors();
    let c = |i: usize| slots.row_data(i).map(|s| from_color(s.value)).unwrap_or(0);
    let [ink, dim, shade] = title_colours(ui.get_edit_soft().then(|| from_color(ui.get_edit_bar_tone())), c(3), c(4), c(0), c(7));
    ui.set_edit_ink(ink);
    ui.set_edit_ink_dim(dim);
    ui.set_edit_shade(shade);
}

fn load_header_preview(ui: &SettingsWindow) {
    let path = ui.get_edit_header_image().to_string();
    match picture(&path) {
        Some(img) => {
            ui.set_edit_header_preview(img);
            ui.set_edit_header_has(true);
        }
        None => ui.set_edit_header_has(false),
    }
}

fn load_preview_image(ui: &SettingsWindow) {
    let path = ui.get_edit_image().to_string();
    match picture(&path) {
        Some(img) => {
            ui.set_edit_image_preview(img);
            ui.set_edit_has_image(true);
        }
        None => ui.set_edit_has_image(false),
    }
}

/// Read the editor back into a theme (keeping the id and built-in flag of `base`).
fn theme_from_ui(ui: &SettingsWindow, base: &Theme) -> Theme {
    let mut t = base.clone();
    t.name = ui.get_edit_name().trim().to_string();
    if t.name.is_empty() {
        t.name = "Untitled theme".into();
    }
    t.author = ui.get_edit_author().trim().to_string();
    t.description = ui.get_edit_description().trim().chars().take(theme::MAX_DESCRIPTION).collect();
    t.buttons_in = [ui.get_edit_in_l(), ui.get_edit_in_r()].map(|v| v.round().clamp(0.0, 80.0) as i32);
    let slots = ui.get_edit_colors();
    for i in 0..SLOTS.len() {
        if let Some(s) = slots.row_data(i) {
            set_theme_color(&mut t, i, from_color(s.value));
            t.opac[i] = s.opacity.round().clamp(0.0, 255.0) as u8;
        }
    }
    t.alpha = ui.get_edit_alpha().round().clamp(40.0, 255.0) as u8;
    t.radius = ui.get_edit_radius().round() as i32;
    t.shadow = ui.get_edit_shadow();
    t.band_on_hover = ui.get_edit_band_hover();
    t.keep_hover = ui.get_edit_keep_hover();
    t.keep_buttons = ui.get_edit_keep_buttons();
    t.buttons = ui.get_edit_buttons();
    t.outline = ui.get_edit_outline();
    t.outline_width = ui.get_edit_outline_w().round().max(1.0) as i32;
    t.gradient = ui.get_edit_gradient();
    t.gradient_horizontal = ui.get_edit_grad_h();
    t.title_font = ui.get_edit_title_font().to_string();
    t.label_font = ui.get_edit_label_font().to_string();
    t.title_size = ui.get_edit_title_size();
    t.label_size = ui.get_edit_label_size();
    t.title_bold = ui.get_edit_title_bold();
    t.image = ui.get_edit_image().to_string();
    t.header_image = ui.get_edit_header_image().to_string();
    border_from_ui(ui, &mut t);
    t.header_fit = ui.get_edit_header_fit().clamp(0, 2) as u8;
    t.header_opacity = ui.get_edit_header_opacity().round().clamp(10.0, 255.0) as u8;
    t.header_h = ui.get_edit_header_h().round().clamp(16.0, 90.0) as i32;
    t.title_italic = ui.get_edit_title_italic();
    t.title_underline = ui.get_edit_title_underline();
    t.label_bold = ui.get_edit_label_bold();
    t.label_italic = ui.get_edit_label_italic();
    t.label_underline = ui.get_edit_label_underline();
    t.image_fit = ui.get_edit_image_fit().clamp(0, 2) as u8;
    t.image_opacity = ui.get_edit_image_opacity().round().clamp(10.0, 255.0) as u8;
    t
}

/// The user's wallpaper behind the previews of themes. (Read beside this thread: it can be a large picture.)
fn show_desk(ui: &SettingsWindow) {
    let (weak, k) = (ui.as_weak(), ui.window().scale_factor());
    std::thread::spawn(move || {
        let sizes = [(400.0, 152.0), (380.0, 300.0)].map(|(w, h)| ((w * k).round() as i32, (h * k).round() as i32));
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let pictures = sizes.map(|(w, h)| layouts::wallpaper_pixels(w, h));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(u) = weak.upgrade() else { return };
            let [wide, tall] = pictures.map(|p| image_of(&p, false));
            u.global::<Desk>().set_wide(wide);
            u.global::<Desk>().set_tall(tall);
        });
    });
}

/// A picture for the window. (Without `see_through` it has no holes, whatever its fourth bytes say.)
fn image_of(pic: &Pic, see_through: bool) -> slint::Image {
    let mut px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(pic.w as u32, pic.h as u32);
    for (to, p) in px.make_mut_slice().iter_mut().zip(&pic.px) {
        *to = slint::Rgba8Pixel { r: (p >> 16) as u8, g: (p >> 8) as u8, b: *p as u8, a: if see_through { (p >> 24) as u8 } else { 255 } };
    }
    slint::Image::from_rgba8_premultiplied(px)
}

thread_local! {
    /// The small pictures of themes with a picture behind the icons, by its file and size.
    static BACKS: RefCell<std::collections::HashMap<String, slint::Image>> = RefCell::default();
}

/// A theme's picture behind the icons as its card shows it: with the theme's opacity, on a bound of 211 x 132.
fn back_of(t: &Theme, scale: f32) -> Option<slint::Image> {
    if t.image.is_empty() {
        return None;
    }
    let changed = std::fs::metadata(&t.image).and_then(|m| m.modified()).ok()?;
    let key = format!("{}|{changed:?}|{scale}|{}|{}|{}", t.image, t.image_fit, t.image_opacity, t.alpha);
    if let Some(i) = BACKS.with(|b| b.borrow().get(&key).cloned()) {
        return Some(i);
    }
    let pic = layouts::load_pixels(std::path::Path::new(&t.image))?;
    let (w, h) = ((211.0 * scale).round(), (132.0 * scale).round());
    // Covering the bound, stretched over it, or in its middle at 60% of its size.
    let (pw, ph) = (pic.w as f32, pic.h as f32);
    let (kx, ky) = match t.image_fit {
        1 => (w / pw, h / ph),
        2 => (0.6 * scale, 0.6 * scale),
        _ => ((w / pw).max(h / ph), (w / pw).max(h / ph)),
    };
    let (nw, nh) = ((pw * kx).round().max(1.0) as i32, (ph * ky).round().max(1.0) as i32);
    let bytes: Vec<u8> = pic.px.iter().flat_map(|p| p.to_le_bytes()).collect();
    let small = scaled(&bytes, 4, (pic.w as u32, pic.h as u32), (nw as u32, nh as u32));
    let (w, h) = (w as i32, h as i32);
    let see = (t.image_opacity as u32 * t.alpha as u32) / 255;
    let mut out = Pic::blank(w, h);
    let (dx, dy) = ((w - nw) / 2, (h - nh) / 2);
    for y in dy.max(0)..(dy + nh).min(h) {
        for x in dx.max(0)..(dx + nw).min(w) {
            let at = (((y - dy) * nw + x - dx) * 4) as usize;
            let c = small.get(at..at + 4)?;
            out.px[(y * w + x) as usize] = c.iter().enumerate().fold(0, |p, (i, v)| p | (*v as u32 * see / 255) << (8 * i));
        }
    }
    let img = image_of(&out, true);
    BACKS.with(|b| b.borrow_mut().insert(key, img.clone()));
    Some(img)
}

fn open_url(url: &str) {
    // Handed to Windows as it is (no command interpreter in between to read anything into it).
    if url.starts_with("https://") {
        let w: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(w.as_ptr()), None, None, SW_SHOWNORMAL);
        }
    }
}

// ---- feature demonstrations (recorded from the desktop by scripts/record_demos.py, packed by the build script)

/// One recording: the name shown under it (when a page has several) and its reel.
type Demo = (&'static str, &'static [u8]);

macro_rules! reel {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".reel"))
    };
}

const WELCOME: Demo = ("Welcome", reel!("welcome"));
const CREATE: Demo = ("On an empty spot", reel!("create"));
const GATHER: Demo = ("Around your icons", reel!("gather"));
const FILL: Demo = ("Fill it", reel!("fill"));
const RESIZE: Demo = ("Resizing", reel!("resize"));
const ROLLUP: Demo = ("On the desktop", reel!("rollup"));
const DOCK: Demo = ("On the taskbar", reel!("dock"));
const DROPDOWN: Demo = ("At the top of the screen", reel!("dropdown"));
const TABS: Demo = ("Stacking bounds", reel!("tabs"));
const TAB_STYLES: Demo = ("Tab styles", reel!("tab-styles"));
const TITLEBAR: Demo = ("Title bars", reel!("titlebar"));
const PORTAL: Demo = ("Opening folders", reel!("portal"));
const ORDER: Demo = ("Previews and order", reel!("order"));
const SEARCH: Demo = ("Search", reel!("search"));
const SNAP: Demo = ("Lining up", reel!("snap"));
const SEVERAL: Demo = ("Several at once", reel!("several"));
const LAYOUTS: Demo = ("Bringing a layout back", reel!("layouts"));
const SORT: Demo = ("By type", reel!("sort"));
const NAMES: Demo = ("By name", reel!("names"));
const OPENING: Demo = ("When it opens", reel!("opening"));
const WIDGETS: Demo = ("Widgets", reel!("widgets"));
const PLAYING: Demo = ("Now Playing", reel!("playing"));
const PLAYING_PLUS: Demo = ("Now Playing Plus", reel!("playing-plus"));
const PHOTOS: Demo = ("Photos", reel!("photos"));
const HIDE: Demo = ("Hide", reel!("hide"));
const DECOR: Demo = ("Decorative themes", reel!("decor"));
const FIT: Demo = ("Any size", reel!("fit"));
const THEMES: Demo = ("Plain themes", reel!("themes"));
const COLOURS: Demo = ("One colour", reel!("colours"));

const PAGE_TUTORIAL: i32 = 13;

/// The first-run tutorial: (title, what to do, a tip) and the recordings that show it.
const TUTORIAL: [(&str, &str, &str, &[Demo]); 12] = [
    ("Draw a bound", "Drag across an empty part of your desktop, then choose Create Bound Here in the little menu that appears. Click its title to give it a name. Drag around some icons instead to make a bound with them in it.", "Draw with the right button, or both buttons, instead: Settings, Draw a bound with.", &[CREATE, GATHER]),
    ("Fill it", "Drag icons from your desktop into the bound. Drag them back out to put them on the desktop again.", "Hold Ctrl or Shift to select multiple items like normal, you can even drag select inside a bound.", &[FILL]),
    ("Give it a size", "Drag any side or corner of a bound. It grows and shrinks by whole icon cells, and shows its size beside the pointer.", "Rather have any size at all? Turn off Keep bounds sized to whole icons under Bounds, Layouts.", &[RESIZE]),
    ("Roll it up", "Double-click a bound's title bar to fold it away. Point at the title to peek inside; double-click again to unfold it.", "How fast it rolls is up to you: Features, Rollup.", &[ROLLUP]),
    ("Tuck it away", "Put a bound down on the taskbar, or against the top of the screen. It rolls itself up there, and opens when you point at it.", "At the top of the screen its name moves to the bottom, where you can still read it.", &[DOCK, DROPDOWN]),
    ("Stack bounds as tabs", "Drag one bound by its title and drop it on another. Click the tabs to switch between them.", "Right-click a tab and choose Separate bound to take it out again.", &[TABS]),
    ("Show a folder", "Drag across the desktop and choose Create Folder Link Here to show any folder's files right on your desktop.", "Turn on Explore folders in this bound (title bar menu) to open folders in place.", &[PORTAL]),
    ("Line things up", "Move a bound near another and it lines up with it, keeping the same gap. It also snaps to the screen's edges and middle.", "Hold Alt while you drag to move freely.", &[SNAP, SEVERAL]),
    ("Let files sort themselves", "Under Features, Sorting, choose a bound for a type of file. New ones that reach your desktop go straight into it.", "Sort the desktop now, on the same page, does it for what is already there.", &[SORT, NAMES]),
    ("Add a widget", "Drag across the desktop, point at Create Widget Here and pick one: a clock, a calendar, notes, or how busy your PC is.", "New Custom Widget, at the end of that list, makes one you write yourself. The wiki on the website shows how.", &[WIDGETS]),
    ("Clear your desktop", "Double-click an empty spot on the desktop to hide everything; double-click again to bring it back.", "Ctrl+Alt+H does the same. Choose what hides on the Hide page.", &[HIDE]),
    ("Make it yours", "Pick a theme for your bounds under Look, make a whole look from one colour, or build your own in the Theme editor.", "That's it. You can come back to this tutorial from Home at any time.", &[DECOR, FIT, THEMES, COLOURS]),
];

/// The recordings a settings page shows at its top, played in turn.
fn demos_for(page: i32, step: i32) -> &'static [Demo] {
    match page {
        0 => &[WELCOME],
        2 => &[SNAP, SEVERAL, RESIZE, LAYOUTS],
        8 => &[PORTAL, SEARCH, ORDER],
        9 => &[HIDE],
        10 => &[ROLLUP, OPENING, DOCK, DROPDOWN],
        11 => &[TABS, TAB_STYLES],
        16 => &[TAB_STYLES, TITLEBAR],
        14 => &[PLAYING, PLAYING_PLUS, PHOTOS], // new in this version; ui/settings.slint has the words
        17 => &[SORT, NAMES],
        PAGE_TUTORIAL => TUTORIAL.get(step.max(0) as usize).map(|t| t.3).unwrap_or_default(),
        _ => &[],
    }
}

/// The notes in CHANGELOG.md, newest first: (version, items).
fn releases() -> Vec<Release> {
    let mut out: Vec<Release> = vec![];
    let mut cur: Option<(String, Vec<NewsLine>)> = None;
    for line in include_str!("../../CHANGELOG.md").lines() {
        if let Some(v) = line.strip_prefix("## ") {
            if let Some((ver, items)) = cur.take() {
                out.push(Release { version: ver.into(), items: ModelRc::from(Rc::new(VecModel::from(items))) });
            }
            cur = Some((v.trim().to_string(), vec![]));
        } else if let Some((_, items)) = cur.as_mut() {
            let head = line.strip_prefix("### ");
            if let Some(text) = head.or(line.strip_prefix("- ")) {
                items.push(NewsLine { text: text.trim().into(), head: head.is_some() });
            }
        }
    }
    if let Some((ver, items)) = cur {
        out.push(Release { version: ver.into(), items: ModelRc::from(Rc::new(VecModel::from(items))) });
    }
    out
}

/// Plays one recording.
struct Player(Reel);

impl Player {
    fn new(reel: &'static [u8]) -> Option<Player> {
        Reel::new(reel).map(Player)
    }

    /// Whether the recording has been shown to its end.
    fn ended(&self) -> bool {
        self.0.at >= self.0.count
    }

    /// The next picture (starting over at the end, unless it plays once and stays on its last one) and how
    /// long to show it, in milliseconds. `wide`: how many pixels across it is shown.
    fn next(&mut self, wide: f32) -> Option<(slint::Image, u64)> {
        let r = &mut self.0;
        if r.at >= r.count {
            if r.once {
                return None;
            }
            r.rewind();
        }
        let ms = r.step()?;
        let from = (r.w as u32, r.h as u32);
        let to = (wide.round().max(1.0) as u32, (wide * from.1 as f32 / from.0 as f32).round().max(1.0) as u32);
        let px = if to == from { r.picture.clone() } else { scaled(&r.picture, 4, from, to) };
        Some((slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, to.0, to.1)), ms.max(30)))
    }
}

/// What `start_demos` is showing.
#[derive(Default)]
struct Showing {
    /// The page (or tutorial step) the recordings belong to; none before the first one.
    key: Option<i32>,
    demos: &'static [Demo],
    current: usize,
    player: Option<Player>,
    /// When the next frame is due, in milliseconds.
    due: u64,
}

fn start_demos(ui: &SettingsWindow) -> Rc<slint::Timer> {
    let timer = Rc::new(slint::Timer::default());
    let own = Rc::downgrade(&timer);
    let weak = ui.as_weak();
    let state = Rc::new(RefCell::new(Showing::default()));
    // Ticks often; shows the next frame once the current one has been up long enough. (On a page without
    // recordings it only looks now and then whether that is still the page.)
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(20), move || {
        let Some(u) = weak.upgrade() else { return };
        if u.window().is_minimized() {
            return;
        }
        let page = u.get_page();
        // Each tutorial step has its own recordings.
        let key = if page == PAGE_TUTORIAL { 1000 + u.get_tutorial_step() } else { page };
        let mut st = state.borrow_mut();
        let mut start = None;
        if st.key != Some(key) {
            st.key = Some(key);
            st.demos = demos_for(page, u.get_tutorial_step());
            let names: Vec<SharedString> = st.demos.iter().map(|d| d.0.into()).collect();
            u.set_demo_names(ModelRc::from(Rc::new(VecModel::from(names))));
            u.set_demo_picked(-1);
            start = Some(0);
            if let Some(t) = own.upgrade() {
                t.set_interval(Duration::from_millis(if st.demos.is_empty() { 120 } else { 20 }));
            }
        } else if u.get_demo_picked() >= 0 && u.get_demo_picked() as usize != st.current {
            start = Some(u.get_demo_picked() as usize);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        if start.is_none() && now < st.due {
            return;
        }
        if start.is_none() && st.demos.len() > 1 && u.get_demo_picked() < 0 && st.player.as_ref().is_some_and(|p| p.ended()) {
            start = Some((st.current + 1) % st.demos.len());
        }
        if let Some(i) = start {
            st.current = i;
            st.player = st.demos.get(i).and_then(|d| Player::new(d.1));
            u.set_demo_current(i as i32);
            if let Some(p) = &st.player {
                u.set_demo_aspect(p.0.w as f32 / p.0.h.max(1) as f32);
            }
        }
        if let Some((img, ms)) = st.player.as_mut().and_then(|p| p.next(u.get_demo_w() * u.window().scale_factor())) {
            u.set_demo_frame(img);
            st.due = now + ms;
        }
    });
    timer
}

/// Give the windows of this program the light or dark look, their title bars included.
struct Paint {
    ui: slint::Weak<SettingsWindow>,
    welcome: RefCell<Option<slint::Weak<WelcomeWindow>>>,
    done: std::cell::Cell<Option<(bool, bool, usize)>>,
}

impl Paint {
    /// (Asked every second as well: Windows' own setting can change at any time. It does nothing when all is as it was.)
    fn apply(&self) {
        let (dark, still) = (look::dark(settings::load().menu_mode), look::still());
        let windows = own_windows();
        let now = Some((dark, still, windows.len()));
        if self.done.replace(now) == now {
            return;
        }
        if let Some(u) = self.ui.upgrade() {
            u.invoke_paint(dark, still);
        }
        if let Some(w) = self.welcome.borrow().as_ref().and_then(|w| w.upgrade()) {
            w.invoke_paint(dark, still);
        }
        // The title bar goes on from the panel at the left. (Windows 10 only knows light and dark.)
        let bar: u32 = if dark { 0x0016_1413 } else { 0x00EA_E8E8 };
        let ink: u32 = if dark { 0x00EF_F1F1 } else { 0x0020_1D1C };
        for h in windows {
            for (what, value) in [(DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark)), (DWMWA_CAPTION_COLOR, bar), (DWMWA_TEXT_COLOR, ink)] {
                let _ = unsafe { DwmSetWindowAttribute(h, what, &value as *const u32 as *const std::ffi::c_void, 4) };
            }
        }
    }
}

/// How large the settings open where there is room (as in settings.slint).
const SIZE: (f32, f32) = (1100.0, 760.0);

/// Where a window of this size (without its frame, at 100%) goes on a screen: in the middle of the part the taskbar
/// leaves free, and no larger than it. Left, top, width and height without the frame, in the screen's pixels.
fn middle_of(free: (i32, i32, i32, i32), scale: f32, size: (f32, f32)) -> (i32, i32, u32, u32) {
    let px = |v: f32| (v * scale).round() as i32;
    let (frame_w, frame_h) = (px(16.0), px(39.0));
    let (left, top, right, bottom) = free;
    let w = (px(size.0) + frame_w).min(right - left);
    let h = (px(size.1) + frame_h).min(bottom - top);
    (left + (right - left - w) / 2, top + (bottom - top - h) / 2, (w - frame_w).max(1) as u32, (h - frame_h).max(1) as u32)
}

/// Before it is shown: put a window in the middle of the screen the pointer is on.
fn place_on_screen(w: &slint::Window, size: (f32, f32)) {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut dpi_y) = (96u32, 96u32);
    unsafe {
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let screen = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(screen, &mut mi).as_bool() {
            return;
        }
        let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
    }
    let free = (mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom);
    let scale = dpi as f32 / 96.0;
    let (x, y, width, height) = middle_of(free, scale, size);
    w.set_position(slint::PhysicalPosition::new(x, y));
    // (Not in pixels: Windows makes the window for the first screen, and scales it when it gets to this one.)
    w.set_size(slint::LogicalSize::new(width as f32 / scale, height as f32 / scale));
}

/// The visible windows of this thread.
fn own_windows() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> windows::core::BOOL {
        if IsWindowVisible(h).as_bool() {
            (*(out.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut out: Vec<HWND> = vec![];
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(&mut out as *mut _ as isize)) };
    out
}

/// Say why the window cannot open (a program with no window would just seem to do nothing).
fn cannot_start(what: &str, e: impl std::fmt::Display) -> ! {
    let text: Vec<u16> = format!("Bounds could not open its settings window.\n\n{what}: {e}\n\nTry again, or restart the computer. If it keeps happening, please report it at github.com/MAGOOSKEE/Bounds/issues").encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Bounds"), MB_OK | MB_ICONWARNING);
    }
    std::process::exit(1)
}

fn main() {
    bounds_core::crash::install("Bounds settings");
    // One settings window at a time: bring the open one forward instead.
    unsafe {
        let _m = CreateMutexW(None, true, w!("Local\\Bounds.Settings")).ok();
        // (BOUNDS_MULTI: a test copy runs beside the real one and leaves it alone.)
        if GetLastError() == ERROR_ALREADY_EXISTS && std::env::var_os("BOUNDS_MULTI").is_none() {
            let page = std::env::args().skip_while(|a| a != "--page").nth(1).and_then(|n| n.parse().ok());
            // (The other one may only just have started, and have no window yet.)
            let mut open = FindWindowW(PCWSTR::null(), w!("Bounds Settings"));
            for _ in 0..40 {
                if open.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
                open = FindWindowW(PCWSTR::null(), w!("Bounds Settings"));
            }
            if let Ok(h) = open {
                if IsWindowVisible(h).as_bool() {
                    if let Some(n) = page {
                        link::show_page(n);
                    }
                    let _ = ShowWindow(h, SW_RESTORE);
                } else {
                    // Only the welcome window is up. The settings have to show themselves: shown from here, they would
                    // stay empty.
                    link::show_page(page.unwrap_or(0));
                    for _ in 0..40 {
                        std::thread::sleep(Duration::from_millis(100));
                        if IsWindowVisible(h).as_bool() {
                            break;
                        }
                    }
                }
                let _ = SetForegroundWindow(h);
            }
            return;
        }
    }

    let ui = SettingsWindow::new().unwrap_or_else(|e| cannot_start("The window", e));
    let exe = bounds_exe();
    let st = settings::load();

    // `--page N` opens a given page (0 General, 1 Your bounds, 2 Layouts, 3 Updates, 4 About, 5 Credits, 6 Themes, 18 Store).
    let paint = Rc::new(Paint { ui: ui.as_weak(), welcome: RefCell::new(None), done: Default::default() });
    paint.apply();

    let args: Vec<String> = std::env::args().collect();
    if let Some(n) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()) {
        // (The Store version has no Updates page: About says where its updates come from.)
        ui.set_page(if n == 3 && update::store_managed() { 4 } else { n.clamp(0, 18) });
    }
    ui.on_file_name(|p| std::path::Path::new(p.as_str()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into());
    ui.set_version(update::current_version().into());
    settings_to_ui(&ui, &st);
    ui.set_start_with_windows(integration::start_with_windows());
    ui.set_desktop_menu(integration::desktop_entry());
    ui.set_desktop_menu_possible(integration::desktop_entry_possible());
    ui.set_desktop_shortcut(integration::desktop_shortcut());
    ui.set_links(integration::opens_links(&exe));
    let data = bounds_core::integration::path_for_others(&model::data_dir()).display().to_string();
    let (start, name) = data.split_at(data.rfind('\\').unwrap_or(0));
    ui.set_data_in(start.into());
    ui.set_data_name(name.into());
    ui.set_store_build(update::store_managed());
    ui.set_update_status("Not checked yet.".into());

    // The previews of themes lie on the user's own wallpaper.
    {
        let weak = ui.as_weak();
        ui.on_look_shown(move || {
            if let Some(u) = weak.upgrade() {
                show_desk(&u);
            }
        });
        if matches!(ui.get_page(), 6 | 7 | 15 | 16) {
            show_desk(&ui);
        }
    }
    // The search box.
    {
        let weak = ui.as_weak();
        ui.on_find(move |typed| {
            if let Some(u) = weak.upgrade() {
                let hits: Vec<Found> = find::find(&typed, update::store_managed()).into_iter().take(9).map(|p| Found { title: p.title.into(), place: p.place.into(), page: p.page }).collect();
                u.set_found(ModelRc::from(Rc::new(VecModel::from(hits))));
            }
        });
    }

    let bounds_model = Rc::new(VecModel::from(bound_rows()));
    let layouts_model = Rc::new(VecModel::from(layout_rows()));
    ui.set_bounds(ModelRc::from(bounds_model.clone()));
    // (Follows the list above by itself.)
    ui.set_folder_links(ModelRc::new(slint::FilterModel::new(bounds_model.clone(), |r: &BoundRow| r.kind == 1)));
    ui.set_orders(ModelRc::from(Rc::new(VecModel::from(ORDERS.iter().map(|o| SharedString::from(o.2)).collect::<Vec<_>>()))));
    ui.set_layouts(ModelRc::from(layouts_model.clone()));

    // A short message at the bottom.
    let toast_timer = Rc::new(Timer::default());
    let toast: Rc<dyn Fn(&str)> = {
        let weak = ui.as_weak();
        let timer = toast_timer.clone();
        Rc::new(move |msg: &str| {
            if let Some(u) = weak.upgrade() {
                u.set_toast(msg.into());
            }
            let w2 = weak.clone();
            timer.start(TimerMode::SingleShot, Duration::from_millis(2600), move || {
                if let Some(u) = w2.upgrade() {
                    u.set_toast(SharedString::new());
                }
            });
        })
    };
    // Actions that need the live bounds start Bounds first if it is not running.
    let need_app = {
        let (toast, exe) = (toast.clone(), exe.clone());
        move || {
            if ipc::running() {
                return true;
            }
            let _ = std::process::Command::new(&exe).spawn();
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(100));
                if ipc::running() {
                    std::thread::sleep(Duration::from_millis(600));
                    return true;
                }
            }
            toast("Could not start Bounds.");
            false
        }
    };

    // ---- settings
    {
        let toast = toast.clone();
        let exe = exe.clone();
        let weak = ui.as_weak();
        ui.on_setting_bool(move |key, v| {
            match key.as_str() {
                "desktop_shortcut" => {
                    if !integration::set_desktop_shortcut(v) {
                        toast("Could not change the shortcut on the desktop.");
                        if let Some(u) = weak.upgrade() {
                            u.set_desktop_shortcut(!v);
                        }
                        return;
                    }
                }
                "start_with_windows" => integration::set_start_with_windows(v, &exe),
                "desktop_menu" => integration::set_desktop_entry(v, &exe),
                "links" => {
                    settings::update(|s| s.links = v);
                    integration::set_opens_links(v, &exe);
                }
                "snap" => { settings::update(|s| s.snap = v); }
                "dblclick_hide" => { settings::update(|s| s.dblclick_hide = v); }
                "autosave" => { settings::update(|s| s.autosave = v); }
                "diagnostics" => { settings::update(|s| s.diagnostics = v); }
                "dblclick_roll" => { settings::update(|s| s.dblclick_roll = v); }
                "tab_hover" => { settings::update(|s| s.tab_hover = v); }
                "snap_cells" => { settings::update(|s| s.snap_cells = v); }
                "auto_update" => { settings::update(|s| s.auto_update = v); }
                _ => {}
            }
            ipc::send("reload-settings");
            toast("Saved");
        });
    }
    let repaint = paint.clone();
    ui.on_setting_int(move |key, v| {
        match key.as_str() {
            "create_buttons" => { settings::update(|s| s.create_buttons = v.clamp(1, 3) as u32); }
            "max_autosaves" => { settings::update(|s| s.max_autosaves = v.clamp(1, 365) as u32); }
            "roll_ms" => { settings::update(|s| s.roll_ms = v.clamp(40, 2000) as u32); }
            "open_on" => { settings::update(|s| s.open_on = v.clamp(0, 3) as u32); }
            "hide_mode" => { settings::update(|s| s.hide_mode = v.clamp(0, 2) as u32); }
            "tab_style" => { settings::update(|s| s.tab_style = v.clamp(0, 3) as u32); }
            "titlebar" => { settings::update(|s| s.titlebar = v.clamp(0, 2) as u32); }
            "menu_mode" => {
                settings::update(|s| s.menu_mode = v.clamp(0, 2) as u32);
                repaint.apply();
            }
            "resolution_scale" => { settings::update(|s| s.resolution_scale = v.clamp(0, 1) as u32); }
            _ => {}
        }
        ipc::send("reload-settings");
    });
    {
        let toast = toast.clone();
        ui.on_setting_text(move |key, v| {
            if key.as_str() == "update_repo" {
                let v = v.trim().to_string();
                settings::update(|s| s.update_repo = if v == update::DEFAULT_REPO { String::new() } else { v });
                ipc::send("reload-settings");
                toast("Saved");
            }
        });
    }

    // ---- bounds
    {
        let need = need_app.clone();
        ui.on_new_bound(move || {
            if need() {
                ipc::send("new-bound");
            }
        });
    }
    ui.on_bound_title(|id, t| { ipc::send(&format!("bound\t{id}\tset\ttitle\t{t}")); });
    ui.on_bound_theme(|id, i| {
        if let Some(t) = theme::load_all().get(i.max(0) as usize) {
            ipc::send(&format!("bound\t{id}\tset\ttheme\t{}", t.id));
        }
    });
    ui.on_bound_lock(|id, v| { ipc::send(&format!("bound\t{id}\tset\tlocked\t{}", v as i32)); });
    ui.on_bound_bar(|id, i| { ipc::send(&format!("bound\t{id}\tset\tbar\t{}", i.clamp(0, 3))); });
    ui.on_bound_order(|id, i| { ipc::send(&format!("bound\t{id}\tset\torder\t{}", ORDERS[i.clamp(0, ORDERS.len() as i32 - 1) as usize].1)); });
    ui.on_bound_explore(|id, v| { ipc::send(&format!("bound\t{id}\tset\texplore\t{}", v as i32)); });
    {
        let need = need_app.clone();
        ui.on_bound_delete(move |id| {
            if need() {
                ipc::send(&format!("bound\t{id}\tdelete"));
            }
        });
    }

    // ---- sorting
    sort_to_ui(&ui);
    ui.on_sort_set(|key, index| sort_set(&key, index));
    {
        let toast = toast.clone();
        ui.on_sort_add(move |typed, index| {
            let Some(ending) = sort::file_ending(&typed) else {
                toast("Type a file ending, such as .blend");
                return false;
            };
            if index < 1 {
                toast("Choose which bound it goes into");
                return false;
            }
            sort_set(&ending, index);
            true
        });
    }
    {
        let toast = toast.clone();
        ui.on_sort_add_words(move |typed, index| {
            let Some(words) = sort::words(&typed) else {
                toast("Type one or more words, without any of * ? / \\ \" < > |");
                return false;
            };
            if index < 1 {
                toast("Choose which bound it goes into");
                return false;
            }
            sort_set(&words, index);
            true
        });
    }
    {
        let need = need_app.clone();
        ui.on_sort_now(move || {
            if need() {
                ipc::send("sort-now");
            }
        });
    }

    // ---- layouts
    {
        let (need, toast) = (need_app.clone(), toast.clone());
        ui.on_layout_save(move |name| {
            if need() {
                ipc::send(&format!("save-layout\t{name}"));
                toast("Saving the layout…");
            }
        });
    }
    {
        let need = need_app.clone();
        ui.on_layout_restore(move |id| {
            if need() {
                // Bounds asks "Restore this layout?" itself, so there is one confirmation everywhere.
                ipc::send(&format!("restore-layout\t{id}"));
            }
        });
    }
    ui.on_layout_rename(|id, name| {
        if !name.trim().is_empty() {
            layouts::rename(&id, name.trim());
        }
    });
    {
        let (m, toast) = (layouts_model.clone(), toast.clone());
        ui.on_layout_delete(move |id| {
            layouts::delete(&id);
            m.set_vec(layout_rows());
            toast("Layout deleted");
        });
    }
    {
        let need = need_app.clone();
        ui.on_layout_preview(move |id| {
            if need() {
                // Let Bounds take the foreground so the picture opens in front.
                unsafe {
                    let _ = AllowSetForegroundWindow(u32::MAX);
                }
                ipc::send(&format!("preview-layout\t{id}"));
            }
        });
    }

    // ---- updates, about
    {
        let weak = ui.as_weak();
        ui.on_check_update(move || {
            let repo = {
                let s = settings::load();
                if s.update_repo.is_empty() { update::DEFAULT_REPO.to_string() } else { s.update_repo }
            };
            if let Some(u) = weak.upgrade() {
                u.set_update_status("Checking…".into());
                u.set_update_found(false);
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let r = update::check(&repo);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = weak.upgrade() {
                        u.set_update_found(matches!(r, Ok(Some(_))));
                        u.set_update_status(
                            match r {
                                Ok(Some(rel)) => format!("Version {} is out.", rel.tag.trim_start_matches('v')),
                                Ok(None) => "This is the newest version.".to_string(),
                                Err(e) => format!("Could not check: {e}"),
                            }
                            .into(),
                        );
                    }
                });
            });
        });
    }
    {
        let (need, weak) = (need_app.clone(), ui.as_weak());
        ui.on_install_update(move || {
            if need() {
                ipc::send("install-update");
                if let Some(u) = weak.upgrade() {
                    u.set_update_status("Downloading. Bounds will restart if an update is installed.".into());
                }
            }
        });
    }
    // Credits: the owner's and the contributors' GitHub pictures, fetched when the page is opened.
    {
        let weak = ui.as_weak();
        let started = Rc::new(std::cell::Cell::new(false));
        let load = {
            let (weak, started) = (weak.clone(), started.clone());
            move || {
                if started.replace(true) {
                    return;
                }
                let weak = weak.clone();
                let repo = {
                    let s = settings::load();
                    if s.update_repo.is_empty() { update::DEFAULT_REPO.to_string() } else { s.update_repo }
                };
                std::thread::spawn(move || {
                    let owner = credits::avatar(credits::OWNER);
                    let people: Vec<(String, Option<std::path::PathBuf>)> = credits::contributors(&repo).into_iter().take(24).map(|l| { let a = credits::avatar(&l); (l, a) }).collect();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = weak.upgrade() {
                            if let Some(img) = owner.and_then(|p| slint::Image::load_from_path(&p).ok()) {
                                u.set_owner_avatar(img);
                                u.set_has_owner_avatar(true);
                            }
                            let rows: Vec<Person> = people
                                .into_iter()
                                .map(|(login, path)| {
                                    let img = path.and_then(|p| slint::Image::load_from_path(&p).ok());
                                    Person { login: login.into(), has_avatar: img.is_some(), avatar: img.unwrap_or_default() }
                                })
                                .collect();
                            u.set_contributors(ModelRc::from(Rc::new(VecModel::from(rows))));
                        }
                    });
                });
            }
        };
        ui.on_credits_shown(load.clone());
        // Already on the Credits page (opened with --page 5)?
        if ui.get_page() == 5 {
            load();
        }
    }
    // ---- themes: library and editor
    {
        let fonts = Rc::new(installed_fonts());
        ui.set_font_results(ModelRc::from(Rc::new(VecModel::from(fonts.iter().map(|f| SharedString::from(f.as_str())).collect::<Vec<_>>()))));
        let current: Rc<RefCell<Theme>> = Rc::new(RefCell::new(Theme::builtins().remove(0)));
        let refresh_library = {
            let weak = ui.as_weak();
            move || {
                if let Some(u) = weak.upgrade() {
                    let all = theme::load_all();
                    u.set_themes(ModelRc::from(Rc::new(VecModel::from(theme_cards(&all, u.window().scale_factor())))));
                    let st = settings::load();
                    let mut counts = [0i32; theme::CATEGORIES + 1];
                    for t in &all {
                        counts[theme::category(t)] += 1;
                        counts[FAVOURITES as usize] += i32::from(st.is_favourite(&t.id));
                    }
                    u.set_cat_counts(ModelRc::from(Rc::new(VecModel::from(counts.to_vec()))));
                    u.set_theme_names(ModelRc::from(Rc::new(VecModel::from(all.iter().map(|t| SharedString::from(t.name.as_str())).collect::<Vec<_>>()))));
                }
            }
        };
        refresh_library();
        // The Store page: the list is fetched when it is opened, never before.
        {
            #[derive(Default)]
            struct Shelf {
                all: Vec<store::Item>,
                pictures: std::collections::HashMap<String, slint::SharedPixelBuffer<slint::Rgb8Pixel>>,
                /// The same in the size they are shown in, and that size.
                small: std::collections::HashMap<String, slint::Image>,
                size: (u32, u32),
                busy: Vec<String>,
                loading: bool,
            }
            let key = |i: &store::Item| format!("{}/{}", if i.link.what == link::What::Widget { "widgets" } else { "themes" }, i.link.name);
            let shelf = Rc::new(RefCell::new(Shelf::default()));
            let show = {
                let (weak, shelf) = (ui.as_weak(), shelf.clone());
                move || {
                    let Some(u) = weak.upgrade() else { return };
                    let mut s = shelf.borrow_mut();
                    let (w, scale) = (u.get_store_picture_w(), u.window().scale_factor());
                    let size = ((w * scale).round().max(1.0) as u32, (w * 440.0 / 590.0 * scale).round().max(1.0) as u32);
                    if s.size != size || s.small.len() != s.pictures.len() {
                        s.small = s.pictures.iter().map(|(k, p)| (k.clone(), small(p, size))).collect();
                        s.size = size;
                    }
                    let have = link::added_themes(&theme::load_all());
                    let view = u.get_store_view();
                    let rows: Vec<StoreItem> = s
                        .all
                        .iter()
                        .filter(|i| view == 0 || (view == 1) == (i.link.what == link::What::Widget))
                        .map(|i| {
                            let (key, widget) = (key(i), i.link.what == link::What::Widget);
                            let picture = s.small.get(&key).cloned();
                            let kind = if widget { "Widget" } else { "Theme" };
                            StoreItem {
                                title: i.title.clone().into(),
                                kind: if i.by.is_empty() { kind.into() } else { format!("{kind} by {}", i.by).into() },
                                about: i.about.clone().into(),
                                asks: i.asks.clone().into(),
                                has_picture: picture.is_some(),
                                picture: picture.unwrap_or_default(),
                                busy: s.busy.contains(&key),
                                have: !widget && have.iter().any(|(name, _)| *name == i.link.name),
                                key: key.into(),
                            }
                        })
                        .collect();
                    u.set_store_loading(s.loading);
                    u.set_store_items(ModelRc::from(Rc::new(VecModel::from(rows))));
                }
            };
            // What the threads below hand back to the window. (Only this thread may touch the window and its pictures.)
            enum News {
                List(Result<Vec<store::Item>, String>),
                Pictures(Vec<(String, std::path::PathBuf)>),
                Got(store::Item, Result<Vec<u8>, String>),
            }
            let (tell, news) = std::sync::mpsc::channel::<News>();
            let open = {
                let (weak, shelf, show, tell) = (ui.as_weak(), shelf.clone(), show.clone(), tell.clone());
                move || {
                    // (Also when coming back to the page: a theme may be gone from the library by now.)
                    let start = { let s = shelf.borrow(); s.all.is_empty() && !s.loading };
                    if start {
                        shelf.borrow_mut().loading = true;
                        if let Some(u) = weak.upgrade() {
                            u.set_store_problem("".into());
                        }
                        let tell = tell.clone();
                        std::thread::spawn(move || {
                            let list = store::list();
                            let _ = tell.send(News::List(list.clone()));
                            if let Ok(all) = list {
                                store::fetch_pictures(&all);
                                let _ = tell.send(News::Pictures(all.iter().filter_map(|i| Some((key(i), i.picture()?))).collect()));
                            }
                        });
                    }
                    show();
                }
            };
            ui.on_store_shown(open.clone());
            ui.on_store_filter({ let show = show.clone(); move |_| show() });
            if ui.get_page() == 18 {
                open();
            }
            ui.on_store_add({
                let (shelf, show, tell) = (shelf.clone(), show.clone(), tell.clone());
                move |k| {
                    let Some(item) = shelf.borrow().all.iter().find(|i| key(i) == k.as_str()).cloned() else { return };
                    shelf.borrow_mut().busy.push(k.to_string());
                    show();
                    let tell = tell.clone();
                    std::thread::spawn(move || {
                        let got = item.link.fetch();
                        let _ = tell.send(News::Got(item, got));
                    });
                }
            });
            let select = {
                let (weak, current, fonts) = (ui.as_weak(), current.clone(), fonts.clone());
                move |id: &str| {
                    let (Some(u), Some(t)) = (weak.upgrade(), theme::load_all().into_iter().find(|t| t.id == id)) else { return };
                    theme_to_ui(&u, &t, &fonts);
                    *current.borrow_mut() = t;
                    u.invoke_show_imported();
                }
            };
            ui.on_store_show(move |k| {
                if let Some((_, id)) = link::added_themes(&theme::load_all()).into_iter().find(|(name, _)| k.strip_prefix("themes/") == Some(name)) {
                    select(&id);
                }
            });
            let (weak, toast, need, refresh) = (ui.as_weak(), toast.clone(), need_app.clone(), refresh_library.clone());
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
                let mut any = false;
                while let Ok(n) = news.try_recv() {
                    any = true;
                    match n {
                        News::List(r) => {
                            shelf.borrow_mut().loading = false;
                            match (r, weak.upgrade()) {
                                (Ok(all), _) => shelf.borrow_mut().all = all,
                                (Err(e), Some(u)) => u.set_store_problem(e.into()),
                                _ => {}
                            }
                        }
                        News::Pictures(all) => shelf.borrow_mut().pictures = all.into_iter().filter_map(|(k, p)| Some((k, slint::Image::load_from_path(&p).ok()?.to_rgb8()?))).collect(),
                        News::Got(item, data) => {
                            let k = key(&item);
                            shelf.borrow_mut().busy.retain(|b| *b != k);
                            let done = if item.link.what == link::What::Widget {
                                data.and_then(|d| { link::widget_head(&d)?; link::save_widget(&item.link.name, &d) }).map(|file| {
                                    if need() && ipc::send(&format!("add-widget\t{file}")) {
                                        toast(&format!("“{}” is on your desktop", item.title));
                                    }
                                })
                            } else {
                                data.and_then(link::as_text).and_then(|t| { link::theme_name(&t)?; link::take_theme(&item.link, &t) }).map(|_| {
                                    ipc::send("reload-themes");
                                    refresh();
                                    toast(&format!("“{}” is in your themes, under Imported", item.title));
                                })
                            };
                            if let Err(e) = done {
                                toast(&format!("“{}” was not added. {e}", item.title));
                            }
                        }
                    }
                }
                if any {
                    show();
                }
            });
            std::mem::forget(timer);
        }
        // The "In use" marks follow what the bounds really use, and the stars what is a favourite (also when a theme
        // is picked or starred on the desktop).
        {
            let marks = || (themes_in_use(), settings::load().favourites);
            let (refresh, last) = (refresh_library.clone(), Rc::new(RefCell::new(marks())));
            // A theme that came with a link on the website is shown (unless another one is being edited).
            let (weak, current, fonts, toast) = (ui.as_weak(), current.clone(), fonts.clone(), toast.clone());
            let show_new = move |refresh: &dyn Fn()| {
                let (Some(id), Some(u)) = (link::to_show(), weak.upgrade()) else { return };
                let hidden = !u.window().is_visible();
                if let Some(n) = id.strip_prefix("page ").and_then(|n| n.parse::<i32>().ok()) {
                    if hidden || n == 18 {
                        u.set_page(if n == 3 && update::store_managed() { 4 } else { n.clamp(0, 18) });
                        match n {
                            5 => u.invoke_credits_shown(),
                            18 => u.invoke_store_shown(),
                            _ => {}
                        }
                        if hidden {
                            place_on_screen(u.window(), SIZE);
                        }
                        let _ = u.show();
                    }
                    return;
                }
                let Some(t) = theme::load_all().into_iter().find(|t| t.id == id) else { return };
                refresh();
                toast(&format!("“{}” is in your themes, under Imported", t.name));
                if u.get_page() != 7 {
                    theme_to_ui(&u, &t, &fonts);
                    *current.borrow_mut() = t;
                    u.invoke_show_imported();
                }
                if hidden {
                    place_on_screen(u.window(), SIZE);
                    let _ = u.show();
                }
            };
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(1200), move || {
                let now = marks();
                if now != *last.borrow() {
                    *last.borrow_mut() = now;
                    refresh();
                }
                show_new(&refresh);
            });
            std::mem::forget(timer);
        }
        sync_picker(&ui);
        theme_to_ui(&ui, &current.borrow(), &fonts);

        let select = {
            let (weak, current, fonts) = (ui.as_weak(), current.clone(), fonts.clone());
            Rc::new(move |id: &str| {
                if let (Some(u), Some(t)) = (weak.upgrade(), theme::load_all().into_iter().find(|t| t.id == id)) {
                    theme_to_ui(&u, &t, &fonts);
                    *current.borrow_mut() = t;
                }
            })
        };
        { let select = select.clone(); ui.on_theme_select(move |id| select(&id)); }
        {
            let (weak, refresh) = (ui.as_weak(), refresh_library.clone());
            ui.on_theme_star(move |id| {
                let Some(u) = weak.upgrade() else { return };
                let rows = |u: &SettingsWindow| {
                    let cols = u.get_cols().max(1);
                    if u.get_open4() { (u.get_cat_counts().row_data(FAVOURITES as usize).unwrap_or(0) + cols - 1) / cols } else { 0 }
                };
                let before = u.invoke_cat_h(FAVOURITES);
                let had = rows(&u);
                settings::update(|s| s.set_favourite(&id, !s.is_favourite(&id)));
                refresh();
                // The favourites above grow or shrink by a row: the themes below stay under the pointer.
                if rows(&u) != had && u.get_library_y() < -before {
                    u.set_library_y(u.get_library_y() - (u.invoke_cat_h(FAVOURITES) - before));
                }
            });
        }
        {
            let (weak, current, fonts, toast) = (ui.as_weak(), current.clone(), fonts.clone(), toast.clone());
            ui.on_theme_new(move || {
                let Some(u) = weak.upgrade() else { return };
                // Nothing is written yet: a theme stays only once it is saved.
                let id = Theme::blank("Unsaved Theme").id;
                let t = Theme { name: "Unsaved Theme".into(), id, builtin: false, author: String::new(), ..Theme::builtins().remove(0) };
                theme_to_ui(&u, &t, &fonts);
                *current.borrow_mut() = t;
                u.set_page(7);
                toast("An unsaved theme. Change it and give it a name, then press Save to keep it.");
            });
        }
        {
            let (weak, current, fonts, toast) = (ui.as_weak(), current.clone(), fonts.clone(), toast.clone());
            ui.on_theme_duplicate(move || {
                let Some(u) = weak.upgrade() else { return };
                let base = theme_from_ui(&u, &current.borrow());
                // A copy is not kept until it is saved.
                let t = Theme { id: theme::new_id(&base.name), name: "Unsaved Theme".into(), builtin: false, author: String::new(), ..base };
                theme_to_ui(&u, &t, &fonts);
                *current.borrow_mut() = t;
                u.set_page(7);
                toast("An unsaved copy. Change it and give it a name, then press Save to keep it.");
            });
        }
        let save = {
            let (weak, current, fonts, refresh, toast) = (ui.as_weak(), current.clone(), fonts.clone(), refresh_library.clone(), toast.clone());
            Rc::new(move |as_new: bool| -> Option<Theme> {
                let u = weak.upgrade()?;
                let cur = current.borrow().clone();
                let mut t = theme_from_ui(&u, &cur);
                if as_new || cur.builtin {
                    t.id = theme::new_id(&t.name);
                    t.builtin = false;
                    if cur.builtin && t.name == cur.name {
                        t.name = format!("{} (mine)", t.name);
                    }
                }
                match theme::save_user(&t) {
                    Ok(()) => {
                        refresh();
                        theme_to_ui(&u, &t, &fonts);
                        *current.borrow_mut() = t.clone();
                        ipc::send("reload-themes");
                        toast("Theme saved");
                        Some(t)
                    }
                    Err(e) => {
                        toast(&format!("Could not save: {e}"));
                        None
                    }
                }
            })
        };
        { let save = save.clone(); ui.on_theme_save(move || { save(false); }); }
        { let save = save.clone(); ui.on_theme_save_as(move || { save(true); }); }
        {
            let (save, need, weak, current, toast) = (save.clone(), need_app.clone(), ui.as_weak(), current.clone(), toast.clone());
            ui.on_theme_use_all(move || {
                if !need() {
                    return;
                }
                let Some(u) = weak.upgrade() else { return };
                let cur = current.borrow().clone();
                // Applying a theme leaves it as it is; only changes made in the editor are saved
                // (a built-in theme that was changed is kept as a copy of its own).
                // What is on disk is what Bounds will load, so the editor is compared with that (not with the copy
                // held here, which already has the changes made since the last Save).
                // An unsaved theme that is applied is kept under a name of its own, not as one more "Unsaved Theme".
                if u.get_edit_name().trim().is_empty() || u.get_edit_name().as_str() == "Unsaved Theme" {
                    let taken: Vec<String> = theme::load_all().into_iter().map(|t| t.name).collect();
                    let n = (1..).find(|n| !taken.contains(&format!("My theme {n}"))).unwrap_or(1);
                    u.set_edit_name(format!("My theme {n}").into());
                }
                let on_disk = theme::load_all().into_iter().find(|t| t.id == cur.id);
                let unchanged = on_disk.as_ref().is_some_and(|d| theme_from_ui(&u, &cur).to_text() == d.to_text());
                if unchanged {
                    ipc::send(&format!("theme-all\t{}", cur.id));
                    toast("Applied to all bounds.");
                } else if let Some(t) = save(false) {
                    ipc::send(&format!("theme-all\t{}", t.id));
                }
            });
        }
        {
            let (weak, current, fonts, refresh, toast) = (ui.as_weak(), current.clone(), fonts.clone(), refresh_library.clone(), toast.clone());
            ui.on_theme_delete(move || {
                let Some(u) = weak.upgrade() else { return };
                let cur = current.borrow().clone();
                if cur.builtin {
                    return;
                }
                theme::delete_user(&cur.id);
                settings::update(|s| s.set_favourite(&cur.id, false));
                refresh();
                let first = Theme::builtins().remove(0);
                theme_to_ui(&u, &first, &fonts);
                *current.borrow_mut() = first;
                ipc::send("reload-themes");
                toast("Theme deleted");
            });
        }
        {
            let (weak, current, fonts, refresh, toast) = (ui.as_weak(), current.clone(), fonts.clone(), refresh_library.clone(), toast.clone());
            ui.on_theme_import(move || {
                let Some(path) = rfd::FileDialog::new().add_filter("Bounds theme", &["btheme", "theme"]).set_title("Import a theme").pick_file() else { return };
                match theme::import(&path) {
                    Ok(t) => {
                        refresh();
                        if let Some(u) = weak.upgrade() {
                            theme_to_ui(&u, &t, &fonts);
                        }
                        let missing = theme::missing_pictures(&t);
                        *current.borrow_mut() = t;
                        if missing.is_empty() {
                            toast("Theme imported");
                        } else {
                            toast(&format!("Theme imported, but its picture{} not in the file: {}", if missing.len() == 1 { " is" } else { "s are" }, missing.join(", ")));
                        }
                    }
                    Err(e) => toast(&format!("Could not import: {e}")),
                }
            });
        }
        {
            let (weak, current, toast) = (ui.as_weak(), current.clone(), toast.clone());
            ui.on_theme_export(move || {
                let Some(u) = weak.upgrade() else { return };
                let t = theme_from_ui(&u, &current.borrow());
                let Some(path) = rfd::FileDialog::new().add_filter("Bounds theme", &["btheme"]).set_file_name(format!("{}.btheme", t.name)).set_title("Export this theme").save_file() else { return };
                match theme::export(&t, &path) {
                    Ok(()) => toast("Theme exported"),
                    Err(e) => toast(&format!("Could not export: {e}")),
                }
            });
        }
        {
            let (weak, toast) = (ui.as_weak(), toast.clone());
            ui.on_theme_browse_image(move |which| {
                let Some(path) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif"]).set_title("Choose a background picture").pick_file() else { return };
                if let Some(u) = weak.upgrade() {
                    if which.as_str() == "header" {
                        u.set_edit_header_image(path.display().to_string().into());
                        load_header_preview(&u);
                    } else if which.as_str() == "topalt" {
                        u.set_edit_top_alt(path.display().to_string().into());
                        load_top_preview(&u);
                    } else if which.as_str() == "frame" {
                        let path = path.display().to_string();
                        let Some(pic) = pixels(&path) else {
                            toast("That picture could not be read.");
                            return;
                        };
                        frame_to_ui(&u, &Frame::suggest(&path, &pic));
                        load_top_preview(&u);
                    } else if which.as_str() == "top" {
                        u.set_edit_top_image(path.display().to_string().into());
                        load_top_preview(&u);
                    } else {
                        u.set_edit_image(path.display().to_string().into());
                        load_preview_image(&u);
                    }
                }
            });
        }
        {
            let weak = ui.as_weak();
            ui.on_theme_clear_image(move |which| {
                if let Some(u) = weak.upgrade() {
                    if which.as_str() == "header" {
                        u.set_edit_header_image(SharedString::new());
                        u.set_edit_header_has(false);
                    } else if which.as_str() == "topalt" {
                        u.set_edit_top_alt(SharedString::new());
                        load_top_preview(&u);
                    } else if which.as_str() == "top" {
                        u.set_edit_top_image(SharedString::new());
                        load_top_preview(&u);
                    } else if which.as_str() == "frame" {
                        u.set_edit_frame_image(SharedString::new());
                        load_frame_picture(&u);
                        load_top_preview(&u);
                    } else {
                        u.set_edit_image(SharedString::new());
                        u.set_edit_has_image(false);
                    }
                }
            });
        }
        {
            let (weak, toast) = (ui.as_weak(), toast.clone());
            ui.on_theme_suggest_cuts(move || {
                let Some(u) = weak.upgrade() else { return };
                let path = u.get_edit_frame_image().to_string();
                match pixels(&path) {
                    Some(pic) => {
                        frame_to_ui(&u, &Frame::suggest(&path, &pic));
                        load_top_preview(&u);
                    }
                    None => toast("That picture could not be read."),
                }
            });
        }
        {
            // The picture was changed in a paint program: show it again here and on the desktop.
            let (weak, toast) = (ui.as_weak(), toast.clone());
            ui.on_theme_reload_pictures(move || {
                let Some(u) = weak.upgrade() else { return };
                load_frame_picture(&u);
                load_preview_image(&u);
                load_header_preview(&u);
                load_top_preview(&u);
                ipc::send("reload-themes");
                toast("Pictures read again.");
            });
        }
        {
            // A copy of the border's picture to draw over.
            let (weak, toast) = (ui.as_weak(), toast.clone());
            ui.on_theme_save_picture(move || {
                let Some(u) = weak.upgrade() else { return };
                let from = std::path::PathBuf::from(u.get_edit_frame_image().as_str());
                let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "border.png".into());
                let ext = from.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "png".into());
                let Some(to) = rfd::FileDialog::new().add_filter("Picture", &[ext.as_str()]).set_file_name(name).set_title("Save a copy of this picture").save_file() else { return };
                // (Saving over itself would empty it.)
                if to == from {
                    return;
                }
                match std::fs::copy(&from, &to) {
                    Ok(_) => toast("Picture saved. Draw over it, then use Choose picture to bring it back."),
                    Err(e) => toast(&format!("Could not save the picture: {e}")),
                }
            });
        }
        {
            let weak = ui.as_weak();
            ui.on_theme_edited(move || {
                if let Some(u) = weak.upgrade() {
                    load_top_preview(&u);
                }
            });
        }
        {
            let weak = ui.as_weak();
            ui.on_color_changed(move |i, c| {
                if let Some(u) = weak.upgrade() {
                    let m = u.get_edit_colors();
                    if let Some(mut slot) = m.row_data(i as usize) {
                        slot.value = c;
                        slot.hex = hex_of(from_color(c)).into();
                        m.set_row_data(i as usize, slot);
                    }
                    title_colours_to_ui(&u);
                }
            });
        }
        {
            let weak = ui.as_weak();
            ui.on_color_hex(move |i, text| {
                if let Some(u) = weak.upgrade() {
                    let m = u.get_edit_colors();
                    if let Some(mut slot) = m.row_data(i as usize) {
                        if let Some(c) = parse_hex(&text) {
                            slot.value = to_color(c);
                            slot.hex = hex_of(c).into();
                        } else {
                            slot.hex = hex_of(from_color(slot.value)).into();
                        }
                        m.set_row_data(i as usize, slot);
                    }
                    title_colours_to_ui(&u);
                }
            });
        }
        {
            // The Simple Theme Editor: one colour makes a whole look. The result is an unsaved theme
            // (shown in the editor like any other) until Save is pressed.
            let simple_id: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
            let apply = {
                let (weak, current, fonts, simple_id) = (ui.as_weak(), current.clone(), fonts.clone(), simple_id.clone());
                Rc::new(move |base: u32, pct: u32| {
                    let Some(u) = weak.upgrade() else { return };
                    let mut t = Theme::quick_alpha(base, pct);
                    let cur_id = current.borrow().id.clone();
                    if !cur_id.is_empty() && *simple_id.borrow() == cur_id && !current.borrow().builtin {
                        // Still the same theme: keep its name and author.
                        t.id = cur_id;
                        let name = u.get_edit_name().to_string();
                        t.name = if name.trim().is_empty() { "Unsaved Theme".into() } else { name };
                        t.author = u.get_edit_author().to_string();
                    } else {
                        t.id = theme::new_id("Unsaved Theme");
                        t.name = "Unsaved Theme".into();
                        *simple_id.borrow_mut() = t.id.clone();
                    }
                    t.builtin = false;
                    theme_to_ui(&u, &t, &fonts);
                    *current.borrow_mut() = t;
                })
            };
            let weak = ui.as_weak();
            let ap = apply.clone();
            // A swatch or a typed code: the picker moves to that colour too.
            ui.on_quick_colour(move |hex, pct| {
                let h = hex.trim().trim_start_matches('#');
                let Ok(base) = u32::from_str_radix(h, 16) else { return };
                if h.len() != 6 {
                    return;
                }
                if let Some(u) = weak.upgrade() {
                    let (hh, ss, vv) = rgb_to_hsv(base);
                    u.set_pk_h(hh.min(0.999));
                    u.set_pk_s(ss);
                    u.set_pk_v(vv);
                    sync_picker(&u);
                }
                ap(base, pct.max(0) as u32);
            });
            let weak = ui.as_weak();
            let ap = apply.clone();
            ui.on_pick_changed(move || {
                if let Some(u) = weak.upgrade() {
                    sync_picker(&u);
                    let base = hsv_to_rgb(u.get_pk_h(), u.get_pk_s(), u.get_pk_v());
                    ap(base, (u.get_pk_o() * 100.0).round() as u32);
                }
            });
            ui.on_pick_done(|| {});
            // Opening the editor: the picker starts from the colour of the theme being edited.
            let (weak, current) = (ui.as_weak(), current.clone());
            ui.on_simple_open(move || {
                let Some(u) = weak.upgrade() else { return };
                let t = current.borrow().clone();
                let (hh, ss, vv) = rgb_to_hsv(t.body);
                u.set_pk_h(hh.min(0.999));
                u.set_pk_s(ss);
                u.set_pk_v(vv);
                u.set_pk_o((t.alpha as f32 * 100.0 / 228.0).clamp(5.0, 100.0) / 100.0);
                sync_picker(&u);
            });
        }
        {
            // Start over: every option back to its usual value (bounds, themes and layouts are kept).
            let (weak, toast, exe) = (ui.as_weak(), toast.clone(), exe.clone());
            ui.on_reset_settings(move || {
                let st = settings::reset();
                integration::refresh_links(&exe);
                if let Some(u) = weak.upgrade() {
                    settings_to_ui(&u, &st);
                    u.set_links(integration::opens_links(&exe));
                }
                ipc::send("reload-settings");
                toast("All settings are back to their usual values.");
            });
        }
        {
            // The whole setup in one file, for another PC.
            let toast = toast.clone();
            ui.on_setup_save(move || {
                let Some(path) = rfd::FileDialog::new().add_filter("Bounds setup", &["bsetup"]).set_file_name("My Bounds setup.bsetup").set_title("Save your setup").save_file() else { return };
                match setup::export(&path) {
                    Ok(()) => toast("Setup saved. Open it on your other PC, on this same page."),
                    Err(e) => toast(&format!("Could not save: {e}")),
                }
            });
        }
        {
            let opened: Rc<RefCell<Option<setup::Setup>>> = Rc::default();
            {
                let (weak, opened, toast) = (ui.as_weak(), opened.clone(), toast.clone());
                ui.on_setup_open(move || {
                    let Some(path) = rfd::FileDialog::new().add_filter("Bounds setup", &["bsetup"]).set_title("Open a setup").pick_file() else { return };
                    match (setup::open(&path), weak.upgrade()) {
                        (Ok(s), Some(u)) => {
                            u.set_setup_waiting(s.summary().into());
                            *opened.borrow_mut() = Some(s);
                        }
                        (Err(e), _) => toast(&format!("Could not open: {e}")),
                        _ => {}
                    }
                });
            }
            let (weak, need, refresh, toast) = (ui.as_weak(), need_app.clone(), refresh_library.clone(), toast.clone());
            ui.on_setup_use(move || {
                if !need() {
                    return;
                }
                let Some(s) = opened.borrow_mut().take() else { return };
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                match setup::apply(s, now) {
                    Ok(layout) => {
                        refresh();
                        if let Some(u) = weak.upgrade() {
                            settings_to_ui(&u, &settings::load());
                        }
                        match layout {
                            Some(id) => ipc::send(&format!("use-setup\t{id}")),
                            None => ipc::send("reload-settings") && ipc::send("reload-themes"),
                        };
                        toast("The setup is in place. Under Layouts you can go back.");
                    }
                    Err(e) => toast(&format!("Could not use it: {e}")),
                }
            });
        }
        {
            // The recovery program closes Bounds, puts every icon back and says so.
            let toast = toast.clone();
            ui.on_recover_icons(move || {
                let exe = bounds_exe().with_file_name("bounds-recover.exe");
                if std::process::Command::new(exe).spawn().is_err() {
                    toast("The recovery program (bounds-recover.exe) was not found next to Bounds.");
                }
            });
        }
        {
            // Start over with themes: the ones you made go; the built-in ones stay.
            let (weak, current, fonts, refresh, toast) = (ui.as_weak(), current.clone(), fonts.clone(), refresh_library.clone(), toast.clone());
            ui.on_reset_themes(move || {
                let n = theme::reset_user_themes();
                let left: Vec<String> = theme::load_all().into_iter().map(|t| t.id).collect();
                settings::update(|s| {
                    for id in s.favourites.split(',').map(str::to_string).collect::<Vec<_>>() {
                        if !left.contains(&id) {
                            s.set_favourite(&id, false);
                        }
                    }
                });
                refresh();
                if let Some(u) = weak.upgrade() {
                    let first = Theme::builtins().remove(0);
                    theme_to_ui(&u, &first, &fonts);
                    *current.borrow_mut() = first;
                }
                ipc::send("reload-themes");
                toast(&format!("Theme library reset ({n} removed)."));
            });
        }
        {
            let weak = ui.as_weak();
            ui.on_font_picked(move |kind, name| {
                let Some(u) = weak.upgrade() else { return };
                let family = if name.as_str() == "Windows font" { String::new() } else { name.to_string() };
                if kind.as_str() == "title" {
                    u.set_edit_title_font(family.into());
                } else {
                    u.set_edit_label_font(family.into());
                }
            });
        }
        {
            // Narrow the list as the search box changes (every word has to appear in the name).
            let (weak, fonts) = (ui.as_weak(), fonts.clone());
            ui.on_font_query(move |q| {
                let Some(u) = weak.upgrade() else { return };
                let words: Vec<String> = q.to_lowercase().split_whitespace().map(|w| w.to_string()).collect();
                let hits: Vec<SharedString> = fonts.iter().filter(|f| { let l = f.to_lowercase(); words.iter().all(|w| l.contains(w.as_str())) }).map(|f| SharedString::from(f.as_str())).collect();
                u.set_font_results(ModelRc::from(Rc::new(VecModel::from(hits))));
            });
        }
    }
    ui.on_open_diagnostics(|| {
        let d = model::data_dir().join("diagnostics");
        let _ = std::fs::create_dir_all(&d);
        let _ = std::process::Command::new("explorer.exe").arg(bounds_core::integration::path_for_others(&d)).spawn();
    });
    {
        let weak = ui.as_weak();
        ui.on_color_opacity(move |i, v| {
            if let Some(u) = weak.upgrade() {
                let m = u.get_edit_colors();
                if let Some(mut slot) = m.row_data(i as usize) {
                    slot.opacity = v;
                    m.set_row_data(i as usize, slot);
                }
            }
        });
    }
    ui.on_open_url(|u| open_url(&u));
    ui.on_open_folder(|| {
        let _ = std::process::Command::new("explorer").arg(bounds_core::integration::path_for_others(&model::data_dir())).spawn();
    });
    // Keep the lists current while the window is open.
    let last: Rc<RefCell<(String, Vec<(String, String)>)>> = Rc::new(RefCell::new((String::new(), vec![])));
    let timer = Timer::default();
    {
        let sorted = RefCell::new((settings::load().sort_rules, sort_targets()));
        let (weak, fm, lm, last) = (ui.as_weak(), bounds_model.clone(), layouts_model.clone(), last.clone());
        let paint = paint.clone();
        timer.start(TimerMode::Repeated, Duration::from_millis(1000), move || {
            let Some(ui) = weak.upgrade() else { return };
            paint.apply();
            let now = (settings::load().sort_rules, sort_targets());
            if *sorted.borrow() != now {
                *sorted.borrow_mut() = now;
                sort_to_ui(&ui);
            }
            let bounds_text = std::fs::read_to_string(model::data_dir().join("bounds.ini")).unwrap_or_default();
            let ids: Vec<(String, String)> = layouts::list().into_iter().map(|m| (m.id, m.name)).collect();
            let mut l = last.borrow_mut();
            if l.0 != bounds_text {
                l.0 = bounds_text;
                fm.set_vec(bound_rows());
            }
            if l.1 != ids {
                l.1 = ids;
                lm.set_vec(layout_rows());
            }
            let _ = lm.row_count();
        });
    }

    let _demos = start_demos(&ui);

    // Tutorial and release notes.
    ui.set_tutorial(ModelRc::from(Rc::new(VecModel::from(TUTORIAL.iter().map(|t| TutorialStep { title: t.0.into(), text: t.1.into(), hint: t.2.into() }).collect::<Vec<_>>()))));
    ui.set_releases(ModelRc::from(Rc::new(VecModel::from(releases()))));
    // Notice the first bound being drawn during the tutorial.
    let bounds_at_start = model::load().len();
    let watch = slint::Timer::default();
    {
        let weak = ui.as_weak();
        watch.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(800), move || {
            if let Some(u) = weak.upgrade() {
                if u.get_page() == PAGE_TUTORIAL && !u.get_tutorial_made_bound() && model::load().len() > bounds_at_start {
                    u.set_tutorial_made_bound(true);
                }
            }
        });
    }

    // First run: a small welcome window comes first; it can open the tutorial or the settings.
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--welcome") {
        let w = WelcomeWindow::new().unwrap_or_else(|e| cannot_start("The welcome window", e));
        *paint.welcome.borrow_mut() = Some(w.as_weak());
        paint.done.set(None);
        paint.apply();
        // It shows how a bound is drawn.
        let reel = slint::Timer::default();
        {
            let (ww, player, due) = (w.as_weak(), RefCell::new(Player::new(CREATE.1)), std::cell::Cell::new(std::time::Instant::now()));
            reel.start(TimerMode::Repeated, Duration::from_millis(20), move || {
                let (Some(w), now) = (ww.upgrade(), std::time::Instant::now()) else { return };
                if now < due.get() || !w.window().is_visible() {
                    return;
                }
                if let Some((img, ms)) = player.borrow_mut().as_mut().and_then(|p| p.next(460.0 * w.window().scale_factor())) {
                    w.set_demo_frame(img);
                    due.set(now + Duration::from_millis(ms));
                }
            });
        }
        let (ww, uw) = (w.as_weak(), ui.as_weak());
        let shown = paint.clone();
        let open = move |page: Option<i32>| {
            if let Some(w) = ww.upgrade() {
                let _ = w.hide();
            }
            if let (Some(p), Some(u)) = (page, uw.upgrade()) {
                u.set_tutorial_step(0);
                u.set_page(p);
                place_on_screen(u.window(), SIZE);
                let _ = u.show();
                shown.apply();
            }
        };
        let o = open.clone();
        w.on_learn(move || o(Some(PAGE_TUTORIAL)));
        let o = open.clone();
        w.on_later(move || o(None));
        w.on_configure(move || open(Some(12)));
        place_on_screen(w.window(), (460.0, 456.0));
        if let Err(e) = w.show() {
            cannot_start("Showing the window", e);
        }
        paint.apply();
        if let Err(e) = slint::run_event_loop() {
            cannot_start("Running the window", e);
        }
        return;
    }
    place_on_screen(ui.window(), SIZE);
    if let Err(e) = ui.show() {
        cannot_start("Showing the window", e);
    }
    paint.apply();
    if let Err(e) = slint::run_event_loop() {
        cannot_start("Running the window", e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_show_what_is_new() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for part in include_str!("../../CHANGELOG.md").split("\n## ").skip(1) {
            let version = part.lines().next().unwrap_or_default().trim();
            let pictures: Vec<&str> = part.split("<img src=\"").skip(1).filter_map(|p| p.split('"').next()).collect();
            for p in &pictures {
                assert!(p.starts_with("http") || root.join(p).is_file(), "{version}: {p} is not there");
            }
            // (See Release notes in CONTRIBUTING.md; the rule began with 0.5.0.)
            let n: Vec<u32> = version.split('.').filter_map(|n| n.parse().ok()).collect();
            if n >= vec![0, 5, 0] && n.get(2) == Some(&0) {
                assert!(pictures.len() >= 3, "{version} should show what is new");
            }
        }
        // Whatever the notes hold beside plain items stays out of the settings window.
        assert!(releases().iter().all(|r| r.items.iter().all(|i| !i.text.contains("<img"))));
    }

    #[test]
    fn the_window_opens_inside_the_screen() {
        // A large screen: its own size, in the middle.
        assert_eq!(middle_of((0, 0, 2560, 1392), 1.0, SIZE), (722, 296, 1100, 760));
        // Laptops, one with the taskbar on the left, and a second screen to the left of the first.
        for (free, scale) in [((0, 0, 1366, 728), 1.0), ((0, 0, 1920, 1008), 1.5), ((72, 0, 1920, 1080), 1.25), ((-1600, 40, 0, 1128), 1.5)] {
            let (x, y, w, h) = middle_of(free, scale, SIZE);
            let (right, bottom) = (x + w as i32 + (16.0 * scale).round() as i32, y + h as i32 + (39.0 * scale).round() as i32);
            assert!(x >= free.0 && y >= free.1 && right <= free.2 && bottom <= free.3, "{x},{y} {w}x{h} in {free:?}");
        }
    }
}

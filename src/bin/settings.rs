//! The Bounds settings window. A separate program so the always-running app stays tiny; it is
//! only loaded while the window is open. It edits the same files and asks the running Bounds
//! (through `ipc`) to apply anything that needs the live bounds.
#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use bounds_core::theme::{self, Theme};
use bounds_core::{credits, integration, ipc, layouts, model, settings, sort, update};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, TEXTMETRICW};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONWARNING, MB_OK, SW_RESTORE, SW_SHOWNORMAL};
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
            if d.tab != 0 {
                detail.push_str("  ·  in a tab group");
            }
            BoundRow { id: d.id as i32, title: d.title.clone().into(), kind: if portal { "Folder link" } else { "Bound" }.into(), detail: detail.into(), theme_index: themes.iter().position(|t| t.id == d.theme).unwrap_or(0) as i32, locked: d.locked, explore: d.explore, portal }
        })
        .collect()
}

/// The bounds a file type can be sent to, with names that tell same-named ones apart.
fn sort_targets() -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = vec![];
    for d in model::load().iter().filter(|d| d.portal.is_empty()) {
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
    ("dim", "Dim text and icons"),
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
    format!("#{c:06x}")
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

/// A decorative top laid out `w` x `h` the way a bound draws it (stretch, repeat, or fixed ends
/// with a stretched or repeated middle), for the previews.
fn texture_strip(path: &str, mode: u8, cap_l: i32, cap_r: i32, w: u32, h: u32) -> Option<slint::Image> {
    use slint::{Rgba8Pixel, SharedPixelBuffer};
    if path.is_empty() || w == 0 || h == 0 {
        return None;
    }
    let src = slint::Image::load_from_path(std::path::Path::new(path)).ok()?.to_rgba8()?;
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let px = src.as_slice();
    let k = h as f32 / sh;
    let cap_r = if cap_r > 0 { cap_r } else { cap_l };
    let (cl, cr) = ((cap_l as f32).clamp(0.0, sw / 2.0), (cap_r as f32).clamp(0.0, sw / 2.0));
    let (ol, or) = ((cl * k).min(w as f32 / 2.0), (cr * k).min(w as f32 / 2.0));
    let mid_src = (sw - cl - cr).max(1.0);
    let mid_out = (w as f32 - ol - or).max(1.0);
    // Output x -> source x.
    let map = |x: f32| -> f32 {
        match mode {
            1 => (x % (sw * k)) / k,
            2 | 3 => {
                if x < ol {
                    x / k
                } else if x >= w as f32 - or {
                    sw - cr + (x - (w as f32 - or)) / k
                } else if mode == 2 {
                    cl + (x - ol) * mid_src / mid_out
                } else {
                    cl + ((x - ol) % (mid_src * k)) / k
                }
            }
            _ => x * sw / w as f32,
        }
    };
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let o = out.make_mut_slice();
    for y in 0..h {
        let sy = ((y as f32 + 0.5) / k - 0.5).clamp(0.0, sh - 1.0);
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        let y1 = (y0 + 1).min(sh as usize - 1);
        for x in 0..w {
            let sx = (map(x as f32 + 0.5) - 0.5).clamp(0.0, sw - 1.0);
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let x1 = (x0 + 1).min(sw as usize - 1);
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (xx, yy, wgt) in [(x0, y0, (1.0 - fx) * (1.0 - fy)), (x1, y0, fx * (1.0 - fy)), (x0, y1, (1.0 - fx) * fy), (x1, y1, fx * fy)] {
                let p = px[yy * sw as usize + xx];
                let pa = p.a as f32 * wgt;
                r += p.r as f32 * pa;
                g += p.g as f32 * pa;
                b += p.b as f32 * pa;
                a += pa;
            }
            o[(y * w + x) as usize] = if a > 0.0 { Rgba8Pixel { r: (r / a) as u8, g: (g / a) as u8, b: (b / a) as u8, a: a.round().min(255.0) as u8 } } else { Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 } };
        }
    }
    Some(slint::Image::from_rgba8(out))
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

/// The decorative top as a library tile draws it (60% size, on a tile of the default window width).
fn tile_top(t: &Theme) -> Option<slint::Image> {
    let h = ((t.top_height as f32) * 0.6).round().max(1.0) as u32;
    texture_strip(&t.top_image, t.top_mode, t.top_cap, t.top_cap_r, 211, h)
}

fn settings_to_ui(ui: &SettingsWindow, st: &settings::Settings) {
    ui.set_create_buttons(st.create_buttons as i32);
    ui.set_snap(st.snap);
    ui.set_reveal_hover(st.reveal_hover);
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

/// Bring the picker's colours and code in line with its hue, saturation and brightness.
fn sync_picker(u: &SettingsWindow) {
    let (h, s, v) = (u.get_pk_h(), u.get_pk_s(), u.get_pk_v());
    let rgb = hsv_to_rgb(h, s, v);
    u.set_pk_colour(to_color(rgb));
    u.set_pk_hue_colour(to_color(hsv_to_rgb(h, 1.0, 1.0)));
    u.set_pk_hex(format!("{rgb:06X}").into());
}

/// The ids of the themes some bound uses right now.
fn themes_in_use() -> std::collections::HashSet<String> {
    model::load().into_iter().map(|b| b.theme).collect()
}

fn theme_cards(all: &[Theme]) -> Vec<ThemeCard> {
    let used = themes_in_use();
    let mut seen = [0i32; 3];
    all.iter()
        .map(|t| {
            let cat = theme::category(t);
            let slot = seen[cat];
            seen[cat] += 1;
            (t, cat as i32, slot)
        })
        .map(|(t, cat, slot)| ThemeCard { cat, slot, id: t.id.clone().into(), name: t.name.clone().into(), author: t.author.clone().into(), builtin: t.builtin, body: to_color(t.body), band: to_color(t.band), text: to_color(t.text), sel: to_color(t.sel), radius: t.radius, gradient: t.gradient, body2: to_color(t.body2), header: t.header_h, dim: to_color(t.dim), detail: theme_detail(t).into(), top: tile_top(t).unwrap_or_default(), has_top: !t.top_image.is_empty(), top_h: t.top_height, top_over: t.top_over.min(t.top_height), top_side: t.top_side, title_font: t.title_font.clone().into(), title_size: t.title_size, title_bold: t.title_bold, title_italic: t.title_italic, title_underline: t.title_underline, label_font: t.label_font.clone().into(), label_size: t.label_size, label_bold: t.label_bold, label_italic: t.label_italic, label_underline: t.label_underline, in_use: used.contains(&t.id) })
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

fn load_top_preview(ui: &SettingsWindow) {
    let path = ui.get_edit_top_image().to_string();
    // Laid out for the preview bound (328 px wide) exactly as the desktop draws it.
    let side = ui.get_edit_top_side().round().max(0.0) as u32;
    let h = ui.get_edit_top_height().round().max(1.0) as u32;
    let strip = texture_strip(&path, ui.get_edit_top_mode().clamp(0, 3) as u8, ui.get_edit_top_cap().round() as i32, ui.get_edit_top_cap_r().round() as i32, 328 + 2 * side, h);
    match strip {
        Some(img) => {
            ui.set_edit_top_preview(img);
            ui.set_edit_top_has(true);
        }
        None => ui.set_edit_top_has(false),
    }
}

fn load_header_preview(ui: &SettingsWindow) {
    let path = ui.get_edit_header_image().to_string();
    match (!path.is_empty()).then(|| slint::Image::load_from_path(std::path::Path::new(&path)).ok()).flatten() {
        Some(img) => {
            ui.set_edit_header_preview(img);
            ui.set_edit_header_has(true);
        }
        None => ui.set_edit_header_has(false),
    }
}

fn load_preview_image(ui: &SettingsWindow) {
    let path = ui.get_edit_image().to_string();
    match (!path.is_empty()).then(|| slint::Image::load_from_path(std::path::Path::new(&path)).ok()).flatten() {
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
    t.top_image = ui.get_edit_top_image().to_string();
    t.top_height = ui.get_edit_top_height().round().clamp(4.0, 400.0) as i32;
    t.top_over = ui.get_edit_top_over().round().clamp(0.0, 300.0) as i32;
    t.top_mode = ui.get_edit_top_mode().clamp(0, 3) as u8;
    t.top_flip = ui.get_edit_top_flip().clamp(0, 2) as u8;
    t.top_image_alt = ui.get_edit_top_alt().to_string();
    t.top_cap = ui.get_edit_top_cap().round().max(0.0) as i32;
    t.top_side = ui.get_edit_top_side().round().clamp(0.0, 300.0) as i32;
    t.top_cap_r = ui.get_edit_top_cap_r().round().max(0.0) as i32;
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

fn open_url(url: &str) {
    // Handed to Windows as it is (no command interpreter in between to read anything into it).
    if url.starts_with("https://") {
        let w: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(w.as_ptr()), None, None, SW_SHOWNORMAL);
        }
    }
}

// ---- feature demonstrations (looping GIFs recorded from the desktop by scripts/record_demos.py)

const GIF_WELCOME: &[u8] = include_bytes!("../../assets/demos/welcome.gif");
const GIF_CREATE: &[u8] = include_bytes!("../../assets/demos/create.gif");
const GIF_FILL: &[u8] = include_bytes!("../../assets/demos/fill.gif");
const GIF_PORTAL: &[u8] = include_bytes!("../../assets/demos/portal.gif");
const GIF_HIDE: &[u8] = include_bytes!("../../assets/demos/hide.gif");
const GIF_ROLLUP: &[u8] = include_bytes!("../../assets/demos/rollup.gif");
const GIF_TABS: &[u8] = include_bytes!("../../assets/demos/tabs.gif");
const GIF_SNAP: &[u8] = include_bytes!("../../assets/demos/snap.gif");
const GIF_THEMES: &[u8] = include_bytes!("../../assets/demos/themes.gif");

const PAGE_TUTORIAL: i32 = 13;

/// The first-run tutorial: (title, what to do, a tip) and the recording that shows it.
const TUTORIAL: [(&str, &str, &str, &[u8]); 8] = [
    ("Draw a bound", "Drag across an empty part of your desktop, then choose Create Bound Here in the little menu that appears. Click its title to give it a name.", "Draw with the right button, or both buttons, instead: Settings, Draw a bound with.", GIF_CREATE),
    ("Fill it", "Drag icons from your desktop into the bound. Drag them back out to put them on the desktop again.", "Hold Ctrl or Shift to select multiple items like normal, you can even drag select inside a bound.", GIF_FILL),
    ("Roll it up", "Double-click a bound's title bar to fold it away. Point at the title to peek inside; double-click again to unfold it.", "You can also put rolled-up bounds on the taskbar: they pop upwards when you point at them.", GIF_ROLLUP),
    ("Stack bounds as tabs", "Drag one bound by its title and drop it on another. Click the tabs to switch between them.", "Right-click a tab and choose Separate bound to take it out again.", GIF_TABS),
    ("Show a folder", "Drag across the desktop and choose Create Folder Link Here to show any folder's files right on your desktop.", "Turn on Explore folders in this bound (title bar menu) to open folders in place.", GIF_PORTAL),
    ("Line things up", "Move a bound near another and it lines up with it, keeping the same gap. It also snaps to the screen's edges and middle.", "Hold Alt while you drag to move freely.", GIF_SNAP),
    ("Clear your desktop", "Double-click an empty spot on the desktop to hide everything; double-click again to bring it back.", "Ctrl+Alt+H does the same. Choose what hides on the Hide page.", GIF_HIDE),
    ("Make it yours", "Pick a theme for your bounds in Personalization, or make your own in the Theme editor.", "That's it. You can come back to this tutorial from Settings at any time.", GIF_THEMES),
];

/// Which recording a settings page shows at its top.
fn demo_for(page: i32, step: i32) -> Option<&'static [u8]> {
    match page {
        0 => Some(GIF_WELCOME),
        2 => Some(GIF_SNAP),
        8 => Some(GIF_PORTAL),
        9 => Some(GIF_HIDE),
        10 => Some(GIF_ROLLUP),
        11 => Some(GIF_TABS),
        PAGE_TUTORIAL => TUTORIAL.get(step.max(0) as usize).map(|t| t.3),
        _ => None,
    }
}

/// The notes in CHANGELOG.md, newest first: (version, items).
fn releases() -> Vec<Release> {
    let mut out: Vec<Release> = vec![];
    let mut cur: Option<(String, Vec<SharedString>)> = None;
    for line in include_str!("../../CHANGELOG.md").lines() {
        if let Some(v) = line.strip_prefix("## ") {
            if let Some((ver, items)) = cur.take() {
                out.push(Release { version: ver.into(), items: ModelRc::from(Rc::new(VecModel::from(items))) });
            }
            cur = Some((v.trim().to_string(), vec![]));
        } else if let (Some(item), Some((_, items))) = (line.strip_prefix("- "), cur.as_mut()) {
            items.push(item.trim().into());
        }
    }
    if let Some((ver, items)) = cur {
        out.push(Release { version: ver.into(), items: ModelRc::from(Rc::new(VecModel::from(items))) });
    }
    out
}

/// Plays one GIF, decoding a frame at a time (so a long recording costs little memory).
struct Player {
    bytes: &'static [u8],
    dec: Option<gif::Decoder<std::io::Cursor<&'static [u8]>>>,
    canvas: Vec<u8>,
    w: usize,
    h: usize,
    clear: Option<(usize, usize, usize, usize)>,
    /// Play once and stay on the last frame (a GIF without a loop setting).
    once: bool,
    done: bool,
}

impl Player {
    fn new(bytes: &'static [u8]) -> Option<Player> {
        let mut p = Player { bytes, dec: None, canvas: vec![], w: 0, h: 0, clear: None, once: false, done: false };
        p.open()?;
        Some(p)
    }

    fn open(&mut self) -> Option<()> {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let d = o.read_info(std::io::Cursor::new(self.bytes)).ok()?;
        self.once = matches!(d.repeat(), gif::Repeat::Finite(0));
        (self.w, self.h) = (d.width() as usize, d.height() as usize);
        self.canvas = vec![0; self.w * self.h * 4];
        self.clear = None;
        self.dec = Some(d);
        Some(())
    }

    /// The next frame (starting over at the end) and how long to show it, in milliseconds.
    fn next(&mut self) -> Option<(slint::Image, u64)> {
        if self.done {
            return None;
        }
        for _ in 0..2 {
            let frame = self.dec.as_mut()?.read_next_frame().ok().flatten().map(|f| (f.left as usize, f.top as usize, f.width as usize, f.height as usize, f.buffer.to_vec(), f.dispose, f.delay));
            let Some((l, t, fw, fh, buf, dispose, delay)) = frame else {
                if self.once {
                    self.done = true; // the last frame stays up
                    return None;
                }
                self.open()?;
                continue;
            };
            if let Some((cl, ct, cw, ch)) = self.clear.take() {
                for y in ct..(ct + ch).min(self.h) {
                    for x in cl..(cl + cw).min(self.w) {
                        let i = (y * self.w + x) * 4;
                        self.canvas[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
                    }
                }
            }
            for y in 0..fh {
                for x in 0..fw {
                    let (cx, cy) = (l + x, t + y);
                    if cx >= self.w || cy >= self.h {
                        continue;
                    }
                    let s = (y * fw + x) * 4;
                    if buf[s + 3] > 0 {
                        let d = (cy * self.w + cx) * 4;
                        self.canvas[d..d + 4].copy_from_slice(&buf[s..s + 4]);
                    }
                }
            }
            if dispose == gif::DisposalMethod::Background {
                self.clear = Some((l, t, fw, fh));
            }
            let px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&self.canvas, self.w as u32, self.h as u32);
            return Some((slint::Image::from_rgba8(px), (delay as u64 * 10).max(30)));
        }
        None
    }
}

fn start_demos(ui: &SettingsWindow) -> slint::Timer {
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let state: Rc<RefCell<(i32, Option<Player>, u64)>> = Rc::new(RefCell::new((-1, None, 0)));
    // Ticks often; shows the next frame once the current one has been up long enough.
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(20), move || {
        let Some(u) = weak.upgrade() else { return };
        let page = u.get_page();
        // Each tutorial step has its own recording.
        let key = if page == PAGE_TUTORIAL { 1000 + u.get_tutorial_step() } else { page };
        let mut st = state.borrow_mut();
        if st.0 != key {
            st.0 = key;
            st.1 = demo_for(page, u.get_tutorial_step()).and_then(Player::new);
            st.2 = 0;
            if let Some(p) = &st.1 {
                u.set_demo_aspect(p.w as f32 / p.h.max(1) as f32);
            }
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        if now < st.2 {
            return;
        }
        if let Some(p) = st.1.as_mut() {
            if let Some((img, ms)) = p.next() {
                u.set_demo_frame(img);
                st.2 = now + ms;
            }
        }
    });
    timer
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
            if let Ok(h) = FindWindowW(PCWSTR::null(), w!("Bounds Settings")) {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
            return;
        }
    }

    let ui = SettingsWindow::new().unwrap_or_else(|e| cannot_start("The window", e));
    let exe = bounds_exe();
    let st = settings::load();

    // `--page N` opens a given page (0 General, 1 Your bounds, 2 Layouts, 3 Updates, 4 About, 5 Credits, 6 Themes).
    let args: Vec<String> = std::env::args().collect();
    if let Some(n) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()) {
        ui.set_page(n.clamp(0, 17));
    }
    ui.set_version(update::current_version().into());
    settings_to_ui(&ui, &st);
    ui.set_start_with_windows(integration::start_with_windows());
    ui.set_desktop_menu(integration::desktop_entry());
    ui.set_data_dir(model::data_dir().display().to_string().into());
    ui.set_store_build(update::store_managed());
    ui.set_update_status(if update::store_managed() { "Updates for this copy come from the Microsoft Store." } else { "Not checked yet." }.into());

    let bounds_model = Rc::new(VecModel::from(bound_rows()));
    let layouts_model = Rc::new(VecModel::from(layout_rows()));
    ui.set_bounds(ModelRc::from(bounds_model.clone()));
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
        ui.on_setting_bool(move |key, v| {
            match key.as_str() {
                "start_with_windows" => integration::set_start_with_windows(v, &exe),
                "desktop_menu" => integration::set_desktop_entry(v, &exe),
                "snap" => { settings::update(|s| s.snap = v); }
                "reveal_hover" => { settings::update(|s| s.reveal_hover = v); }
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
    ui.on_setting_int(move |key, v| {
        match key.as_str() {
            "create_buttons" => { settings::update(|s| s.create_buttons = v.clamp(1, 3) as u32); }
            "max_autosaves" => { settings::update(|s| s.max_autosaves = v.clamp(1, 365) as u32); }
            "roll_ms" => { settings::update(|s| s.roll_ms = v.clamp(40, 2000) as u32); }
            "hide_mode" => { settings::update(|s| s.hide_mode = v.clamp(0, 2) as u32); }
            "tab_style" => { settings::update(|s| s.tab_style = v.clamp(0, 3) as u32); }
            "titlebar" => { settings::update(|s| s.titlebar = v.clamp(0, 2) as u32); }
            "menu_mode" => { settings::update(|s| s.menu_mode = v.clamp(0, 2) as u32); }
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
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let r = update::check(&repo);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = weak.upgrade() {
                        u.set_update_status(
                            match r {
                                Ok(Some(rel)) => format!("Version {} is available (you have {}).", rel.tag, update::current_version()),
                                Ok(None) => format!("You are up to date ({}).", update::current_version()),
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
                    u.set_themes(ModelRc::from(Rc::new(VecModel::from(theme_cards(&all)))));
                    let mut counts = [0i32; 3];
                    for t in &all {
                        counts[theme::category(t)] += 1;
                    }
                    u.set_cat_counts(ModelRc::from(Rc::new(VecModel::from(counts.to_vec()))));
                    u.set_theme_names(ModelRc::from(Rc::new(VecModel::from(all.iter().map(|t| SharedString::from(t.name.as_str())).collect::<Vec<_>>()))));
                }
            }
        };
        refresh_library();
        // The "In use" marks follow what the bounds really use (also when a theme is picked on the desktop).
        {
            let (refresh, last) = (refresh_library.clone(), Rc::new(RefCell::new(themes_in_use())));
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(1200), move || {
                let now = themes_in_use();
                if now != *last.borrow() {
                    *last.borrow_mut() = now;
                    refresh();
                }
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
            let weak = ui.as_weak();
            ui.on_theme_browse_image(move |which| {
                let Some(path) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif"]).set_title("Choose a background picture").pick_file() else { return };
                if let Some(u) = weak.upgrade() {
                    if which.as_str() == "header" {
                        u.set_edit_header_image(path.display().to_string().into());
                        load_header_preview(&u);
                    } else if which.as_str() == "topalt" {
                        u.set_edit_top_alt(path.display().to_string().into());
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
                    } else if which.as_str() == "top" {
                        u.set_edit_top_image(SharedString::new());
                        u.set_edit_top_has(false);
                    } else {
                        u.set_edit_image(SharedString::new());
                        u.set_edit_has_image(false);
                    }
                }
            });
        }
        {
            let weak = ui.as_weak();
            ui.on_theme_edited(move || {
                if let Some(u) = weak.upgrade() {
                    if !u.get_edit_top_image().is_empty() {
                        load_top_preview(&u);
                    }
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
            let (weak, toast) = (ui.as_weak(), toast.clone());
            ui.on_reset_settings(move || {
                let st = settings::reset();
                if let Some(u) = weak.upgrade() {
                    settings_to_ui(&u, &st);
                }
                ipc::send("reload-settings");
                toast("All settings are back to their usual values.");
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
        let _ = std::process::Command::new("explorer.exe").arg(d).spawn();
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
        let _ = std::process::Command::new("explorer").arg(model::data_dir()).spawn();
    });
    // Keep the lists current while the window is open.
    let last: Rc<RefCell<(String, Vec<(String, String)>)>> = Rc::new(RefCell::new((String::new(), vec![])));
    let timer = Timer::default();
    {
        let sorted = RefCell::new((settings::load().sort_rules, sort_targets()));
        let (weak, fm, lm, last) = (ui.as_weak(), bounds_model.clone(), layouts_model.clone(), last.clone());
        timer.start(TimerMode::Repeated, Duration::from_millis(1000), move || {
            let Some(ui) = weak.upgrade() else { return };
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
        let (ww, uw) = (w.as_weak(), ui.as_weak());
        let open = move |page: Option<i32>| {
            if let Some(w) = ww.upgrade() {
                let _ = w.hide();
            }
            if let (Some(p), Some(u)) = (page, uw.upgrade()) {
                u.set_tutorial_step(0);
                u.set_page(p);
                let _ = u.show();
            }
        };
        let o = open.clone();
        w.on_learn(move || o(Some(PAGE_TUTORIAL)));
        let o = open.clone();
        w.on_later(move || o(None));
        w.on_configure(move || open(Some(12)));
        if let Err(e) = w.show() {
            cannot_start("Showing the window", e);
        }
        if let Err(e) = slint::run_event_loop() {
            cannot_start("Running the window", e);
        }
        return;
    }
    if let Err(e) = ui.run() {
        cannot_start("Running the window", e);
    }
}

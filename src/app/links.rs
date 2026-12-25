//! A `bounds:` link was clicked: ask, get the widget or theme from Bounds' website, and add it. Windows starts a copy of
//! Bounds for the link, which does all this by itself; the one on the desktop only shows the widget (`place`).
//! What a link can say at all is decided in `link.rs`.
use super::*;
use bounds_core::link::{self, Link, What};
use bounds_core::script::{self, Header};

const FROM: &str = "It comes from Bounds' own website.";

pub(crate) fn open(text: &str) {
    // One question at a time, however often a page opens links.
    let _one = unsafe { CreateMutexW(None, true, w!("Local\\Bounds.Link")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    if !settings::load().links {
        message_box("“Add to Bounds” is switched off. You can switch it on in the settings of Bounds.", "Bounds", MB_OK | MB_ICONINFORMATION);
        return;
    }
    let Some(link) = Link::parse(text) else {
        message_box("Bounds cannot use this link. A link can only add a widget or a theme from Bounds' own website.", "Bounds", MB_OK | MB_ICONWARNING);
        return;
    };
    log(&format!("link: {link:?}"));
    let done = link.fetch().and_then(|text| if link.what == What::Widget { add_widget(&link, &text) } else { add_theme(&link, &text) });
    if let Err(e) = done {
        log(&format!("link: {e}"));
        message_box(&format!("Nothing was added.\n\n{e}"), "Bounds", MB_OK | MB_ICONWARNING);
    }
}

fn yes(question: &str) -> bool {
    message_box(question, "Add to Bounds", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
}

fn add_widget(link: &Link, text: &str) -> Result<(), String> {
    let head = link::widget_head(text)?;
    let name = if head.name.is_empty() { &link.name } else { &head.name };
    let needs: String = head.needs.iter().map(|n| format!("\n•  {}", n.describe())).collect();
    let more = if needs.is_empty() { "It asks for no permissions.".into() } else { format!("Bounds will then ask whether it may do this:\n{needs}") };
    if !yes(&format!("Add the widget “{name}” to your desktop?\n\n{FROM} {more}")) {
        return Ok(());
    }
    let file = link::save_widget(&link.name, text)?;
    if !running()? || !ipc::send(&format!("add-widget\t{file}")) {
        return Err("Bounds is not running.".into());
    }
    // The browser covers the desktop, so say that it is there. (If it needs something, Bounds asks that now.)
    if head.needs.is_empty() {
        bounds_core::notice::show(&format!("“{name}” is on your desktop"), 2600);
    }
    Ok(())
}

/// Start Bounds if it is not running. (Its own question about permissions may then come to the front.)
fn running() -> Result<bool, String> {
    if !ipc::running() {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        std::process::Command::new(exe).spawn().map_err(|e| e.to_string())?;
        for _ in 0..150 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if ipc::running() {
                break;
            }
        }
    }
    let _ = unsafe { AllowSetForegroundWindow(u32::MAX) };
    Ok(ipc::running())
}

fn add_theme(link: &Link, text: &str) -> Result<(), String> {
    let name = link::theme_name(text)?;
    let id = match link::have_theme(text) {
        Some(id) => id,
        None if yes(&format!("Add the theme “{name}” to your themes?\n\n{FROM} Your bounds keep the themes they have until you choose it.")) => link::take_theme(link, text)?,
        None => return Ok(()),
    };
    ipc::send("reload-themes");
    link::show_theme(&id);
    let _ = unsafe { AllowSetForegroundWindow(u32::MAX) };
    open_settings_with(&["--page", "6"]);
    // Windows puts a new window behind the browser, unless the program that was just clicked in brings it forward.
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Ok(h) = unsafe { FindWindowW(PCWSTR::null(), w!("Bounds Settings")) } {
            if unsafe { IsWindowVisible(h) }.as_bool() {
                let _ = unsafe { SetForegroundWindow(h) };
                break;
            }
        }
    }
    Ok(())
}

/// Put a widget that came with a link or from the store on the main screen: near the middle, where nothing is in its way.
pub(crate) fn place(file: &str) {
    let Some(text) = script::read_script(file) else { return };
    let size = Header::parse(&text).0.size;
    let mut area = RECT::default();
    let dpi = unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        dpi_at(POINT { x: area.left, y: area.top })
    };
    let rect_of = |h: HWND| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r).is_ok() }.then_some(r)
    };
    let bounds: Vec<RECT> = app(|a| a.wins.iter().filter_map(|w| rect_of(w.hwnd)).collect()).unwrap_or_default();
    // (The settings window, if it was added there: it is not to be behind it.)
    let settings = unsafe { FindWindowW(PCWSTR::null(), w!("Bounds Settings")) }.ok().filter(|h| unsafe { IsWindowVisible(*h).as_bool() && !IsIconic(*h).as_bool() }).and_then(rect_of);
    let (w, h, step) = (size.0 * dpi / 96, size.1 * dpi / 96, 16 * dpi / 96);
    let all: Vec<RECT> = bounds.iter().copied().chain(settings).collect();
    let (x, y) = empty_spot(area, (w, h), &all, step)
        .or_else(|| empty_spot(area, (w, h), settings.as_slice(), step).map(|at| free_spot(at, &corners(&bounds), 2 * step)))
        .unwrap_or_else(|| free_spot(((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2), &corners(&bounds), 2 * step));
    custom::place(RECT { left: x, top: y, right: x, bottom: y }, file, false);
}

fn corners(all: &[RECT]) -> Vec<(i32, i32)> {
    all.iter().map(|r| (r.left, r.top)).collect()
}

/// The place nearest to the middle of `area` where something of this size touches none of `taken`.
fn empty_spot(area: RECT, (w, h): (i32, i32), taken: &[RECT], step: i32) -> Option<(i32, i32)> {
    let middle = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
    let step = step.max(4);
    let along = |from: i32, to: i32| (from + step..=to - step).step_by(step as usize);
    along(area.top, area.bottom - h)
        .flat_map(|y| along(area.left, area.right - w).map(move |x| (x, y)))
        .chain((middle.0 >= area.left && middle.1 >= area.top).then_some(middle))
        .filter(|&(x, y)| !taken.iter().any(|r| x < r.right + step && x + w + step > r.left && y < r.bottom + step && y + h + step > r.top))
        .min_by_key(|&(x, y)| ((x - middle.0) as i64).pow(2) + ((y - middle.1) as i64).pow(2))
}

/// `at`, or a few steps down to the right, so that a bound's corner does not hide another one's.
fn free_spot(at: (i32, i32), taken: &[(i32, i32)], step: i32) -> (i32, i32) {
    let near = |p: (i32, i32)| taken.iter().any(|t| (t.0 - p.0).abs() < step / 2 && (t.1 - p.1).abs() < step / 2);
    (0..8).map(|i| (at.0 + i * step, at.1 + i * step)).find(|p| !near(*p)).unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_widget_goes_where_nothing_is() {
        let area = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(empty_spot(area, (260, 150), &[], 16), Some((830, 445)));
        // Beside a window in the middle, and wholly on the screen.
        let window = r(400, 100, 1500, 900);
        let (x, y) = empty_spot(area, (260, 150), &[window], 16).unwrap();
        assert!((x >= 1516 && x + 260 <= 1920) || x + 260 + 16 <= 400 || y + 150 + 16 <= 100 || y >= 916, "{x} {y}");
        assert!(x >= 0 && y >= 0 && y + 150 <= 1040);
        assert_eq!(empty_spot(area, (260, 150), &[r(0, 0, 1920, 1040)], 16), None);
        assert_eq!(empty_spot(r(0, 0, 200, 100), (260, 150), &[], 16), None);
    }

    #[test]
    fn widgets_from_links_do_not_hide_each_other() {
        assert_eq!(free_spot((100, 100), &[], 32), (100, 100));
        assert_eq!(free_spot((100, 100), &[(102, 99), (131, 133), (600, 100)], 32), (164, 164));
        let all: Vec<_> = (0..8).map(|i| (100 + i * 32, 100 + i * 32)).collect();
        assert_eq!(free_spot((100, 100), &all, 32), (100, 100));
    }
}

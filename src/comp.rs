//! Drawing bounds through DirectComposition.
//!
//! Since Windows 11 24H2 the desktop window has no redirection bitmap, so a child window that is
//! drawn with UpdateLayeredWindow never shows. A DirectComposition visual does: each bound gets
//! one visual holding its picture (premultiplied BGRA, so its background can be see-through).
use std::cell::RefCell;
use std::collections::HashMap;

use bounds_core::frame::Pic;
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3};
use windows::Win32::UI::WindowsAndMessaging::SetTimer;

struct Comp {
    dev: IDCompositionDevice,
    ctx: ID3D11DeviceContext,
    d3d: ID3D11Device,
}

struct Win {
    _target: IDCompositionTarget,
    /// The whole bound (its strength is set here); the pictures hang under it.
    visual: IDCompositionVisual,
    body: IDCompositionVisual,
    fx: Option<IDCompositionEffectGroup>,
    surface: Option<IDCompositionSurface>,
    w: i32,
    h: i32,
    /// This bound's own strength (tab animations), times the whole-desktop fade.
    own: f32,
    /// A second picture kept at the bottom edge while a drop-down opens (its title bar).
    footer: Option<(IDCompositionVisual, IDCompositionSurface, i32, i32)>,
    /// The pieces of an overhang window (`pieces`), each with its picture and size.
    parts: Vec<(IDCompositionVisual, Option<(IDCompositionSurface, i32, i32)>)>,
}

thread_local! {
    static COMP: RefCell<Option<Option<Comp>>> = const { RefCell::new(None) };
    static WINS: RefCell<HashMap<isize, Win>> = RefCell::new(HashMap::new());
    static FADE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// Strengths set before a window's visual exists (a bound that is about to fade in).
    static EARLY: RefCell<HashMap<isize, f32>> = RefCell::new(HashMap::new());
    /// Bytes drawn since the driver last gave its memory back.
    static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The device has to be made again (the last try did not work, or a test asked for it).
    static REBUILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn make(kind: D3D_DRIVER_TYPE) -> Option<Comp> {
    unsafe {
        let mut d3d = None;
        let mut ctx = None;
        D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d3d), None, Some(&mut ctx)).ok()?;
        let (d3d, ctx): (ID3D11Device, ID3D11DeviceContext) = (d3d?, ctx?);
        let dxgi: IDXGIDevice = d3d.cast().ok()?;
        let dev: IDCompositionDevice = DCompositionCreateDevice(&dxgi).ok()?;
        Some(Comp { dev, ctx, d3d })
    }
}

fn with<R>(f: impl FnOnce(&Comp) -> Option<R>) -> Option<R> {
    COMP.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Some(make(D3D_DRIVER_TYPE_HARDWARE).or_else(|| make(D3D_DRIVER_TYPE_WARP)));
        }
        c.as_ref()?.as_ref().and_then(f)
    })
}

/// Can bounds be drawn this way here? (Sets the device up on first use.)
pub fn available() -> bool {
    std::env::var_os("BOUNDS_NO_DCOMP").is_none() && with(|_| Some(())).is_some()
}

/// Has the graphics device gone (driver updated or crashed, adapter taken away)? Everything made
/// with it is dead then, and nothing drawn shows until `reset` and a redraw.
pub fn lost() -> bool {
    if REBUILD.with(|r| r.get()) {
        return true;
    }
    COMP.with(|c| {
        let Ok(c) = c.try_borrow() else { return false };
        let Some(Some(c)) = c.as_ref() else { return false };
        unsafe { c.d3d.GetDeviceRemovedReason().is_err() || !c.dev.CheckDeviceState().is_ok_and(|ok| ok.as_bool()) }
    })
}

/// Bytes drawn that make it worth asking the driver for its memory back.
const MUCH: usize = 8 * 1024 * 1024;

/// Give back what the graphics driver keeps for drawing: tens of MB after the start, or after the look of
/// many bounds changed. It takes that again when it needs it (this and the next picture take half a
/// millisecond each). Asked for by `upload`, a little later.
pub fn trim() {
    DRAWN.with(|d| d.set(0));
    with(|c| unsafe {
        c.ctx.ClearState();
        c.ctx.Flush();
        c.d3d.cast::<IDXGIDevice3>().ok()?.Trim();
        Some(())
    });
}

/// Test aid: behave as if the device had gone.
pub fn pretend_lost() {
    REBUILD.with(|r| r.set(true));
}

/// Throw away the device and every visual and make a new device. The caller then draws every bound
/// again. False when none can be made yet (`lost` stays true, so this is tried again).
pub fn reset() -> bool {
    let old: Vec<(isize, Win)> = WINS.with(|m| m.borrow_mut().drain().collect());
    EARLY.with(|e| {
        // Each bound's own strength goes on to its new visual.
        for (key, win) in &old {
            if win.own < 1.0 {
                e.borrow_mut().insert(*key, win.own);
            }
        }
    });
    // A window can have only one target, so the old ones are let go of before new ones are made.
    drop(old);
    COMP.with(|c| {
        if let Some(Some(old)) = c.borrow_mut().take() {
            let _ = unsafe { old.dev.Commit() };
        }
    });
    let ok = with(|_| Some(())).is_some();
    if !ok {
        COMP.with(|c| *c.borrow_mut() = None);
    }
    REBUILD.with(|r| r.set(!ok));
    ok
}

/// Show `px` (w*h premultiplied BGRA pixels, top row first) as the window's picture.
pub fn show(hwnd: HWND, px: &[u32], w: i32, h: i32) -> bool {
    if w <= 0 || h <= 0 || px.len() < (w * h) as usize {
        return false;
    }
    with(|c| unsafe {
        let key = hwnd.0 as isize;
        set_up(c, hwnd)?;
        WINS.with(|m| {
            let mut m = m.borrow_mut();
            let win = m.get_mut(&key)?;
            if win.surface.is_none() || win.w != w || win.h != h {
                let s = c.dev.CreateSurface(w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED).ok()?;
                win.body.SetContent(&s).ok()?;
                win.surface = Some(s);
                win.w = w;
                win.h = h;
            }
            upload(c, win.surface.as_ref()?, px, w, h)
        })?;
        c.dev.Commit().ok()?;
        Some(())
    })
    .is_some()
}

/// Give a window its visuals if it has none yet.
fn set_up(c: &Comp, hwnd: HWND) -> Option<()> {
    unsafe {
        let key = hwnd.0 as isize;
        if WINS.with(|m| !m.borrow().contains_key(&key)) {
            let target = c.dev.CreateTargetForHwnd(hwnd, true).ok()?;
            let visual = c.dev.CreateVisual().ok()?;
            let body = c.dev.CreateVisual().ok()?;
            visual.AddVisual(&body, true, None::<&IDCompositionVisual>).ok()?;
            target.SetRoot(&visual).ok()?;
            let fx = c.dev.CreateEffectGroup().ok();
            let own = EARLY.with(|e| e.borrow_mut().remove(&key)).unwrap_or(1.0);
            if let Some(fx) = &fx {
                let _ = fx.SetOpacity2(FADE.with(|f| f.get()) * own);
                let _ = visual.SetEffect(fx);
            }
            WINS.with(|m| m.borrow_mut().insert(key, Win { _target: target, visual, body, fx, surface: None, w: 0, h: 0, own, footer: None, parts: vec![] }));
        }
        Some(())
    }
}

/// Several pictures in one window, laid over each other in order: `new` gives the ones that changed
/// (None takes one away). `arrange` puts them in place and on screen.
pub fn pieces(hwnd: HWND, count: usize, new: &[(usize, Option<Pic>)]) -> bool {
    with(|c| unsafe {
        set_up(c, hwnd)?;
        WINS.with(|m| {
            let mut m = m.borrow_mut();
            let win = m.get_mut(&(hwnd.0 as isize))?;
            while win.parts.len() < count {
                let v = c.dev.CreateVisual().ok()?;
                let last = win.parts.last().map(|p| &p.0).unwrap_or(&win.body);
                win.visual.AddVisual(&v, true, last).ok()?;
                win.parts.push((v, None));
            }
            for (i, pic) in new {
                let part = win.parts.get_mut(*i)?;
                let Some(p) = pic.as_ref().filter(|p| !p.is_empty()) else {
                    let _ = part.0.SetContent(None::<&windows::core::IUnknown>);
                    part.1 = None;
                    continue;
                };
                if !part.1.as_ref().is_some_and(|(_, w, h)| (*w, *h) == (p.w, p.h)) {
                    let s = c.dev.CreateSurface(p.w as u32, p.h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED).ok()?;
                    part.0.SetContent(&s).ok()?;
                    part.1 = Some((s, p.w, p.h));
                }
                upload(c, &part.1.as_ref()?.0, &p.px, p.w, p.h)?;
            }
            Some(())
        })
    })
    .is_some()
}

/// Place pieces: (which, x, y, first row to show, row to stop at).
pub fn arrange(hwnd: HWND, at: &[(usize, i32, i32, i32, i32)]) {
    with(|c| unsafe {
        WINS.with(|m| {
            let m = m.borrow();
            let win = m.get(&(hwnd.0 as isize))?;
            for (i, x, y, from, to) in at {
                let Some((v, Some((_, w, _)))) = win.parts.get(*i) else { continue };
                let clip = c.dev.CreateRectangleClip().ok()?;
                let _ = clip.SetLeft2(0.0);
                let _ = clip.SetTop2(*from as f32);
                let _ = clip.SetRight2(*w as f32);
                let _ = clip.SetBottom2(*to as f32);
                let _ = v.SetOffsetX2(*x as f32);
                let _ = v.SetOffsetY2(*y as f32);
                let _ = v.SetClip(&clip);
            }
            Some(())
        });
        c.dev.Commit().ok()
    });
}

unsafe fn upload(c: &Comp, s: &IDCompositionSurface, px: &[u32], w: i32, h: i32) -> Option<()> {
    unsafe {
        let mut off = POINT::default();
        let tex: ID3D11Texture2D = s.BeginDraw(None, &mut off).ok()?;
        let bx = D3D11_BOX { left: off.x as u32, top: off.y as u32, front: 0, right: (off.x + w) as u32, bottom: (off.y + h) as u32, back: 1 };
        c.ctx.UpdateSubresource(&tex, 0, Some(&bx), px.as_ptr() as *const _, (w * 4) as u32, 0);
        let _ = s.EndDraw();
        let was = DRAWN.with(|d| d.replace(d.get().saturating_add(px.len() * 4)));
        if was < MUCH && was + px.len() * 4 >= MUCH {
            let ctl = crate::CTL.with(|c| c.get());
            if !ctl.0.is_null() {
                SetTimer(Some(ctl), crate::T_TRIM, 5000, None);
            } else {
                DRAWN.with(|d| d.set(was));
            }
        }
        Some(())
    }
}

// Opening and closing a rolled-up bound: the picture is drawn once at the full open size, and while the
// window grows or shrinks over it only a clip moves. Nothing is redrawn during the motion, so the edge
// can never be seen waiting for its picture.

/// Give (or replace) the title bar that stays on the bottom edge of an opening drop-down. Shown from the
/// next `reveal`.
pub fn footer(hwnd: HWND, px: &[u32], w: i32, h: i32) {
    if w <= 0 || h <= 0 || px.len() < (w * h) as usize {
        return;
    }
    with(|c| unsafe {
        WINS.with(|m| {
            let mut m = m.borrow_mut();
            let win = m.get_mut(&(hwnd.0 as isize))?;
            if !win.footer.as_ref().is_some_and(|(_, _, fw, fh)| (*fw, *fh) == (w, h)) {
                drop_footer(win);
                let v = c.dev.CreateVisual().ok()?;
                let s = c.dev.CreateSurface(w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED).ok()?;
                v.SetContent(&s).ok()?;
                win.visual.AddVisual(&v, true, &win.body).ok()?;
                win.footer = Some((v, s, w, h));
            }
            upload(c, &win.footer.as_ref()?.1, px, w, h)
        })
    });
}

fn drop_footer(win: &mut Win) {
    if let Some((v, ..)) = win.footer.take() {
        unsafe {
            let _ = win.visual.RemoveVisual(&v);
        }
    }
}

/// Show the picture down to `h` pixels of a `w` wide window, with `radius` bottom corners (a footer, if
/// one was given, sits on the bottom edge instead). `now` puts it on screen at once; otherwise it goes
/// with the next picture shown.
pub fn reveal(hwnd: HWND, w: i32, h: i32, radius: i32, now: bool) {
    with(|c| unsafe {
        WINS.with(|m| {
            let m = m.borrow();
            let win = m.get(&(hwnd.0 as isize))?;
            let clip = c.dev.CreateRectangleClip().ok()?;
            let (bottom, round) = match &win.footer {
                Some((v, _, _, fh)) => {
                    let _ = v.SetOffsetY2((h - fh) as f32);
                    (h - fh, 0)
                }
                None => (h, radius),
            };
            let _ = clip.SetLeft2(0.0);
            let _ = clip.SetTop2(0.0);
            let _ = clip.SetRight2(w as f32);
            let _ = clip.SetBottom2(bottom as f32);
            let r = round as f32;
            let _ = clip.SetBottomLeftRadiusX2(r);
            let _ = clip.SetBottomLeftRadiusY2(r);
            let _ = clip.SetBottomRightRadiusX2(r);
            let _ = clip.SetBottomRightRadiusY2(r);
            win.body.SetClip(&clip).ok()
        });
        if now { c.dev.Commit().ok() } else { Some(()) }
    });
}

/// Back to showing the picture as it is (takes effect with the next picture shown).
pub fn unreveal(hwnd: HWND) {
    WINS.with(|m| {
        if let Some(win) = m.borrow_mut().get_mut(&(hwnd.0 as isize)) {
            unsafe {
                let _ = win.body.SetClip(None::<&IDCompositionClip>);
            }
            drop_footer(win);
        }
    });
}

/// Forget a window (it is being destroyed).
pub fn drop_window(hwnd: HWND) {
    let gone = WINS.with(|m| m.borrow_mut().remove(&(hwnd.0 as isize)));
    if gone.is_some() {
        with(|c| unsafe { c.dev.Commit().ok() });
    }
}

/// Fade every bound (quick-hide), 0 to 1.
pub fn fade(v: f32) {
    FADE.with(|f| f.set(v));
    with(|c| unsafe {
        WINS.with(|m| {
            for w in m.borrow().values() {
                if let Some(fx) = &w.fx {
                    let _ = fx.SetOpacity2(v * w.own);
                }
            }
        });
        c.dev.Commit().ok()
    });
}

/// One window's own strength, 0 to 1 (kept until changed again).
pub fn set_opacity(hwnd: HWND, v: f32) {
    let g = FADE.with(|f| f.get());
    with(|c| unsafe {
        WINS.with(|m| {
            if let Some(w) = m.borrow_mut().get_mut(&(hwnd.0 as isize)) {
                w.own = v;
                if let Some(fx) = &w.fx {
                    let _ = fx.SetOpacity2(g * v);
                }
            } else {
                EARLY.with(|e| e.borrow_mut().insert(hwnd.0 as isize, v));
            }
        });
        c.dev.Commit().ok()
    });
}

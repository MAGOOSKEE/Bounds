//! Drawing bounds through DirectComposition.
//!
//! Since Windows 11 24H2 the desktop window has no redirection bitmap, so a child window that is
//! drawn with UpdateLayeredWindow never shows. A DirectComposition visual does: each bound gets
//! one visual holding its picture (premultiplied BGRA, so its background can be see-through).
use std::cell::RefCell;
use std::collections::HashMap;

use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;

struct Comp {
    dev: IDCompositionDevice,
    ctx: ID3D11DeviceContext,
    _d3d: ID3D11Device,
}

struct Win {
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    fx: Option<IDCompositionEffectGroup>,
    surface: Option<IDCompositionSurface>,
    w: i32,
    h: i32,
    /// This bound's own strength (tab animations), times the whole-desktop fade.
    own: f32,
}

thread_local! {
    static COMP: RefCell<Option<Option<Comp>>> = const { RefCell::new(None) };
    static WINS: RefCell<HashMap<isize, Win>> = RefCell::new(HashMap::new());
    static FADE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// Strengths set before a window's visual exists (a bound that is about to fade in).
    static EARLY: RefCell<HashMap<isize, f32>> = RefCell::new(HashMap::new());
}

fn make(kind: D3D_DRIVER_TYPE) -> Option<Comp> {
    unsafe {
        let mut d3d = None;
        let mut ctx = None;
        D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d3d), None, Some(&mut ctx)).ok()?;
        let (d3d, ctx): (ID3D11Device, ID3D11DeviceContext) = (d3d?, ctx?);
        let dxgi: IDXGIDevice = d3d.cast().ok()?;
        let dev: IDCompositionDevice = DCompositionCreateDevice(&dxgi).ok()?;
        Some(Comp { dev, ctx, _d3d: d3d })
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

/// Show `px` (w*h premultiplied BGRA pixels, top row first) as the window's picture.
pub fn show(hwnd: HWND, px: &[u32], w: i32, h: i32) -> bool {
    if w <= 0 || h <= 0 || px.len() < (w * h) as usize {
        return false;
    }
    with(|c| unsafe {
        let key = hwnd.0 as isize;
        let fresh = WINS.with(|m| !m.borrow().contains_key(&key));
        if fresh {
            let target = c.dev.CreateTargetForHwnd(hwnd, true).ok()?;
            let visual = c.dev.CreateVisual().ok()?;
            target.SetRoot(&visual).ok()?;
            let fx = c.dev.CreateEffectGroup().ok();
            let own = EARLY.with(|e| e.borrow_mut().remove(&key)).unwrap_or(1.0);
            if let Some(fx) = &fx {
                let _ = fx.SetOpacity2(FADE.with(|f| f.get()) * own);
                let _ = visual.SetEffect(fx);
            }
            WINS.with(|m| m.borrow_mut().insert(key, Win { _target: target, visual, fx, surface: None, w: 0, h: 0, own }));
        }
        WINS.with(|m| {
            let mut m = m.borrow_mut();
            let win = m.get_mut(&key)?;
            if win.surface.is_none() || win.w != w || win.h != h {
                let s = c.dev.CreateSurface(w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED).ok()?;
                win.visual.SetContent(&s).ok()?;
                win.surface = Some(s);
                win.w = w;
                win.h = h;
            }
            let s = win.surface.as_ref()?;
            let mut off = POINT::default();
            let tex: ID3D11Texture2D = s.BeginDraw(None, &mut off).ok()?;
            let bx = D3D11_BOX { left: off.x as u32, top: off.y as u32, front: 0, right: (off.x + w) as u32, bottom: (off.y + h) as u32, back: 1 };
            c.ctx.UpdateSubresource(&tex, 0, Some(&bx), px.as_ptr() as *const _, (w * 4) as u32, 0);
            let _ = s.EndDraw();
            Some(())
        })?;
        c.dev.Commit().ok()?;
        Some(())
    })
    .is_some()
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

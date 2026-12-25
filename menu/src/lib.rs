//! "Configure Bounds" in the desktop's right-click menu, for the Microsoft Store package.
//!
//! The package's manifest names this library, and Windows runs it in a process of its own (not in Explorer). It
//! shows the entry on the desktop only, and only while the user has switched it on in Bounds' settings, which keep the
//! choice in a small file.
#![cfg(windows)]
// (The linker says that exports of a library like this should be "private", which Rust has no way to ask for.)
#![allow(linker_messages)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{implement, Error, Interface, Ref, Result, BOOL, GUID, HRESULT, HSTRING, IUnknown, PWSTR};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{CoAllowSetForegroundWindow, CoCreateInstance, CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl, IServiceProvider, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl};
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, FOLDERID_Desktop, IApplicationActivationManager, IEnumExplorerCommand, IExplorerCommand, IExplorerCommand_Impl, IFolderView, IShellItem, IShellItemArray,
    SHGetKnownFolderPath, SHStrDupW, AO_NONE, ECF_DEFAULT, ECS_ENABLED, ECS_HIDDEN, KF_FLAG_DEFAULT, SIGDN_DESKTOPABSOLUTEPARSING,
};

/// The entry: the manifest puts it on the background of folders, and the desktop is one.
const ENTRY: GUID = GUID::from_u128(0x02681BCF_39F0_46B2_96C9_2456FE52F537);

const TITLE: &str = "Configure Bounds";

/// Objects in use: Windows may unload the library when there are none (else an update of the package would wait for it).
static IN_USE: AtomicU32 = AtomicU32::new(0);

struct Counted;

impl Counted {
    fn new() -> Self {
        IN_USE.fetch_add(1, Ordering::Relaxed);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        IN_USE.fetch_sub(1, Ordering::Relaxed);
    }
}

#[implement(IExplorerCommand, IObjectWithSite)]
struct Entry {
    /// The view the menu belongs to, from Windows.
    site: std::cell::RefCell<Option<IUnknown>>,
    _counted: Counted,
}

/// Has the user switched the entry on? Bounds writes the file (`integration::set_desktop_entry`).
fn switched_on() -> bool {
    let Some(data) = std::env::var_os("APPDATA") else { return false };
    std::fs::read_to_string(std::path::Path::new(&data).join("Bounds").join("desktop-menu.txt")).is_ok_and(|t| t.trim() == "1")
}

/// Text that Windows made, freed here.
fn owned(p: Result<PWSTR>) -> Option<String> {
    let p = p.ok()?;
    let text = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    text
}

fn path_of(item: &IShellItem) -> Option<String> {
    owned(unsafe { item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) })
}

/// The folder that was right-clicked: Windows names it, or leaves it to be asked of the view (`site`).
fn clicked(items: Option<&IShellItemArray>, site: Option<&IUnknown>) -> Option<String> {
    unsafe {
        if let Some(first) = items.and_then(|i| i.GetItemAt(0).ok()) {
            return path_of(&first);
        }
        let view: IFolderView = site?.cast::<IServiceProvider>().ok()?.QueryService(&IFolderView::IID).ok()?;
        path_of(&view.GetFolder::<IShellItem>().ok()?)
    }
}

/// The entry belongs to the desktop. (If Windows does not say where the click was, better there than missing.)
fn belongs(clicked: Option<&str>, desktop: Option<&str>) -> bool {
    match (clicked, desktop) {
        (Some(c), Some(d)) => c.to_lowercase() == d.to_lowercase(),
        _ => true,
    }
}

/// The package's folder and the id that starts its app, as Windows knows them.
fn package() -> Option<(String, String)> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackagePath(length: *mut u32, path: *mut u16) -> i32;
        fn GetCurrentPackageFamilyName(length: *mut u32, name: *mut u16) -> i32;
    }
    let text = |f: unsafe extern "system" fn(*mut u32, *mut u16) -> i32| {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        // (The length counts the closing zero.)
        (unsafe { f(&mut len, buf.as_mut_ptr()) } == 0).then(|| String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]))
    };
    Some((text(GetCurrentPackagePath)?, format!("{}!Bounds", text(GetCurrentPackageFamilyName)?)))
}

impl IExplorerCommand_Impl for Entry_Impl {
    fn GetTitle(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        unsafe { SHStrDupW(&HSTRING::from(TITLE)) }
    }

    fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        let (folder, _) = package().ok_or(E_FAIL)?;
        unsafe { SHStrDupW(&HSTRING::from(format!("{folder}\\bounds.exe,0"))) }
    }

    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(ENTRY)
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
        let show = switched_on() && {
            let site = self.site.borrow().clone();
            let desktop = owned(unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) });
            belongs(clicked(items.as_ref(), site.as_ref()).as_deref(), desktop.as_deref())
        };
        Ok(if show { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32)
    }

    fn Invoke(&self, _: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
        let (_, app) = package().ok_or(E_FAIL)?;
        unsafe {
            let start: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            let _ = CoAllowSetForegroundWindow(&start, None);
            // Bounds opens its settings window for this, whether it is running or not.
            start.ActivateApplication(&HSTRING::from(app), &HSTRING::from("--config"), AO_NONE)?;
        }
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}

impl IObjectWithSite_Impl for Entry_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
        *self.site.borrow_mut() = site.cloned();
        Ok(())
    }

    fn GetSite(&self, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        match self.site.borrow().as_ref() {
            Some(s) => unsafe { s.query(iid, out).ok() },
            None => Err(E_FAIL.into()),
        }
    }
}

#[implement(IClassFactory)]
struct Factory {
    _counted: Counted,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(Error::from(CLASS_E_NOAGGREGATION));
        }
        let entry: IExplorerCommand = Entry { site: Default::default(), _counted: Counted::new() }.into();
        unsafe { entry.query(iid, out).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            IN_USE.fetch_add(1, Ordering::Relaxed);
        } else {
            IN_USE.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

/// # Safety
/// Called by Windows, with pointers it owns.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe {
        *out = std::ptr::null_mut();
        if *class != ENTRY {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory { _counted: Counted::new() }.into();
        factory.query(iid, out)
    }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if IN_USE.load(Ordering::Relaxed) == 0 { S_OK } else { S_FALSE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_names_this_entry() {
        let manifest = include_str!("../../msix/AppxManifest.xml.in");
        assert_eq!(manifest.matches(&format!("{ENTRY:?}")).count(), 2, "once as a class, once as an entry");
        assert_eq!(manifest.matches("Clsid=").count(), 1, "Windows puts two entries in a submenu");
    }

    #[test]
    fn it_shows_on_the_desktop_and_not_in_folders() {
        let desktop = Some("C:\\Users\\VM\\Desktop");
        assert!(belongs(Some("c:\\users\\vm\\desktop"), desktop));
        assert!(!belongs(Some("C:\\Users\\VM\\Documents"), desktop));
        assert!(!belongs(Some("C:\\Users\\VM\\Desktop\\Work"), desktop));
        assert!(belongs(None, desktop), "Windows did not say where");
    }

    #[test]
    fn windows_can_make_an_entry_and_let_go_of_it() {
        unsafe {
            let mut out = std::ptr::null_mut();
            assert_eq!(DllGetClassObject(&GUID::zeroed(), &IClassFactory::IID, &mut out), CLASS_E_CLASSNOTAVAILABLE);
            assert_eq!(DllGetClassObject(&ENTRY, &IClassFactory::IID, &mut out), S_OK);
            let factory = IClassFactory::from_raw(out);
            let entry: IExplorerCommand = factory.CreateInstance(None).unwrap();
            let title = entry.GetTitle(None).unwrap();
            assert_eq!(title.to_string().unwrap(), TITLE);
            CoTaskMemFree(Some(title.0 as *const c_void));
            assert_eq!(entry.GetCanonicalName().unwrap(), ENTRY);
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            drop((entry, factory));
            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }
}

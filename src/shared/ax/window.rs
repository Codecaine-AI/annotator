//! One app's Accessibility windows on macOS: which of them is the window server's window
//! (`AppWindows`, for `walk::find_window`), a window's place and size, and turning an Electron
//! app's tree on and back off (`AXManualAccessibility`).

use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::string::{CFString, CFStringRef};

use super::tree::{AxElement, MacTree, Owned, attribute};
use super::walk::Windows;
use crate::shared::privacy::Tree;

pub(crate) const AX_VALUE_CG_POINT: u32 = 1;
pub(crate) const AX_VALUE_CG_SIZE: u32 = 2;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementSetAttributeValue(
        element: AxElement,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut std::ffi::c_void) -> bool;
    fn AXValueGetTypeID() -> usize;
    /// Private, and what window managers use: the window server's id (`CGWindowID`) of an
    /// Accessibility window. An error for an element that is no window, and for the apps
    /// that give none.
    fn _AXUIElementGetWindow(element: AxElement, id: *mut u32) -> i32;
}

/// A point or size attribute (`AXPosition`, `AXSize`) as two numbers.
pub(crate) fn pair(element: &Owned, name: &'static str, kind: u32) -> Option<[f64; 2]> {
    let value = attribute(element.0, name)?;
    if unsafe { core_foundation::base::CFGetTypeID(value.0) } != unsafe { AXValueGetTypeID() } {
        return None;
    }
    let mut out = [0.0_f64; 2];
    unsafe { AXValueGetValue(value.0, kind, out.as_mut_ptr().cast()) }.then_some(out)
}

/// An app's Accessibility windows (`find_window`): each gives the window server's id it
/// is known by, which is how a captured window finds its Accessibility element.
pub(crate) struct AppWindows<'a> {
    pub tree: &'a MacTree,
    pub app: &'a Owned,
}

impl Windows for AppWindows<'_> {
    type Window = Owned;

    fn windows(&self) -> Vec<Owned> {
        self.tree.elements(self.app, "AXWindows")
    }

    fn id(&self, window: &Owned) -> Option<u32> {
        window_id(window)
    }

    fn pair(&self, window: &Owned, attribute: &'static str) -> Option<[f64; 2]> {
        let kind = if attribute == "AXPosition" {
            AX_VALUE_CG_POINT
        } else {
            AX_VALUE_CG_SIZE
        };
        pair(window, attribute, kind)
    }

    fn title(&self, window: &Owned) -> Option<String> {
        self.tree.string(window, "AXTitle")
    }
}

pub(crate) fn is_electron(pid: i32) -> bool {
    use objc2_app_kit::NSRunningApplication;
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.bundleURL())
        .and_then(|url| url.path())
        .is_some_and(|path| {
            std::path::Path::new(&path.to_string())
                .join("Contents/Frameworks/Electron Framework.framework")
                .exists()
        })
}

pub(crate) fn set_manual_accessibility(app: AxElement, on: bool) {
    let key = CFString::from_static_string("AXManualAccessibility");
    let value = if on {
        CFBoolean::true_value()
    } else {
        CFBoolean::false_value()
    };
    unsafe { AXUIElementSetAttributeValue(app, key.as_concrete_TypeRef(), value.as_CFTypeRef()) };
}

/// The window server's id (`CGWindowID`) of an Accessibility window, when the app gives it.
pub(crate) fn window_id(window: &Owned) -> Option<u32> {
    let mut id = 0_u32;
    let error = unsafe { _AXUIElementGetWindow(window.0, &mut id) };
    (error == 0 && id != 0).then_some(id)
}

/// An Electron app's `AXManualAccessibility`, when it gives one.
pub(crate) fn manual_accessibility(app: &Owned) -> Option<bool> {
    let value = attribute(app.0, "AXManualAccessibility")?;
    unsafe { CFType::wrap_under_get_rule(value.0) }
        .downcast::<CFBoolean>()
        .map(bool::from)
}

/// How long an Electron app gets to build its tree once it is turned on.
const ELECTRON_WAKE: std::time::Duration = std::time::Duration::from_millis(400);

/// Turns an Electron app's tree on for one read when it was off, and off again when dropped, so
/// the app is left as it was found. Any other app is not touched.
pub(crate) struct ElectronSwitch<'a> {
    app: &'a Owned,
    set: bool,
}

impl<'a> ElectronSwitch<'a> {
    pub(crate) fn on(pid: i32, app: &'a Owned) -> Self {
        let set = objc2::rc::autoreleasepool(|_| is_electron(pid))
            && manual_accessibility(app) == Some(false);
        if set {
            set_manual_accessibility(app.0, true);
            std::thread::sleep(ELECTRON_WAKE);
        }
        Self { app, set }
    }
}

impl Drop for ElectronSwitch<'_> {
    fn drop(&mut self) {
        if self.set {
            set_manual_accessibility(self.app.0, false);
        }
    }
}

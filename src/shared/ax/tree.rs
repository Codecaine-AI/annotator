//! The Accessibility tree as Parley reads it on macOS: an owned CoreFoundation value, one
//! attribute read, and `MacTree`, the real `privacy::Tree`. Annotate's click and mark lookups
//! (`crate::ax`), its app shots (`crate::appshot`) and Capture's window read all ask through it.

use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;

use crate::shared::privacy::{ReadFailed, Tree};

pub(crate) type AxElement = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    pub(crate) fn AXUIElementCreateSystemWide() -> AxElement;
    pub(crate) fn AXUIElementCreateApplication(pid: i32) -> AxElement;
    pub(crate) fn AXUIElementCopyElementAtPosition(
        element: AxElement,
        x: f32,
        y: f32,
        out: *mut AxElement,
    ) -> i32;
    pub(crate) fn AXUIElementCopyAttributeValue(
        element: AxElement,
        attribute: CFStringRef,
        out: *mut CFTypeRef,
    ) -> i32;
    pub(crate) fn AXUIElementSetMessagingTimeout(element: AxElement, seconds: f32) -> i32;
    pub(crate) fn AXUIElementGetPid(element: AxElement, pid: *mut i32) -> i32;
    pub(crate) fn AXUIElementGetTypeID() -> usize;
}

/// Owns a CoreFoundation value returned under the create rule.
pub(crate) struct Owned(pub(crate) CFTypeRef);

impl Clone for Owned {
    fn clone(&self) -> Self {
        if !self.0.is_null() {
            unsafe { core_foundation::base::CFRetain(self.0) };
        }
        Self(self.0)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { core_foundation::base::CFRelease(self.0) };
        }
    }
}

pub(crate) fn attribute(element: AxElement, name: &'static str) -> Option<Owned> {
    read_attribute(element, name).ok().flatten()
}

/// `attribute`, with `Err` for any answer but a value, `kAXErrorNoValue` and
/// `kAXErrorAttributeUnsupported` (a timeout is `kAXErrorCannotComplete`).
pub(crate) fn read_attribute(
    element: AxElement,
    name: &'static str,
) -> Result<Option<Owned>, ReadFailed> {
    let key = CFString::from_static_string(name);
    let mut out: CFTypeRef = std::ptr::null();
    let status =
        unsafe { AXUIElementCopyAttributeValue(element, key.as_concrete_TypeRef(), &raw mut out) };
    match status {
        0 => Ok((!out.is_null()).then_some(Owned(out))),
        -25212 | -25205 => Ok(None),
        _ => Err(ReadFailed),
    }
}

pub(crate) fn string_attribute(
    element: AxElement,
    name: &'static str,
) -> Result<Option<String>, ReadFailed> {
    Ok(read_attribute(element, name)?.and_then(|value| {
        unsafe { CFType::wrap_under_get_rule(value.0) }
            .downcast::<CFString>()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
    }))
}

pub(crate) fn element_attribute(element: AxElement, name: &'static str) -> Option<Owned> {
    let value = attribute(element, name)?;
    let is_element =
        unsafe { core_foundation::base::CFGetTypeID(value.0) } == unsafe { AXUIElementGetTypeID() };
    is_element.then_some(value)
}

/// The real Accessibility tree. Every element it hands out gives up on a message after
/// `timeout_s`, so an app that hangs costs one timeout per read, never the caller's thread.
pub(crate) struct MacTree {
    pub timeout_s: f32,
}

impl MacTree {
    /// `element` with this tree's timeout set, ready to be asked.
    pub(crate) fn adopt(&self, element: Owned) -> Owned {
        unsafe { AXUIElementSetMessagingTimeout(element.0, self.timeout_s) };
        element
    }
}

impl Tree for MacTree {
    type Element = Owned;

    fn string(&self, element: &Owned, attribute: &'static str) -> Option<String> {
        string_attribute(element.0, attribute).ok().flatten()
    }

    fn try_string(
        &self,
        element: &Owned,
        attribute: &'static str,
    ) -> Result<Option<String>, ReadFailed> {
        string_attribute(element.0, attribute)
    }

    fn url(&self, element: &Owned, name: &'static str) -> Option<String> {
        use core_foundation::url::CFURL;
        let value = attribute(element.0, name)?;
        let value = unsafe { CFType::wrap_under_get_rule(value.0) };
        if let Some(url) = value.downcast::<CFURL>() {
            return Some(url.get_string().to_string()).filter(|s| !s.trim().is_empty());
        }
        value
            .downcast::<CFString>()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
    }

    fn element(&self, element: &Owned, attribute: &'static str) -> Option<Owned> {
        element_attribute(element.0, attribute).map(|found| self.adopt(found))
    }

    fn boolean(&self, element: &Owned, name: &'static str) -> Option<bool> {
        use core_foundation::boolean::CFBoolean;
        let value = attribute(element.0, name)?;
        unsafe { CFType::wrap_under_get_rule(value.0) }
            .downcast::<CFBoolean>()
            .map(bool::from)
    }

    fn children(&self, element: &Owned) -> Vec<Owned> {
        self.elements(element, "AXChildren")
    }

    fn try_children(&self, element: &Owned) -> Result<Vec<Owned>, ReadFailed> {
        self.try_elements(element, "AXChildren")
    }

    fn key(&self, element: &Owned) -> u64 {
        unsafe { core_foundation::base::CFHash(element.0) as u64 }
    }
}

impl MacTree {
    /// The elements of a list attribute (`AXChildren`, `AXWindows`); none when the read fails.
    pub(crate) fn elements(&self, element: &Owned, name: &'static str) -> Vec<Owned> {
        self.try_elements(element, name).unwrap_or_default()
    }

    /// `elements`, with `Err` when the read failed rather than found no list.
    pub(crate) fn try_elements(
        &self,
        element: &Owned,
        name: &'static str,
    ) -> Result<Vec<Owned>, ReadFailed> {
        use core_foundation::array::{CFArray, CFArrayRef};
        let Some(value) = read_attribute(element.0, name)? else {
            return Ok(Vec::new());
        };
        if unsafe { core_foundation::base::CFGetTypeID(value.0) } != CFArray::<CFType>::type_id() {
            return Ok(Vec::new());
        }
        let array: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(value.0 as CFArrayRef) };
        let element_type = unsafe { AXUIElementGetTypeID() };
        Ok(array
            .iter()
            .filter(|child| child.type_of() == element_type)
            .map(|child| {
                let child = child.as_CFTypeRef();
                unsafe { core_foundation::base::CFRetain(child) };
                self.adopt(Owned(child))
            })
            .collect())
    }
}

pub(crate) fn pid_of(element: AxElement) -> Option<i32> {
    let mut pid = 0;
    (unsafe { AXUIElementGetPid(element, &raw mut pid) } == 0).then_some(pid)
}

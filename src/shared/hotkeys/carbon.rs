//! The Carbon side of the hotkey registry: one event handler for every Parley hotkey, and the
//! registered hotkeys, replaced as a set.

use std::ffi::c_void;
use std::ptr;
use std::sync::{Mutex, Once};

use super::{Registration, pressed};
use crate::shared::log::parley_log;

// Carbon HIToolbox global hotkey constants (requires zero TCC permissions).
const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const HOTKEY_SIG: u32 = u32::from_be_bytes(*b"SCRW");

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn GetEventDispatcherTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        num_types: usize,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        hot_key_code: u32,
        hot_key_modifiers: u32,
        hot_key_id: EventHotKeyID,
        target: *mut c_void,
        options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;
}

/// The registered hotkeys' refs, so a change can replace all of them.
static REFS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

unsafe extern "C" fn carbon_hotkey_handler(
    _next_handler: *mut c_void,
    event: *mut c_void,
    _user_data: *mut c_void,
) -> i32 {
    if event.is_null() {
        return -1;
    }
    let mut hotkey_id = EventHotKeyID {
        signature: 0,
        id: 0,
    };
    let status = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            ptr::null_mut(),
            (&raw mut hotkey_id).cast(),
        )
    };
    let sig = hotkey_id.signature;
    let id = hotkey_id.id;
    parley_log(format!(
        "carbon_hotkey_handler GetEventParameter status={status} sig={sig:#x} id={id}"
    ));
    if status == 0 && sig == HOTKEY_SIG {
        pressed(id);
    }
    0
}

/// Installs the handler on both `GetEventDispatcherTarget()` and `GetApplicationEventTarget()`,
/// once.
pub(super) fn install_handler() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        unsafe {
            let dispatcher = GetEventDispatcherTarget();
            let app_target = GetApplicationEventTarget();
            for (name, target) in [("dispatcher", dispatcher), ("app_target", app_target)] {
                if target.is_null() || (name == "app_target" && target == dispatcher) {
                    continue;
                }
                let mut handler_ref: *mut c_void = ptr::null_mut();
                let rc = InstallEventHandler(
                    target,
                    carbon_hotkey_handler,
                    1,
                    &raw const spec,
                    ptr::null_mut(),
                    &raw mut handler_ref,
                );
                parley_log(format!(
                    "InstallEventHandler({name}) -> rc={rc} handler_ref={handler_ref:p}"
                ));
            }
        }
    });
}

fn hotkey_target() -> *mut c_void {
    unsafe {
        let a = GetApplicationEventTarget();
        if a.is_null() {
            GetEventDispatcherTarget()
        } else {
            a
        }
    }
}

/// Unregisters every hotkey, then registers `wanted`. Returns the ones macOS refused.
pub(super) fn register_all(wanted: &[Registration]) -> Vec<Registration> {
    let mut refs = REFS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for r in refs.drain(..) {
        unsafe { UnregisterEventHotKey(r as *mut c_void) };
    }
    let target = hotkey_target();
    let mut refused = Vec::new();
    for registration in wanted {
        let mut r: *mut c_void = ptr::null_mut();
        let rc = unsafe {
            RegisterEventHotKey(
                registration.code,
                registration.mods,
                EventHotKeyID {
                    signature: HOTKEY_SIG,
                    id: registration.id,
                },
                target,
                0,
                &raw mut r,
            )
        };
        parley_log(format!(
            "RegisterEventHotKey({:?} id={}, code={}, mods={}) -> rc={rc} ref={r:p}",
            registration.kind, registration.id, registration.code, registration.mods
        ));
        if rc == 0 && !r.is_null() {
            refs.push(r as usize);
        } else {
            refused.push(*registration);
        }
    }
    refused
}

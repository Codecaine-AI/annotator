//! Putting the words into the focused field, as Transcriber did:
//!
//! 1. A password field, a field that could be one (its role or subrole cannot be read), a field
//!    with protected content, or a password manager in front: nothing is written or pasted.
//! 2. A native text field or text area whose selected text can be set, and whose parents lead
//!    to its window with no web area on the way: the words replace the selection by an
//!    Accessibility write. A field whose parents cannot be followed counts as web.
//! 3. Any other field (a web page, an Electron app such as T3 Code): a paste, as Transcriber
//!    does it: the app's own Edit > Paste menu item, else ⌘V posted to the app.
//! 4. No focused element: the words are left on the clipboard.
//!
//! No result code is trusted: an Electron editor can answer a write with success and change
//! nothing. Each write and each paste is confirmed by the caret (`Caret`, `confirms`): after
//! it, the caret sits just past the words. Only the caret is read, never the field's text. A
//! paste that is not confirmed leaves the words on the clipboard.
//!
//! The write goes to the element that was checked, not to whatever has focus by then. A paste
//! can only go to the focus, so the focus is read again first (`Recheck`).

use crate::shared::privacy::{self, ReadFailed};

/// The focused element as Accessibility gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub role: Result<Option<String>, ReadFailed>,
    pub subrole: Result<Option<String>, ReadFailed>,
    /// `AXProtectedContent`.
    pub protected: bool,
    /// An `AXWebArea` is above it (a web page's or an Electron app's field), or its parents
    /// could not be followed to its window: it is not known to be native.
    pub web: bool,
    /// `AXSelectedText` can be set.
    pub settable: bool,
    /// The app it belongs to.
    pub bundle_id: Option<String>,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            role: Ok(None),
            subrole: Ok(None),
            protected: false,
            web: false,
            settable: false,
            bundle_id: None,
        }
    }
}

/// How the words go in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Accessibility,
    Paste,
    /// No field has focus: the words stay on the clipboard.
    Clipboard,
    /// A password field or a password manager: the words go nowhere.
    Refuse,
}

/// Native editable roles whose selection an Accessibility write replaces reliably.
const NATIVE_TEXT: [&str; 3] = ["AXTextField", "AXTextArea", "AXComboBox"];

pub fn plan(field: &Field) -> Plan {
    if privacy::is_sensitive_app(field.bundle_id.as_deref())
        || field.protected
        || privacy::unsure_secure(&field.role, &field.subrole)
    {
        return Plan::Refuse;
    }
    let role = field.role.clone().ok().flatten().unwrap_or_default();
    let subrole = field.subrole.clone().ok().flatten().unwrap_or_default();
    if privacy::is_secure(&role, &subrole) {
        return Plan::Refuse;
    }
    if role.is_empty() {
        return Plan::Clipboard;
    }
    if field.settable && !field.web && NATIVE_TEXT.contains(&role.as_str()) {
        Plan::Accessibility
    } else {
        Plan::Paste
    }
}

/// What a paste may do, given the element checked before (`checked`) and the focus now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recheck {
    /// The same element still has focus and is still no password field.
    Paste,
    /// The focus moved to another field or to nothing: no paste, the words stay on the clipboard.
    Moved,
    /// The focus is now on a password field or a password manager: the words go nowhere.
    Refuse,
}

/// `checked` is the element the plan was made for; `now` the focused element and its field now.
pub fn recheck<E>(checked: &E, now: Option<(&E, &Field)>, same: impl Fn(&E, &E) -> bool) -> Recheck {
    match now {
        Some((_, field)) if plan(field) == Plan::Refuse => Recheck::Refuse,
        Some((element, _)) if same(checked, element) => Recheck::Paste,
        _ => Recheck::Moved,
    }
}

/// The selection as Accessibility counts it (`AXSelectedTextRange`, UTF-16 units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub location: usize,
    pub length: usize,
}

/// What the caret says of words just written over the selection `before`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// The caret sits just past the words: they went in.
    Confirmed,
    /// The caret has not moved: nothing went in (yet).
    Unchanged,
    /// The caret moved elsewhere, or cannot be read: whether they went in is unknown.
    Unknown,
}

/// As Transcriber confirms: the caret is a bare caret just past where the words began.
pub fn confirms(before: Caret, now: Option<Caret>, text: &str) -> Seen {
    match now {
        Some(now)
            if now.length == 0 && now.location == before.location + text.encode_utf16().count() =>
        {
            Seen::Confirmed
        }
        Some(now) if now == before => Seen::Unchanged,
        _ => Seen::Unknown,
    }
}

/// How many times, and how far apart, the caret is read after a write or a paste: about 700
/// ms in all, as Transcriber waits.
pub const CONFIRM_TRIES: usize = 8;
pub const CONFIRM_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// What the clipboard held: each item's types and bytes.
pub type Snapshot = Vec<Vec<(String, Vec<u8>)>>;

/// The clipboard, as a paste needs it.
pub trait Pasteboard {
    /// Goes up by one or more on every write, by anyone.
    fn change_count(&self) -> i64;
    fn snapshot(&self) -> Snapshot;
    /// Replaces the contents with `text`. The change count after, or `None` if refused.
    fn write_text(&mut self, text: &str) -> Option<i64>;
    fn restore(&mut self, snapshot: &Snapshot);
}

/// How a paste left the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clipboard {
    /// What it held before is back.
    Restored,
    /// Something newer was copied after the words: it stays.
    KeptNewer,
    /// The paste showed no sign of the words: they stay, so they are not lost.
    KeptWords,
}

/// What the field showed after a paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// A positive sign: the caret just past the words, or the text grew by them.
    Confirmed,
    /// The field shows neither caret nor length, so nothing can be seen; the paste is taken
    /// as done (a web or Electron field, as Transcriber's editors without caret metadata).
    Unverifiable,
    /// The field could be read and shows no sign of the words.
    Unconfirmed,
}

/// What a paste did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pasted {
    pub check: Check,
    pub clipboard: Clipboard,
}

/// Why a paste was not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// At the last check a password field had focus: the old clipboard is back, and no
    /// dictated word is left on it.
    Refused,
    /// At the last check the focus was on another field or none: the old clipboard is back.
    Moved,
    /// The paste could not be sent: the old clipboard is back.
    NotSent(String),
}

/// Pastes `text` by a route already found (the menu item or ⌘V, `send`): the clipboard's
/// contents are kept and the words written; then the focus is checked one last time
/// (`check`), and only if it is still the checked field and no password field is the paste
/// sent, with nothing in between. `confirm` then watches the field for up to
/// `CONFIRM_TRIES` reads, the time Transcriber gives an editor to take a paste (it may see the
/// clipboard change). Confirmed or unverifiable: the old contents go back after it, unless
/// the clipboard changed since. Unconfirmed: the words stay on the clipboard. Not sent: the
/// old contents go back at once.
pub fn paste<B: Pasteboard>(
    board: &mut B,
    text: &str,
    check: impl FnOnce() -> Recheck,
    send: impl FnOnce() -> Result<(), String>,
    confirm: impl FnOnce(&mut B) -> Check,
) -> Result<Pasted, Stopped> {
    let saved = board.snapshot();
    let ours = board
        .write_text(text)
        .ok_or_else(|| Stopped::NotSent("the clipboard did not take the words".into()))?;
    let stop = match check() {
        Recheck::Paste => match send() {
            Ok(()) => None,
            Err(error) => Some(Stopped::NotSent(error)),
        },
        Recheck::Refuse => Some(Stopped::Refused),
        Recheck::Moved => Some(Stopped::Moved),
    };
    if let Some(stop) = stop {
        if board.change_count() == ours {
            board.restore(&saved);
        }
        return Err(stop);
    }
    let check = confirm(board);
    let clipboard = if board.change_count() != ours {
        Clipboard::KeptNewer
    } else if check == Check::Unconfirmed {
        Clipboard::KeptWords
    } else {
        board.restore(&saved);
        Clipboard::Restored
    };
    Ok(Pasted { check, clipboard })
}

/// `kAXErrorCannotComplete`: the app did not answer in time, so a write may still have landed.
pub const AX_TIMED_OUT: i32 = -25204;

#[cfg(target_os = "macos")]
pub(crate) use live::{
    MacPasteboard, Route, caret, char_count, dispatch, enable_web_accessibility, focus_now,
    focused, paste_route, same_element, write_selection,
};
#[cfg(target_os = "macos")]
pub(crate) use crate::shared::ax::tree::Owned;

#[cfg(target_os = "macos")]
mod live {
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};
    use std::ffi::c_void;

    use super::{Caret, Field, Pasteboard, Snapshot};
    use crate::shared::ax::tree::{
        AXUIElementCreateApplication, AXUIElementCreateSystemWide, AXUIElementGetPid,
        AXUIElementSetMessagingTimeout, AxElement, MacTree, Owned, attribute, element_attribute,
        pid_of, string_attribute,
    };
    use crate::shared::privacy::Tree;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementIsAttributeSettable(
            element: AxElement,
            attribute: CFStringRef,
            settable: *mut u8,
        ) -> i32;
        fn AXUIElementSetAttributeValue(
            element: AxElement,
            attribute: CFStringRef,
            value: *const c_void,
        ) -> i32;
        fn AXUIElementCopyAttributeValue(
            element: AxElement,
            attribute: CFStringRef,
            out: *mut *const c_void,
        ) -> i32;
        fn AXUIElementPerformAction(element: AxElement, action: CFStringRef) -> i32;
        fn AXValueGetType(value: *const c_void) -> u32;
        fn AXValueGetValue(value: *const c_void, kind: u32, out: *mut c_void) -> bool;
        fn CGEventSourceCreate(state: i32) -> *mut c_void;
        fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
        fn CGEventSetFlags(event: *mut c_void, flags: u64);
        fn CGEventPostToPid(pid: i32, event: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: *const c_void);
        fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
    }

    const MESSAGE_TIMEOUT_S: f32 = 0.5;
    /// How many parents up the field's window (or a web area) is looked for.
    const WEB_DEPTH: usize = 12;

    fn focused_element() -> Option<Owned> {
        let system = Owned(unsafe { AXUIElementCreateSystemWide() });
        unsafe { AXUIElementSetMessagingTimeout(system.0, MESSAGE_TIMEOUT_S) };
        let element = element_attribute(system.0, "AXFocusedUIElement")?;
        unsafe { AXUIElementSetMessagingTimeout(element.0, MESSAGE_TIMEOUT_S) };
        Some(element)
    }

    fn bundle_of(element: &Owned) -> Option<String> {
        let mut pid = 0;
        if unsafe { AXUIElementGetPid(element.0, &raw mut pid) } != 0 {
            return None;
        }
        objc2::rc::autoreleasepool(|_| running_bundle_id(pid))
    }

    /// The bundle id of the running app `pid`.
    fn running_bundle_id(pid: i32) -> Option<String> {
        use objc2::msg_send;
        use objc2::rc::Retained;
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2_foundation::NSString;
        let class = AnyClass::get(c"NSRunningApplication")?;
        let app: Option<Retained<AnyObject>> =
            unsafe { msg_send![class, runningApplicationWithProcessIdentifier: pid] };
        let id: Option<Retained<NSString>> = unsafe { msg_send![&*app?, bundleIdentifier] };
        id.map(|id| id.to_string())
    }

    /// The focused element and what it is: its role, subrole, whether it is protected, whether
    /// a web area is above it, whether its selection can be set, and its app.
    pub(crate) fn focused() -> Option<(Owned, Field)> {
        let element = focused_element()?;
        let field = field_of(&element);
        Some((element, field))
    }

    /// Whether `a` and `b` are one Accessibility element.
    pub(crate) fn same_element(a: &Owned, b: &Owned) -> bool {
        !a.0.is_null() && !b.0.is_null() && unsafe { CFEqual(a.0, b.0) } != 0
    }

    fn field_of(element: &Owned) -> Field {
        let tree = MacTree {
            timeout_s: MESSAGE_TIMEOUT_S,
        };
        // Native only when the parents reach the window with no web area on the way, as
        // Transcriber decides: a chain that breaks or runs too deep counts as web.
        let mut web = true;
        let mut at = element.clone();
        for _ in 0..WEB_DEPTH {
            let Some(parent) = tree.element(&at, "AXParent") else {
                break;
            };
            match tree.string(&parent, "AXRole").as_deref() {
                Some("AXWebArea") | None => break,
                Some("AXWindow" | "AXApplication") => {
                    web = false;
                    break;
                }
                Some(_) => at = parent,
            }
        }
        let name = CFString::from_static_string("AXSelectedText");
        let mut settable = 0_u8;
        let settable = unsafe {
            AXUIElementIsAttributeSettable(element.0, name.as_concrete_TypeRef(), &raw mut settable)
        } == 0
            && settable != 0;
        Field {
            role: string_attribute(element.0, "AXRole"),
            subrole: string_attribute(element.0, "AXSubrole"),
            protected: tree.boolean(element, "AXProtectedContent") == Some(true),
            web,
            settable,
            bundle_id: bundle_of(element),
        }
    }

    /// Replaces `element`'s selection with `text`: the element that was checked, wherever the
    /// focus is now. `Err` is the Accessibility status (`super::AX_TIMED_OUT` when the app may
    /// have taken the words anyway).
    pub(crate) fn write_selection(element: &Owned, text: &str) -> Result<(), i32> {
        let name = CFString::from_static_string("AXSelectedText");
        let value = CFString::new(text);
        let status = unsafe {
            AXUIElementSetAttributeValue(
                element.0,
                name.as_concrete_TypeRef(),
                value.as_concrete_TypeRef().cast(),
            )
        };
        if status == 0 { Ok(()) } else { Err(status) }
    }

    /// `element`'s selection (`AXSelectedTextRange`), or `None` if it cannot be read.
    pub(crate) fn caret(element: &Owned) -> Option<Caret> {
        const CF_RANGE: u32 = 4; // kAXValueCFRangeType
        #[repr(C)]
        struct CfRange {
            location: isize,
            length: isize,
        }
        let name = CFString::from_static_string("AXSelectedTextRange");
        let mut value: *const c_void = std::ptr::null();
        let status = unsafe {
            AXUIElementCopyAttributeValue(element.0, name.as_concrete_TypeRef(), &raw mut value)
        };
        if status != 0 || value.is_null() {
            return None;
        }
        let value = Owned(value);
        if unsafe { AXValueGetType(value.0) } != CF_RANGE {
            return None;
        }
        let mut range = CfRange {
            location: 0,
            length: 0,
        };
        let ok = unsafe { AXValueGetValue(value.0, CF_RANGE, (&raw mut range).cast()) };
        (ok && range.location >= 0 && range.length >= 0).then(|| Caret {
            location: range.location as usize,
            length: range.length as usize,
        })
    }

    /// How a paste goes to the field's app, as Transcriber sends it.
    pub(crate) enum Route {
        /// Its own Edit > Paste menu item.
        Menu(Owned),
        /// ⌘V posted to its process.
        Keys(i32),
    }

    /// `element`'s length in characters (`AXNumberOfCharacters`), if it says. Only the length
    /// is read, never the text.
    pub(crate) fn char_count(element: &Owned) -> Option<usize> {
        let value = attribute(element.0, "AXNumberOfCharacters")?;
        unsafe { core_foundation::base::CFType::wrap_under_get_rule(value.0) }
            .downcast::<core_foundation::number::CFNumber>()?
            .to_i64()
            .and_then(|n| usize::try_from(n).ok())
    }

    /// Finds the route for `element`'s app: the menu item when it has exactly one ⌘V item,
    /// else ⌘V to its process. It walks the menus (up to 750 ms) and sends nothing.
    pub(crate) fn paste_route(element: &Owned) -> Result<Route, String> {
        let pid = pid_of(element.0).ok_or("the field's app is unknown")?;
        Ok(paste_menu_item(pid).map_or(Route::Keys(pid), Route::Menu))
    }

    /// Sends the paste by `route`. A menu item pressed, even with an unclear answer, is never
    /// followed by a second paste.
    pub(crate) fn dispatch(route: &Route) -> Result<(), String> {
        match route {
            Route::Menu(item) => {
                let press = CFString::from_static_string("AXPress");
                match unsafe { AXUIElementPerformAction(item.0, press.as_concrete_TypeRef()) } {
                    0 => Ok(()),
                    status => Err(format!("Edit > Paste answered {status}")),
                }
            }
            Route::Keys(pid) => post_paste_to(*pid),
        }
    }

    /// The focused element and only what the last check before a paste needs: its role,
    /// subrole, protection and app. No walk of its parents, so the check sits right before
    /// the paste.
    pub(crate) fn focus_now() -> Option<(Owned, Field)> {
        let element = focused_element()?;
        let tree = MacTree {
            timeout_s: MESSAGE_TIMEOUT_S,
        };
        let field = Field {
            bundle_id: bundle_of(&element),
            protected: tree.boolean(&element, "AXProtectedContent") == Some(true),
            role: string_attribute(element.0, "AXRole"),
            subrole: string_attribute(element.0, "AXSubrole"),
            web: false,
            settable: true,
        };
        Some((element, field))
    }

    /// ⌘V to process `pid` only, whatever is in front.
    fn post_paste_to(pid: i32) -> Result<(), String> {
        const KEY_V: u16 = 9;
        const FLAG_COMMAND: u64 = 1 << 20;
        const COMBINED_SESSION: i32 = 0;
        let source = unsafe { CGEventSourceCreate(COMBINED_SESSION) };
        for down in [true, false] {
            let event = unsafe { CGEventCreateKeyboardEvent(source.cast_const(), KEY_V, down) };
            if event.is_null() {
                if !source.is_null() {
                    unsafe { CFRelease(source.cast_const()) };
                }
                return Err("no ⌘V event".into());
            }
            unsafe {
                CGEventSetFlags(event, FLAG_COMMAND);
                CGEventPostToPid(pid, event);
                CFRelease(event.cast_const());
            }
        }
        if !source.is_null() {
            unsafe { CFRelease(source.cast_const()) };
        }
        Ok(())
    }

    /// The one enabled menu item of `pid`'s top-level menus whose shortcut is ⌘V alone. None
    /// when there is none, more than one, or a ⌘V item whose modifiers cannot be read.
    fn paste_menu_item(pid: i32) -> Option<Owned> {
        const MAX_NODES: usize = 512;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(750);
        let tree = MacTree { timeout_s: 0.2 };
        let app = tree.adopt(Owned(unsafe { AXUIElementCreateApplication(pid) }));
        let bar = tree.element(&app, "AXMenuBar")?;
        let mut seen = 0;
        let mut found: Option<Owned> = None;
        for title in tree.children(&bar) {
            for menu in tree.children(&title) {
                for item in tree.children(&menu) {
                    seen += 1;
                    if seen > MAX_NODES || std::time::Instant::now() > deadline {
                        return None;
                    }
                    let key = tree.string(&item, "AXMenuItemCmdChar");
                    if !key.is_some_and(|key| key.eq_ignore_ascii_case("v")) {
                        continue;
                    }
                    // Modifiers 0 means ⌘ alone; unread could hide a second ⌘V.
                    let modifiers = attribute(item.0, "AXMenuItemCmdModifiers").and_then(|value| {
                        unsafe { core_foundation::base::CFType::wrap_under_get_rule(value.0) }
                            .downcast::<core_foundation::number::CFNumber>()?
                            .to_i64()
                    })?;
                    if modifiers != 0 {
                        continue;
                    }
                    if found.is_some() {
                        return None;
                    }
                    if tree.boolean(&item, "AXEnabled") == Some(true) {
                        found = Some(item);
                    } else {
                        return None;
                    }
                }
            }
        }
        found
    }

    /// Electron builds its Accessibility tree only for a client that asks
    /// (`AXManualAccessibility`, as Transcriber asks). Asked once at the start of a dictation,
    /// the focused app's tree is ready by the time the words go in, so its field and caret can
    /// be read. Other apps refuse the write and nothing changes. `true` when it was just
    /// turned on: the tree takes a moment to build.
    pub(crate) fn enable_web_accessibility() -> bool {
        let system = Owned(unsafe { AXUIElementCreateSystemWide() });
        unsafe { AXUIElementSetMessagingTimeout(system.0, 0.2) };
        let Some(app) = element_attribute(system.0, "AXFocusedApplication") else {
            return false;
        };
        unsafe { AXUIElementSetMessagingTimeout(app.0, 0.2) };
        let name = CFString::from_static_string("AXManualAccessibility");
        let mut value: *const c_void = std::ptr::null();
        let read = unsafe {
            AXUIElementCopyAttributeValue(app.0, name.as_concrete_TypeRef(), &raw mut value)
        };
        if read == 0 && !value.is_null() {
            let on = unsafe { core_foundation::base::CFType::wrap_under_create_rule(value) }
                .downcast::<core_foundation::boolean::CFBoolean>()
                .is_some_and(bool::from);
            if on {
                return false;
            }
        } else if !matches!(read, -25205 | -25208 | -25212) {
            // Not unsupported, not implemented, no value: an error, so no write.
            return false;
        }
        let on = core_foundation::boolean::CFBoolean::true_value();
        let status = unsafe {
            AXUIElementSetAttributeValue(
                app.0,
                name.as_concrete_TypeRef(),
                on.as_concrete_TypeRef().cast(),
            )
        };
        status == 0
    }

    /// The general clipboard.
    pub struct MacPasteboard;

    impl Pasteboard for MacPasteboard {
        fn change_count(&self) -> i64 {
            objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as i64
        }

        fn snapshot(&self) -> Snapshot {
            objc2::rc::autoreleasepool(|_| {
                let board = objc2_app_kit::NSPasteboard::generalPasteboard();
                let Some(items) = board.pasteboardItems() else {
                    return Vec::new();
                };
                items
                    .iter()
                    .map(|item| {
                        item.types()
                            .iter()
                            .filter_map(|kind| {
                                let data = item.dataForType(&kind)?;
                                Some((kind.to_string(), data.to_vec()))
                            })
                            .collect()
                    })
                    .collect()
            })
        }

        fn write_text(&mut self, text: &str) -> Option<i64> {
            use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
            use objc2_foundation::NSString;
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            let written =
                unsafe { board.setString_forType(&NSString::from_str(text), NSPasteboardTypeString) };
            written.then(|| board.changeCount() as i64)
        }

        fn restore(&mut self, snapshot: &Snapshot) {
            use objc2::runtime::ProtocolObject;
            use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
            use objc2_foundation::{NSArray, NSData, NSString};
            objc2::rc::autoreleasepool(|_| {
                let board = NSPasteboard::generalPasteboard();
                board.clearContents();
                let items: Vec<objc2::rc::Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
                    snapshot
                        .iter()
                        .map(|values| {
                            let item = NSPasteboardItem::new();
                            for (kind, bytes) in values {
                                item.setData_forType(
                                    &NSData::with_bytes(bytes),
                                    &NSString::from_str(kind),
                                );
                            }
                            ProtocolObject::from_retained(item)
                        })
                        .collect();
                if !items.is_empty() {
                    board.writeObjects(&NSArray::from_retained_slice(&items));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(role: &str, subrole: &str) -> Field {
        Field {
            role: Ok(Some(role.into()).filter(|r: &String| !r.is_empty())),
            subrole: Ok(Some(subrole.into()).filter(|r: &String| !r.is_empty())),
            settable: true,
            bundle_id: Some("com.apple.TextEdit".into()),
            ..Field::default()
        }
    }

    #[test]
    fn privacy_a_password_field_gets_no_write_and_no_paste() {
        for (role, subrole) in [
            ("AXTextField", "AXSecureTextField"),
            ("AXSecureTextField", ""),
        ] {
            assert_eq!(plan(&field(role, subrole)), Plan::Refuse, "{role} {subrole}");
        }
        let protected = Field {
            protected: true,
            ..field("AXTextField", "")
        };
        assert_eq!(plan(&protected), Plan::Refuse);
        // A field whose role or subrole cannot be read could be a password field.
        let unread_role = Field {
            role: Err(ReadFailed),
            ..field("AXTextField", "")
        };
        assert_eq!(plan(&unread_role), Plan::Refuse);
        let unread_subrole = Field {
            subrole: Err(ReadFailed),
            ..field("AXTextField", "")
        };
        assert_eq!(plan(&unread_subrole), Plan::Refuse);
        // A password manager in front, whatever its field says.
        let manager = Field {
            bundle_id: Some("com.1password.1password".into()),
            ..field("AXTextField", "")
        };
        assert_eq!(plan(&manager), Plan::Refuse);
    }

    #[test]
    fn privacy_a_paste_goes_only_to_the_field_that_was_checked() {
        let same = |a: &u32, b: &u32| a == b;
        let ok = field("AXTextArea", "");
        assert_eq!(recheck(&1, Some((&1, &ok)), same), Recheck::Paste);
        assert_eq!(recheck(&1, Some((&2, &ok)), same), Recheck::Moved);
        assert_eq!(recheck(&1, None, same), Recheck::Moved);
        let secure = field("AXTextField", "AXSecureTextField");
        assert_eq!(recheck(&1, Some((&2, &secure)), same), Recheck::Refuse);
        // The same element turned secure (a field that masks itself) is refused too.
        assert_eq!(recheck(&1, Some((&1, &secure)), same), Recheck::Refuse);
    }

    #[test]
    fn a_native_field_is_written_and_a_web_or_other_field_is_pasted() {
        assert_eq!(plan(&field("AXTextArea", "")), Plan::Accessibility);
        assert_eq!(plan(&field("AXTextField", "")), Plan::Accessibility);
        let web = Field {
            web: true,
            ..field("AXTextArea", "")
        };
        assert_eq!(plan(&web), Plan::Paste, "Chrome, T3 Code");
        let fixed = Field {
            settable: false,
            ..field("AXTextField", "")
        };
        assert_eq!(plan(&fixed), Plan::Paste);
        assert_eq!(plan(&field("AXGroup", "")), Plan::Paste);
        assert_eq!(plan(&Field::default()), Plan::Clipboard, "nothing has focus");
    }

    /// A clipboard whose count goes up on each write, like `NSPasteboard`'s.
    #[derive(Default)]
    struct FakeBoard {
        count: i64,
        items: Snapshot,
    }

    impl Pasteboard for FakeBoard {
        fn change_count(&self) -> i64 {
            self.count
        }
        fn snapshot(&self) -> Snapshot {
            self.items.clone()
        }
        fn write_text(&mut self, text: &str) -> Option<i64> {
            self.count += 1;
            self.items = vec![vec![("public.utf8-plain-text".into(), text.as_bytes().to_vec())]];
            Some(self.count)
        }
        fn restore(&mut self, snapshot: &Snapshot) {
            self.count += 1;
            self.items = snapshot.clone();
        }
    }

    fn held() -> Snapshot {
        vec![
            vec![
                ("public.png".into(), vec![1, 2, 3]),
                ("public.utf8-plain-text".into(), b"mine".to_vec()),
            ],
            vec![("public.file-url".into(), b"file:///a".to_vec())],
        ]
    }

    #[test]
    fn a_paste_puts_back_every_item_the_clipboard_held() {
        let mut board = FakeBoard {
            count: 7,
            items: held(),
            ..FakeBoard::default()
        };
        let pasted = std::cell::RefCell::new(Vec::new());
        let done = paste(
            &mut board,
            "hello there",
            || Recheck::Paste,
            || {
                pasted.borrow_mut().push("⌘V".to_owned());
                Ok(())
            },
            |_| Check::Confirmed,
        );
        assert_eq!(
            done,
            Ok(Pasted {
                check: Check::Confirmed,
                clipboard: Clipboard::Restored
            })
        );
        assert_eq!(*pasted.borrow(), ["⌘V"]);
        assert_eq!(board.items, held());
    }

    #[test]
    fn something_copied_while_the_app_reads_the_words_is_kept() {
        let mut board = FakeBoard {
            items: held(),
            ..FakeBoard::default()
        };
        let newer: Snapshot = vec![vec![("public.utf8-plain-text".into(), b"newer".to_vec())]];
        let done = paste(&mut board, "hello", || Recheck::Paste, || Ok(()), |board| {
            // The user copies something while the app reads the words.
            board.count += 1;
            board.items = newer.clone();
            Check::Confirmed
        });
        assert_eq!(done.map(|p| p.clipboard), Ok(Clipboard::KeptNewer));
        assert_eq!(board.items, newer);
    }

    #[test]
    fn a_failed_paste_puts_the_clipboard_back_at_once() {
        let mut board = FakeBoard {
            items: held(),
            ..FakeBoard::default()
        };
        let done = paste(&mut board, "hello", || Recheck::Paste, || Err("no event".into()), |_| {
            panic!("no wait after a failed ⌘V")
        });
        assert_eq!(done, Err(Stopped::NotSent("no event".into())));
        assert_eq!(board.items, held());
    }

    #[test]
    fn an_unconfirmed_paste_leaves_the_words_on_the_clipboard() {
        let mut board = FakeBoard {
            items: held(),
            ..FakeBoard::default()
        };
        let done = paste(&mut board, "hello", || Recheck::Paste, || Ok(()), |_| Check::Unconfirmed);
        assert_eq!(
            done,
            Ok(Pasted {
                check: Check::Unconfirmed,
                clipboard: Clipboard::KeptWords
            })
        );
        assert_eq!(
            board.items,
            [vec![("public.utf8-plain-text".to_owned(), b"hello".to_vec())]]
        );
    }

    #[test]
    fn an_unverifiable_paste_puts_the_clipboard_back_after_the_wait() {
        let mut board = FakeBoard {
            items: held(),
            ..FakeBoard::default()
        };
        let done = paste(&mut board, "hello", || Recheck::Paste, || Ok(()), |_| Check::Unverifiable);
        assert_eq!(done.map(|p| p.clipboard), Ok(Clipboard::Restored));
        assert_eq!(board.items, held());
    }

    #[test]
    fn privacy_the_last_check_stops_the_paste_and_puts_the_clipboard_back() {
        for (check, stop) in [
            (Recheck::Refuse, Stopped::Refused),
            (Recheck::Moved, Stopped::Moved),
        ] {
            let mut board = FakeBoard {
                items: held(),
                ..FakeBoard::default()
            };
            let done = paste(
                &mut board,
                "hunter2",
                || check,
                || panic!("no paste after the last check said no"),
                |_| panic!("nothing to confirm"),
            );
            assert_eq!(done, Err(stop));
            assert_eq!(board.items, held(), "no dictated word is left on the clipboard");
        }
    }

    #[test]
    fn the_caret_just_past_the_words_confirms_them() {
        let at = |location, length| Caret { location, length };
        // "héllo ✓" is 7 UTF-16 units; the caret was at 3 with 2 selected.
        let before = at(3, 2);
        assert_eq!(confirms(before, Some(at(10, 0)), "héllo ✓"), Seen::Confirmed);
        assert_eq!(confirms(before, Some(before), "héllo ✓"), Seen::Unchanged);
        assert_eq!(confirms(before, Some(at(12, 0)), "héllo ✓"), Seen::Unknown);
        assert_eq!(confirms(before, None, "héllo ✓"), Seen::Unknown);
        // An emoji is two UTF-16 units.
        assert_eq!(confirms(at(0, 0), Some(at(2, 0)), "🎙"), Seen::Confirmed);
    }
}

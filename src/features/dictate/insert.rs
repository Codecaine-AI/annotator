//! Putting the words into the focused field, as Transcriber did:
//!
//! 1. A password field, a field that could be one (its role or subrole cannot be read), a field
//!    with protected content, or a password manager in front: nothing is written or pasted.
//! 2. A native text field or text area (nothing web above it) whose selected text can be set:
//!    the words replace the selection by an Accessibility write.
//! 3. Any other field: a ⌘V paste of the words, after which the clipboard gets back what it held,
//!    unless something newer was copied meanwhile.
//! 4. No focused element: the words are left on the clipboard.

use crate::shared::privacy::{self, ReadFailed};

/// The focused element as Accessibility gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub role: Result<Option<String>, ReadFailed>,
    pub subrole: Result<Option<String>, ReadFailed>,
    /// `AXProtectedContent`.
    pub protected: bool,
    /// An `AXWebArea` is above it: a web page's or an Electron app's field.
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
}

/// Pastes `text`: the clipboard's contents are kept, the words written, ⌘V sent (`send`), and
/// after the app had time to read them (`settle`, which may see the clipboard change) the old
/// contents go back unless the clipboard changed since. A failed ⌘V puts them back at once.
pub fn paste<B: Pasteboard>(
    board: &mut B,
    text: &str,
    send: impl FnOnce() -> Result<(), String>,
    settle: impl FnOnce(&mut B),
) -> Result<Clipboard, String> {
    let saved = board.snapshot();
    let ours = board
        .write_text(text)
        .ok_or("the clipboard did not take the words")?;
    let sent = send();
    if sent.is_ok() {
        settle(board);
    }
    let kept = if board.change_count() == ours {
        board.restore(&saved);
        Clipboard::Restored
    } else {
        Clipboard::KeptNewer
    };
    sent.map(|()| kept)
}

/// `kAXErrorCannotComplete`: the app did not answer in time, so a write may still have landed.
pub const AX_TIMED_OUT: i32 = -25204;

#[cfg(target_os = "macos")]
pub use live::{MacPasteboard, focused_field, post_paste, write_selection};

#[cfg(target_os = "macos")]
mod live {
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};
    use std::ffi::c_void;

    use super::{Field, Pasteboard, Snapshot};
    use crate::shared::ax::tree::{
        AXUIElementCreateSystemWide, AXUIElementGetPid, AXUIElementSetMessagingTimeout, AxElement,
        MacTree, Owned, element_attribute, string_attribute,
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
        fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
        fn CGEventSetFlags(event: *mut c_void, flags: u64);
        fn CGEventPost(tap: u32, event: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: *const c_void);
    }

    const MESSAGE_TIMEOUT_S: f32 = 0.5;
    /// How many parents up an `AXWebArea` is looked for.
    const WEB_DEPTH: usize = 12;

    fn focused() -> Option<Owned> {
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

    /// The focused element: its role, subrole, whether it is protected, whether a web area is
    /// above it, whether its selection can be set, and its app.
    pub fn focused_field() -> Field {
        let Some(element) = focused() else {
            return Field::default();
        };
        let tree = MacTree {
            timeout_s: MESSAGE_TIMEOUT_S,
        };
        let mut web = false;
        let mut at = element.clone();
        for _ in 0..WEB_DEPTH {
            let Some(parent) = tree.element(&at, "AXParent") else {
                break;
            };
            if tree.string(&parent, "AXRole").as_deref() == Some("AXWebArea") {
                web = true;
                break;
            }
            at = parent;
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
            protected: tree.boolean(&element, "AXProtectedContent") == Some(true),
            web,
            settable,
            bundle_id: bundle_of(&element),
        }
    }

    /// Replaces the focused element's selection with `text`. `Err` is the Accessibility status
    /// (`super::AX_TIMED_OUT` when the app may have taken the words anyway).
    pub fn write_selection(text: &str) -> Result<(), i32> {
        // kAXErrorNoValue: nothing has focus, so nothing was written.
        let element = focused().ok_or(-25212)?;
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

    /// ⌘V to the front app.
    pub fn post_paste() -> Result<(), String> {
        const KEY_V: u16 = 9;
        const FLAG_COMMAND: u64 = 1 << 20;
        const HID_TAP: u32 = 0;
        for down in [true, false] {
            let event = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), KEY_V, down) };
            if event.is_null() {
                return Err("no ⌘V event".into());
            }
            unsafe {
                CGEventSetFlags(event, FLAG_COMMAND);
                CGEventPost(HID_TAP, event);
                CFRelease(event.cast_const());
            }
        }
        Ok(())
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
            || {
                pasted.borrow_mut().push("⌘V".to_owned());
                Ok(())
            },
            |_| {},
        );
        assert_eq!(done, Ok(Clipboard::Restored));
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
        let done = paste(&mut board, "hello", || Ok(()), |board| {
            // The user copies something while the app reads the words.
            board.count += 1;
            board.items = newer.clone();
        });
        assert_eq!(done, Ok(Clipboard::KeptNewer));
        assert_eq!(board.items, newer);
    }

    #[test]
    fn a_failed_paste_puts_the_clipboard_back_at_once() {
        let mut board = FakeBoard {
            items: held(),
            ..FakeBoard::default()
        };
        let done = paste(&mut board, "hello", || Err("no event".into()), |_| {
            panic!("no wait after a failed ⌘V")
        });
        assert_eq!(done, Err("no event".into()));
        assert_eq!(board.items, held());
    }
}

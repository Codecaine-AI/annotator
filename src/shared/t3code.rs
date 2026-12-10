//! T3 Code as Parley's modes reach it: the seam between Capture and Dictate.
//!
//! Capture opens a new intake thread in T3 Code and hands back an `OpenedThread`. The
//! coordinator then calls `bring_up`: it waits for T3 Code to come to the front, lets the thread
//! load, and makes sure the focus is in the thread's composer (an `AXTextArea`, the last one in
//! the focused window). Only on `Ready::Composer` does a dictation start, so the words never go
//! into a field Parley did not check. Parley never presses Enter: Ford sends the message.
//!
//! Neither mode imports the other: Capture makes an `OpenedThread`, and only the coordinator
//! starts the dictation.

use std::time::Duration;

use crate::shared::privacy::{self, Tree};

/// T3 Code's bundle id. A build with its own id (`com.t3tools.t3code.<channel>`) counts too.
pub const BUNDLE_ID: &str = "com.t3tools.t3code";

/// Whether `bundle_id` is T3 Code.
pub fn is_t3code(bundle_id: Option<&str>) -> bool {
    bundle_id.is_some_and(|id| {
        id == BUNDLE_ID
            || id
                .strip_prefix(BUNDLE_ID)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// A thread T3 Code was asked to open, by its `t3code://threads/…` link. Capture makes one only
/// for a good post of an app that may be followed up: never a failed post or a sensitive app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedThread {
    pub link: String,
}

/// How long each step of `bring_up` may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    /// T3 Code must be in front within this, after the link opened.
    pub front: Duration,
    /// Once in front, the thread gets this long to load before the focus is checked, so the
    /// composer of the thread that was open before is not taken for the new one.
    pub settle: Duration,
    /// The composer must have the focus within this, after the settle.
    pub focus: Duration,
    /// How often the front app and the focus are read.
    pub poll: Duration,
}

pub const WAITS: Waits = Waits {
    front: Duration::from_secs(10),
    settle: Duration::from_millis(600),
    focus: Duration::from_secs(4),
    poll: Duration::from_millis(150),
};

/// Where `bring_up` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    /// T3 Code is in front and its composer has the focus.
    Composer,
    /// T3 Code did not come to the front in time.
    NotInFront,
    /// T3 Code came to the front, then another app took it.
    Left,
    /// T3 Code is in front, but its composer did not take the focus in time.
    NoComposer,
}

impl Ready {
    /// The bar's line when no dictation starts.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Composer => None,
            Self::NotInFront => Some("Sent to Intake, but T3 Code did not come to the front"),
            Self::Left => Some("Sent to Intake: T3 Code left the front, so no dictation"),
            Self::NoComposer => Some("Sent to Intake, but the composer did not take the focus"),
        }
    }
}

/// What `bring_up` asks of the Mac. `Live` is the real one.
pub trait Mac {
    /// The bundle id of the app in front.
    fn front_bundle_id(&self) -> Option<String>;
    /// Whether T3 Code's focused element is its composer; when it is not, puts the focus in the
    /// composer (`find_composer`) and reads the focus again.
    fn focus_composer(&self) -> bool;
    fn wait(&self, time: Duration);
    /// Time since an arbitrary start.
    fn elapsed(&self) -> Duration;
}

/// Waits for T3 Code to come to the front, lets the thread load and puts the focus in its
/// composer. Every wait has an end.
pub fn bring_up<M: Mac>(mac: &M, waits: &Waits) -> Ready {
    let began = mac.elapsed();
    while !is_t3code(mac.front_bundle_id().as_deref()) {
        if mac.elapsed().saturating_sub(began) >= waits.front {
            return Ready::NotInFront;
        }
        mac.wait(waits.poll);
    }
    mac.wait(waits.settle);
    let began = mac.elapsed();
    loop {
        if !is_t3code(mac.front_bundle_id().as_deref()) {
            return Ready::Left;
        }
        if mac.focus_composer() {
            return Ready::Composer;
        }
        if mac.elapsed().saturating_sub(began) >= waits.focus {
            return Ready::NoComposer;
        }
        mac.wait(waits.poll);
    }
}

/// Whether an element with this role and subrole is a composer: a text area that is no secure
/// field. A one-line text field (a search box) is not.
pub fn is_composer(role: &str, subrole: &str) -> bool {
    role == "AXTextArea" && !privacy::is_secure(role, subrole)
}

/// At most this many elements are looked at for the composer.
pub const MAX_NODES: usize = 4_000;

/// T3 Code's composer in `window`: the last text area in tree order (the composer sits below
/// the messages), never one in or under a secure field. Looks at most at `max_nodes` elements.
pub fn find_composer<T: Tree>(
    tree: &T,
    window: &T::Element,
    max_nodes: usize,
) -> Option<T::Element> {
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![window.clone()];
    let mut found = None;
    let mut looked = 0;
    while let Some(element) = stack.pop() {
        if looked >= max_nodes {
            break;
        }
        if !seen.insert(tree.key(&element)) {
            continue;
        }
        looked += 1;
        let role = tree.string(&element, "AXRole").unwrap_or_default();
        let subrole = tree.string(&element, "AXSubrole").unwrap_or_default();
        if privacy::is_secure(&role, &subrole) {
            continue;
        }
        if is_composer(&role, &subrole) {
            found = Some(element.clone());
        }
        // Depth first, in tree order: the children go on the stack last first.
        let mut children = tree.children(&element);
        children.reverse();
        stack.extend(children);
    }
    found
}

#[cfg(target_os = "macos")]
pub use live::bring_up_live;

#[cfg(target_os = "macos")]
mod live {
    use std::time::{Duration, Instant};

    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::string::{CFString, CFStringRef};

    use super::{MAX_NODES, Mac, Ready, WAITS, bring_up, find_composer, is_composer, is_t3code};
    use crate::shared::ax::tree::{AXUIElementCreateApplication, AxElement, MacTree, Owned};
    use crate::shared::ax::window::ElectronSwitch;
    use crate::shared::privacy::Tree;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementSetAttributeValue(
            element: AxElement,
            attribute: CFStringRef,
            value: *const std::ffi::c_void,
        ) -> i32;
    }

    /// Each Accessibility message gives up after this.
    const MESSAGE_TIMEOUT_S: f32 = 0.25;

    /// The real Mac.
    pub struct Live {
        began: Instant,
    }

    impl Live {
        pub fn new() -> Self {
            Self {
                began: Instant::now(),
            }
        }
    }

    impl Default for Live {
        fn default() -> Self {
            Self::new()
        }
    }

    fn focused_is_composer(tree: &MacTree, app: &Owned) -> bool {
        tree.element(app, "AXFocusedUIElement")
            .is_some_and(|focused| {
                is_composer(
                    &tree.string(&focused, "AXRole").unwrap_or_default(),
                    &tree.string(&focused, "AXSubrole").unwrap_or_default(),
                )
            })
    }

    impl Mac for Live {
        fn front_bundle_id(&self) -> Option<String> {
            crate::shared::screen::front_app()?.bundle_id
        }

        fn focus_composer(&self) -> bool {
            let Some(front) = crate::shared::screen::front_app() else {
                return false;
            };
            if !is_t3code(front.bundle_id.as_deref()) {
                return false;
            }
            let tree = MacTree {
                timeout_s: MESSAGE_TIMEOUT_S,
            };
            let app = tree.adopt(Owned(unsafe { AXUIElementCreateApplication(front.pid) }));
            let _electron = ElectronSwitch::on(front.pid, &app);
            if focused_is_composer(&tree, &app) {
                return true;
            }
            let Some(window) = tree.element(&app, "AXFocusedWindow") else {
                return false;
            };
            let Some(composer) = find_composer(&tree, &window, MAX_NODES) else {
                return false;
            };
            let name = CFString::from_static_string("AXFocused");
            let status = unsafe {
                AXUIElementSetAttributeValue(
                    composer.0,
                    name.as_concrete_TypeRef(),
                    CFBoolean::true_value().as_CFTypeRef(),
                )
            };
            if status != 0 {
                crate::shared::log::parley_log(format!(
                    "T3 Code: the composer did not take the focus ({status})"
                ));
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
            focused_is_composer(&tree, &app)
        }

        fn wait(&self, time: Duration) {
            std::thread::sleep(time);
        }

        fn elapsed(&self) -> Duration {
            self.began.elapsed()
        }
    }

    /// `bring_up` on the real Mac. Blocks for up to about 15 s: run it off the main thread.
    pub fn bring_up_live() -> Ready {
        bring_up(&Live::new(), &WAITS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::privacy::fake::FakeTree;
    use std::cell::{Cell, RefCell};

    /// A fake Mac on a fake clock: each read of the front app takes the next of `fronts` (the
    /// last one stays), and the composer takes the focus on the `focus_on`th try.
    struct Fake {
        fronts: RefCell<Vec<Option<&'static str>>>,
        focus_on: Option<usize>,
        tries: Cell<usize>,
        clock: Cell<Duration>,
    }

    impl Fake {
        fn new(fronts: Vec<Option<&'static str>>, focus_on: Option<usize>) -> Self {
            Self {
                fronts: RefCell::new(fronts),
                focus_on,
                tries: Cell::new(0),
                clock: Cell::new(Duration::ZERO),
            }
        }
    }

    impl Mac for Fake {
        fn front_bundle_id(&self) -> Option<String> {
            let mut fronts = self.fronts.borrow_mut();
            let front = if fronts.len() > 1 {
                fronts.remove(0)
            } else {
                fronts[0]
            };
            front.map(str::to_owned)
        }
        fn focus_composer(&self) -> bool {
            self.tries.set(self.tries.get() + 1);
            self.focus_on.is_some_and(|on| self.tries.get() >= on)
        }
        fn wait(&self, time: Duration) {
            self.clock.set(self.clock.get() + time);
        }
        fn elapsed(&self) -> Duration {
            self.clock.get()
        }
    }

    const CHROME: Option<&str> = Some("com.google.Chrome");
    const T3: Option<&str> = Some("com.t3tools.t3code");

    #[test]
    fn the_composer_is_ready_once_t3_code_is_in_front_and_has_settled() {
        let fake = Fake::new(vec![CHROME, CHROME, T3], Some(1));
        assert_eq!(bring_up(&fake, &WAITS), Ready::Composer);
        // Two polls for the front, then the settle, before the focus was tried.
        assert_eq!(fake.clock.get(), WAITS.poll * 2 + WAITS.settle);
        assert_eq!(fake.tries.get(), 1);
    }

    #[test]
    fn t3_code_that_never_comes_to_the_front_ends_the_wait_with_a_message() {
        let fake = Fake::new(vec![CHROME], Some(1));
        assert_eq!(bring_up(&fake, &WAITS), Ready::NotInFront);
        assert!(fake.clock.get() >= WAITS.front && fake.clock.get() < WAITS.front + WAITS.poll);
        assert_eq!(fake.tries.get(), 0, "the focus is never touched");
        assert!(Ready::NotInFront.message().is_some());
    }

    #[test]
    fn a_composer_that_never_takes_the_focus_ends_the_wait() {
        let fake = Fake::new(vec![T3], None);
        assert_eq!(bring_up(&fake, &WAITS), Ready::NoComposer);
        assert!(fake.clock.get() >= WAITS.settle + WAITS.focus);
        // A late focus still counts.
        let fake = Fake::new(vec![T3], Some(5));
        assert_eq!(bring_up(&fake, &WAITS), Ready::Composer);
    }

    #[test]
    fn another_app_taking_the_front_ends_the_wait() {
        let fake = Fake::new(vec![T3, CHROME], Some(1));
        assert_eq!(bring_up(&fake, &WAITS), Ready::Left);
        assert_eq!(fake.tries.get(), 0);
    }

    #[test]
    fn t3_code_is_known_by_its_bundle_id() {
        assert!(is_t3code(Some("com.t3tools.t3code")));
        assert!(is_t3code(Some("com.t3tools.t3code.nightly")));
        assert!(!is_t3code(Some("com.t3tools.t3codex")));
        assert!(!is_t3code(None));
    }

    #[test]
    fn privacy_the_composer_is_the_last_text_area_and_never_a_secure_field() {
        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let web = tree.add(Some(window), &[("AXRole", "AXWebArea")]);
        let _search = tree.add(Some(web), &[("AXRole", "AXTextField")]);
        let messages = tree.add(Some(web), &[("AXRole", "AXGroup")]);
        let _code = tree.add(Some(messages), &[("AXRole", "AXTextArea")]);
        let composer = tree.add(Some(web), &[("AXRole", "AXTextArea")]);
        let secure = tree.add(
            Some(web),
            &[
                ("AXRole", "AXTextField"),
                ("AXSubrole", "AXSecureTextField"),
            ],
        );
        let under_secure = tree.add(Some(secure), &[("AXRole", "AXTextArea")]);
        assert_eq!(find_composer(&tree, &window, MAX_NODES), Some(composer));
        assert!(!tree.was_read(under_secure, "AXRole"));
        assert!(!is_composer("AXTextArea", "AXSecureTextField"));
        assert!(!is_composer("AXTextField", ""));
        // A window with no text area has no composer, and the walk has an end.
        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let group = tree.add(Some(window), &[("AXRole", "AXGroup")]);
        tree.link(group, window);
        assert_eq!(find_composer(&tree, &window, MAX_NODES), None);
    }
}

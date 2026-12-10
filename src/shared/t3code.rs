//! T3 Code as Parley's modes reach it: the seam between Capture and Dictate.
//!
//! Capture opens a new intake thread in T3 Code and hands back an `OpenedThread`: its
//! environment and thread ids. The coordinator then calls `bring_up`. It waits for T3 Code to
//! come to the front, then looks (`look`) until T3 Code shows that thread and its composer has
//! the focus. Only on `Ready::Composer` does a dictation start, so the words never go into a
//! field Parley did not check. Parley never presses Enter: Ford sends the message.
//!
//! The sign that the new thread is shown is the page's route: T3 Code's web area gives
//! `AXURL` = `t3code://app/#/<environment>/<thread>`, and both ids must be the opened thread's
//! (`shows`). A focused text area of another thread never counts, and the composer is focused
//! only once the route matches. With no route, or a route of another thread, nothing starts.
//!
//! Every wait has one end: `look` checks the deadline before each Accessibility request, and
//! readiness is never reported after it.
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

/// A thread T3 Code was asked to open, by its `t3code://threads/<environment>/<thread>` link.
/// Capture makes one only for a good post of an app that may be followed up: never a failed
/// post or a sensitive app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedThread {
    pub link: String,
    pub environment_id: String,
    pub thread_id: String,
}

/// `%XX` escapes decoded; a bad escape stays as it is.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[at] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(at + 1).copied().and_then(hex),
                bytes.get(at + 2).copied().and_then(hex),
            )
        {
            out.push((hi * 16 + lo) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether the page `url` (the web area's `AXURL`) shows `thread`: its route after `#` is
/// `/<environment>/<thread>`, with nothing more than a query after it.
pub fn shows(url: &str, thread: &OpenedThread) -> bool {
    let Some((page, route)) = url.split_once('#') else {
        return false;
    };
    if !page.to_ascii_lowercase().starts_with("t3code:") {
        return false;
    }
    let route = route.split('?').next().unwrap_or_default();
    let mut parts = route.trim_start_matches('/').split('/');
    let (Some(environment), Some(id)) = (parts.next(), parts.next()) else {
        return false;
    };
    parts.next().is_none_or(str::is_empty)
        && !thread.thread_id.is_empty()
        && decode(environment) == thread.environment_id
        && decode(id) == thread.thread_id
}

/// How long each step of `bring_up` may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    /// T3 Code must be in front within this, after the link opened.
    pub front: Duration,
    /// Once in front, T3 Code must show the thread with the focus in its composer within this.
    pub focus: Duration,
    /// How long to wait between two looks.
    pub poll: Duration,
}

pub const WAITS: Waits = Waits {
    front: Duration::from_secs(10),
    focus: Duration::from_secs(5),
    poll: Duration::from_millis(150),
};

/// Where `bring_up` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    /// T3 Code is in front, shows the new thread, and its composer has the focus.
    Composer,
    /// T3 Code did not come to the front in time.
    NotInFront,
    /// T3 Code came to the front, then another app took it.
    Left,
    /// T3 Code did not show the new thread in time.
    OtherThread,
    /// T3 Code showed the new thread, but its composer did not take the focus in time.
    NoComposer,
}

impl Ready {
    /// The bar's line when no dictation starts.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Composer => None,
            Self::NotInFront => Some("Sent to Intake, but T3 Code did not come to the front"),
            Self::Left => Some("Sent to Intake: T3 Code left the front, so no dictation"),
            Self::OtherThread => Some("Sent to Intake, but T3 Code did not show the new thread"),
            Self::NoComposer => Some("Sent to Intake, but the composer did not take the focus"),
        }
    }
}

/// What one look at T3 Code saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// The thread is shown and its composer has the focus.
    Composer,
    /// No route of the thread: another thread, or no route could be read.
    OtherThread,
    /// The thread is shown, but its composer has no focus and took none.
    NoComposer,
    /// The deadline passed during the look.
    OutOfTime,
}

/// What `bring_up` asks of the Mac. `Live` is the real one.
pub trait Mac {
    /// The bundle id of the app in front.
    fn front_bundle_id(&self) -> Option<String>;
    /// One look at T3 Code (`look`), which stops each Accessibility request once `elapsed`
    /// reaches `deadline`.
    fn look(&self, thread: &OpenedThread, deadline: Duration) -> Look;
    fn wait(&self, time: Duration);
    /// Time since an arbitrary start.
    fn elapsed(&self) -> Duration;
}

/// Waits for T3 Code to come to the front, then looks until it shows `thread` with the focus in
/// its composer. Every wait has an end, and nothing is ready after it.
pub fn bring_up<M: Mac>(mac: &M, thread: &OpenedThread, waits: &Waits) -> Ready {
    let began = mac.elapsed();
    while !is_t3code(mac.front_bundle_id().as_deref()) {
        if mac.elapsed().saturating_sub(began) >= waits.front {
            return Ready::NotInFront;
        }
        mac.wait(waits.poll);
    }
    let deadline = mac.elapsed() + waits.focus;
    let mut shown = false;
    loop {
        if !is_t3code(mac.front_bundle_id().as_deref()) {
            return Ready::Left;
        }
        match mac.look(thread, deadline) {
            Look::Composer if mac.elapsed() < deadline => return Ready::Composer,
            Look::Composer | Look::NoComposer => shown = true,
            Look::OtherThread | Look::OutOfTime => {}
        }
        if mac.elapsed() >= deadline {
            return if shown {
                Ready::NoComposer
            } else {
                Ready::OtherThread
            };
        }
        mac.wait(waits.poll);
    }
}

/// Whether an element with this role and subrole is a composer: a text area that is no secure
/// field. A one-line text field (a search box) is not.
pub fn is_composer(role: &str, subrole: &str) -> bool {
    role == "AXTextArea" && !privacy::is_secure(role, subrole)
}

/// At most this many elements are looked at in one search.
pub const MAX_NODES: usize = 4_000;

/// The elements under `root` in tree order, `root` first, each once, at most `max_nodes`; never
/// anything in or under a secure field. `visit` gets each with its role and subrole and says
/// whether to stop. `stop` is checked before each Accessibility request; `None` when it fired.
fn walk<T: Tree>(
    tree: &T,
    root: &T::Element,
    max_nodes: usize,
    stop: &dyn Fn() -> bool,
    mut visit: impl FnMut(&T::Element, &str, &str) -> bool,
) -> Option<()> {
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![root.clone()];
    let mut looked = 0;
    while let Some(element) = stack.pop() {
        if looked >= max_nodes {
            break;
        }
        if !seen.insert(tree.key(&element)) {
            continue;
        }
        looked += 1;
        if stop() {
            return None;
        }
        let role = tree.string(&element, "AXRole").unwrap_or_default();
        if stop() {
            return None;
        }
        let subrole = tree.string(&element, "AXSubrole").unwrap_or_default();
        if privacy::is_secure(&role, &subrole) {
            continue;
        }
        if visit(&element, &role, &subrole) {
            return Some(());
        }
        if stop() {
            return None;
        }
        // Depth first, in tree order: the children go on the stack last first.
        let mut children = tree.children(&element);
        children.reverse();
        stack.extend(children);
    }
    Some(())
}

/// The first web area under `window`: T3 Code's page.
fn web_area<T: Tree>(tree: &T, window: &T::Element, stop: &dyn Fn() -> bool) -> Option<T::Element> {
    let mut found = None;
    walk(tree, window, MAX_NODES, stop, |element, role, _| {
        if role == "AXWebArea" {
            found = Some(element.clone());
        }
        found.is_some()
    })?;
    found
}

/// T3 Code's composer under `page`: the last text area in tree order (the composer sits below
/// the messages), never one in or under a secure field. `None` when there is none or `stop`
/// fired.
pub fn find_composer<T: Tree>(
    tree: &T,
    page: &T::Element,
    max_nodes: usize,
    stop: &dyn Fn() -> bool,
) -> Option<T::Element> {
    let mut found = None;
    walk(tree, page, max_nodes, stop, |element, role, subrole| {
        if is_composer(role, subrole) {
            found = Some(element.clone());
        }
        false
    })?;
    found
}

/// One look at T3 Code's app element `app`: its focused window's page must show `thread` (by its
/// route), and then its focused element must be a composer. When it is not, the composer of that
/// page is focused (`set_focus`) and the focus read again. The route is read again last, so a
/// page that moved on in the meantime does not count. `stop` is checked before each request.
pub fn look<T: Tree>(
    tree: &T,
    app: &T::Element,
    thread: &OpenedThread,
    stop: &dyn Fn() -> bool,
    set_focus: &dyn Fn(&T::Element) -> bool,
) -> Look {
    let out_of_time = Look::OutOfTime;
    if stop() {
        return out_of_time;
    }
    let Some(window) = tree.element(app, "AXFocusedWindow") else {
        return Look::OtherThread;
    };
    let Some(page) = web_area(tree, &window, stop) else {
        return if stop() {
            out_of_time
        } else {
            Look::OtherThread
        };
    };
    let shown = || -> Option<bool> {
        if stop() {
            return None;
        }
        Some(
            tree.url(&page, "AXURL")
                .is_some_and(|url| shows(&url, thread)),
        )
    };
    let focused = || -> Option<bool> {
        if stop() {
            return None;
        }
        let Some(element) = tree.element(app, "AXFocusedUIElement") else {
            return Some(false);
        };
        if stop() {
            return None;
        }
        let role = tree.string(&element, "AXRole").unwrap_or_default();
        if stop() {
            return None;
        }
        let subrole = tree.string(&element, "AXSubrole").unwrap_or_default();
        Some(is_composer(&role, &subrole))
    };
    let confirmed = || match shown() {
        None => out_of_time,
        Some(true) if stop() => out_of_time,
        Some(true) => Look::Composer,
        Some(false) => Look::OtherThread,
    };
    match shown() {
        None => return out_of_time,
        Some(false) => return Look::OtherThread,
        Some(true) => {}
    }
    match focused() {
        None => return out_of_time,
        Some(true) => return confirmed(),
        Some(false) => {}
    }
    let Some(composer) = find_composer(tree, &page, MAX_NODES, stop) else {
        return if stop() {
            out_of_time
        } else {
            Look::NoComposer
        };
    };
    if stop() {
        return out_of_time;
    }
    if !set_focus(&composer) {
        return Look::NoComposer;
    }
    match focused() {
        None => out_of_time,
        Some(true) => confirmed(),
        Some(false) => Look::NoComposer,
    }
}

#[cfg(target_os = "macos")]
pub use live::bring_up_live;

#[cfg(target_os = "macos")]
mod live {
    use std::time::{Duration, Instant};

    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::string::{CFString, CFStringRef};

    use super::{Look, Mac, OpenedThread, Ready, WAITS, bring_up, is_t3code, look};
    use crate::shared::ax::tree::{AXUIElementCreateApplication, AxElement, MacTree, Owned};
    use crate::shared::ax::window::ElectronSwitch;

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
    /// How long the page gets to move the focus once it was set.
    const FOCUS_SETTLE: Duration = Duration::from_millis(100);

    /// The real Mac.
    struct Live {
        began: Instant,
    }

    impl Mac for Live {
        fn front_bundle_id(&self) -> Option<String> {
            crate::shared::screen::front_app()?.bundle_id
        }

        fn look(&self, thread: &OpenedThread, deadline: Duration) -> Look {
            let stop = || self.elapsed() >= deadline;
            let Some(front) = crate::shared::screen::front_app() else {
                return Look::OtherThread;
            };
            if !is_t3code(front.bundle_id.as_deref()) {
                return Look::OtherThread;
            }
            let tree = MacTree {
                timeout_s: MESSAGE_TIMEOUT_S,
            };
            let app = tree.adopt(Owned(unsafe { AXUIElementCreateApplication(front.pid) }));
            let _electron = ElectronSwitch::on(front.pid, &app);
            let set_focus = |composer: &Owned| {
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
                std::thread::sleep(FOCUS_SETTLE);
                true
            };
            look(&tree, &app, thread, &stop, &set_focus)
        }

        fn wait(&self, time: Duration) {
            std::thread::sleep(time);
        }

        fn elapsed(&self) -> Duration {
            self.began.elapsed()
        }
    }

    /// `bring_up` on the real Mac. Blocks for up to about 15 s: run it off the main thread.
    pub fn bring_up_live(thread: &OpenedThread) -> Ready {
        let live = Live {
            began: Instant::now(),
        };
        bring_up(&live, thread, &WAITS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::privacy::fake::FakeTree;
    use std::cell::{Cell, RefCell};

    fn thread() -> OpenedThread {
        OpenedThread {
            link: "t3code://threads/env-1/thread-new".into(),
            environment_id: "env-1".into(),
            thread_id: "thread-new".into(),
        }
    }

    const OLD: &str = "t3code://app/#/env-1/thread-old";
    const NEW: &str = "t3code://app/#/env-1/thread-new";

    /// A fake Mac on a fake clock: each read of the front app and each look takes the next of
    /// its list (the last one stays). Each look costs `look_cost` on the clock.
    struct Fake {
        fronts: RefCell<Vec<Option<&'static str>>>,
        looks: RefCell<Vec<Look>>,
        look_cost: Duration,
        asked: Cell<usize>,
        clock: Cell<Duration>,
    }

    impl Fake {
        fn new(fronts: Vec<Option<&'static str>>, looks: Vec<Look>) -> Self {
            Self {
                fronts: RefCell::new(fronts),
                looks: RefCell::new(looks),
                look_cost: Duration::ZERO,
                asked: Cell::new(0),
                clock: Cell::new(Duration::ZERO),
            }
        }
    }

    fn next<T: Copy>(list: &RefCell<Vec<T>>) -> T {
        let mut list = list.borrow_mut();
        if list.len() > 1 {
            list.remove(0)
        } else {
            list[0]
        }
    }

    impl Mac for Fake {
        fn front_bundle_id(&self) -> Option<String> {
            next(&self.fronts).map(str::to_owned)
        }
        fn look(&self, _: &OpenedThread, _: Duration) -> Look {
            self.asked.set(self.asked.get() + 1);
            self.clock.set(self.clock.get() + self.look_cost);
            next(&self.looks)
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
    fn the_route_must_name_the_opened_thread() {
        assert!(shows(NEW, &thread()));
        assert!(shows("t3code://app/#/env-1/thread-new?tab=1", &thread()));
        assert!(shows("t3code://app/#/env%2D1/thread-new/", &thread()));
        assert!(!shows(OLD, &thread()));
        assert!(!shows("t3code://app/#/env-2/thread-new", &thread()));
        assert!(!shows("t3code://app/#/env-1/thread-new/files", &thread()));
        assert!(!shows("t3code://app/#/env-1", &thread()));
        assert!(!shows("t3code://app/", &thread()));
        assert!(!shows("https://evil.test/#/env-1/thread-new", &thread()));
    }

    #[test]
    fn the_dictation_waits_until_t3_code_shows_the_new_thread() {
        // Chrome, then T3 Code still on the old thread for two looks, then the new one.
        let fake = Fake::new(
            vec![CHROME, T3],
            vec![Look::OtherThread, Look::OtherThread, Look::Composer],
        );
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::Composer);
        assert_eq!(fake.asked.get(), 3);
        assert_eq!(fake.clock.get(), WAITS.poll * 3, "no fixed sleep");
    }

    #[test]
    fn an_old_thread_that_stays_starts_no_dictation_and_says_so() {
        let fake = Fake::new(vec![T3], vec![Look::OtherThread]);
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::OtherThread);
        assert!(fake.clock.get() >= WAITS.focus);
        assert!(Ready::OtherThread.message().is_some());
    }

    #[test]
    fn t3_code_that_never_comes_to_the_front_ends_the_wait_with_a_message() {
        let fake = Fake::new(vec![CHROME], vec![Look::Composer]);
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::NotInFront);
        assert!(fake.clock.get() >= WAITS.front && fake.clock.get() < WAITS.front + WAITS.poll);
        assert_eq!(fake.asked.get(), 0, "T3 Code is never looked at");
    }

    #[test]
    fn a_composer_that_never_takes_the_focus_ends_the_wait() {
        let fake = Fake::new(vec![T3], vec![Look::NoComposer]);
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::NoComposer);
        let fake = Fake::new(
            vec![T3],
            vec![Look::NoComposer, Look::NoComposer, Look::Composer],
        );
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::Composer);
    }

    #[test]
    fn another_app_taking_the_front_ends_the_wait() {
        let fake = Fake::new(vec![T3, CHROME], vec![Look::Composer]);
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::Left);
        assert_eq!(fake.asked.get(), 0);
    }

    #[test]
    fn a_look_that_ends_past_the_deadline_is_never_ready() {
        let mut fake = Fake::new(vec![T3], vec![Look::Composer]);
        fake.look_cost = WAITS.focus + Duration::from_millis(1);
        assert_eq!(bring_up(&fake, &thread(), &WAITS), Ready::NoComposer);
    }

    #[test]
    fn t3_code_is_known_by_its_bundle_id() {
        assert!(is_t3code(Some("com.t3tools.t3code")));
        assert!(is_t3code(Some("com.t3tools.t3code.nightly")));
        assert!(!is_t3code(Some("com.t3tools.t3codex")));
        assert!(!is_t3code(None));
    }

    /// T3 Code as the probe saw it: app, window, web area with its route, messages, composer.
    struct Page {
        tree: FakeTree,
        app: usize,
        page: usize,
        composer: usize,
        search: usize,
    }

    fn page(route: &str) -> Page {
        let mut tree = FakeTree::default();
        let app = tree.add(None, &[("AXRole", "AXApplication")]);
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let page = tree.add(Some(window), &[("AXRole", "AXWebArea"), ("AXURL", route)]);
        let search = tree.add(Some(page), &[("AXRole", "AXTextField")]);
        let messages = tree.add(Some(page), &[("AXRole", "AXGroup")]);
        let _code = tree.add(Some(messages), &[("AXRole", "AXTextArea")]);
        let composer = tree.add(Some(page), &[("AXRole", "AXTextArea")]);
        tree.point(app, "AXFocusedWindow", window);
        Page {
            tree,
            app,
            page,
            composer,
            search,
        }
    }

    fn never() -> bool {
        false
    }

    /// Focuses `element` in `tree`, and records it.
    fn focuser<'a>(
        tree: &'a FakeTree,
        app: usize,
        focused: &'a RefCell<Vec<usize>>,
    ) -> impl Fn(&usize) -> bool + 'a {
        move |element: &usize| {
            focused.borrow_mut().push(*element);
            tree.point(app, "AXFocusedUIElement", *element);
            true
        }
    }

    #[test]
    fn capture_in_t3_code_on_another_thread_never_takes_its_composer() {
        // T3 Code is in front on the old thread, its composer focused: that is no sign.
        let old = page(OLD);
        old.tree.point(old.app, "AXFocusedUIElement", old.composer);
        let focused = RefCell::default();
        let set = focuser(&old.tree, old.app, &focused);
        assert_eq!(
            look(&old.tree, &old.app, &thread(), &never, &set),
            Look::OtherThread
        );
        assert!(
            focused.borrow().is_empty(),
            "the focus is never moved on the old thread"
        );

        // Once the new thread is shown, its composer is focused and the look is ready.
        let new = page(NEW);
        new.tree.point(new.app, "AXFocusedUIElement", new.search);
        let set = focuser(&new.tree, new.app, &focused);
        assert_eq!(
            look(&new.tree, &new.app, &thread(), &never, &set),
            Look::Composer
        );
        assert_eq!(
            *focused.borrow(),
            [new.composer],
            "the last text area of the page"
        );
        // A page that already has its composer focused needs no focus.
        let focused = RefCell::default();
        let set = focuser(&new.tree, new.app, &focused);
        assert_eq!(
            look(&new.tree, &new.app, &thread(), &never, &set),
            Look::Composer
        );
        assert!(focused.borrow().is_empty());
    }

    #[test]
    fn a_page_with_no_route_or_no_composer_is_not_ready() {
        let mut tree = FakeTree::default();
        let app = tree.add(None, &[("AXRole", "AXApplication")]);
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let page = tree.add(Some(window), &[("AXRole", "AXWebArea")]);
        let _field = tree.add(Some(page), &[("AXRole", "AXTextArea")]);
        tree.point(app, "AXFocusedWindow", window);
        let refuse = |_: &usize| -> bool { panic!("no focus is set") };
        assert_eq!(
            look(&tree, &app, &thread(), &never, &refuse),
            Look::OtherThread
        );

        let mut tree = FakeTree::default();
        let app = tree.add(None, &[("AXRole", "AXApplication")]);
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let page = tree.add(Some(window), &[("AXRole", "AXWebArea"), ("AXURL", NEW)]);
        let secure = tree.add(
            Some(page),
            &[
                ("AXRole", "AXTextField"),
                ("AXSubrole", "AXSecureTextField"),
            ],
        );
        let under_secure = tree.add(Some(secure), &[("AXRole", "AXTextArea")]);
        tree.point(app, "AXFocusedWindow", window);
        assert_eq!(
            look(&tree, &app, &thread(), &never, &refuse),
            Look::NoComposer
        );
        assert!(!tree.was_read(under_secure, "AXRole"));
    }

    #[test]
    fn a_slow_tree_stops_at_the_deadline_before_its_next_request() {
        // Each Accessibility request costs 250 ms on a fake clock that the reads drive.
        let slow = page(NEW);
        let budget = Duration::from_secs(4);
        let cost = Duration::from_millis(250);
        let spent = || cost * slow.tree.reads.borrow().len() as u32;
        // The small page needs fewer than 30 requests: inside a budget of 40.
        let stop = || spent() >= cost * 40;
        // A page much bigger than the budget: the walk for the composer never ends in time.
        let mut big = page(NEW);
        for _ in 0..3_000 {
            big.tree.add(Some(big.page), &[("AXRole", "AXGroup")]);
        }
        let big_spent = || cost * big.tree.reads.borrow().len() as u32;
        let big_stop = || big_spent() >= budget;
        let focused = RefCell::default();
        let set = focuser(&big.tree, big.app, &focused);
        assert_eq!(
            look(&big.tree, &big.app, &thread(), &big_stop, &set),
            Look::OutOfTime
        );
        assert_eq!(big_spent(), budget, "not one request after the deadline");
        assert!(focused.borrow().is_empty());

        // The small page is ready inside its budget.
        let focused = RefCell::default();
        let set = focuser(&slow.tree, slow.app, &focused);
        assert_eq!(
            look(&slow.tree, &slow.app, &thread(), &stop, &set),
            Look::Composer
        );
        assert!(spent() < cost * 40);
    }

    #[test]
    fn privacy_the_composer_is_the_last_text_area_and_never_a_secure_field() {
        let p = page(NEW);
        assert_eq!(
            find_composer(&p.tree, &p.page, MAX_NODES, &never),
            Some(p.composer)
        );
        assert!(!is_composer("AXTextArea", "AXSecureTextField"));
        assert!(!is_composer("AXTextField", ""));
        // A tree that loops has an end.
        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let group = tree.add(Some(window), &[("AXRole", "AXGroup")]);
        tree.link(group, window);
        assert_eq!(find_composer(&tree, &window, MAX_NODES, &never), None);
    }
}

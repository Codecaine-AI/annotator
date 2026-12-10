//! The front window as Capture reads it on one press: found by its window id, never by its
//! place, with its title, document, outline and the selected text of its focused element.
//!
//! - The window is the front app's first normal window (layer 0, front to back) whose
//!   Accessibility window gives that id (`choose`). A popover or an AutoFill panel is never it:
//!   it is not on layer 0, its Accessibility window is a popover, or the app does not list it.
//! - The selection is `AXSelectedText` of the app's focused element, read only when that element
//!   is in the window and is no text field, search field or secure field, nor under one
//!   (`selected_text`, `privacy::selection_allowed`).
//! - An Electron app whose tree is off gets it turned on for the read and off again after it
//!   (`ElectronSwitch`), so the app is left as it was found.
//!
//! Nothing here applies the sensitive-app rule: the caller asks `privacy::is_sensitive_app`
//! before it reads anything.

use crate::shared::privacy::Tree;
use crate::shared::screen::RawWindow;

use super::walk::{Miss, Outline};

/// The smallest window that can be the front window, in points: a panel smaller than this is a
/// tooltip or a badge.
const MIN_SIDE_PT: f64 = 40.0;

/// How many ancestors a selection climbs to reach its window.
const MAX_ANCESTORS: usize = 64;

/// The front app's windows that can be its front window: on layer 0, visible and not tiny,
/// front to back. Popovers, menus and AutoFill panels sit on higher layers.
pub fn candidates(raw: &[RawWindow], pid: i32) -> Vec<&RawWindow> {
    raw.iter()
        .filter(|w| {
            w.pid == pid
                && w.layer == 0
                && w.alpha > 0.01
                && w.bounds[2] >= MIN_SIDE_PT
                && w.bounds[3] >= MIN_SIDE_PT
        })
        .collect()
}

/// The front window among `candidates` (front to back) and its Accessibility window, if one
/// proves it. `find` looks a candidate's Accessibility window up by id (`walk::find_window`);
/// `popover` says whether a found one is a popover or an AutoFill panel.
///
/// A candidate the app does not list (`Miss::NoWindow`) or whose Accessibility window is a
/// popover is skipped for the next one. Any other miss ends the search on that candidate with
/// no Accessibility window: it is the front window, and nothing proves which tree is its.
/// With no candidate left, the first candidate is the window, without a tree.
pub fn choose<W>(
    candidates: &[&RawWindow],
    mut find: impl FnMut(&RawWindow) -> Result<W, Miss>,
    popover: impl Fn(&W) -> bool,
) -> Option<(usize, Option<W>)> {
    for (at, window) in candidates.iter().enumerate() {
        match find(window) {
            Ok(found) if popover(&found) => continue,
            Ok(found) => return Some((at, Some(found))),
            Err(Miss::NoWindow) => continue,
            Err(_) => return Some((at, None)),
        }
    }
    (!candidates.is_empty()).then_some((0, None))
}

/// The selected text of `focused`, as an app shot may keep it (`privacy::selection`), or
/// `None`. Reads the role and subrole of `focused` and of each ancestor up to its window first;
/// `AXSelectedText` is read only when that window is the front window (`is_window`) and
/// `privacy::selection_allowed` says the path holds no field whose selection is typed text. A
/// read that fails gives no selection.
pub fn selected_text<T: Tree>(
    tree: &T,
    focused: &T::Element,
    is_window: &dyn Fn(&T::Element) -> bool,
    stop: &dyn Fn() -> bool,
) -> Option<String> {
    let mut chain = Vec::new();
    let mut at = Some(focused.clone());
    let mut window = None;
    while let Some(element) = at {
        if stop() || chain.len() > MAX_ANCESTORS {
            return None;
        }
        let role = tree.try_string(&element, "AXRole").ok()??;
        let subrole = tree
            .try_string(&element, "AXSubrole")
            .ok()?
            .unwrap_or_default();
        let is_top = role == "AXWindow";
        chain.push((role, subrole));
        if is_top {
            window = Some(element);
            break;
        }
        at = tree.element(&element, "AXParent");
    }
    let window = window?;
    if !is_window(&window) || !crate::shared::privacy::selection_allowed(&chain) || stop() {
        return None;
    }
    let raw = tree.string(focused, "AXSelectedText")?;
    crate::shared::privacy::selection(&raw)
}

/// What one read of the front window gave, before the privacy policy's last word
/// (`features::capture` applies it).
#[derive(Clone, Debug, Default)]
pub struct WindowRead {
    /// The window the read is of.
    pub window: Option<RawWindow>,
    /// The Accessibility title, when the window server gave none.
    pub title: Option<String>,
    /// `AXDocument`: a file path or a URL.
    pub document: Option<String>,
    pub outline: Outline,
    pub selection: Option<String>,
    /// Whether an Accessibility window was found for it.
    pub found: bool,
}

#[cfg(target_os = "macos")]
pub use mac::read;

#[cfg(target_os = "macos")]
mod mac {
    use std::time::{Duration, Instant};

    use super::{WindowRead, candidates, choose, selected_text};
    use crate::shared::ax::tree::{AXUIElementCreateApplication, MacTree, Owned};
    use crate::shared::ax::walk::{LIMITS, find_window, walk};
    use crate::shared::ax::window::{
        AppWindows, is_electron, manual_accessibility, set_manual_accessibility, window_id,
    };
    use crate::shared::privacy::Tree;
    use crate::shared::screen::RawWindow;

    /// Each Accessibility message gives up after this.
    const MESSAGE_TIMEOUT_S: f32 = 0.25;
    /// How long an Electron app gets to build its tree once it is turned on.
    const ELECTRON_WAKE: Duration = Duration::from_millis(400);

    /// Turns an Electron app's tree on for one read when it was off, and off again when
    /// dropped, so the app is left as it was found. Any other app is not touched.
    struct ElectronSwitch<'a> {
        app: &'a Owned,
        set: bool,
    }

    impl<'a> ElectronSwitch<'a> {
        fn on(pid: i32, app: &'a Owned) -> Self {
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

    /// Reads the front window of the app `pid` from the window list `raw` (front to back):
    /// title, document, outline and selection, within `LIMITS.deadline` after the Electron
    /// wait.
    pub fn read(pid: i32, raw: &[RawWindow]) -> WindowRead {
        let candidates = candidates(raw, pid);
        if candidates.is_empty() {
            return WindowRead::default();
        }
        let tree = MacTree {
            timeout_s: MESSAGE_TIMEOUT_S,
        };
        let app = tree.adopt(Owned(unsafe { AXUIElementCreateApplication(pid) }));
        let _electron = ElectronSwitch::on(pid, &app);
        let began = Instant::now();
        let stop = || began.elapsed() > LIMITS.deadline;
        let windows = AppWindows {
            tree: &tree,
            app: &app,
        };
        let chosen = choose(
            &candidates,
            |w| find_window(&windows, w.id, w.bounds, &w.title, &stop),
            |found| {
                let role = tree.string(found, "AXRole").unwrap_or_default();
                let subrole = tree.string(found, "AXSubrole").unwrap_or_default();
                role != "AXWindow" || crate::shared::privacy::is_popover("", &subrole)
            },
        );
        let Some((at, element)) = chosen else {
            return WindowRead::default();
        };
        let window = candidates[at].clone();
        let mut read = WindowRead {
            window: Some(window.clone()),
            ..WindowRead::default()
        };
        let Some(element) = element else {
            return read;
        };
        read.found = true;
        read.document = tree.url(&element, "AXDocument");
        if window.title.trim().is_empty() {
            read.title = tree.string(&element, "AXTitle");
        }
        let internal = read
            .document
            .as_deref()
            .is_some_and(crate::shared::privacy::is_internal_url);
        if !internal {
            read.outline = walk(&tree, &element, &LIMITS, &stop);
        }
        let key = tree.key(&element);
        read.selection = tree
            .element(&app, "AXFocusedUIElement")
            .and_then(|focused| {
                selected_text(
                    &tree,
                    &focused,
                    &|w: &Owned| {
                        window_id(w).map_or_else(|| tree.key(w) == key, |id| id == window.id)
                    },
                    &stop,
                )
            });
        read
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::privacy::fake::FakeTree;

    fn never() -> bool {
        false
    }

    fn window(id: u32, layer: i32, bounds: [f64; 4]) -> RawWindow {
        RawWindow {
            id,
            pid: 42,
            owner: "Safari".into(),
            title: String::new(),
            bounds,
            layer,
            alpha: 1.0,
        }
    }

    const MAIN: [f64; 4] = [0.0, 25.0, 1200.0, 800.0];
    const PANEL: [f64; 4] = [300.0, 200.0, 320.0, 180.0];

    #[test]
    fn privacy_the_front_window_is_never_an_autofill_panel_or_popover() {
        // An AutoFill panel on a higher layer is not a candidate at all.
        let raw = vec![window(9, 3, PANEL), window(7, 0, MAIN), window(8, 0, MAIN)];
        let found = candidates(&raw, 42);
        assert_eq!(found.iter().map(|w| w.id).collect::<Vec<_>>(), [7, 8]);

        // One on layer 0 that the app does not list as a window is skipped.
        let raw = vec![window(9, 0, PANEL), window(7, 0, MAIN)];
        let found = candidates(&raw, 42);
        let chosen = choose(
            &found,
            |w| {
                if w.id == 9 {
                    Err(Miss::NoWindow)
                } else {
                    Ok(w.id)
                }
            },
            |_| false,
        );
        assert_eq!(chosen, Some((1, Some(7))));

        // One the app lists, but as a popover, is skipped too.
        let chosen = choose(&found, |w| Ok(w.id), |id| *id == 9);
        assert_eq!(chosen, Some((1, Some(7))));
    }

    #[test]
    fn a_front_window_that_nothing_proves_has_no_tree_and_another_window_is_never_read() {
        let raw = vec![window(7, 0, MAIN), window(8, 0, MAIN)];
        let found = candidates(&raw, 42);
        let chosen = choose(
            &found,
            |w| if w.id == 7 { Err(Miss::NoId) } else { Ok(w.id) },
            |_| false,
        );
        assert_eq!(chosen, Some((0, None)));
        let none: Vec<&RawWindow> = Vec::new();
        assert_eq!(choose(&none, |w| Ok(w.id), |_: &u32| false), None);
    }

    /// A window with web text, a text field, a search field, a secure field and a text area,
    /// each with selected text.
    fn page() -> (FakeTree, [usize; 7]) {
        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let web = tree.add(Some(window), &[("AXRole", "AXWebArea")]);
        let text = tree.add(
            Some(web),
            &[
                ("AXRole", "AXStaticText"),
                ("AXSelectedText", "small diff gates"),
            ],
        );
        let field = tree.add(
            Some(web),
            &[
                ("AXRole", "AXTextField"),
                ("AXSelectedText", "typed-in-field"),
            ],
        );
        let search = tree.add(
            Some(window),
            &[
                ("AXRole", "AXTextField"),
                ("AXSubrole", "AXSearchField"),
                ("AXSelectedText", "typed-in-search"),
            ],
        );
        let secure = tree.add(
            Some(web),
            &[
                ("AXRole", "AXTextField"),
                ("AXSubrole", "AXSecureTextField"),
                ("AXSelectedText", "hunter2"),
            ],
        );
        let area = tree.add(
            Some(window),
            &[
                ("AXRole", "AXTextArea"),
                ("AXSelectedText", "a paragraph of a document"),
            ],
        );
        (tree, [window, web, text, field, search, secure, area])
    }

    #[test]
    fn privacy_the_selection_is_read_in_page_text_and_a_document_but_never_in_a_field() {
        let (tree, [window, _, text, field, search, secure, area]) = page();
        let front = |w: &usize| *w == window;
        let select = |element: usize| selected_text(&tree, &element, &front, &never);
        assert_eq!(select(text).as_deref(), Some("small diff gates"));
        assert_eq!(select(area).as_deref(), Some("a paragraph of a document"));
        for typed in [field, search, secure] {
            assert_eq!(select(typed), None);
            assert!(!tree.was_read(typed, "AXSelectedText"), "{typed} was asked");
        }
    }

    #[test]
    fn privacy_a_selection_under_a_secure_field_or_in_an_autofill_panel_is_never_read() {
        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let secure = tree.add(Some(window), &[("AXRole", "AXSecureTextField")]);
        let inner = tree.add(
            Some(secure),
            &[("AXRole", "AXStaticText"), ("AXSelectedText", "hunter2")],
        );
        let panel = tree.add(
            Some(window),
            &[("AXRole", "AXGroup"), ("AXSubrole", "AXAutoFillPanel")],
        );
        let saved = tree.add(
            Some(panel),
            &[
                ("AXRole", "AXStaticText"),
                ("AXSelectedText", "kit@example.com"),
            ],
        );
        let front = |w: &usize| *w == window;
        for element in [inner, saved] {
            assert_eq!(selected_text(&tree, &element, &front, &never), None);
            assert!(!tree.was_read(element, "AXSelectedText"));
        }
    }

    #[test]
    fn privacy_a_selection_in_another_window_or_one_that_cannot_be_traced_is_never_read() {
        let (tree, [_, _, text, ..]) = page();
        assert_eq!(selected_text(&tree, &text, &|_| false, &never), None);
        assert!(!tree.was_read(text, "AXSelectedText"));

        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let text = tree.add(
            Some(window),
            &[("AXRole", "AXStaticText"), ("AXSelectedText", "words")],
        );
        tree.fail(text, "AXSubrole");
        assert_eq!(selected_text(&tree, &text, &|w| *w == window, &never), None);
    }

    #[test]
    fn privacy_a_selection_loses_keys_and_url_secrets_and_stops_at_8000_characters() {
        let mut tree = FakeTree::default();
        let window = tree.add(None, &[("AXRole", "AXWindow")]);
        let key = format!("ghp_{}", "a".repeat(36));
        let raw = format!("see https://kit:pw@a.dev/x?token=1#top and {key}\nnext  line");
        let text = tree.add(
            Some(window),
            &[("AXRole", "AXStaticText"), ("AXSelectedText", raw.as_str())],
        );
        assert_eq!(
            selected_text(&tree, &text, &|w| *w == window, &never).as_deref(),
            Some("see https://a.dev/x and [***]\nnext line")
        );

        let long = "word ".repeat(3_000);
        let kept = crate::shared::privacy::selection(&long).unwrap();
        assert_eq!(
            kept.chars().count(),
            crate::shared::privacy::SELECTION_MAX_CHARS
        );
        assert!(kept.ends_with('…'));
    }
}

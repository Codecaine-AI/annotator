//! Reading one window's Accessibility tree: the text outline (`walk`), the URL it shows
//! (`window_url`) and which of an app's Accessibility windows is the window server's window
//! (`find_window`). Annotate's app shots and Capture read through it. What may be read and kept
//! is `crate::shared::privacy`'s to say.
//!
//! Popovers and AutoFill panels are not the window: `walk` skips them and what is under them
//! (`privacy::is_popover`), so a Safari AutoFill list never lands in an outline.

use std::collections::HashSet;
use std::time::Duration;

use crate::shared::privacy::Tree;

/// How far one walk goes.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub depth: usize,
    pub nodes: usize,
    pub bytes: usize,
    pub deadline: Duration,
}

pub const LIMITS: Limits = Limits {
    depth: 12,
    nodes: 1_500,
    bytes: 64 * 1024,
    deadline: Duration::from_millis(1_500),
};

/// A window's text outline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    /// One element per line, indented two spaces per level.
    pub lines: Vec<String>,
    pub nodes: usize,
    /// The cap that cut the walk (`depth`, `nodes`, `bytes`) or `timeout`.
    pub truncated: Option<&'static str>,
    /// The `AXURL` of each web area met, in order: the first is the top one.
    pub urls: Vec<String>,
    /// Whether the walk met a sheet or a drawer under the window, or an element it could not
    /// name, which could be one (`privacy::is_sheet`). Its text is never read; Capture takes no
    /// image of such a window.
    pub sheet: bool,
}

/// `AXStaticText` → `static text`.
pub fn role_name(role: &str) -> String {
    let mut name = String::new();
    for c in role.strip_prefix("AX").unwrap_or(role).chars() {
        if c.is_uppercase() && !name.is_empty() {
            name.push(' ');
        }
        name.extend(c.to_lowercase());
    }
    if name.is_empty() {
        "element".into()
    } else {
        name
    }
}

/// `button "Save" #save`: one element as a line of the outline.
fn line(node: &crate::shared::privacy::Node, depth: usize) -> String {
    let role = if node.subrole == "AXSecureTextField" {
        "secure text field".to_owned()
    } else {
        role_name(&node.role)
    };
    let mut out = format!("{}{role}", "  ".repeat(depth));
    let label = node
        .value
        .as_ref()
        .or(node.title.as_ref())
        .or(node.description.as_ref());
    if let Some(label) = label {
        out.push_str(&format!(" \"{label}\""));
    }
    if let Some(id) = &node.identifier {
        out.push_str(&format!(" #{id}"));
    }
    out
}

/// Walks the tree under `root` in document order. It reads each element's role and subrole
/// first, then its names, and its value only where `crate::shared::privacy` allows (`privacy::read`);
/// nothing under an input is read. `stop` is checked before every read: when it fires the
/// outline keeps what it has and says `timeout`.
pub fn walk<T: Tree>(
    tree: &T,
    root: &T::Element,
    limits: &Limits,
    stop: &dyn Fn() -> bool,
) -> Outline {
    let mut out = Outline::default();
    let mut bytes = 0;
    let mut visited = HashSet::new();
    let mut stack = vec![(root.clone(), 0_usize)];
    while let Some((element, depth)) = stack.pop() {
        if !visited.insert(tree.key(&element)) {
            continue;
        }
        if out.nodes >= limits.nodes {
            out.truncated = Some("nodes");
            break;
        }
        if stop() {
            out.truncated = Some("timeout");
            break;
        }
        // An element whose role or subrole read fails could be anything, a secure field or an
        // AutoFill panel too: none of it is read. One that has none is read as before.
        let Ok(role) = tree.try_string(&element, "AXRole") else {
            out.sheet = true;
            continue;
        };
        if stop() {
            out.truncated = Some("timeout");
            break;
        }
        let Ok(subrole) = tree.try_string(&element, "AXSubrole") else {
            out.sheet = true;
            continue;
        };
        let (role, subrole) = (role.unwrap_or_default(), subrole.unwrap_or_default());
        if depth > 0 && crate::shared::privacy::is_sheet(&role, &subrole) {
            out.sheet = true;
        }
        // A popover, an AutoFill panel or a sheet floats over the window or holds a form of
        // its own: none of it is read, not even its names.
        if depth > 0 && crate::shared::privacy::is_popover(&role, &subrole) {
            continue;
        }
        let Some((node, descend)) =
            crate::shared::privacy::read(tree, &element, &role, &subrole, stop)
        else {
            out.truncated = Some("timeout");
            break;
        };
        let text = line(&node, depth);
        if bytes + text.len() + 1 > limits.bytes {
            out.truncated = Some("bytes");
            break;
        }
        bytes += text.len() + 1;
        out.lines.push(text);
        out.nodes += 1;
        if role == "AXWebArea" {
            if stop() {
                out.truncated = Some("timeout");
                break;
            }
            out.urls.extend(tree.url(&element, "AXURL"));
        }
        if !descend {
            continue;
        }
        if stop() {
            out.truncated = Some("timeout");
            break;
        }
        // A list of children that cannot be read could hold a sheet: say so, as for a role.
        let children = tree.try_children(&element).unwrap_or_else(|_| {
            out.sheet = true;
            Vec::new()
        });
        if depth >= limits.depth {
            if !children.is_empty() {
                out.truncated = Some("depth");
            }
            continue;
        }
        stack.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
    }
    out
}

/// The URL a window shows: the web area's `AXURL` that is the window's `AXDocument`, else
/// `AXDocument`, else the first web area's URL (a browser that names no document).
pub fn window_url(document: Option<&str>, web_areas: &[String]) -> Option<String> {
    let bare = |url: &str| url.split('#').next().unwrap_or(url).to_owned();
    document
        .and_then(|document| web_areas.iter().find(|url| bare(url) == bare(document)))
        .map(String::as_str)
        .or(document)
        .or(web_areas.first().map(String::as_str))
        .map(str::to_owned)
}

/// An app's Accessibility windows, as finding the captured one asks for them. The real one
/// talks to the Accessibility API (`mac::AppWindows`); tests use a fake.
pub trait Windows {
    type Window;
    /// The app's `AXWindows`.
    fn windows(&self) -> Vec<Self::Window>;
    /// The window server's id of a window, when the app's element gives it.
    fn id(&self, window: &Self::Window) -> Option<u32>;
    /// `AXPosition` or `AXSize` of a window.
    fn pair(&self, window: &Self::Window, attribute: &'static str) -> Option<[f64; 2]>;
    /// A window's `AXTitle`.
    fn title(&self, window: &Self::Window) -> Option<String>;
}

/// Without its id, an app's only window is the captured one when its position and size are
/// this close to the window server's.
const WINDOW_SLOP_PT: f64 = 2.0;

/// Why a window has no shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// None of the app's Accessibility windows has the captured window's id.
    NoWindow,
    /// The app's windows do not give their ids, and it has more than one: nothing proves
    /// which of them is the captured one.
    NoId,
    /// The app's only window gives no id and is not where the captured one is.
    OtherPlace,
    /// The app's only window gives no id and has another title.
    OtherTitle,
    /// The walk's time ran out, or the capture no longer wants the shot.
    Stopped,
}

impl Miss {
    /// For the log.
    pub fn reason(self) -> &'static str {
        match self {
            Self::NoWindow => "none of the app's Accessibility windows has its id",
            Self::NoId => "the app's Accessibility windows give no window id",
            Self::OtherPlace => "the app's one window gives no id and is at another place",
            Self::OtherTitle => "the app's one window gives no id and has another title",
            Self::Stopped => "the app did not show its windows in time",
        }
    }
}

/// The Accessibility window of the captured window: the one of the app's windows that gives
/// the window server's `id`. Nothing else proves it. A window's place and title do not: the
/// captured window may have moved or closed since the window server was asked, and another
/// window of the app may be at its old place with a title that begins the same.
///
/// When a window gives no id, the place and title are taken as proof only if it is the app's
/// one window: it must be at `bounds` (global points, within `WINDOW_SLOP_PT`), and its
/// `AXTitle` must be `title`, begin with it or the other way round (a browser's Accessibility
/// title is the window's title and more), or be missing on either side.
///
/// There is no second guess. Any other case is a `Miss` and no shot is taken: the app's
/// focused window may be another window than the captured one, and a shot must never carry a
/// window id that its tree is not of.
///
/// `stop` is checked before every question to the app, as `walk` does: an app that hangs
/// costs the walk's one deadline, not a timeout per window.
pub fn find_window<W: Windows>(
    app: &W,
    id: u32,
    bounds: [f64; 4],
    title: &str,
    stop: &dyn Fn() -> bool,
) -> Result<W::Window, Miss> {
    let ask = || if stop() { Err(Miss::Stopped) } else { Ok(()) };
    ask()?;
    let mut windows = app.windows();
    let mut without_id = 0;
    for at in 0..windows.len() {
        ask()?;
        match app.id(&windows[at]) {
            Some(own) if own == id => return Ok(windows.swap_remove(at)),
            Some(_) => {}
            None => without_id += 1,
        }
    }
    if without_id == 0 {
        return Err(Miss::NoWindow);
    }
    if windows.len() != 1 {
        return Err(Miss::NoId);
    }
    let window = windows.remove(0);
    let near = |a: f64, b: f64| (a - b).abs() <= WINDOW_SLOP_PT;
    ask()?;
    let at_place = app
        .pair(&window, "AXPosition")
        .is_some_and(|[x, y]| near(x, bounds[0]) && near(y, bounds[1]));
    if !at_place {
        return Err(Miss::OtherPlace);
    }
    ask()?;
    let sized = app
        .pair(&window, "AXSize")
        .is_some_and(|[w, h]| near(w, bounds[2]) && near(h, bounds[3]));
    if !sized {
        return Err(Miss::OtherPlace);
    }
    let title = title.trim();
    if !title.is_empty() {
        ask()?;
        let other = app.title(&window).is_some_and(|own| {
            let own = own.trim();
            !own.starts_with(title) && !title.starts_with(own)
        });
        if other {
            return Err(Miss::OtherTitle);
        }
    }
    Ok(window)
}

//! What app state may keep. Every collector goes through here before it stores a string: the
//! click and mark lookups (`crate::ax`), the window log and the capture's window title
//! (`crate::windows`, `crate::capture`), dev-page events (`crate::page`) and app shots
//! (`crate::appshot`), and Capture's app shot (`crate::features::capture`).
//!
//! The rules:
//! - A value is kept only for static text. A text field, text area, combo box, search field or
//!   secure field keeps its role and name, and its value and everything under it are dropped:
//!   text under an input is that input's value.
//! - Every string is one line of at most `MAX_CHARS`, and a URL inside it loses its query, its
//!   fragment and its `user:password@`, with a scheme or without one.
//! - A key of a listed shape (`mask_keys`) becomes `KEY_MARKER`, before the length cut.
//! - A password manager (`SENSITIVE_APPS`) gives its app name and nothing else.
//! - A browser's own pages (`chrome://`, `about:`) give no tree.
//! - A place (`model::Place`) reads ids on the element and its parents, the address of
//!   the outermost web area, and `AXSelected` of the element that carries the id, as a boolean
//!   only (`selected`). A place id is a reference the app set, never typed text, so it is read
//!   in and under an input too (a `contenteditable` editor is a text area): there the climb
//!   keeps only place ids (`kind:value`) and reads nothing else, and the hit still keeps only
//!   the input's role and name. A secure field, or an element under one, gives no place
//!   (`gives_place`), nor does a path where a failed read hides whether it has one
//!   (`unsure_secure`).
//!
//! - Popovers and AutoFill panels are not part of a window (`is_popover`): an outline skips
//!   them, and Capture reads no selection in one.
//! - Capture's selection (`AXSelectedText`) is left out in a text field, a search field and a
//!   secure field, or under one (`selection_allowed`). What is kept goes through the key masks
//!   and the URL rule line by line, and is cut at `SELECTION_MAX_CHARS` (`selection`).
//!
//! Text an app shows as static text (a code in a message, say) is kept: it is on the keyframe
//! image too.

/// The longest string app state keeps.
pub const MAX_CHARS: usize = 200;

/// Apps whose windows are secrets, by exact bundle id (read with `mdls -name
/// kMDItemCFBundleIdentifier`): 1Password, Bitwarden, Keychain Access, Passwords and LastPass.
pub const SENSITIVE_APPS: [&str; 5] = [
    "com.1password.1password",
    "com.bitwarden.desktop",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    "com.lastpass.LastPass",
];

/// URL schemes of a browser's own pages (settings, history, saved passwords).
const INTERNAL_URLS: [&str; 9] = [
    "chrome://",
    "edge://",
    "brave://",
    "vivaldi://",
    "chrome-extension://",
    "arc://",
    "safari-web-extension://",
    "about:",
    "safari-resource:",
];

/// A sensitive app gives no title, URL, tree, label, identifier or document.
pub fn is_sensitive_app(bundle_id: Option<&str>) -> bool {
    bundle_id.is_some_and(|id| SENSITIVE_APPS.contains(&id))
}

/// A browser's own page gives no tree.
pub fn is_internal_url(url: &str) -> bool {
    let url = url.trim_start().to_ascii_lowercase();
    INTERNAL_URLS.iter().any(|scheme| url.starts_with(scheme))
}

/// Roles whose value is what the user typed. Their value is never read, nor anything under them.
pub fn is_input(role: &str, subrole: &str) -> bool {
    subrole == "AXSecureTextField"
        || matches!(
            role,
            "AXSecureTextField" | "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField"
        )
}

/// A password field, by role or subrole.
pub fn is_secure(role: &str, subrole: &str) -> bool {
    role == "AXSecureTextField" || subrole == "AXSecureTextField"
}

/// Whether a place may be read for the element first in `chain` (its `(role, subrole)`, then
/// each ancestor's up to its window): not when it is a secure field or sits under one. An
/// input (`input_over`) still gives a place: place ids are references the app set, not what
/// the user typed, so the climb reads them in and under an input, and only them.
pub fn gives_place(chain: &[(String, String)]) -> bool {
    !chain.iter().any(|(role, subrole)| is_secure(role, subrole))
}

/// A read that failed or got no answer in time, as against an attribute with no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadFailed;

/// Whether an element may be a secure field that a failed read hides, so its path gives no
/// place: its role could not be read, or it is an input whose subrole could not be read (a
/// secure field may say so only in its subrole).
pub fn unsure_secure(
    role: &Result<Option<String>, ReadFailed>,
    subrole: &Result<Option<String>, ReadFailed>,
) -> bool {
    match role {
        Err(ReadFailed) => true,
        Ok(role) => subrole.is_err() && is_input(role.as_deref().unwrap_or_default(), ""),
    }
}

/// Whether an element's `AXValue` may be read at all: only static text shows its value as
/// text on screen. Ask this before the read, so a typed value never leaves its app.
pub fn reads_value(role: &str, subrole: &str) -> bool {
    role == "AXStaticText" && !is_input(role, subrole)
}

/// One element as the Accessibility tree gave it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub role: String,
    pub subrole: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub identifier: Option<String>,
    pub value: Option<String>,
}

/// The node as it may be stored, and whether what is under it may be read. An input keeps its
/// role and its names (title, description and identifier, which the app's developer wrote),
/// and nothing under it is read.
pub fn node(raw: Node) -> (Node, bool) {
    let input = is_input(&raw.role, &raw.subrole);
    let keep = |s: Option<String>| s.as_deref().and_then(text);
    let value = if reads_value(&raw.role, &raw.subrole) {
        keep(raw.value)
    } else {
        None
    };
    (
        Node {
            title: keep(raw.title),
            description: keep(raw.description),
            identifier: keep(raw.identifier),
            value,
            role: raw.role,
            subrole: raw.subrole,
        },
        !input,
    )
}

/// Read access to an Accessibility tree. The click and mark lookups (`crate::ax`) and app shots
/// (`crate::appshot`) read through it, so tests run them over a fake tree that records every
/// attribute asked for.
pub trait Tree {
    type Element: Clone;
    /// A string attribute; `None` when it is missing, empty or not a string.
    fn string(&self, element: &Self::Element, attribute: &'static str) -> Option<String>;
    /// `string`, with `Err` when the read failed rather than found no value.
    fn try_string(
        &self,
        element: &Self::Element,
        attribute: &'static str,
    ) -> Result<Option<String>, ReadFailed> {
        Ok(self.string(element, attribute))
    }
    /// A URL attribute (`AXURL`, `AXDocument`) as text.
    fn url(&self, element: &Self::Element, attribute: &'static str) -> Option<String>;
    /// A boolean attribute; `None` when it is missing or not a boolean. Never read as text.
    fn boolean(&self, element: &Self::Element, attribute: &'static str) -> Option<bool>;
    /// An element attribute (`AXParent`, `AXWindow`).
    fn element(&self, element: &Self::Element, attribute: &'static str) -> Option<Self::Element>;
    fn children(&self, element: &Self::Element) -> Vec<Self::Element>;
    /// `children`, with `Err` when the read failed rather than found none.
    fn try_children(&self, element: &Self::Element) -> Result<Vec<Self::Element>, ReadFailed> {
        Ok(self.children(element))
    }
    /// The same number for the same element, to walk each one once.
    fn key(&self, element: &Self::Element) -> u64;
}

/// Reads an element's names (its `role` and `subrole` are read already) and, for static text
/// only, its value. This is the one place that asks for `AXValue`. `stop` is checked before each
/// read; `None` when it fired. Returns the node as it may be stored and whether what is under
/// it may be read (`node`).
pub fn read<T: Tree>(
    tree: &T,
    element: &T::Element,
    role: &str,
    subrole: &str,
    stop: &dyn Fn() -> bool,
) -> Option<(Node, bool)> {
    let mut raw = Node {
        role: role.to_owned(),
        subrole: subrole.to_owned(),
        ..Node::default()
    };
    for (attribute, slot) in [
        ("AXTitle", &mut raw.title),
        ("AXDescription", &mut raw.description),
        ("AXIdentifier", &mut raw.identifier),
    ] {
        if stop() {
            return None;
        }
        *slot = tree.string(element, attribute);
    }
    if reads_value(role, subrole) {
        if stop() {
            return None;
        }
        raw.value = tree.string(element, "AXValue");
    }
    Some(node(raw))
}

/// For a place (`crate::ax`, `model::Place`): whether the element that carries the place
/// id is selected (a choice such as `role="option"` with `aria-selected`). This is the one read
/// of `AXSelected`. It is read as a boolean, never as text, and only on that one element, which
/// is never a secure field nor under one (`gives_place`).
pub fn selected<T: Tree>(tree: &T, element: &T::Element) -> Option<bool> {
    tree.boolean(element, "AXSelected")
}

/// For a point lookup: the nearest input in `chain`, which holds the `(role, subrole)` of the
/// element under the point first and then of each ancestor up to its window. Text under an
/// input is that input's value, so the lookup names the input and reads no value.
pub fn input_over(chain: &[(String, String)]) -> Option<usize> {
    chain
        .iter()
        .position(|(role, subrole)| is_input(role, subrole))
}

/// One line of at most `max` characters (never more than `MAX_CHARS`), URLs in it without
/// their query, fragment and login (`bare_token`). `None` when nothing is left.
pub fn clip(raw: &str, max: usize) -> Option<String> {
    // On the joined text, so a PEM block still reads as one, and before the cut.
    clip_masked(raw, max, |compact| mask_keys(compact))
}

/// `clip` with `mask` in place of `mask_keys`.
fn clip_masked(raw: &str, max: usize, mask: impl Fn(&str) -> String) -> Option<String> {
    let max = max.clamp(1, MAX_CHARS);
    let compact = raw
        .split_whitespace()
        .map(bare_token)
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if compact.is_empty() {
        return None;
    }
    let compact = mask(&compact);
    Some(if compact.chars().count() <= max {
        compact
    } else {
        let cut: String = compact.chars().take(max - 1).collect();
        format!("{}…", cut.trim_end())
    })
}

/// `clip` at `MAX_CHARS`: any string app state stores.
pub fn text(raw: &str) -> Option<String> {
    clip(raw, MAX_CHARS)
}

/// What stands in for a masked key: no ASCII letter or digit, so nothing that reads words
/// can score it.
pub const KEY_MARKER: &str = "[***]";

/// Labels that follow `sk-` in a vendor's key.
const SK_LABELS: [&str; 7] = [
    "ant-api03-",
    "ant-admin01-",
    "ant-oat01-",
    "proj-",
    "svcacct-",
    "admin-",
    "or-v1-",
];

/// `text` with each whole key of a listed shape replaced by `KEY_MARKER`. A key starts at the
/// start or after a character that is not an ASCII letter or digit (for `sk-`, not `-` either).
/// It is a list of shapes, not a secret scanner.
pub fn mask_keys(text: &str) -> String {
    mask_spans(text, &key_spans(text))
}

/// The byte ranges of `text` that hold a whole key of a listed shape, in order.
fn key_spans(text: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let key = (bytes[at].is_ascii() && !before.is_some_and(|b| b.is_ascii_alphanumeric()))
            .then(|| key_at(&text[at..], before == Some(b'-')))
            .flatten();
        match key {
            Some(len) => {
                spans.push(at..at + len);
                at += len;
            }
            None => at += 1,
        }
    }
    spans
}

/// `text` with each of `spans` replaced by one `KEY_MARKER`. Spans that overlap or touch
/// become one; each must start and end on a character boundary.
fn mask_spans(text: &str, spans: &[std::ops::Range<usize>]) -> String {
    let mut spans = spans.to_vec();
    spans.sort_by_key(|span| span.start);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut masked = false;
    for span in spans {
        if span.end <= copied {
            continue;
        }
        if !masked || span.start > copied {
            out.push_str(&text[copied..span.start]);
            out.push_str(KEY_MARKER);
            masked = true;
        }
        copied = span.end;
    }
    out.push_str(&text[copied..]);
    out
}

/// How a key of a listed shape starts (`key_at`). A key that a line break wraps can have this
/// split too, so it is matched in the text with the breaks taken out.
const KEY_STARTS: [&str; 13] = [
    "AKIA",
    "ASIA",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "xox",
    "AIza",
    "sk-",
    "eyJ",
    "-----BEGIN ",
];

/// How far past its start a wrapped key is looked for: longer than any listed shape but a PEM
/// block.
const WRAPPED_KEY_MAX: usize = 16 * 1024;

/// `mask_keys` for text with line breaks: a key that line breaks wrap is masked too, each piece
/// of it on its own line, as is a key inside one line. Keys are matched in a view of `text` with
/// the breaks taken out, under these rules:
///
/// - A line's start is always a key's start boundary, whatever ends the line before it.
/// - A break is always a key's end: a key that ends where a line ends is a key, even when the
///   next line goes on with letters (`AKIA…` exactly 20 long, then a line that starts a word).
/// - Each start is tried, also one inside a key found before, so a key at a line's end never
///   hides one that starts the next line.
/// - Of the ends a key can have (each break after it, or the end of its run), the longest wins.
///   A key of no fixed length (`ghp_`, `sk-`, `xox`, `eyJ`) that ends a line so takes the next
///   line's first word with it: more is masked, never less.
fn mask_wrapped_keys(text: &str) -> String {
    let mut view = String::with_capacity(text.len());
    let mut origin = Vec::with_capacity(text.len());
    // Where in `view` each line after the first starts.
    let mut breaks: Vec<usize> = Vec::new();
    for (at, ch) in text.char_indices() {
        if ch == '\n' {
            if breaks.last() != Some(&view.len()) {
                breaks.push(view.len());
            }
            continue;
        }
        view.push(ch);
        origin.extend((0..ch.len_utf8()).map(|i| at + i));
    }
    let bytes = view.as_bytes();
    let mut spans = Vec::new();
    for at in 0..bytes.len() {
        if !bytes[at].is_ascii() {
            continue;
        }
        let line_start = at == 0 || breaks.binary_search(&at).is_ok();
        let before = (!line_start).then(|| bytes[at - 1]);
        if before.is_some_and(|b| b.is_ascii_alphanumeric())
            || !KEY_STARTS.iter().any(|start| view[at..].starts_with(start))
        {
            continue;
        }
        let after_hyphen = before == Some(b'-');
        let first = breaks.partition_point(|&b| b <= at);
        let len = breaks[first..]
            .iter()
            .copied()
            .take_while(|&end| end - at <= WRAPPED_KEY_MAX)
            .chain([bytes.len()])
            .filter_map(|end| key_at(&view[at..end], after_hyphen))
            .max();
        let Some(len) = len else {
            continue;
        };
        let (start, end) = (origin[at], origin[at + len - 1] + 1);
        let mut from = start;
        for (cut, _) in text[start..end].match_indices('\n') {
            spans.push(from..start + cut);
            from = start + cut + 1;
        }
        spans.push(from..end);
    }
    spans.retain(|span| !span.is_empty());
    mask_spans(text, &spans)
}

/// How many bytes from `from` on pass `ok`.
fn run(b: &[u8], from: usize, ok: impl Fn(u8) -> bool) -> usize {
    b.get(from..)
        .map_or(0, |rest| rest.iter().take_while(|&&c| ok(c)).count())
}

/// A letter, a digit, `_` or `-`.
fn base64url(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

/// The length of the key that `s` starts with, if it starts with one of a listed shape.
fn key_at(s: &str, after_hyphen: bool) -> Option<usize> {
    let b = s.as_bytes();
    let alnum = |c: u8| c.is_ascii_alphanumeric();
    if s.starts_with("AKIA") || s.starts_with("ASIA") {
        let n = run(b, 4, |c| c.is_ascii_uppercase() || c.is_ascii_digit());
        return (n >= 16 && !b.get(20).is_some_and(|c| c.is_ascii_alphanumeric())).then_some(20);
    }
    if ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]
        .iter()
        .any(|p| s.starts_with(p))
    {
        let n = run(b, 4, alnum);
        return (n >= 36).then_some(4 + n);
    }
    if s.starts_with("github_pat_") {
        let n = run(b, 11, |c| alnum(c) || c == b'_');
        return (n >= 22).then_some(11 + n);
    }
    if s.starts_with("xox")
        && b.get(3).is_some_and(|c| b"aberps".contains(c))
        && b.get(4) == Some(&b'-')
    {
        let n = run(b, 5, |c| alnum(c) || c == b'-');
        return (n >= 20 && b[5].is_ascii_digit()).then_some(5 + n);
    }
    if s.starts_with("AIza") {
        return (run(b, 4, base64url) == 35).then_some(39);
    }
    if s.starts_with("sk-") && !after_hyphen {
        if let Some(label) = SK_LABELS.iter().find(|l| s[3..].starts_with(*l)) {
            let from = 3 + label.len();
            let n = run(b, from, base64url);
            return (n >= 20).then_some(from + n);
        }
        let n = run(b, 3, |c| alnum(c) || c == b'-');
        let body = &b[3..3 + n];
        return (n >= 32 && !body.contains(&b'-') && body.iter().any(u8::is_ascii_digit))
            .then_some(3 + n);
    }
    if s.starts_with("eyJ") {
        let head = run(b, 3, base64url);
        let body = run(b, 4 + head, base64url);
        if head < 10 || b.get(3 + head) != Some(&b'.') || body < 10 {
            return None;
        }
        let end = 4 + head + body;
        let sig = run(b, end + 1, base64url);
        return Some(if b.get(end) == Some(&b'.') && sig > 0 {
            end + 1 + sig
        } else {
            end
        });
    }
    if s.starts_with("-----BEGIN ") {
        let end = s
            .find("-----END ")
            .and_then(|e| s[e + 9..].find("-----").map(|t| e + 9 + t + 5));
        return Some(end.unwrap_or(s.len()));
    }
    None
}

/// What may stand in front of a URL in a word: `(a.dev/x)`.
const OPENERS: [char; 9] = ['(', '[', '{', '<', '"', '\'', '“', '‘', '«'];
/// What may end a word of prose after its `?` or `#`: `(why?)`.
const CLOSERS: [char; 16] = [
    ')', ']', '}', '>', '"', '\'', '”', '’', '»', '.', ',', ';', ':', '!', '?', '…',
];

/// Schemes that are followed by `someone@host` and no slashes (mail, calls, chat, accounts).
const ADDRESS_SCHEMES: [&str; 7] = ["mailto", "sip", "sips", "xmpp", "acct", "im", "pres"];

/// A word without the secrets of a URL in it: its query, its fragment and its login.
///
/// A `?` or `#` after a scheme (`https://a.dev/x?token=1#top`) always starts one. Anywhere else
/// it starts one when something follows it and either that holds a `=` (`?token=1`) or the word
/// up to there reads as an address (`url_like`: `page.html?1`, `a.dev/x#1`). So "why?", "#42"
/// and "C#" stay.
fn bare_token(token: &str) -> String {
    let scheme = token.find("://");
    let cut = token.char_indices().find(|&(at, c)| {
        matches!(c, '?' | '#')
            && (scheme.is_some_and(|scheme| scheme < at)
                || is_query(&token[..at], &token[at + 1..]))
    });
    without_login(cut.map_or(token, |(at, _)| &token[..at]))
}

/// Whether the `?` or `#` between `before` and `after` starts a query or a fragment.
/// A word with a masked key in it (`KEY_MARKER`) counts as an address too: the key may have been
/// what made it read as one (`eyJ….x.y#rest`), and masking it must not keep what follows.
fn is_query(before: &str, after: &str) -> bool {
    after.chars().any(|c| !CLOSERS.contains(&c))
        && (after.contains('=') || url_like(before) || before.contains(KEY_MARKER))
}

/// Whether a word reads as an address without a scheme: it has a path (`/reset`), a dotted
/// name (`a.dev`, `page.html`) or a port (`localhost:3000`).
fn url_like(word: &str) -> bool {
    let chars: Vec<char> = word.trim_start_matches(OPENERS).chars().collect();
    chars.contains(&'/')
        || chars.windows(3).any(|w| {
            w[0].is_alphanumeric()
                && ((w[1] == '.' && w[2].is_alphanumeric())
                    || (w[1] == ':' && w[2].is_ascii_digit()))
        })
}

/// Where the host of the address in a word starts, and whether whatever stands before an `@`
/// there is a login.
///
/// The host is behind the slashes that open the address, however many there are: browsers take
/// `https:/a.dev`, `https:///a.dev` and backslashes for `https://a.dev`, and `//a.dev` takes
/// its scheme from the page. Only a file has no host there: its path starts at the third
/// slash. After such an opening anything before `@` is a login (`https://token@a.dev`).
/// Without one only `user:password@` is: `kit@a.dev` is an address, and so is what follows an
/// address scheme (`mailto:kit@a.dev`, `ADDRESS_SCHEMES`).
fn host_start(word: &str) -> (usize, bool) {
    let slashes = |at: usize| {
        word[at..]
            .chars()
            .take_while(|c| matches!(c, '/' | '\\'))
            .count()
    };
    if let Some(colon) = word.find(":/").or_else(|| word.find(":\\")) {
        let run = slashes(colon + 1);
        let file = word[..colon].to_ascii_lowercase().ends_with("file");
        return (colon + 1 + if file { run.min(2) } else { run }, true);
    }
    let lead = word.len() - word.trim_start_matches(OPENERS).len();
    match slashes(lead) {
        0 | 1 => {}
        run => return (lead + run, true),
    }
    // `mailto:kit@a.dev` names a person at a host: the scheme is not the user of a login.
    let scheme = word[lead..].split(':').next().unwrap_or_default();
    if scheme.len() < word.len() - lead
        && ADDRESS_SCHEMES
            .iter()
            .any(|name| scheme.eq_ignore_ascii_case(name))
    {
        return (lead + scheme.len() + 1, false);
    }
    (lead, false)
}

/// A word without the login in front of its host (`host_start`).
fn without_login(word: &str) -> String {
    let (host_at, any) = host_start(word);
    let host_end = word[host_at..]
        .find(['/', '\\'])
        .map_or(word.len(), |at| host_at + at);
    match word[host_at..host_end].rfind('@') {
        Some(at) if any || word[host_at..host_at + at].contains(':') => {
            format!("{}{}", &word[..host_at], &word[host_at + at + 1..])
        }
        _ => word.to_owned(),
    }
}

/// A URL as it may be stored: no query, no fragment, no `user:password@` (`clip` takes the
/// login off). Keys are masked everywhere but in the authority of a URL that starts with a
/// scheme and `://` (`https://host:port`): a masked host would no longer route. The authority
/// ends at the first `/`, `\`, `?`, `#` or space. Any other string is masked as plain text.
pub fn url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    clip_masked(
        raw.split(['?', '#']).next().unwrap_or(raw),
        MAX_CHARS,
        |url| {
            let b = url.as_bytes();
            let scheme = url.find("://").filter(|&at| {
                b[0].is_ascii_alphabetic()
                    && b[..at]
                        .iter()
                        .all(|&c| c.is_ascii_alphanumeric() || b"+.-".contains(&c))
            });
            let Some(at) = scheme else {
                return mask_keys(url);
            };
            let path_at = url[at + 3..]
                .find(|c: char| matches!(c, '/' | '\\' | '?' | '#') || c.is_whitespace())
                .map_or(url.len(), |end| at + 3 + end);
            let (scheme, authority) = (&url[..at], &url[at..path_at]);
            mask_keys(scheme) + authority + &mask_keys(&url[path_at..])
        },
    )
}

/// A URL as it may be stored or logged: no query, no fragment, no login. Every way to make one
/// goes through `url`, reading one from JSON included, so a field of this type cannot hold a
/// secret a page put in its address. Empty when nothing was left of what it was made from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(from = "String", into = "String")]
pub struct CleanUrl(String);

impl CleanUrl {
    /// `None` when nothing is left of `raw`.
    pub fn new(raw: &str) -> Option<Self> {
        url(raw).map(Self)
    }
}

impl From<&str> for CleanUrl {
    fn from(raw: &str) -> Self {
        Self::new(raw).unwrap_or_default()
    }
}

impl From<String> for CleanUrl {
    fn from(raw: String) -> Self {
        Self::from(raw.as_str())
    }
}

impl From<CleanUrl> for String {
    fn from(url: CleanUrl) -> Self {
        url.0
    }
}

impl std::ops::Deref for CleanUrl {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<&str> for CleanUrl {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl std::fmt::Display for CleanUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A whole URL, with its query, fragment and login, as routing may hold it in memory to tell
/// one page from another, and nowhere else: it cannot be serialized, and `Debug` and
/// `Display` show its clean form. `whole` is for a lookup or a file's path, never for a
/// string that is kept; what is kept is `clean`.
#[derive(Clone, PartialEq, Eq)]
pub struct WholeUrl {
    whole: String,
    clean: CleanUrl,
}

impl WholeUrl {
    /// `None` when nothing is left of `raw` once it is cleaned.
    pub fn new(raw: &str) -> Option<Self> {
        Some(Self {
            whole: raw.trim().to_owned(),
            clean: CleanUrl::new(raw)?,
        })
    }

    pub fn whole(&self) -> &str {
        &self.whole
    }

    pub fn clean(&self) -> &CleanUrl {
        &self.clean
    }
}

/// A URL that was stored: its clean form is all there is of it.
impl From<CleanUrl> for WholeUrl {
    fn from(clean: CleanUrl) -> Self {
        Self {
            whole: clean.to_string(),
            clean,
        }
    }
}

impl std::fmt::Debug for WholeUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WholeUrl").field(&self.clean).finish()
    }
}

impl std::fmt::Display for WholeUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.clean.fmt(f)
    }
}

/// A name for a whole URL that shows nothing of it: the same for the same URL, so two pages
/// that differ only in what `CleanUrl` drops (the query, the fragment, a path past
/// `MAX_CHARS`) are still told apart by something that may be kept. It is a SipHash of the
/// URL behind a secret (the ingest token), so it cannot be worked back to the URL, nor checked
/// against a guess without the secret. It is the same in every process of one build.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct UrlKey(u64);

impl UrlKey {
    pub fn of(secret: &str, whole: &str) -> Self {
        use std::hash::Hasher as _;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hasher.write(secret.as_bytes());
        hasher.write_u8(0xff);
        hasher.write(whole.trim().as_bytes());
        Self(hasher.finish())
    }
}

/// The longest selection an app shot keeps.
pub const SELECTION_MAX_CHARS: usize = 8_000;

/// Whether an element is a sheet or a drawer: a dialog attached to a window. A save, sign-in,
/// password or certificate dialog is a sheet.
pub fn is_sheet(role: &str, subrole: &str) -> bool {
    matches!(role, "AXSheet" | "AXDrawer") || matches!(subrole, "AXSheet" | "AXDrawer")
}

/// Whether an element is a popover, a menu, a help tag, a window inside another window, an
/// AutoFill panel, a sheet or a drawer (`is_sheet`): something that floats over a window, or a
/// dialog attached to it, that an outline or a selection never reads. Safari shows its AutoFill
/// list (saved logins, cards) as a panel. A window with a sheet gives no image either: Capture
/// asks `walk` and the window's children for one (`Outline::sheet`).
pub fn is_popover(role: &str, subrole: &str) -> bool {
    matches!(role, "AXPopover" | "AXMenu" | "AXHelpTag" | "AXWindow")
        || is_sheet(role, subrole)
        || subrole.to_ascii_lowercase().contains("autofill")
}

/// The fields whose selection is left out: a text field (a combo box and a number field are
/// ones), a search field and a secure field, by role or subrole. What is selected in them is what was typed.
fn hides_selection(role: &str, subrole: &str) -> bool {
    is_secure(role, subrole)
        || matches!(
            role,
            "AXTextField" | "AXSearchField" | "AXComboBox" | "AXIncrementor"
        )
        || subrole == "AXSearchField"
}

/// Whether the selected text of the element first in `chain` may be read: `chain` holds its
/// `(role, subrole)`, then each ancestor's up to its window. Not in or under a text field, a
/// search field or a secure field, nor in a popover or an AutoFill panel. Ask before the read,
/// so a typed value never leaves its app.
pub fn selection_allowed(chain: &[(String, String)]) -> bool {
    !chain.is_empty()
        && !chain.iter().enumerate().any(|(at, (role, subrole))| {
            hides_selection(role, subrole)
                || (at + 1 < chain.len() && is_popover(role, subrole))
                || (at + 1 == chain.len() && role != "AXWindow")
        })
}

/// A selection as an app shot may keep it: keys of a listed shape masked even when line breaks
/// wrap them (`mask_wrapped_keys`), each word without the query, fragment and login of a URL in
/// it (`bare_token`), at most `SELECTION_MAX_CHARS`. Line breaks stay; runs of spaces become one.
/// `None` when nothing is left.
///
/// The order of the stages is the privacy rule:
///
/// 1. Lines: split at `\n`, `\r\n` and a bare `\r`; in each, runs of whitespace become one
///    space. Only whitespace and line ends change, and no key holds any.
/// 2. Keys are masked on the whole text. Nothing before it removes a character of a key, so a
///    key is whole for the mask even inside a URL query (`?key=AIza…`) cut by a line break.
/// 3. Queries, fragments and logins of URLs go (`bare_token`, a masked key counts as part of an
///    address). It only takes text out, never puts any back.
/// 4. The length cut only takes text out.
pub fn selection(raw: &str) -> Option<String> {
    let lines: Vec<String> = raw
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let masked = mask_wrapped_keys(&lines.join("\n"));
    let bare: Vec<String> = masked
        .split('\n')
        .map(|line| {
            line.split(' ')
                .map(bare_token)
                .filter(|token| !token.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let joined = bare.join("\n");
    let kept = joined.trim_matches('\n');
    if kept.trim().is_empty() {
        return None;
    }
    Some(if kept.chars().count() <= SELECTION_MAX_CHARS {
        kept.to_owned()
    } else {
        let cut: String = kept.chars().take(SELECTION_MAX_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    })
}

/// A window's title as the window log and the capture's target may keep it: empty for a
/// sensitive app.
pub fn window_title(bundle_id: Option<&str>, title: &str) -> String {
    if is_sensitive_app(bundle_id) {
        return String::new();
    }
    text(title).unwrap_or_default()
}

/// An Accessibility tree for tests: elements are indexes, every read is logged, and each read
/// can take time (a slow or hung app).
/// A capture's target as a bundle may keep it: its window title goes through `window_title`.
pub fn target(target: &mut crate::model::TargetInfo) {
    target.window_title = target
        .window_title
        .take()
        .map(|title| window_title(target.bundle_id.as_deref(), &title))
        .filter(|title| !title.is_empty());
}

#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::time::Duration;

    use super::ReadFailed;

    #[derive(Default)]
    pub struct FakeTree {
        attributes: Vec<HashMap<&'static str, String>>,
        parents: Vec<Option<usize>>,
        children: Vec<Vec<usize>>,
        /// Every `(element, attribute)` asked for, in order.
        pub reads: RefCell<Vec<(usize, &'static str)>>,
        /// How long each read takes.
        pub delay: Duration,
        /// `(element, attribute)` reads that fail (`fail`).
        failing: HashSet<(usize, &'static str)>,
        /// Element attributes other than `AXParent` and `AXWindow` (`point`), such as
        /// `AXFocusedUIElement`.
        refs: RefCell<HashMap<(usize, &'static str), usize>>,
    }

    impl FakeTree {
        /// Adds an element under `parent` and returns it.
        pub fn add(&mut self, parent: Option<usize>, attributes: &[(&'static str, &str)]) -> usize {
            let id = self.attributes.len();
            self.attributes.push(
                attributes
                    .iter()
                    .map(|(name, value)| (*name, (*value).to_owned()))
                    .collect(),
            );
            self.parents.push(parent);
            self.children.push(Vec::new());
            if let Some(parent) = parent {
                self.children[parent].push(id);
            }
            id
        }

        /// Makes the element attribute `attribute` of `element` give `target`.
        pub fn point(&self, element: usize, attribute: &'static str, target: usize) {
            self.refs.borrow_mut().insert((element, attribute), target);
        }

        /// Makes each read of `attribute` on `element` fail, as on an app that gives no answer.
        pub fn fail(&mut self, element: usize, attribute: &'static str) {
            self.failing.insert((element, attribute));
        }

        /// Makes `child` a child of `parent` too (a tree that loops).
        pub fn link(&mut self, parent: usize, child: usize) {
            self.children[parent].push(child);
        }

        /// Whether `attribute` was ever asked of `element`.
        pub fn was_read(&self, element: usize, attribute: &str) -> bool {
            self.reads
                .borrow()
                .iter()
                .any(|(e, a)| *e == element && *a == attribute)
        }

        fn note(&self, element: usize, attribute: &'static str) {
            self.reads.borrow_mut().push((element, attribute));
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
        }
    }

    impl super::Tree for FakeTree {
        type Element = usize;

        fn string(&self, element: &usize, attribute: &'static str) -> Option<String> {
            self.try_string(element, attribute).ok().flatten()
        }

        fn try_string(
            &self,
            element: &usize,
            attribute: &'static str,
        ) -> Result<Option<String>, ReadFailed> {
            self.note(*element, attribute);
            if self.failing.contains(&(*element, attribute)) {
                return Err(ReadFailed);
            }
            Ok(self.attributes[*element]
                .get(attribute)
                .filter(|v| !v.trim().is_empty())
                .cloned())
        }

        fn url(&self, element: &usize, attribute: &'static str) -> Option<String> {
            self.string(element, attribute)
        }

        /// Logged as `(element, "bool:<attribute>")`, so a test tells it from a text read.
        fn boolean(&self, element: &usize, attribute: &'static str) -> Option<bool> {
            let name: &'static str = match attribute {
                "AXSelected" => "bool:AXSelected",
                _ => "bool:?",
            };
            self.note(*element, name);
            match self.attributes[*element].get(attribute).map(String::as_str) {
                Some("true") => Some(true),
                Some("false") => Some(false),
                _ => None,
            }
        }

        fn element(&self, element: &usize, attribute: &'static str) -> Option<usize> {
            self.note(*element, attribute);
            match attribute {
                "AXParent" => self.parents[*element],
                "AXWindow" => {
                    let mut at = Some(*element);
                    while let Some(id) = at {
                        if self.attributes[id].get("AXRole").map(String::as_str) == Some("AXWindow")
                        {
                            return Some(id);
                        }
                        at = self.parents[id];
                    }
                    None
                }
                _ => self.refs.borrow().get(&(*element, attribute)).copied(),
            }
        }

        fn children(&self, element: &usize) -> Vec<usize> {
            self.try_children(element).unwrap_or_default()
        }

        fn try_children(&self, element: &usize) -> Result<Vec<usize>, ReadFailed> {
            self.note(*element, "AXChildren");
            if self.failing.contains(&(*element, "AXChildren")) {
                return Err(ReadFailed);
            }
            Ok(self.children[*element].clone())
        }

        fn key(&self, element: &usize) -> u64 {
            *element as u64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKER: &str = "SECRET-MARKER";

    /// Whether any 8 characters in a row of `key` after its first `skip` are left in `kept`.
    fn leaks(kept: &str, key: &str, skip: usize) -> Option<String> {
        let body: Vec<char> = key.chars().skip(skip).collect();
        body.windows(8)
            .map(|w| w.iter().collect::<String>())
            .find(|run| kept.contains(run.as_str()))
    }

    /// The selections the review found that leaked a wrapped key, each masked line by line.
    #[test]
    fn privacy_a_wrapped_key_is_masked_whatever_ends_the_line_before_or_starts_the_line_after() {
        let ghp = format!("ghp_{}", "a".repeat(36));
        let cases = [
            (
                "token\nghp_aaaaaaaaaaaaaaaaaaaa\nbbbbbbbbbbbbbbbb".to_owned(),
                "token\n[***]\n[***]",
            ),
            (
                "Here is my key\nsk-ant-api03-aaaaaaaaaa\nbbbbbbbbbbbbbbbbbbbb".to_owned(),
                "Here is my key\n[***]\n[***]",
            ),
            (
                "JWT\neyJhbGciOiJIUzI1NiJ9.\neyJzdWIiOiIxMjM0NTY3ODkwIn0.sig123".to_owned(),
                "JWT\n[***]\n[***]",
            ),
            (
                "---\nsk-ant-api03-aaaaaaaaaa\nbbbbbbbbbbbbbbbbbbbb".to_owned(),
                "---\n[***]\n[***]",
            ),
            (
                "AKIA12345678\n90123456\nnext line".to_owned(),
                "[***]\n[***]\nnext line",
            ),
            (
                "AIzaSyA1234567890123\n4567890123456789012\nDONE".to_owned(),
                "[***]\n[***]\nDONE",
            ),
            (
                "sk-1234567890abcdef\n1234567890abcdef1234\nfoo-bar".to_owned(),
                "[***]\n[***]\nfoo-bar",
            ),
            // The `ghp_` key ends its line and takes the `sk` that starts the next with it; the
            // wrapped `sk-` key is still masked whole.
            (
                format!("KEY1={ghp}\nsk-ant-api03-bbbbbbbbbb\ncccccccccccccccccccc"),
                "KEY1=[***]\n[***]\n[***]",
            ),
        ];
        for (raw, kept) in cases {
            assert_eq!(selection(&raw).as_deref(), Some(kept), "{raw:?}");
        }
    }

    /// Each listed key shape, wrapped at three places and at two at once, after a line that ends
    /// in a letter, a digit or `-`, and before a line that starts with a word: no 8 characters of
    /// its body are left.
    #[test]
    fn privacy_no_run_of_a_wrapped_key_of_any_shape_is_left() {
        let alnum = |n: usize| -> String {
            "Q7rX2m9KD4hZp8WNc3Vb6Ty1Lf5Gs0Ja"
                .chars()
                .cycle()
                .take(n)
                .collect()
        };
        let keys = [
            ("AKIA".to_owned() + "Q7RX2M9KD4HZP8WN", 4),
            ("ASIA".to_owned() + "Z3LM8QW2RT6YP0XB", 4),
            ("AIza".to_owned() + &alnum(30) + "_-a9z", 4),
            ("ghp_".to_owned() + &alnum(36), 4),
            ("github_pat_".to_owned() + &alnum(30) + "_" + &alnum(20), 11),
            ("xoxb-1234567890-".to_owned() + &alnum(24), 5),
            ("sk-ant-api03-".to_owned() + &alnum(60), 13),
            ("sk-proj-".to_owned() + &alnum(48), 8),
            ("sk-".to_owned() + &alnum(48), 3),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fw".to_owned(),
                3,
            ),
        ];
        for (key, skip) in &keys {
            assert_eq!(mask_keys(key), KEY_MARKER, "{key} is a listed shape");
            let n = key.len();
            let wraps = [vec![2], vec![n / 2], vec![n - 3], vec![n / 3, 2 * n / 3]];
            for before in ["token a", "count 7", "flag -"] {
                for cuts in &wraps {
                    let mut wrapped = String::new();
                    let mut from = 0;
                    for &cut in cuts {
                        wrapped.push_str(&key[from..cut]);
                        wrapped.push('\n');
                        from = cut;
                    }
                    wrapped.push_str(&key[from..]);
                    let raw = format!("{before}\n{wrapped}\nnext word");
                    let kept = selection(&raw).unwrap();
                    assert_eq!(leaks(&kept, key, *skip), None, "{raw:?} -> {kept:?}");
                    assert!(kept.starts_with(before), "{kept:?}");
                    assert!(kept.ends_with(" word"), "{kept:?}");
                }
            }
            // The same keys as the value of a URL query or fragment, wrapped after it.
            for url in [
                "see https://host.dev/path?key=",
                "see https://app.dev/cb#access_token=",
                "see api.dev/v1?key=",
            ] {
                for cuts in &wraps {
                    let mut wrapped = String::new();
                    let mut from = 0;
                    for &cut in cuts {
                        wrapped.push_str(&key[from..cut]);
                        wrapped.push('\n');
                        from = cut;
                    }
                    wrapped.push_str(&key[from..]);
                    let raw = format!("{url}{wrapped}\nnext word");
                    let kept = selection(&raw).unwrap();
                    assert_eq!(leaks(&kept, key, *skip), None, "{raw:?} -> {kept:?}");
                    assert!(kept.starts_with("see "), "{kept:?}");
                    assert!(kept.ends_with(" word"), "{kept:?}");
                }
            }
        }
    }

    /// A wrapped key in a URL's query or fragment: the query goes, and no piece of the key is
    /// left on the next line.
    #[test]
    fn privacy_a_key_in_a_url_query_or_fragment_that_wraps_is_masked_on_every_line() {
        let cases = [
            (
                "https://generativelanguage.googleapis.com/v1/models?key=AIzaSyA1234567890123\n4567890123456789012",
                "https://generativelanguage.googleapis.com/v1/models\n[***]",
            ),
            (
                "https://api.example.com/v1?token=ghp_1234567890abcdefgh\nijklmnopqrstuvwxyz01234567",
                "https://api.example.com/v1\n[***]",
            ),
            (
                "https://api.example.com/v1?api_key=sk-ant-api03-aaaaaaaaaa\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "https://api.example.com/v1\n[***]",
            ),
            (
                "https://app.example.com/cb#access_token=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkw\nIn0.SflKxwRJSMeKKF2QT4fw",
                "https://app.example.com/cb\n[***]",
            ),
            (
                "example.com/api?key=sk-proj-aaaaaaaaaa\nbbbbbbbbbbbbbbbbbbbb",
                "example.com/api\n[***]",
            ),
            ("?key=sk-proj-aaaaaaaaaa\nbbbbbbbbbbbbbbbbbbbb", "[***]"),
        ];
        for (raw, kept) in cases {
            assert_eq!(selection(raw).as_deref(), Some(kept), "{raw:?}");
        }
    }

    /// A bare carriage return breaks a line as `\n` does, so a key it wraps is masked; `\r\n`
    /// is one break.
    #[test]
    fn privacy_a_carriage_return_breaks_a_line_for_the_key_mask() {
        assert_eq!(
            selection("token\rghp_aaaaaaaaaaaaaaaaaaaa\rbbbbbbbbbbbbbbbb").as_deref(),
            Some("token\n[***]\n[***]")
        );
        assert_eq!(
            selection("one\r\ntwo  three\r\n").as_deref(),
            Some("one\ntwo three")
        );
    }

    /// A masked key that made a word read as an address still takes its fragment with it.
    #[test]
    fn privacy_a_fragment_after_a_masked_key_still_goes() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fw";
        assert_eq!(
            selection(&format!("see {jwt}#secretpart")).as_deref(),
            Some("see [***]")
        );
    }

    #[test]
    fn spans_that_touch_or_overlap_give_one_marker() {
        assert_eq!(mask_spans("abcdefgh", &[2..4, 4..6]), "ab[***]gh");
        assert_eq!(mask_spans("abcdefgh", &[0..3, 1..5]), "[***]fgh");
        assert_eq!(mask_spans("abcdefgh", &[0..2, 3..5]), "[***]c[***]fgh");
    }

    #[test]
    fn privacy_never_asks_an_input_for_its_value() {
        let mut tree = fake::FakeTree::default();
        let field = tree.add(
            None,
            &[
                ("AXRole", "AXTextField"),
                ("AXTitle", "Name"),
                ("AXValue", "SECRET-MARKER-INPUT"),
            ],
        );
        let secure = tree.add(
            None,
            &[
                ("AXRole", "AXTextField"),
                ("AXSubrole", "AXSecureTextField"),
                ("AXValue", "SECRET-MARKER-INPUT"),
            ],
        );
        let label = tree.add(
            None,
            &[("AXRole", "AXStaticText"), ("AXValue", "Open the settings")],
        );
        let never = || false;
        let (kept, descend) = read(&tree, &field, "AXTextField", "", &never).unwrap();
        assert_eq!(
            (kept.title.as_deref(), kept.value, descend),
            (Some("Name"), None, false)
        );
        let (kept, descend) =
            read(&tree, &secure, "AXTextField", "AXSecureTextField", &never).unwrap();
        assert_eq!((kept.value, descend), (None, false));
        let (kept, descend) = read(&tree, &label, "AXStaticText", "", &never).unwrap();
        assert_eq!(
            (kept.value.as_deref(), descend),
            (Some("Open the settings"), true)
        );
        assert!(
            !tree.was_read(field, "AXValue"),
            "a text field's value is never read"
        );
        assert!(
            !tree.was_read(secure, "AXValue"),
            "a secure field's value is never read"
        );
        assert!(tree.was_read(label, "AXValue"));
        // A read that is stopped gives nothing rather than half a node.
        assert!(read(&tree, &label, "AXStaticText", "", &|| true).is_none());
    }

    fn raw(role: &str, subrole: &str) -> Node {
        Node {
            role: role.into(),
            subrole: subrole.into(),
            title: Some("Name".into()),
            description: Some("Your name".into()),
            identifier: Some("name-field".into()),
            value: Some(format!("{MARKER}-INPUT")),
        }
    }

    #[test]
    fn privacy_keeps_a_value_only_for_static_text() {
        let (kept, descend) = node(Node {
            value: Some("Your code is 481 516".into()),
            ..raw("AXStaticText", "")
        });
        assert_eq!(kept.value.as_deref(), Some("Your code is 481 516"));
        assert!(descend);
        for role in [
            "AXButton",
            "AXGroup",
            "AXLink",
            "AXCell",
            "AXPopUpButton",
            "AXSlider",
            "AXWebArea",
            "AXHeading",
        ] {
            let (kept, descend) = node(raw(role, ""));
            assert_eq!(kept.value, None, "{role} keeps no value");
            assert_eq!(kept.title.as_deref(), Some("Name"));
            assert!(descend, "{role} is walked into");
            assert!(!reads_value(role, ""), "{role}'s value is never read");
        }
        assert!(reads_value("AXStaticText", ""));
    }

    #[test]
    fn privacy_drops_an_inputs_value_and_everything_under_it() {
        for (role, subrole) in [
            ("AXTextField", ""),
            ("AXTextArea", ""),
            ("AXComboBox", ""),
            ("AXSearchField", ""),
            ("AXSecureTextField", ""),
            ("AXTextField", "AXSecureTextField"),
            // A secure field that calls itself static text is still a secure field.
            ("AXStaticText", "AXSecureTextField"),
        ] {
            assert!(is_input(role, subrole));
            assert!(!reads_value(role, subrole), "{role}/{subrole}");
            let (kept, descend) = node(raw(role, subrole));
            assert_eq!(kept.value, None, "{role}/{subrole} keeps no value");
            assert_eq!(kept.role, role);
            assert_eq!(kept.title.as_deref(), Some("Name"));
            assert!(!descend, "nothing under {role}/{subrole} is read");
            assert!(!format!("{kept:?}").contains(MARKER));
        }
        assert!(!is_input("AXStaticText", ""));
        assert!(!is_input("AXButton", ""));
    }

    #[test]
    fn privacy_names_the_input_when_the_point_is_on_text_inside_it() {
        let chain = |roles: &[(&str, &str)]| -> Vec<(String, String)> {
            roles
                .iter()
                .map(|(r, s)| ((*r).to_owned(), (*s).to_owned()))
                .collect()
        };
        // The typed text of a web text field is a static text under it.
        assert_eq!(
            input_over(&chain(&[
                ("AXStaticText", ""),
                ("AXGroup", ""),
                ("AXTextField", ""),
                ("AXWebArea", ""),
                ("AXWindow", ""),
            ])),
            Some(2)
        );
        assert_eq!(
            input_over(&chain(&[
                ("AXStaticText", ""),
                ("AXTextField", "AXSecureTextField"),
                ("AXWindow", ""),
            ])),
            Some(1)
        );
        assert_eq!(input_over(&chain(&[("AXTextArea", "")])), Some(0));
        assert_eq!(
            input_over(&chain(&[
                ("AXStaticText", ""),
                ("AXButton", ""),
                ("AXWindow", "")
            ])),
            None
        );
    }

    #[test]
    fn privacy_cuts_every_string_to_one_short_line() {
        assert_eq!(text("  New\n  Tab "), Some("New Tab".into()));
        assert_eq!(text("   "), None);
        let clipped = text(&"x".repeat(500)).unwrap();
        assert_eq!(clipped.chars().count(), MAX_CHARS);
        assert!(clipped.ends_with('…'));
        assert_eq!(clip(&"x".repeat(500), 60).unwrap().chars().count(), 60);
        assert_eq!(
            clip(&"x".repeat(500), 10_000).unwrap().chars().count(),
            MAX_CHARS,
            "no caller can ask for more than the cap"
        );
        let (kept, _) = node(Node {
            title: Some("t".repeat(900)),
            description: Some("d".repeat(900)),
            identifier: Some("i".repeat(900)),
            value: Some("v".repeat(900)),
            ..raw("AXStaticText", "")
        });
        for field in [kept.title, kept.description, kept.identifier, kept.value] {
            assert_eq!(field.unwrap().chars().count(), MAX_CHARS);
        }
    }

    #[test]
    fn privacy_takes_the_query_and_fragment_off_urls_inside_text() {
        let cases = [
            (
                "Fixture https://a.dev/reset?token=SECRET-MARKER-URL#SECRET-MARKER-FRAG done",
                "Fixture https://a.dev/reset done",
            ),
            (
                "file:///Users/k/appshot-secret.html?token=SECRET-MARKER-URL",
                "file:///Users/k/appshot-secret.html",
            ),
            (
                "appshot-secret.html?token=SECRET-MARKER-URL",
                "appshot-secret.html",
            ),
            (
                "a.dev/callback#access_token=SECRET-MARKER-URL",
                "a.dev/callback",
            ),
            (
                "(see https://a.dev/x?k=SECRET-MARKER-URL)",
                "(see https://a.dev/x",
            ),
            (
                "http://localhost:3000/#SECRET-MARKER",
                "http://localhost:3000/",
            ),
        ];
        for (raw, kept) in cases {
            let out = text(raw).unwrap();
            assert_eq!(out, kept);
            assert!(!out.contains(MARKER), "{out}");
        }
        // Ordinary punctuation is not a URL.
        for plain in ["Why? Because a=b.", "Issue #42 is fixed", "What is 2+2=?"] {
            assert_eq!(text(plain).as_deref(), Some(plain));
        }
    }

    #[test]
    fn privacy_text_strips_every_login_query_and_fragment_scheme_or_not() {
        let cases = [
            // A login, with a scheme: whatever stands before `@`.
            (
                "Reset at https://user:SECRET-MARKER@example.test/reset now",
                "Reset at https://example.test/reset now",
            ),
            (
                "https://SECRET-MARKER@example.test/reset",
                "https://example.test/reset",
            ),
            ("(https://kit:SECRET-MARKER@a.dev/x)", "(https://a.dev/x)"),
            // A login without a scheme is `user:password@`.
            (
                "user:SECRET-MARKER@example.test/reset",
                "example.test/reset",
            ),
            ("(kit:SECRET-MARKER@a.dev/x)", "(a.dev/x)"),
            // A fragment or a query with no `=`, without a scheme.
            (
                "example.test/callback#SECRET-MARKER",
                "example.test/callback",
            ),
            ("a.dev/reset#SECRET-MARKER", "a.dev/reset"),
            ("reset.html?SECRET-MARKER", "reset.html"),
            ("/reset?SECRET-MARKER", "/reset"),
            ("localhost:3000?SECRET-MARKER", "localhost:3000"),
            ("Open ?token=SECRET-MARKER now", "Open now"),
            ("Go #access_token=SECRET-MARKER", "Go"),
            // A query in front of a URL.
            ("next?to=https://a.dev/x&token=SECRET-MARKER", "next"),
            (
                "https://a.dev/x?next=/home&mail=SECRET-MARKER@b.dev",
                "https://a.dev/x",
            ),
        ];
        for (raw, kept) in cases {
            let out = text(raw).unwrap();
            assert_eq!(out, kept, "{raw}");
            assert!(!out.contains(MARKER), "{out}");
        }
        assert_eq!(text("?token=SECRET-MARKER"), None);
        // Ordinary prose stays as it is written.
        for plain in [
            "Is the build done?",
            "Fix #1 first",
            "See step #1.",
            "Really?!",
            "Is it in config.json?",
            "(why?)",
            "“Ready?” she said",
            "C# and F#",
            "and/or?",
            "Mail kit@a.dev",
            "git@github.com:kit/parley.git",
            "[#12](https://a.dev/pull/12)",
            "src/App.tsx:4",
        ] {
            assert_eq!(text(plain).as_deref(), Some(plain));
        }
    }

    #[test]
    fn privacy_text_strips_a_login_however_the_address_starts() {
        let cases = [
            // An address that takes its scheme from the page.
            ("//user:SECRET-MARKER@a.dev/x", "//a.dev/x"),
            ("(//user:SECRET-MARKER@a.dev/x)", "(//a.dev/x)"),
            ("//SECRET-MARKER@a.dev", "//a.dev"),
            (
                "See //user:SECRET-MARKER@a.dev/x?next=1 now",
                "See //a.dev/x now",
            ),
            // Browsers take a scheme with one slash, with three, and with backslashes.
            ("https:/user:SECRET-MARKER@a.dev/x", "https:/a.dev/x"),
            ("https:///user:SECRET-MARKER@a.dev/x", "https:///a.dev/x"),
            (
                "https:\\\\user:SECRET-MARKER@a.dev\\x",
                "https:\\\\a.dev\\x",
            ),
            ("///user:SECRET-MARKER@a.dev/x", "///a.dev/x"),
            // A file server's login; a file's own path is not a host.
            (
                "file://kit:SECRET-MARKER@server/share",
                "file://server/share",
            ),
        ];
        for (raw, kept) in cases {
            let out = text(raw).unwrap();
            assert_eq!(out, kept, "{raw}");
            assert!(!out.contains(MARKER), "{out}");
        }
        assert_eq!(
            url("//user:SECRET-MARKER@a.dev/x?token=SECRET-MARKER-URL").as_deref(),
            Some("//a.dev/x")
        );
        for plain in [
            "// a comment",
            "file:///Users/k/a@b/x.md",
            "PATH:/usr/local/bin",
            "C:\\Users\\kit",
            "either/or",
            "git@github.com:/kit/parley.git",
        ] {
            assert_eq!(text(plain).as_deref(), Some(plain));
        }
    }

    #[test]
    fn privacy_text_keeps_an_address_behind_its_scheme() {
        // `mailto:` and its like name a person at a host: no login is in them.
        for plain in [
            "mailto:kit@a.dev",
            "Write to (mailto:kit@a.dev) today",
            "MAILTO:Kit@A.dev",
            "sip:kit@a.dev",
            "xmpp:kit@a.dev",
            "acct:kit@a.dev",
        ] {
            assert_eq!(text(plain).as_deref(), Some(plain));
        }
        // Its query still goes, and a password in it still does.
        assert_eq!(
            text("mailto:kit@a.dev?subject=SECRET-MARKER").as_deref(),
            Some("mailto:kit@a.dev")
        );
        assert_eq!(
            text("mailto:kit:SECRET-MARKER@a.dev").as_deref(),
            Some("mailto:a.dev")
        );
        // Any other `name:password@` without slashes is a login, as before.
        assert_eq!(
            text("user:SECRET-MARKER@example.test/reset").as_deref(),
            Some("example.test/reset")
        );
    }

    #[test]
    fn privacy_stores_urls_without_query_fragment_or_login() {
        assert_eq!(
            url("https://a.dev/reset?token=SECRET-MARKER-URL#frag").as_deref(),
            Some("https://a.dev/reset")
        );
        assert_eq!(
            url("https://kit:SECRET-MARKER@a.dev/x").as_deref(),
            Some("https://a.dev/x")
        );
        assert_eq!(
            url("file:///Users/k/My%20Notes.md#SECRET-MARKER").as_deref(),
            Some("file:///Users/k/My%20Notes.md")
        );
        assert_eq!(url("  "), None);
        assert!(
            url(&format!("https://a.dev/{}", "p".repeat(900)))
                .unwrap()
                .chars()
                .count()
                <= MAX_CHARS
        );
    }

    #[test]
    fn privacy_gives_nothing_but_the_app_for_a_password_manager() {
        for id in SENSITIVE_APPS {
            assert!(is_sensitive_app(Some(id)));
            assert_eq!(window_title(Some(id), "Login: SECRET-MARKER vault"), "");
        }
        // Exact ids only: a look-alike is an ordinary app.
        assert!(!is_sensitive_app(Some("com.1password.1password.helper")));
        assert!(!is_sensitive_app(Some("com.apple.Safari")));
        assert!(!is_sensitive_app(None));
        assert_eq!(
            window_title(
                Some("com.apple.Safari"),
                "Fixture https://a.dev/?t=SECRET-MARKER"
            ),
            "Fixture https://a.dev/"
        );
        assert_eq!(window_title(None, "  Notes  "), "Notes");
    }

    #[test]
    fn privacy_cleans_a_capture_targets_window_title() {
        let title = "Fixture https://a.dev/reset?token=SECRET-MARKER-URL";
        let make = |bundle_id: &str| crate::model::TargetInfo {
            mode: crate::model::CaptureMode::Window,
            app: Some("App".into()),
            bundle_id: Some(bundle_id.into()),
            window_title: Some(title.into()),
            window_id: Some(7),
            display_id: 1,
            frame: crate::model::TargetFrame {
                x: 0.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
                scale: 2.0,
            },
        };
        let mut browser = make("com.apple.Safari");
        target(&mut browser);
        assert_eq!(
            browser.window_title.as_deref(),
            Some("Fixture https://a.dev/reset")
        );
        let mut vault = make("com.1password.1password");
        target(&mut vault);
        assert_eq!(
            vault.window_title, None,
            "a password manager's title is dropped"
        );
        assert_eq!(vault.app.as_deref(), Some("App"));
    }

    #[test]
    fn privacy_reads_no_tree_from_a_browsers_own_pages() {
        for internal in [
            "chrome://settings/passwords",
            "edge://settings",
            "about:blank",
            "safari-resource:/ErrorPage.html",
            "Chrome://History",
        ] {
            assert!(is_internal_url(internal), "{internal}");
        }
        for page in [
            "https://a.dev/about:",
            "file:///a.html",
            "http://chrome.dev",
        ] {
            assert!(!is_internal_url(page), "{page}");
        }
    }

    /// One key of each listed shape, built from parts so no real-looking key sits in the source.
    fn sample_keys() -> Vec<String> {
        let mut keys = vec![
            ["AK", "IA", &"Q7".repeat(8)].concat(),
            ["AS", "IA", &"Z9".repeat(8)].concat(),
            ["github", "_pat_", &"Ab1_".repeat(6)].concat(),
            ["AI", "za", "Sy", &"aB3_-".repeat(6), "xyz"].concat(),
            ["sk", "-", &"aB3d".repeat(8)].concat(),
            [
                "ey",
                "J",
                "hbGciOiJIUzI1",
                ".",
                "eyJzdWIiOiIx",
                ".",
                "SflKxwRJSMeK",
            ]
            .concat(),
            ["ey", "J", "hbGciOiJIUzI1", ".", "eyJzdWIiOiIx"].concat(),
        ];
        for kind in ["p", "o", "u", "s", "r"] {
            keys.push(["gh", kind, "_", &"aB3".repeat(12)].concat());
        }
        for kind in ["a", "b", "e", "p", "r", "s"] {
            keys.push(["xo", "x", kind, "-", "1234567890-", "AbCdEfGhIjK"].concat());
        }
        for label in SK_LABELS {
            keys.push(["sk", "-", label, &"aB3_-".repeat(5)].concat());
        }
        keys
    }

    #[test]
    fn privacy_keys_of_each_listed_shape_are_masked_whole() {
        let m = KEY_MARKER;
        for key in sample_keys() {
            for (raw, kept) in [
                (key.clone(), m.to_string()),
                (format!("{key} at start"), format!("{m} at start")),
                (format!("see {key} here"), format!("see {m} here")),
                (format!("ends with {key}"), format!("ends with {m}")),
                (format!("{key}, {key}"), format!("{m}, {m}")),
                (
                    format!("https://a.dev/keys/{key}/edit"),
                    format!("https://a.dev/keys/{m}/edit"),
                ),
            ] {
                assert_eq!(text(&raw).as_deref(), Some(kept.as_str()), "{raw}");
            }
            // A key across the length cut is masked first, so no part of it is left.
            let long = format!("{} {key} tail", "word ".repeat(38).trim_end());
            let cut = text(&long).unwrap();
            assert!(cut.contains(m) && !cut.contains(&key[..6]), "{cut}");
        }
        let pem = [
            "-----BEGIN ",
            "PRIVATE KEY-----\nMIIEvQIBADAN\nBgkqhkiG9w0B\n",
        ]
        .concat()
            + "-----END PRIVATE KEY-----";
        let two = format!("before {} after", sample_keys()[0]);
        assert_eq!(
            text(&format!("cert:\n{pem}\nthen {two}")).as_deref(),
            Some(format!("cert: {m} then before {m} after").as_str())
        );
        let open = ["-----BEGIN ", "OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1r"].concat();
        assert_eq!(text(&format!("a {open}")).as_deref(), Some("a [***]"));
    }

    #[test]
    fn privacy_text_that_only_looks_near_a_key_is_kept() {
        let lower: String = (0..91).map(|i| (b'a' + (i % 26) as u8) as char).collect();
        let mixed: String = (0..97).map(|i| b"aB3-xQ9_k"[i % 9] as char).collect();
        let keep = [
            "sk-learn-tutorial-for-2026".to_string(),
            "ASIA-pacific-conference-2026".into(),
            "task-sk-1".into(),
            "risk-assessment-2026".into(),
            "block:pm-mb2k3f-12-a8x9qz".into(),
            format!("block:pm-sk-{lower}"),
            format!("block:{mixed}"),
            "key rotation".into(),
            "eyJ".into(),
            "AKIAtoo-short".into(),
            "0123456789abcdef".repeat(2) + "01234567",
            "123e4567-e89b-12d3-a456-426614174000".into(),
        ];
        assert_eq!(keep[5].len(), 103);
        assert_eq!(keep[6].len(), 103);
        for raw in keep {
            assert_eq!(text(&raw).as_deref(), Some(raw.as_str()));
        }
    }

    #[test]
    fn privacy_url_keeps_a_key_shaped_host_and_masks_its_path() {
        let key = ["xo", "xb-", "1234567890-", "AbCdEfGhIjK"].concat();
        assert_eq!(
            url(&format!("http://{key}.localhost:5173/keys/{key}?t=1")).as_deref(),
            Some(format!("http://{key}.localhost:5173/keys/{KEY_MARKER}").as_str())
        );
        assert_eq!(url(&key).as_deref(), Some(KEY_MARKER));
    }

    #[test]
    fn privacy_url_masks_keys_outside_the_authority_only() {
        let slack = ["xo", "xb-", "1234567890-", "AbCdEfGhIjK"].concat();
        let aws = ["AK", "IA", "IOSFODNN7", "EXAMPLE"].concat();
        let m = KEY_MARKER;
        let rows = [
            // A key-shaped host stays: a masked host would no longer route.
            (
                format!("https://{slack}.localhost:5173/a"),
                format!("https://{slack}.localhost:5173/a"),
            ),
            (
                format!("https://example.test/{aws}/x"),
                format!("https://example.test/{m}/x"),
            ),
            // A `://` inside the path does not open an authority.
            (
                format!("file:/tmp/{aws}/https://example.test"),
                format!("file:/tmp/{m}/https://example.test"),
            ),
            (format!("file:///tmp/{aws}/x"), format!("file:///tmp/{m}/x")),
            (
                format!("https://example.test/a/https://{slack}.other.test/b"),
                format!("https://example.test/a/https://{m}.other.test/b"),
            ),
            // A key used as the scheme is a valid scheme: the scheme is masked, the host stays.
            (
                format!("{aws}://example.test/x"),
                format!("{m}://example.test/x"),
            ),
            (format!("example.test/{aws}"), format!("example.test/{m}")),
            ("https://example.test".into(), "https://example.test".into()),
            (
                "https://example.test/".into(),
                "https://example.test/".into(),
            ),
            (
                format!("https://exämple.test/ü{aws}/ñ"),
                format!("https://exämple.test/ü{m}/ñ"),
            ),
            (
                format!("ü{aws}://example.test"),
                format!("ü{m}://example.test"),
            ),
            // A space or a backslash also ends the authority.
            (
                format!("https://example.test {aws}"),
                format!("https://example.test {m}"),
            ),
            (
                format!("https://example.test\\{aws}"),
                format!("https://example.test\\{m}"),
            ),
        ];
        for (raw, stored) in rows {
            assert_eq!(url(&raw).as_deref(), Some(stored.as_str()), "{raw}");
        }
    }

    #[test]
    fn privacy_the_key_marker_holds_no_letter_or_digit() {
        assert!(!KEY_MARKER.chars().any(|c| c.is_ascii_alphanumeric()));
    }
}

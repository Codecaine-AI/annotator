//! Dictate, Parley's speech-to-text mode. A tap of the Dictate key (Right Option, Right Control
//! in Parley Dev) starts a dictation and a second tap puts the words into the focused field;
//! `"dictateMode": "hold"` makes it hold to talk. The key is one trigger of the one hotkey
//! registry (`crate::shared::hotkeys`, a lone modifier on the key tap).
//!
//! 1. `control`: what each press, Esc or bar button does. Esc pauses, a second Esc cancels and
//!    the key resumes, by the one bar's rule (`crate::pause`).
//! 2. `Recording`: the microphone streams to `shared::speech` while the dictation listens, and
//!    not while it is paused.
//! 3. `deliver`: the words from `shared::speech` (Deepgram with its key on this Mac, else Apple
//!    Speech) go into the focused field (`insert`) and wait in the local queue (`queue`).
//!
//! Dictate builds only on `crate::shared` and the bar's pause rule, never on Annotate's or
//! Capture's modules.

pub mod control;
pub mod insert;
pub mod queue;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::shared::log::parley_log;
use crate::shared::speech::{self, Heard, Stream};

use self::insert::Plan;
use self::queue::{Delivery, Dictation};

/// How often the microphone's new samples are handed to speech.
const FEED_EVERY: Duration = Duration::from_millis(40);

/// A piece of what the microphone heard goes to speech only while the dictation listens.
pub fn feed(stream: &mut Stream, piece: &[f32], paused: bool) {
    if !paused {
        stream.push(piece);
    }
}

/// The microphone of one dictation, read on its own thread and fed to a `Stream`.
pub struct Recording {
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: std::thread::JoinHandle<Result<Stream, String>>,
    /// Unix ms when it started.
    pub started_at_ms: u64,
    /// The dictation's own clock, for the pause rule and the bar's timer.
    pub started: Instant,
}

impl Recording {
    /// Opens the microphone on a thread of its own, so the key never waits for it.
    pub fn start() -> std::io::Result<Self> {
        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (worker_paused, worker_stop) = (Arc::clone(&paused), Arc::clone(&stop));
        let worker = std::thread::Builder::new()
            .name("parley-dictate".into())
            .spawn(move || {
                // An Electron app builds its Accessibility tree now, so its field and caret can
                // be read when the words go in.
                #[cfg(target_os = "macos")]
                insert::enable_web_accessibility();
                let mut mic = speech::mic::Mic::open().map_err(|error| format!("{error:#}"))?;
                let mut stream = Stream::default();
                loop {
                    let stopping = worker_stop.load(Ordering::Acquire);
                    feed(
                        &mut stream,
                        &mic.take_new(),
                        worker_paused.load(Ordering::Acquire),
                    );
                    if stopping {
                        break;
                    }
                    std::thread::sleep(FEED_EVERY);
                }
                mic.close();
                Ok(stream)
            })?;
        Ok(Self {
            paused,
            stop,
            worker,
            started_at_ms: unix_ms(SystemTime::now()),
            started: Instant::now(),
        })
    }

    /// Milliseconds on the dictation's clock.
    pub fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// Closes the microphone: what speech was fed.
    pub fn stop(self) -> Result<Stream, String> {
        self.stop.store(true, Ordering::Release);
        self.worker
            .join()
            .map_err(|_| "the microphone thread stopped".to_owned())?
    }
}

fn unix_ms(at: SystemTime) -> u64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// How a dictation ended, as the bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// A line for the bar; `None` when the words simply went in.
    pub message: Option<String>,
    pub failed: bool,
    /// Its file in the queue, when it was queued.
    pub queued: Option<PathBuf>,
}

impl Outcome {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            failed: true,
            queued: None,
        }
    }
}

/// What delivery asks of the Mac. `Live` is the real one.
pub trait Outside {
    /// An Accessibility element.
    type Element;
    /// The focused element and what it is, or `None` when nothing has focus.
    fn focused(&self) -> Option<(Self::Element, insert::Field)>;
    fn same(&self, a: &Self::Element, b: &Self::Element) -> bool;
    /// `element`'s selection, or `None` when it cannot be read.
    fn caret(&self, element: &Self::Element) -> Option<insert::Caret>;
    /// `element`'s length in characters, if it says (never its text).
    fn char_count(&self, element: &Self::Element) -> Option<usize>;
    /// Replaces `element`'s selection by Accessibility. `Err(true)` when the app may have taken
    /// the words anyway (it did not answer in time); `Err(false)` when it refused them.
    fn write_selection(&self, element: &Self::Element, text: &str) -> Result<(), bool>;
    /// How a paste reaches `element`'s app (`insert::Route` on the Mac).
    type Route;
    /// Finds the route; sends nothing. On the Mac it walks the app's menus, which takes time.
    fn paste_route(&self, element: &Self::Element) -> Result<Self::Route, String>;
    /// The focused element and what the last check before a paste needs, read as quickly as
    /// the system allows (`insert::focus_now`).
    fn focus_now(&self) -> Option<(Self::Element, insert::Field)>;
    /// Sends the paste by `route`.
    fn dispatch(&self, route: &Self::Route) -> Result<(), String>;
    /// The clipboard (`insert::Pasteboard`).
    fn clipboard_count(&self) -> i64;
    fn clipboard_snapshot(&self) -> insert::Snapshot;
    fn clipboard_write(&self, text: &str) -> Option<i64>;
    fn clipboard_restore(&self, snapshot: &insert::Snapshot);
    /// Leaves `text` on the clipboard.
    fn copy(&self, text: &str) -> Result<(), String> {
        self.clipboard_write(text)
            .map(|_| ())
            .ok_or_else(|| "the clipboard did not take the words".to_owned())
    }
    /// The pause between two reads of the caret (`insert::CONFIRM_EVERY`).
    fn wait(&self);
}

/// Where the words ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Put {
    /// In the field, and the caret confirmed it: by `Delivery::Accessibility` or `Paste`.
    Inserted(Delivery),
    /// On the clipboard (`Delivery::Clipboard`), or nowhere if the copy failed; `why` is the
    /// bar's line, and `failed` whether the user expected them in a field.
    Copied { why: &'static str, failed: bool },
    /// A paste that was not confirmed left the words on the clipboard already. Failed.
    LeftOnClipboard,
    /// Neither confirmed nor on the clipboard (something newer was copied): only the queue.
    Queued,
    /// A password field: nowhere.
    Refused,
}

/// One dictation's words, as speech gave them, into the focused field and the queue in
/// `queue_dir`. Words for a password field go nowhere, and are not queued.
///
/// The field checked is the one written to. No answer of a write or a paste is trusted; the
/// caret confirms it (`insert::confirms`):
///
/// - A web or Electron field (or one whose parents cannot be followed): no write, a paste.
/// - A native field whose caret cannot be read: no write (it could not be confirmed), a paste.
/// - A native write the caret confirms: done. One the app took with success but the caret did
///   not move: it was ignored, so a paste. One that timed out or moved the caret elsewhere:
///   unknown, so no paste (never two copies); the words go on the clipboard.
/// - Before a paste the focus is checked again (`insert::recheck`). A paste the caret does not
///   confirm leaves the words on the clipboard.
///
/// Anything not confirmed shows on the bar as failed, and is queued.
pub fn deliver<O: Outside>(
    outside: &O,
    queue_dir: &Path,
    heard: &Heard,
    started_at_ms: u64,
    duration_ms: u64,
) -> Outcome {
    let text = heard.transcript.text.trim();
    if text.is_empty() {
        return Outcome::failed(match &heard.transcript.missing {
            Some(missing) => format!("No words: {}", missing.reason.trim_end_matches('.')),
            None => "Heard no words".to_owned(),
        });
    }
    let focused = outside.focused();
    let field = focused
        .as_ref()
        .map_or_else(insert::Field::default, |(_, field)| field.clone());
    let put = match (insert::plan(&field), &focused) {
        (Plan::Refuse, _) => Put::Refused,
        (Plan::Accessibility, Some((element, _))) => write(outside, element, text),
        (Plan::Paste, Some((element, _))) => paste(outside, element, text, field.web),
        _ => Put::Copied {
            why: "Copied: no text field has focus",
            failed: false,
        },
    };
    let (delivery, message, failed) = match put {
        Put::Refused => {
            parley_log("Dictate: a password field or manager has focus; nothing inserted");
            return Outcome::failed("Not inserted: a password field has focus");
        }
        Put::Inserted(delivery) => (delivery, None, false),
        Put::Copied { why, failed } => match outside.copy(text) {
            Ok(()) => (Delivery::Clipboard, Some(why), failed),
            Err(error) => {
                parley_log(format!("Dictate: copy failed: {error}"));
                (Delivery::None, Some("Not inserted: kept in the queue"), true)
            }
        },
        Put::LeftOnClipboard => (Delivery::Clipboard, Some(NOT_CONFIRMED), true),
        Put::Queued => (Delivery::None, Some("Not inserted: kept in the queue"), true),
    };
    let dictation = Dictation {
        id: format!("{started_at_ms:x}{:x}", std::process::id()),
        started_at_ms,
        duration_ms,
        text: text.to_owned(),
        engine: heard.engine.id().to_owned(),
        fallback: heard.fallback.clone(),
        app: field.bundle_id.clone(),
        delivery,
    };
    let queued = match queue::enqueue(queue_dir, &dictation) {
        Ok(path) => {
            crate::shared::hub::nudge();
            Some(path)
        }
        Err(error) => {
            parley_log(format!("Dictate: not queued: {error}"));
            None
        }
    };
    // `delivery` is the path that really put the words in (confirmed), or where they wait.
    parley_log(format!(
        "Dictate: {} words by {}{} into {} ({delivery:?})",
        text.split_whitespace().count(),
        heard.engine.title(),
        heard
            .fallback
            .as_deref()
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default(),
        field.bundle_id.as_deref().unwrap_or("no app"),
    ));
    Outcome {
        message: message.map(str::to_owned),
        failed,
        queued,
    }
}

/// Reads `element`'s caret until it confirms `text` went over `before`, or the time is up.
fn watch<O: Outside>(outside: &O, element: &O::Element, before: insert::Caret, text: &str) -> insert::Seen {
    let mut seen = insert::Seen::Unknown;
    for attempt in 0..insert::CONFIRM_TRIES {
        if attempt > 0 {
            outside.wait();
        }
        seen = insert::confirms(before, outside.caret(element), text);
        if seen == insert::Seen::Confirmed {
            break;
        }
    }
    seen
}

/// Watches `element` after a paste for the time Transcriber gives an editor
/// (`insert::CONFIRM_TRIES`). `before`: its caret and length before the paste.
///
/// - Confirmed: the caret sits just past the words, or the length grew by at least half the
///   words (an editor may fold spaces; nothing else types in these 700 ms). Only lengths are
///   read, never text.
/// - Unverifiable: a web or Electron field that shows neither caret nor length before the
///   paste. The paste went to the checked field, so it counts as done after the full wait,
///   as Transcriber treats editors without caret metadata.
/// - Unconfirmed: anything else, as a native field without a caret, or a field that can be
///   read and shows no sign of the words.
fn observe<O: Outside>(
    outside: &O,
    element: &O::Element,
    before: (Option<insert::Caret>, Option<usize>),
    text: &str,
    web: bool,
) -> insert::Check {
    let words = text.encode_utf16().count();
    for attempt in 0..insert::CONFIRM_TRIES {
        if attempt > 0 {
            outside.wait();
        }
        let caret = before
            .0
            .is_some_and(|b| insert::confirms(b, outside.caret(element), text) == insert::Seen::Confirmed);
        let grew = before.1.is_some_and(|b| {
            outside
                .char_count(element)
                .is_some_and(|now| now >= b && 2 * (now - b) >= words)
        });
        if caret || grew {
            return insert::Check::Confirmed;
        }
    }
    if web && before.0.is_none() && before.1.is_none() {
        insert::Check::Unverifiable
    } else {
        insert::Check::Unconfirmed
    }
}

const NOT_CONFIRMED: &str = "Not confirmed: the words are on the clipboard";

/// A native field: the Accessibility write, confirmed by the caret.
fn write<O: Outside>(outside: &O, element: &O::Element, text: &str) -> Put {
    let Some(before) = outside.caret(element) else {
        parley_log("Dictate: the field's caret cannot be read; pasting instead of a write");
        return paste(outside, element, text, false);
    };
    let answer = outside.write_selection(element, text);
    if answer == Err(false) {
        parley_log("Dictate: the field refused the write; pasting");
        return paste(outside, element, text, false);
    }
    match watch(outside, element, before, text) {
        insert::Seen::Confirmed => Put::Inserted(Delivery::Accessibility),
        insert::Seen::Unchanged if answer.is_ok() => {
            parley_log("Dictate: the write answered success but changed nothing; pasting");
            paste(outside, element, text, false)
        }
        _ => {
            parley_log("Dictate: the write was not confirmed; no paste, so never two copies");
            Put::Copied {
                why: NOT_CONFIRMED,
                failed: true,
            }
        }
    }
}

/// A paste, only if `checked` still has focus and is still no password field, then watched
/// (`observe`). The focus moved: the words stay on the clipboard. A password field has focus
/// now: nothing. `web`: the field is a web or Electron one.
fn paste<O: Outside>(outside: &O, checked: &O::Element, text: &str, web: bool) -> Put {
    let now = outside.focused();
    match insert::recheck(checked, now.as_ref().map(|(e, f)| (e, f)), |a, b| outside.same(a, b)) {
        insert::Recheck::Refuse => return Put::Refused,
        insert::Recheck::Moved => {
            parley_log("Dictate: the focus moved before the paste; the words stay on the clipboard");
            return Put::Copied {
                why: "Not inserted: the focus moved; the words are on the clipboard",
                failed: true,
            };
        }
        insert::Recheck::Paste => {}
    }
    let before = (outside.caret(checked), outside.char_count(checked));
    // The route first (the menu walk takes time), then the clipboard, then the last look at
    // the focus right before the paste goes out.
    let route = match outside.paste_route(checked) {
        Ok(route) => route,
        Err(error) => {
            parley_log(format!("Dictate: no way to paste: {error}"));
            return Put::Copied {
                why: "Not inserted: the words are on the clipboard",
                failed: true,
            };
        }
    };
    let last_check = || {
        let now = outside.focus_now();
        insert::recheck(checked, now.as_ref().map(|(e, f)| (e, f)), |a, b| outside.same(a, b))
    };
    let confirm = |_: &mut Board<'_, O>| observe(outside, checked, before, text, web);
    let sent = insert::paste(
        &mut Board(outside),
        text,
        last_check,
        || outside.dispatch(&route),
        confirm,
    );
    if let Ok(pasted) = &sent
        && pasted.clipboard == insert::Clipboard::KeptNewer
    {
        parley_log("Dictate: the clipboard changed during the paste; the newer copy stays");
    }
    match sent {
        Ok(pasted) if pasted.check == insert::Check::Confirmed => Put::Inserted(Delivery::Paste),
        Ok(pasted) if pasted.check == insert::Check::Unverifiable => {
            parley_log("Dictate: Paste, not verified: the field shows neither caret nor length");
            Put::Inserted(Delivery::PasteUnverified)
        }
        Ok(pasted) => {
            parley_log("Dictate: the paste was not confirmed by the caret or the length");
            match pasted.clipboard {
                // The words are already on the clipboard.
                insert::Clipboard::KeptWords => Put::LeftOnClipboard,
                // Something newer was copied: it is not overwritten.
                _ => Put::Queued,
            }
        }
        Err(insert::Stopped::Refused) => Put::Refused,
        Err(insert::Stopped::Moved) => {
            parley_log("Dictate: the focus moved right before the paste; the words stay on the clipboard");
            Put::Copied {
                why: "Not inserted: the focus moved; the words are on the clipboard",
                failed: true,
            }
        }
        Err(insert::Stopped::NotSent(error)) => {
            parley_log(format!("Dictate: paste failed: {error}"));
            Put::Copied {
                why: "Not inserted: the words are on the clipboard",
                failed: true,
            }
        }
    }
}

/// `Outside`'s clipboard as `insert::paste` needs it.
struct Board<'a, O>(&'a O);

impl<O: Outside> insert::Pasteboard for Board<'_, O> {
    fn change_count(&self) -> i64 {
        self.0.clipboard_count()
    }
    fn snapshot(&self) -> insert::Snapshot {
        self.0.clipboard_snapshot()
    }
    fn write_text(&mut self, text: &str) -> Option<i64> {
        self.0.clipboard_write(text)
    }
    fn restore(&mut self, snapshot: &insert::Snapshot) {
        self.0.clipboard_restore(snapshot);
    }
}

#[cfg(target_os = "macos")]
pub use live::finish_live;

#[cfg(target_os = "macos")]
mod live {
    use super::insert::{self, MacPasteboard, Pasteboard};
    use super::{Outcome, Outside, Recording, deliver, queue};
    use crate::shared::speech;

    /// The real Mac.
    pub(crate) struct Live;

    impl Outside for Live {
        type Element = insert::Owned;

        /// An Electron app (T3 Code) that has not built its Accessibility tree yet is asked
        /// to now, and given up to `TREE_WAIT` for the field's caret to show: with the
        /// tree, the composer has a caret and a length that confirm the paste. The dictation
        /// may have started in another app (Capture opens T3 Code as it starts one).
        fn focused(&self) -> Option<(insert::Owned, insert::Field)> {
            const TREE_WAIT: usize = 25;
            if insert::enable_web_accessibility() {
                for _ in 0..TREE_WAIT {
                    if insert::focused().is_some_and(|(e, _)| insert::caret(&e).is_some()) {
                        break;
                    }
                    std::thread::sleep(insert::CONFIRM_EVERY);
                }
            }
            insert::focused()
        }

        fn char_count(&self, element: &insert::Owned) -> Option<usize> {
            insert::char_count(element)
        }

        fn same(&self, a: &insert::Owned, b: &insert::Owned) -> bool {
            insert::same_element(a, b)
        }

        fn caret(&self, element: &insert::Owned) -> Option<insert::Caret> {
            insert::caret(element)
        }

        fn write_selection(&self, element: &insert::Owned, text: &str) -> Result<(), bool> {
            insert::write_selection(element, text).map_err(|status| status == insert::AX_TIMED_OUT)
        }

        type Route = insert::Route;

        fn paste_route(&self, element: &insert::Owned) -> Result<insert::Route, String> {
            insert::paste_route(element)
        }

        fn focus_now(&self) -> Option<(insert::Owned, insert::Field)> {
            insert::focus_now()
        }

        fn dispatch(&self, route: &insert::Route) -> Result<(), String> {
            insert::dispatch(route)
        }

        fn clipboard_count(&self) -> i64 {
            MacPasteboard.change_count()
        }

        fn clipboard_snapshot(&self) -> insert::Snapshot {
            MacPasteboard.snapshot()
        }

        fn clipboard_write(&self, text: &str) -> Option<i64> {
            MacPasteboard.write_text(text)
        }

        fn clipboard_restore(&self, snapshot: &insert::Snapshot) {
            MacPasteboard.restore(snapshot);
        }

        fn wait(&self) {
            std::thread::sleep(insert::CONFIRM_EVERY);
        }
    }

    /// Stops `recording`, transcribes what speech was fed and delivers it. Runs off the main
    /// thread: the transcript can take seconds.
    pub fn finish_live(recording: Recording) -> Outcome {
        let started_at_ms = recording.started_at_ms;
        let stream = match recording.stop() {
            Ok(stream) => stream,
            Err(error) => {
                super::parley_log(format!("Dictate: microphone: {error}"));
                return Outcome::failed("The microphone did not open");
            }
        };
        let duration_ms = stream.len() as u64 / 16;
        let scratch = std::env::temp_dir().join("parley-dictate");
        let heard = match stream.finish(&scratch, speech::prefers_deepgram()) {
            Ok(heard) => heard,
            Err(error) => {
                super::parley_log(format!("Dictate: no audio file: {error:#}"));
                return Outcome::failed("Not transcribed: the audio could not be saved");
            }
        };
        deliver(&Live, &queue::root(), &heard, started_at_ms, duration_ms)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TranscriptData;
    use crate::shared::speech::Engine;
    use insert::Caret;
    use std::cell::{Cell, RefCell};

    /// A fake Accessibility tree and clipboard. Each read of the focus takes the next of
    /// `focus` (the last one stays); an element is a number, `None` means nothing has focus.
    /// The focused field has one caret; a write or a paste that lands moves it past the words.
    struct Fake {
        focus: RefCell<Vec<Option<(u32, insert::Field)>>>,
        caret: Cell<Option<Caret>>,
        /// `AXNumberOfCharacters`, when the field says.
        chars: Cell<Option<usize>>,
        write: Result<(), bool>,
        /// The app really takes a write (T3 Code's composer answers success and does not).
        write_lands: bool,
        /// The write moves the caret here instead, a place the words do not explain.
        write_jumps: Option<Caret>,
        send: Result<(), String>,
        paste_lands: bool,
        asked: RefCell<Vec<String>>,
        /// Every step of a paste, in order: route, clipboard, focus, dispatch, restore.
        calls: RefCell<Vec<&'static str>>,
        clipboard: RefCell<String>,
        clipboard_count: Cell<i64>,
    }

    impl Fake {
        fn new(field: insert::Field) -> Self {
            let focus = (field != insert::Field::default()).then_some((1, field));
            Self::moving(vec![focus])
        }

        fn moving(focus: Vec<Option<(u32, insert::Field)>>) -> Self {
            Self {
                focus: RefCell::new(focus),
                caret: Cell::new(Some(Caret {
                    location: 5,
                    length: 0,
                })),
                chars: Cell::new(None),
                write: Ok(()),
                write_lands: true,
                write_jumps: None,
                send: Ok(()),
                paste_lands: true,
                asked: RefCell::default(),
                calls: RefCell::default(),
                clipboard: RefCell::new("mine".into()),
                clipboard_count: Cell::new(0),
            }
        }

        fn land(&self, text: &str) {
            if let Some(n) = self.chars.get() {
                self.chars.set(Some(n + text.encode_utf16().count()));
            }
            if let Some(at) = self.caret.get() {
                self.caret.set(Some(Caret {
                    location: at.location + text.encode_utf16().count(),
                    length: 0,
                }));
            }
        }

        fn asked(&self) -> Vec<String> {
            self.asked.borrow().clone()
        }
    }

    impl Outside for Fake {
        type Element = u32;
        fn focused(&self) -> Option<(u32, insert::Field)> {
            let mut focus = self.focus.borrow_mut();
            if focus.len() > 1 {
                focus.remove(0)
            } else {
                focus[0].clone()
            }
        }
        fn same(&self, a: &u32, b: &u32) -> bool {
            a == b
        }
        fn caret(&self, _: &u32) -> Option<Caret> {
            self.caret.get()
        }
        fn char_count(&self, _: &u32) -> Option<usize> {
            self.chars.get()
        }
        fn write_selection(&self, element: &u32, text: &str) -> Result<(), bool> {
            self.asked.borrow_mut().push(format!("write {text} to {element}"));
            if let Some(jump) = self.write_jumps {
                self.caret.set(Some(jump));
            } else if self.write_lands && self.write != Err(false) {
                self.land(text);
            }
            self.write
        }
        type Route = ();
        fn paste_route(&self, _: &u32) -> Result<(), String> {
            self.calls.borrow_mut().push("route");
            Ok(())
        }
        fn focus_now(&self) -> Option<(u32, insert::Field)> {
            self.calls.borrow_mut().push("focus");
            self.focused()
        }
        fn dispatch(&self, _: &()) -> Result<(), String> {
            self.send.clone()?;
            self.calls.borrow_mut().push("dispatch");
            let text = self.clipboard.borrow().clone();
            self.asked.borrow_mut().push(format!("paste {text}"));
            if self.paste_lands {
                self.land(&text);
            }
            Ok(())
        }
        fn clipboard_count(&self) -> i64 {
            self.clipboard_count.get()
        }
        fn clipboard_snapshot(&self) -> insert::Snapshot {
            vec![vec![("public.utf8-plain-text".into(), self.clipboard.borrow().as_bytes().to_vec())]]
        }
        fn clipboard_write(&self, text: &str) -> Option<i64> {
            self.calls.borrow_mut().push("clipboard");
            *self.clipboard.borrow_mut() = text.to_owned();
            self.clipboard_count.set(self.clipboard_count.get() + 1);
            Some(self.clipboard_count.get())
        }
        fn clipboard_restore(&self, snapshot: &insert::Snapshot) {
            self.calls.borrow_mut().push("restore");
            *self.clipboard.borrow_mut() = String::from_utf8_lossy(&snapshot[0][0].1).into_owned();
            self.clipboard_count.set(self.clipboard_count.get() + 1);
        }
        fn copy(&self, text: &str) -> Result<(), String> {
            self.asked.borrow_mut().push(format!("copy {text}"));
            *self.clipboard.borrow_mut() = text.to_owned();
            Ok(())
        }
        fn wait(&self) {}
    }

    fn text_field(role: &str, web: bool) -> insert::Field {
        insert::Field {
            role: Ok(Some(role.into())),
            settable: true,
            web,
            bundle_id: Some("com.google.Chrome".into()),
            ..insert::Field::default()
        }
    }

    fn password() -> insert::Field {
        insert::Field {
            subrole: Ok(Some("AXSecureTextField".into())),
            ..text_field("AXTextField", false)
        }
    }

    fn heard(text: &str, engine: Engine, fallback: Option<&str>) -> Heard {
        Heard {
            transcript: TranscriptData {
                source: "x".into(),
                text: text.into(),
                ..Default::default()
            },
            engine,
            fallback: fallback.map(str::to_owned),
        }
    }

    fn one(fake: &Fake, dir: &Path, text: &str, at: u64) -> Outcome {
        deliver(fake, dir, &heard(text, Engine::Deepgram, None), at, 1)
    }

    #[test]
    fn the_words_go_in_and_stay_in_the_queue_with_no_hub() {
        let dir = queue::tests::temp("deliver");
        let fake = Fake::new(text_field("AXTextArea", true));
        let outcome = deliver(
            &fake,
            &dir,
            &heard(" Hello there. ", Engine::Apple, Some("no DEEPGRAM_API_KEY")),
            1_800_000_000_000,
            2_400,
        );
        assert_eq!((outcome.message.as_deref(), outcome.failed), (None, false));
        assert_eq!(fake.asked(), ["paste Hello there."]);
        let waiting = queue::pending(&dir);
        assert_eq!(waiting.len(), 1);
        assert_eq!(Some(&waiting[0].0), outcome.queued.as_ref());
        let queued = &waiting[0].1;
        assert_eq!(
            (
                queued.text.as_str(),
                queued.engine.as_str(),
                queued.fallback.as_deref(),
                queued.delivery,
                queued.duration_ms,
                queued.app.as_deref()
            ),
            (
                "Hello there.",
                "apple",
                Some("no DEEPGRAM_API_KEY"),
                Delivery::Paste,
                2_400,
                Some("com.google.Chrome")
            )
        );
        // A second dictation joins it; nothing took the first.
        deliver(&fake, &dir, &heard("More.", Engine::Deepgram, None), 1_800_000_009_000, 900);
        assert_eq!(queue::pending(&dir).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_confirmed_native_write_is_not_pasted() {
        let dir = queue::tests::temp("native");
        let fake = Fake::new(text_field("AXTextField", false));
        let outcome = one(&fake, &dir, "one", 1);
        assert_eq!(fake.asked(), ["write one to 1"]);
        assert!(!outcome.failed);
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Accessibility);
        assert_eq!(*fake.clipboard.borrow(), "mine", "the clipboard is not touched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T3 Code's composer: the write answers success and nothing changes.
    #[test]
    fn a_write_that_answers_success_and_changes_nothing_is_pasted_once() {
        let dir = queue::tests::temp("ignored");
        let mut fake = Fake::new(text_field("AXTextArea", false));
        fake.write_lands = false;
        let outcome = one(&fake, &dir, "six words for the composer here", 1);
        assert_eq!(
            fake.asked(),
            [
                "write six words for the composer here to 1",
                "paste six words for the composer here"
            ]
        );
        assert!(!outcome.failed);
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Paste);
        assert_eq!(*fake.clipboard.borrow(), "mine", "restored after a confirmed paste");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_field_in_a_web_area_is_pasted_with_no_write() {
        let dir = queue::tests::temp("web");
        let fake = Fake::new(text_field("AXTextArea", true));
        one(&fake, &dir, "hello", 1);
        assert_eq!(fake.asked(), ["paste hello"]);
        // A native field whose caret cannot be read is not written either: it could not be
        // confirmed.
        let fake = Fake::new(text_field("AXTextField", false));
        fake.caret.set(None);
        let outcome = one(&fake, &dir, "hello", 2);
        assert_eq!(fake.asked(), ["paste hello"]);
        assert!(outcome.failed, "a paste with no caret is not confirmed either");
        assert_eq!(*fake.clipboard.borrow(), "hello", "the words stay on the clipboard");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T3 Code's composer before its tree is built: no caret, no length. The paste went to
    /// the checked field, so it counts as done, as Transcriber treats such editors.
    #[test]
    fn a_paste_into_a_web_field_that_shows_nothing_is_done_but_not_verified() {
        let dir = queue::tests::temp("unverified");
        let fake = Fake::new(text_field("AXTextArea", true));
        fake.caret.set(None);
        let outcome = one(&fake, &dir, "six words for the composer here", 1);
        assert_eq!(fake.asked(), ["paste six words for the composer here"]);
        assert_eq!((outcome.message.as_deref(), outcome.failed), (None, false));
        assert_eq!(*fake.clipboard.borrow(), "mine", "the old clipboard is back");
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::PasteUnverified);
        // The same field when the paste cannot be sent: failed, the words on the clipboard.
        let mut fake = Fake::new(text_field("AXTextArea", true));
        fake.caret.set(None);
        fake.send = Err("no ⌘V event".into());
        let outcome = one(&fake, &dir, "words", 2);
        assert!(outcome.failed);
        assert_eq!(*fake.clipboard.borrow(), "words");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The composer with its tree: a length that grows by the words confirms the paste, even
    /// with no caret.
    #[test]
    fn a_length_that_grows_by_the_words_confirms_a_paste() {
        let dir = queue::tests::temp("length");
        let fake = Fake::new(text_field("AXTextArea", true));
        fake.caret.set(None);
        fake.chars.set(Some(1));
        let outcome = one(&fake, &dir, "hello there", 1);
        assert!(!outcome.failed);
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Paste);
        // A length that does not grow is no sign: the words stay on the clipboard.
        let mut fake = Fake::new(text_field("AXTextArea", true));
        fake.caret.set(None);
        fake.chars.set(Some(1));
        fake.paste_lands = false;
        let outcome = one(&fake, &dir, "hello there", 2);
        assert!(outcome.failed);
        assert_eq!(*fake.clipboard.borrow(), "hello there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_that_may_have_landed_is_never_pasted() {
        let dir = queue::tests::temp("timeout");
        // Timed out and the caret never moved; or the caret moved somewhere unexpected.
        let mut timed_out = Fake::new(text_field("AXTextField", false));
        timed_out.write = Err(true);
        timed_out.write_lands = false;
        let outcome = one(&timed_out, &dir, "three", 1);
        assert_eq!(timed_out.asked(), ["write three to 1", "copy three"]);
        assert!(outcome.failed);
        let mut elsewhere = Fake::new(text_field("AXTextField", false));
        elsewhere.write_jumps = Some(Caret {
            location: 99,
            length: 0,
        });
        let outcome = one(&elsewhere, &dir, "four", 2);
        assert_eq!(elsewhere.asked(), ["write four to 1", "copy four"]);
        assert!(outcome.failed);
        assert_eq!(queue::pending(&dir).len(), 2, "both are queued");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_write_is_pasted() {
        let dir = queue::tests::temp("refused-write");
        let mut fake = Fake::new(text_field("AXTextField", false));
        fake.write = Err(false);
        one(&fake, &dir, "two", 1);
        assert_eq!(fake.asked(), ["write two to 1", "paste two"]);
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Paste);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unconfirmed_write_and_a_paste_the_recheck_refuses_fail_with_the_words_kept() {
        let dir = queue::tests::temp("unconfirmed-moved");
        // The write changes nothing, then the focus moves before the paste.
        let mut fake = Fake::moving(vec![
            Some((1, text_field("AXTextArea", false))),
            Some((2, text_field("AXTextArea", false))),
        ]);
        fake.write_lands = false;
        let outcome = one(&fake, &dir, "keep me", 1);
        assert_eq!(fake.asked(), ["write keep me to 1", "copy keep me"]);
        assert!(outcome.failed);
        assert!(outcome.message.is_some());
        assert_eq!(*fake.clipboard.borrow(), "keep me");
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Clipboard);
        // The focus moved to a password field instead: nothing is pasted, copied or queued.
        let mut fake = Fake::moving(vec![Some((1, text_field("AXTextArea", false))), Some((2, password()))]);
        fake.write_lands = false;
        let outcome = one(&fake, &dir, "secret plan", 2);
        assert!(outcome.failed);
        assert_eq!(fake.asked(), ["write secret plan to 1"]);
        assert_eq!(*fake.clipboard.borrow(), "mine");
        assert_eq!(queue::pending(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unconfirmed_paste_fails_with_the_words_on_the_clipboard_and_queued() {
        let dir = queue::tests::temp("unconfirmed-paste");
        let mut fake = Fake::new(text_field("AXTextArea", true));
        fake.paste_lands = false;
        let outcome = one(&fake, &dir, "lost words", 1);
        assert_eq!(fake.asked(), ["paste lost words"], "no second paste");
        assert!(outcome.failed);
        assert_eq!(*fake.clipboard.borrow(), "lost words");
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Clipboard);
        // A paste that could not be sent: the words go on the clipboard instead.
        let mut fake = Fake::new(text_field("AXTextArea", true));
        fake.send = Err("no ⌘V event".into());
        let outcome = one(&fake, &dir, "words", 2);
        assert_eq!(fake.asked(), ["copy words"]);
        assert!(outcome.failed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_paste_finds_its_route_writes_the_clipboard_checks_the_focus_then_sends() {
        let dir = queue::tests::temp("order");
        let fake = Fake::new(text_field("AXTextArea", true));
        let outcome = one(&fake, &dir, "hello", 1);
        assert!(!outcome.failed);
        assert_eq!(
            *fake.calls.borrow(),
            ["route", "clipboard", "focus", "dispatch", "restore"]
        );
        assert_eq!(fake.asked(), ["paste hello"], "one paste");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn privacy_a_password_field_focused_during_the_route_lookup_gets_nothing() {
        let dir = queue::tests::temp("lookup-secure");
        let field = text_field("AXTextArea", true);
        // Focus read by deliver, by the first recheck, then at the last check: a password field.
        let fake = Fake::moving(vec![
            Some((1, field.clone())),
            Some((1, field)),
            Some((2, password())),
        ]);
        let outcome = one(&fake, &dir, "secret plan", 1);
        assert!(outcome.failed);
        assert_eq!(*fake.calls.borrow(), ["route", "clipboard", "focus", "restore"]);
        assert!(fake.asked().is_empty(), "no paste, no copy: {:?}", fake.asked());
        assert_eq!(*fake.clipboard.borrow(), "mine", "the old clipboard is back");
        assert!(queue::pending(&dir).is_empty(), "not queued");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_field_focused_during_the_route_lookup_gets_no_paste() {
        let dir = queue::tests::temp("lookup-moved");
        let field = text_field("AXTextArea", true);
        let fake = Fake::moving(vec![
            Some((1, field.clone())),
            Some((1, field.clone())),
            Some((2, field)),
        ]);
        let outcome = one(&fake, &dir, "note", 1);
        assert!(outcome.failed);
        assert_eq!(*fake.calls.borrow(), ["route", "clipboard", "focus", "restore"]);
        assert_eq!(fake.asked(), ["copy note"], "no paste; the words go on the clipboard");
        assert_eq!(*fake.clipboard.borrow(), "note");
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Clipboard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn privacy_words_for_a_password_field_are_not_pasted_or_queued() {
        let dir = queue::tests::temp("secure");
        let fake = Fake::new(password());
        let outcome = one(&fake, &dir, "hunter2", 1);
        assert!(outcome.failed);
        assert!(fake.asked().is_empty(), "{:?}", fake.asked());
        assert!(queue::pending(&dir).is_empty());
    }

    #[test]
    fn privacy_no_paste_when_the_focus_moves_to_a_password_field_after_the_check() {
        let dir = queue::tests::temp("moved-secure");
        let fake = Fake::moving(vec![Some((1, text_field("AXTextArea", true))), Some((2, password()))]);
        let outcome = one(&fake, &dir, "secret plan", 1);
        assert!(outcome.failed);
        assert!(fake.asked().is_empty(), "{:?}", fake.asked());
        assert!(queue::pending(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_focus_moving_to_another_field_or_nothing_leaves_the_words_on_the_clipboard() {
        let dir = queue::tests::temp("moved");
        for (at, later) in [(1, Some((2, text_field("AXTextArea", true)))), (2, None)] {
            let fake = Fake::moving(vec![Some((1, text_field("AXTextArea", true))), later]);
            let outcome = one(&fake, &dir, "note", at);
            assert_eq!(fake.asked(), ["copy note"]);
            assert!(outcome.failed, "the words did not go where the user meant");
        }
        let queued = queue::pending(&dir);
        assert_eq!(queued.len(), 2, "both are queued");
        assert!(queued.iter().all(|(_, d)| d.delivery == Delivery::Clipboard));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_words_inserts_and_queues_nothing() {
        let dir = queue::tests::temp("empty");
        let fake = Fake::new(text_field("AXTextField", false));
        let outcome = one(&fake, &dir, "  ", 1);
        assert_eq!(outcome.message.as_deref(), Some("Heard no words"));
        assert!(fake.asked().is_empty());
        assert!(queue::pending(&dir).is_empty());
    }

    #[test]
    fn no_focused_field_leaves_the_words_on_the_clipboard() {
        let dir = queue::tests::temp("nofield");
        let fake = Fake::new(insert::Field::default());
        let outcome = one(&fake, &dir, "note", 1);
        assert_eq!(fake.asked(), ["copy note"]);
        assert!(!outcome.failed);
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Clipboard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn speech_hears_nothing_from_a_pause() {
        let mut stream = Stream::default();
        feed(&mut stream, &[0.1; 640], false);
        feed(&mut stream, &[0.2; 640], true);
        feed(&mut stream, &[0.3; 320], false);
        assert_eq!(stream.len(), 960);
    }
}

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
/// How long an app gets to read pasted words before the clipboard goes back.
const PASTE_SETTLE: Duration = Duration::from_millis(400);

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
    /// Replaces `element`'s selection by Accessibility. `Err(true)` when the app may have taken
    /// the words anyway (it did not answer in time), so no paste may follow.
    fn write_selection(&self, element: &Self::Element, text: &str) -> Result<(), bool>;
    /// ⌘V into whatever has focus, restoring the clipboard after.
    fn paste(&self, text: &str) -> Result<insert::Clipboard, String>;
    /// Leaves `text` on the clipboard.
    fn copy(&self, text: &str) -> Result<(), String>;
}

/// One dictation's words, as speech gave them, into the focused field and the queue in
/// `queue_dir`. Words for a password field go nowhere, and are not queued. The field checked is
/// the one written to; before a paste the focus is checked again (`insert::recheck`).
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
    let delivery = match (insert::plan(&field), &focused) {
        (Plan::Refuse, _) => return refused(),
        (Plan::Accessibility, Some((element, _))) => {
            match outside.write_selection(element, text) {
                Ok(()) => Delivery::Accessibility,
                Err(true) => Delivery::None,
                Err(false) => match paste(outside, element, text) {
                    Some(delivery) => delivery,
                    None => return refused(),
                },
            }
        }
        (Plan::Paste, Some((element, _))) => match paste(outside, element, text) {
            Some(delivery) => delivery,
            None => return refused(),
        },
        _ => copy(outside, text),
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
        Ok(path) => Some(path),
        Err(error) => {
            parley_log(format!("Dictate: not queued: {error}"));
            None
        }
    };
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
    let (message, failed) = match delivery {
        Delivery::Accessibility | Delivery::Paste => (None, false),
        Delivery::Clipboard => (Some("Copied: no text field has focus".to_owned()), false),
        Delivery::None => (Some("Not inserted: kept in the queue".to_owned()), true),
    };
    Outcome {
        message,
        failed,
        queued,
    }
}

fn refused() -> Outcome {
    parley_log("Dictate: a password field or manager has focus; nothing inserted");
    Outcome::failed("Not inserted: a password field has focus")
}

fn copy<O: Outside>(outside: &O, text: &str) -> Delivery {
    match outside.copy(text) {
        Ok(()) => Delivery::Clipboard,
        Err(error) => {
            parley_log(format!("Dictate: copy failed: {error}"));
            Delivery::None
        }
    }
}

/// ⌘V, only if `checked` still has focus and is still no password field. The focus moved: the
/// words stay on the clipboard. `None`: a password field has focus now, so nothing.
fn paste<O: Outside>(outside: &O, checked: &O::Element, text: &str) -> Option<Delivery> {
    let now = outside.focused();
    match insert::recheck(checked, now.as_ref().map(|(e, f)| (e, f)), |a, b| outside.same(a, b)) {
        insert::Recheck::Refuse => return None,
        insert::Recheck::Moved => {
            parley_log("Dictate: the focus moved before the paste; the words stay on the clipboard");
            return Some(copy(outside, text));
        }
        insert::Recheck::Paste => {}
    }
    Some(match outside.paste(text) {
        Ok(kept) => {
            if kept == insert::Clipboard::KeptNewer {
                parley_log("Dictate: the clipboard changed during the paste; the newer copy stays");
            }
            Delivery::Paste
        }
        Err(error) => {
            parley_log(format!("Dictate: paste failed: {error}"));
            Delivery::None
        }
    })
}

#[cfg(target_os = "macos")]
pub use live::finish_live;

#[cfg(target_os = "macos")]
mod live {
    use super::insert::{self, MacPasteboard, Pasteboard};
    use super::{Outcome, Outside, PASTE_SETTLE, Recording, deliver, queue};
    use crate::shared::speech;

    /// The real Mac.
    pub(crate) struct Live;

    impl Outside for Live {
        type Element = insert::Owned;

        fn focused(&self) -> Option<(insert::Owned, insert::Field)> {
            insert::focused()
        }

        fn same(&self, a: &insert::Owned, b: &insert::Owned) -> bool {
            insert::same_element(a, b)
        }

        fn write_selection(&self, element: &insert::Owned, text: &str) -> Result<(), bool> {
            insert::write_selection(element, text).map_err(|status| status == insert::AX_TIMED_OUT)
        }

        fn paste(&self, text: &str) -> Result<insert::Clipboard, String> {
            insert::paste(&mut MacPasteboard, text, insert::post_paste, |_| {
                std::thread::sleep(PASTE_SETTLE);
            })
        }

        fn copy(&self, text: &str) -> Result<(), String> {
            MacPasteboard
                .write_text(text)
                .map(|_| ())
                .ok_or_else(|| "the clipboard did not take the words".to_owned())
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
    use std::cell::RefCell;

    /// A fake Accessibility tree: each read of the focus takes the next of `focus` (the last
    /// one stays). An element is a number; `None` means nothing has focus.
    struct Fake {
        focus: RefCell<Vec<Option<(u32, insert::Field)>>>,
        write: Result<(), bool>,
        asked: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(field: insert::Field) -> Self {
            let focus = (field != insert::Field::default()).then_some((1, field));
            Self::moving(vec![focus])
        }

        fn moving(focus: Vec<Option<(u32, insert::Field)>>) -> Self {
            Self {
                focus: RefCell::new(focus),
                write: Ok(()),
                asked: RefCell::default(),
            }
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
        fn write_selection(&self, element: &u32, text: &str) -> Result<(), bool> {
            self.asked.borrow_mut().push(format!("write {text} to {element}"));
            self.write
        }
        fn paste(&self, text: &str) -> Result<insert::Clipboard, String> {
            self.asked.borrow_mut().push(format!("paste {text}"));
            Ok(insert::Clipboard::Restored)
        }
        fn copy(&self, text: &str) -> Result<(), String> {
            self.asked.borrow_mut().push(format!("copy {text}"));
            Ok(())
        }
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
        assert_eq!(*fake.asked.borrow(), ["paste Hello there."]);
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
    fn a_native_field_is_written_and_a_failed_write_is_pasted_unless_it_may_have_landed() {
        let dir = queue::tests::temp("native");
        let mut fake = Fake::new(text_field("AXTextField", false));
        deliver(&fake, &dir, &heard("one", Engine::Deepgram, None), 1, 1);
        assert_eq!(*fake.asked.borrow(), ["write one to 1"]);
        fake.asked.borrow_mut().clear();
        fake.write = Err(false);
        deliver(&fake, &dir, &heard("two", Engine::Deepgram, None), 2, 1);
        assert_eq!(*fake.asked.borrow(), ["write two to 1", "paste two"]);
        fake.asked.borrow_mut().clear();
        fake.write = Err(true);
        let outcome = deliver(&fake, &dir, &heard("three", Engine::Deepgram, None), 3, 1);
        assert_eq!(*fake.asked.borrow(), ["write three to 1"], "never a second copy");
        assert!(outcome.failed);
        assert_eq!(queue::pending(&dir).len(), 3, "each is queued");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn privacy_words_for_a_password_field_are_not_pasted_or_queued() {
        let dir = queue::tests::temp("secure");
        let fake = Fake::new(insert::Field {
            subrole: Ok(Some("AXSecureTextField".into())),
            ..text_field("AXTextField", false)
        });
        let outcome = deliver(&fake, &dir, &heard("hunter2", Engine::Deepgram, None), 1, 1);
        assert!(outcome.failed);
        assert!(fake.asked.borrow().is_empty(), "{:?}", fake.asked.borrow());
        assert!(queue::pending(&dir).is_empty());
    }

    #[test]
    fn no_words_inserts_and_queues_nothing() {
        let dir = queue::tests::temp("empty");
        let fake = Fake::new(text_field("AXTextField", false));
        let outcome = deliver(&fake, &dir, &heard("  ", Engine::Deepgram, None), 1, 1);
        assert_eq!(outcome.message.as_deref(), Some("Heard no words"));
        assert!(fake.asked.borrow().is_empty());
        assert!(queue::pending(&dir).is_empty());
    }

    #[test]
    fn no_focused_field_leaves_the_words_on_the_clipboard() {
        let dir = queue::tests::temp("nofield");
        let fake = Fake::new(insert::Field::default());
        let outcome = deliver(&fake, &dir, &heard("note", Engine::Deepgram, None), 1, 1);
        assert_eq!(*fake.asked.borrow(), ["copy note"]);
        assert!(!outcome.failed);
        assert_eq!(queue::pending(&dir)[0].1.delivery, Delivery::Clipboard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn password() -> insert::Field {
        insert::Field {
            subrole: Ok(Some("AXSecureTextField".into())),
            ..text_field("AXTextField", false)
        }
    }

    #[test]
    fn privacy_no_paste_when_the_focus_moves_to_a_password_field_after_the_check() {
        let dir = queue::tests::temp("moved-secure");
        let fake = Fake::moving(vec![
            Some((1, text_field("AXTextArea", true))),
            Some((2, password())),
        ]);
        let outcome = deliver(&fake, &dir, &heard("secret plan", Engine::Deepgram, None), 1, 1);
        assert!(outcome.failed);
        assert!(fake.asked.borrow().is_empty(), "{:?}", fake.asked.borrow());
        assert!(queue::pending(&dir).is_empty());
        // The same when a native write failed and the paste would follow it.
        let mut fake = Fake::moving(vec![
            Some((1, text_field("AXTextField", false))),
            Some((2, password())),
        ]);
        fake.write = Err(false);
        deliver(&fake, &dir, &heard("secret plan", Engine::Deepgram, None), 2, 1);
        assert_eq!(*fake.asked.borrow(), ["write secret plan to 1"]);
        assert!(queue::pending(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_focus_moving_to_another_field_or_nothing_leaves_the_words_on_the_clipboard() {
        let dir = queue::tests::temp("moved");
        for (at, later) in [(1, Some((2, text_field("AXTextArea", true)))), (2, None)] {
            let fake = Fake::moving(vec![Some((1, text_field("AXTextArea", true))), later]);
            let outcome = deliver(&fake, &dir, &heard("note", Engine::Deepgram, None), at, 1);
            assert_eq!(*fake.asked.borrow(), ["copy note"]);
            assert!(!outcome.failed);
        }
        let queued = queue::pending(&dir);
        assert_eq!(queued.len(), 2, "both are queued");
        assert!(queued.iter().all(|(_, d)| d.delivery == Delivery::Clipboard));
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

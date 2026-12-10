//! The coordinator's link from a Capture press to a dictation: one press posts the app shot,
//! brings T3 Code to the front, waits until it shows the new intake thread (by its route) with
//! the focus in that thread's composer (`shared::t3code::bring_up`), and starts a dictation in the one bar. Ford speaks, taps the
//! Dictate key, and the words go into the composer by Dictate's own insert, with its password
//! field rule. Parley never presses Enter.
//!
//! Capture and Dictate never meet: Capture hands over an `OpenedThread`, and this decides.

use crate::shared::t3code::Ready;

/// What the coordinator does once a Capture press, and the wait for T3 Code after it, ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Start a dictation into the composer that has the focus.
    Dictate,
    /// Show this line in the bar (`failed` makes it red), and start nothing.
    Message { message: String, failed: bool },
}

/// What one press gave, as the coordinator decides on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press<'a> {
    /// Capture's own line for the bar.
    pub message: &'a str,
    pub failed: bool,
    /// Capture opened a new thread a dictation may follow (`capture::Outcome::opened`).
    pub opened: bool,
    /// Where the wait for T3 Code ended; `None` when there was no wait.
    pub ready: Option<Ready>,
}

/// Whether to wait for T3 Code at all: only after a thread a dictation may follow, with
/// `captureDictates` on.
pub fn waits(opened: bool, setting_on: bool) -> bool {
    opened && setting_on
}

/// A dictation starts only after a good post that opened its thread, with `captureDictates`
/// on, T3 Code in front, the focus in the composer and the bar free (no recording, picker,
/// capture or dictation has it). A wait that timed out says so; anything else shows Capture's
/// own line.
pub fn next(press: Press<'_>, setting_on: bool, bar_free: bool) -> Next {
    let capture = || Next::Message {
        message: press.message.to_owned(),
        failed: press.failed,
    };
    if press.failed || !waits(press.opened, setting_on) {
        return capture();
    }
    match press.ready {
        Some(Ready::Composer) if bar_free => Next::Dictate,
        Some(Ready::Composer) | None => capture(),
        Some(ready) => Next::Message {
            message: ready.message().unwrap_or(press.message).to_owned(),
            failed: ready != Ready::Left,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(failed: bool, opened: bool, ready: Option<Ready>) -> Press<'static> {
        Press {
            message: if failed {
                "Not sent: the Knowledge server did not answer"
            } else {
                "Sent to Intake"
            },
            failed,
            opened,
            ready,
        }
    }

    fn message(next: Next) -> (String, bool) {
        match next {
            Next::Message { message, failed } => (message, failed),
            Next::Dictate => panic!("a dictation started"),
        }
    }

    #[test]
    fn a_good_post_with_the_composer_focused_starts_a_dictation() {
        let good = press(false, true, Some(Ready::Composer));
        assert_eq!(next(good, true, true), Next::Dictate);
    }

    #[test]
    fn privacy_a_failed_post_or_a_sensitive_app_starts_no_dictation_and_shows_the_message() {
        // A failed post: Capture's line, red, whatever the wait said.
        let failed = press(true, false, Some(Ready::Composer));
        assert_eq!(
            message(next(failed, true, true)),
            ("Not sent: the Knowledge server did not answer".into(), true)
        );
        // A sensitive app opens no thread a dictation may follow: there is no wait at all.
        assert!(!waits(false, true));
        let sensitive = press(false, false, None);
        assert_eq!(
            message(next(sensitive, true, true)),
            ("Sent to Intake".into(), false)
        );
    }

    #[test]
    fn the_setting_off_only_opens_the_thread() {
        assert!(!waits(true, false));
        let good = press(false, true, Some(Ready::Composer));
        assert_eq!(
            message(next(good, false, true)),
            ("Sent to Intake".into(), false)
        );
    }

    #[test]
    fn a_timed_out_wait_ends_with_its_message_and_no_dictation() {
        for (ready, failed) in [
            (Ready::NotInFront, true),
            (Ready::OtherThread, true),
            (Ready::NoComposer, true),
            (Ready::Left, false),
        ] {
            let (line, red) = message(next(press(false, true, Some(ready)), true, true));
            assert_eq!(line, ready.message().unwrap());
            assert_eq!(red, failed, "{ready:?}");
        }
    }

    #[test]
    fn a_busy_bar_keeps_its_dictation_or_recording_and_starts_no_second_one() {
        let good = press(false, true, Some(Ready::Composer));
        assert_eq!(
            message(next(good, true, false)),
            ("Sent to Intake".into(), false)
        );
    }
}

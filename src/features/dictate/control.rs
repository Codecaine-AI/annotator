//! What a press of the Dictate key, the cancel key or a button on the bar does to the dictation.
//! The pause and cancel rule is the one bar's (`crate::pause::Session`): the first Esc pauses,
//! the next one cancels at any delay, and the mode's key resumes. This only adds the key's own
//! rule:
//!
//! - Tap (the default): a clean tap starts a dictation, the next inserts it, and a tap while
//!   paused resumes. A tap is the key alone, down and up: Right Option + E stays an é.
//! - Hold (`"dictateMode": "hold"`): down starts (or resumes), up inserts. A key or a click
//!   while held makes it a chord: the dictation that press started is dropped.
//!
//! A dictation can also start with no press (`begin`: Capture's new thread). Then the next tap
//! inserts it in tap mode; in hold mode the next press and release of the key inserts it.
//!
//! The cancel key is no chord, in either mode, even with the Dictate key held (Right ⌃ + Esc).
//! Esc pressed during a press of the key spends that press: Esc pauses, and letting go of the
//! key then neither inserts (hold) nor resumes (tap). The next press of the key resumes, and a
//! second Esc cancels.

use crate::pause::{Change, Session};
use crate::shared::hotkeys::modifier::{Edge, PressMode};

/// Where the dictation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Listening,
    Paused,
    /// The words are being transcribed and inserted.
    Working,
}

/// What the coordinator does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    None,
    /// Open the microphone and show the bar.
    Start,
    /// Stop feeding speech; the bar says Paused.
    Pause,
    /// Feed speech again.
    Resume,
    /// Stop the microphone, transcribe and insert.
    Finish,
    /// Stop the microphone and drop what it heard.
    Cancel,
}

/// One dictation at a time. Every time is milliseconds on the dictation's own clock.
#[derive(Debug, Default)]
pub struct Controller {
    /// The pause rule's state, while listening or paused.
    session: Option<Session>,
    working: bool,
    /// The press under way started the dictation (hold mode: a chord drops it).
    started_by_press: bool,
    /// The press under way resumed it (hold mode: a chord pauses it again).
    resumed_by_press: bool,
    /// The cancel key went down since the key's last Down: its release does nothing.
    cancelled_in_press: bool,
    /// The dictation started with no press of the key (`begin`), and no press has taken it yet.
    begun_without_key: bool,
}

impl Controller {
    pub fn phase(&self) -> Phase {
        match &self.session {
            Some(session) if session.is_paused() => Phase::Paused,
            Some(_) => Phase::Listening,
            None if self.working => Phase::Working,
            None => Phase::Idle,
        }
    }

    /// How long it has been paused in all at `now_ms`: the bar's timer stands still.
    pub fn paused_ms(&self, now_ms: u64) -> u64 {
        self.session.as_ref().map_or(0, |s| s.paused_ms(now_ms))
    }

    /// An edge of the Dictate key (`shared::hotkeys::modifier`).
    pub fn key(&mut self, edge: Edge, mode: PressMode, now_ms: u64) -> Command {
        if edge == Edge::Down {
            self.cancelled_in_press = false;
        } else if matches!(edge, Edge::Up { .. }) && std::mem::take(&mut self.cancelled_in_press) {
            self.started_by_press = false;
            self.resumed_by_press = false;
            return Command::None;
        }
        match mode {
            PressMode::Tap => match edge {
                Edge::Up { clean: true } => self.tap(now_ms),
                Edge::Down | Edge::Chord | Edge::Up { clean: false } => Command::None,
            },
            PressMode::Hold => self.hold(edge, now_ms),
        }
    }

    fn tap(&mut self, now_ms: u64) -> Command {
        match self.phase() {
            Phase::Idle => self.start(),
            Phase::Listening => self.finish(),
            Phase::Paused => self.resume(now_ms),
            Phase::Working => Command::None,
        }
    }

    fn hold(&mut self, edge: Edge, now_ms: u64) -> Command {
        match edge {
            Edge::Down => {
                self.started_by_press = false;
                self.resumed_by_press = false;
                match self.phase() {
                    Phase::Idle => {
                        self.started_by_press = true;
                        self.start()
                    }
                    Phase::Paused => {
                        self.resumed_by_press = true;
                        self.resume(now_ms)
                    }
                    // A dictation that started with no press: this press takes it, so its
                    // release inserts (a chord pauses it).
                    Phase::Listening if std::mem::take(&mut self.begun_without_key) => {
                        self.resumed_by_press = true;
                        Command::None
                    }
                    Phase::Listening | Phase::Working => Command::None,
                }
            }
            Edge::Chord => {
                if std::mem::take(&mut self.started_by_press) {
                    self.cancel()
                } else if std::mem::take(&mut self.resumed_by_press) {
                    self.toggle_pause(now_ms)
                } else {
                    Command::None
                }
            }
            Edge::Up { .. } => {
                let ours = std::mem::take(&mut self.started_by_press)
                    | std::mem::take(&mut self.resumed_by_press);
                if ours && self.phase() == Phase::Listening {
                    self.finish()
                } else {
                    Command::None
                }
            }
        }
    }

    fn start(&mut self) -> Command {
        self.session = Some(Session::default());
        self.begun_without_key = false;
        Command::Start
    }

    /// Starts a dictation with no press of the key (Capture's new thread), only when none
    /// runs: listening, paused or working, it does nothing.
    pub fn begin(&mut self) -> Command {
        if self.phase() != Phase::Idle {
            return Command::None;
        }
        self.started_by_press = false;
        self.resumed_by_press = false;
        let command = self.start();
        self.begun_without_key = true;
        command
    }

    fn resume(&mut self, now_ms: u64) -> Command {
        self.apply(|s| s.resume(now_ms))
    }

    /// The cancel key went down: it pauses a running dictation and cancels a paused one
    /// (`pause::Session::press`).
    pub fn cancel_key(&mut self, now_ms: u64) -> Command {
        self.cancelled_in_press = true;
        self.apply(|s| s.press(now_ms))
    }

    /// The bar's Pause or Resume button.
    pub fn toggle_pause(&mut self, now_ms: u64) -> Command {
        self.apply(|s| s.toggle(now_ms))
    }

    /// The bar's Cancel button.
    pub fn cancel(&mut self) -> Command {
        self.apply(Session::cancel)
    }

    /// The bar's Finish button, or the key: what was heard goes in, paused or not.
    pub fn finish(&mut self) -> Command {
        match self.session.as_mut().map(Session::finish) {
            Some(Some(_)) => {
                self.session = None;
                self.working = true;
                Command::Finish
            }
            _ => Command::None,
        }
    }

    /// The words went in, or the dictation failed: the next press starts a new one.
    pub fn done(&mut self) {
        self.working = false;
    }

    fn apply(&mut self, change: impl FnOnce(&mut Session) -> Change) -> Command {
        let Some(session) = self.session.as_mut() else {
            return Command::None;
        };
        match change(session) {
            Change::None => Command::None,
            Change::Paused => Command::Pause,
            Change::Resumed => Command::Resume,
            Change::Cancelled => {
                self.session = None;
                self.started_by_press = false;
                self.resumed_by_press = false;
                Command::Cancel
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAP: Edge = Edge::Up { clean: true };
    const CHORDED: Edge = Edge::Up { clean: false };

    fn tap(c: &mut Controller, now_ms: u64) -> Command {
        assert_eq!(c.key(Edge::Down, PressMode::Tap, now_ms), Command::None);
        c.key(TAP, PressMode::Tap, now_ms + 80)
    }

    #[test]
    fn a_tap_starts_and_the_next_tap_inserts() {
        let mut c = Controller::default();
        assert_eq!(c.phase(), Phase::Idle);
        assert_eq!(tap(&mut c, 0), Command::Start);
        assert_eq!(c.phase(), Phase::Listening);
        assert_eq!(tap(&mut c, 4_000), Command::Finish);
        assert_eq!(c.phase(), Phase::Working);
        // A tap while the words are worked on does nothing.
        assert_eq!(tap(&mut c, 4_500), Command::None);
        c.done();
        assert_eq!(c.phase(), Phase::Idle);
        assert_eq!(tap(&mut c, 9_000), Command::Start);
    }

    #[test]
    fn right_option_with_a_letter_starts_nothing_in_tap_mode() {
        let mut c = Controller::default();
        assert_eq!(c.key(Edge::Down, PressMode::Tap, 0), Command::None);
        assert_eq!(c.key(Edge::Chord, PressMode::Tap, 30), Command::None);
        assert_eq!(c.key(CHORDED, PressMode::Tap, 90), Command::None);
        assert_eq!(c.phase(), Phase::Idle);
    }

    #[test]
    fn hold_talks_while_down_and_inserts_on_release() {
        let mut c = Controller::default();
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 0), Command::Start);
        assert_eq!(c.phase(), Phase::Listening);
        assert_eq!(c.key(TAP, PressMode::Hold, 3_000), Command::Finish);
        assert_eq!(c.phase(), Phase::Working);
        c.done();
        // A chord drops the dictation its press started, and its release does nothing.
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 5_000), Command::Start);
        assert_eq!(c.key(Edge::Chord, PressMode::Hold, 5_050), Command::Cancel);
        assert_eq!(c.key(CHORDED, PressMode::Hold, 5_100), Command::None);
        assert_eq!(c.phase(), Phase::Idle);
    }

    #[test]
    fn esc_pauses_the_key_resumes_and_a_second_esc_cancels() {
        let mut c = Controller::default();
        tap(&mut c, 0);
        assert_eq!(c.cancel_key(2_000), Command::Pause);
        assert_eq!(c.phase(), Phase::Paused);
        // The same press seen twice (the key tap and the bar) pauses once.
        assert_eq!(c.cancel_key(2_010), Command::None);
        assert_eq!(c.paused_ms(5_000), 3_000, "the timer stands still");
        assert_eq!(tap(&mut c, 5_000), Command::Resume);
        assert_eq!(c.phase(), Phase::Listening);
        // After a resume Esc pauses again, and the next Esc cancels at any delay.
        assert_eq!(c.cancel_key(6_000), Command::Pause);
        assert_eq!(c.cancel_key(60_000), Command::Cancel);
        assert_eq!(c.phase(), Phase::Idle);
        assert_eq!(c.cancel_key(61_000), Command::None, "nothing left to cancel");
        // A cancelled dictation is never worked on: the next tap starts a new one.
        assert_eq!(tap(&mut c, 62_000), Command::Start);
    }

    #[test]
    fn hold_mode_resumes_on_the_next_press_and_esc_during_a_hold_keeps_it_paused() {
        let mut c = Controller::default();
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 0), Command::Start);
        assert_eq!(c.cancel_key(1_000), Command::Pause);
        // Letting go while paused inserts nothing.
        assert_eq!(c.key(TAP, PressMode::Hold, 1_500), Command::None);
        assert_eq!(c.phase(), Phase::Paused);
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 4_000), Command::Resume);
        // A chord on the resuming press pauses it again rather than dropping it.
        assert_eq!(c.key(Edge::Chord, PressMode::Hold, 4_050), Command::Pause);
        assert_eq!(c.key(CHORDED, PressMode::Hold, 4_100), Command::None);
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 6_000), Command::Resume);
        assert_eq!(c.key(TAP, PressMode::Hold, 9_000), Command::Finish);
    }

    /// Right ⌃ (Parley Dev) or Right ⌥ held, then Esc: the first Esc pauses, letting go keeps
    /// it paused, the key resumes, and a second Esc cancels. One pause rule in both modes.
    #[test]
    fn esc_while_the_key_is_held_pauses_and_the_release_keeps_it_paused() {
        for mode in [PressMode::Hold, PressMode::Tap] {
            let mut c = Controller::default();
            if mode == PressMode::Tap {
                tap(&mut c, 0);
                assert_eq!(c.key(Edge::Down, mode, 1_000), Command::None);
            } else {
                assert_eq!(c.key(Edge::Down, mode, 0), Command::Start);
            }
            assert_eq!(c.cancel_key(2_000), Command::Pause, "{mode:?}");
            assert_eq!(c.key(TAP, mode, 2_300), Command::None, "{mode:?}: no insert, no resume");
            assert_eq!(c.phase(), Phase::Paused);
            let resumed = match mode {
                PressMode::Hold => c.key(Edge::Down, mode, 4_000),
                PressMode::Tap => tap(&mut c, 4_000),
            };
            assert_eq!(resumed, Command::Resume, "{mode:?}");
            assert_eq!(c.cancel_key(5_000), Command::Pause);
            assert_eq!(c.cancel_key(9_000), Command::Cancel, "{mode:?}: a second Esc cancels");
            assert_eq!(c.key(TAP, mode, 9_200), Command::None);
            assert_eq!(c.phase(), Phase::Idle);
        }
    }

    #[test]
    fn a_dictation_begun_with_no_press_is_inserted_by_the_next_tap_or_hold() {
        let mut c = Controller::default();
        assert_eq!(c.begin(), Command::Start);
        assert_eq!(c.phase(), Phase::Listening);
        assert_eq!(c.begin(), Command::None, "one dictation at a time");
        assert_eq!(tap(&mut c, 3_000), Command::Finish);
        assert_eq!(c.begin(), Command::None, "not while the words are worked on");
        c.done();

        // Hold mode: the next press and release inserts it.
        assert_eq!(c.begin(), Command::Start);
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 2_000), Command::None);
        assert_eq!(c.phase(), Phase::Listening);
        assert_eq!(c.key(TAP, PressMode::Hold, 2_200), Command::Finish);
        c.done();

        // Esc pauses it, a second Esc cancels: the one pause rule.
        assert_eq!(c.begin(), Command::Start);
        assert_eq!(c.cancel_key(1_000), Command::Pause);
        assert_eq!(c.cancel_key(1_500), Command::Cancel);
        assert_eq!(c.phase(), Phase::Idle);

        // A chord on the press that took it pauses it rather than dropping it.
        assert_eq!(c.begin(), Command::Start);
        assert_eq!(c.key(Edge::Down, PressMode::Hold, 2_000), Command::None);
        assert_eq!(c.key(Edge::Chord, PressMode::Hold, 2_050), Command::Pause);
        assert_eq!(c.key(CHORDED, PressMode::Hold, 2_100), Command::None);
        assert_eq!(c.phase(), Phase::Paused);
    }

    #[test]
    fn the_bar_buttons_pause_resume_finish_and_cancel() {
        let mut c = Controller::default();
        assert_eq!(c.toggle_pause(0), Command::None, "nothing runs");
        assert_eq!(c.finish(), Command::None);
        tap(&mut c, 0);
        assert_eq!(c.toggle_pause(1_000), Command::Pause);
        assert_eq!(c.toggle_pause(1_100), Command::Resume);
        assert_eq!(c.toggle_pause(2_000), Command::Pause);
        // Finish while paused inserts what was heard before the pause.
        assert_eq!(c.finish(), Command::Finish);
        assert_eq!(c.cancel(), Command::None, "a finished one is not cancelled");
        c.done();
        tap(&mut c, 9_000);
        assert_eq!(c.cancel(), Command::Cancel);
        assert_eq!(c.phase(), Phase::Idle);
    }
}

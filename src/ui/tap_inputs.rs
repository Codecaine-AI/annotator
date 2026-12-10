//! The UI loop's one ordered step for `capture::TapInput`: Dictate key edges, the cancel key and
//! the capture shortcut, applied strictly in the order the key tap saw them. Nothing that acts on
//! a dictation is read from a second channel, so a release can never overtake the Esc before it.

use crate::capture::TapInput;
use crate::shared::hotkeys::modifier::{Edge, PressMode};

/// What the ordered inputs act on: the coordinator, or a fake in the tests.
pub trait Target {
    /// A dictation has the bar (listening, paused or working).
    fn dictating(&self) -> bool;
    /// A capture shortcut press is pending: its own poll takes the cancel key (`take_escape`).
    fn shortcut_pending(&self) -> bool;
    fn dictate_key(&mut self, edge: Edge, press: PressMode);
    /// The cancel key, to the dictation (`pause::Session::press`).
    fn dictate_cancel(&mut self);
    /// The cancel key, to Annotate's picker or recording, at `at_ms` on the capture clock.
    fn annotate_cancel(&mut self, at_ms: u64);
    fn capture_shortcut(&mut self);
}

/// Applies `inputs` in order. The cancel key goes to a dictation when one has the bar at that
/// point in the order; else to Annotate, unless it came with the held Dictate key.
pub fn apply(inputs: impl IntoIterator<Item = TapInput>, target: &mut impl Target) {
    for input in inputs {
        match input {
            TapInput::DictateKey(edge, press) => target.dictate_key(edge, press),
            TapInput::Cancel {
                at_ms,
                dictate_only,
            } => {
                if target.dictating() {
                    target.dictate_cancel();
                } else if !dictate_only && !target.shortcut_pending() {
                    target.annotate_cancel(at_ms);
                }
            }
            TapInput::CaptureShortcut => target.capture_shortcut(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::dictate::control::{Command, Controller, Phase};

    /// The coordinator's dictation part: the real controller, a clock, and what it was told.
    #[derive(Default)]
    struct Fake {
        controller: Controller,
        now_ms: u64,
        commands: Vec<Command>,
        annotate: Vec<&'static str>,
        /// Annotate has the bar: the Dictate key does nothing (`ParleyCoordinator::dictate_key`).
        annotate_active: bool,
    }

    impl Fake {
        fn run(&mut self, command: Command) {
            self.now_ms += 100;
            if command != Command::None {
                self.commands.push(command);
            }
        }

        fn inserted(&self) -> bool {
            self.commands.contains(&Command::Finish)
        }
    }

    impl Target for Fake {
        fn dictating(&self) -> bool {
            self.controller.phase() != Phase::Idle
        }
        fn shortcut_pending(&self) -> bool {
            false
        }
        fn dictate_key(&mut self, edge: Edge, press: PressMode) {
            if self.annotate_active {
                return;
            }
            let command = self.controller.key(edge, press, self.now_ms);
            self.run(command);
        }
        fn dictate_cancel(&mut self) {
            let command = self.controller.cancel_key(self.now_ms);
            self.run(command);
        }
        fn annotate_cancel(&mut self, _at_ms: u64) {
            self.annotate.push("cancel");
        }
        fn capture_shortcut(&mut self) {
            // Annotate takes the bar and drops a live dictation (`set_island_phase`).
            self.annotate.push("shortcut");
            self.annotate_active = true;
            if self.dictating() && self.controller.phase() != Phase::Working {
                let command = self.controller.cancel();
                self.run(command);
            }
        }
    }

    const DOWN: TapInput = TapInput::DictateKey(Edge::Down, PressMode::Hold);
    const UP: TapInput = TapInput::DictateKey(Edge::Up { clean: true }, PressMode::Hold);
    /// Esc with the held Right ⌃ (Parley Dev).
    const ESC_HELD: TapInput = TapInput::Cancel {
        at_ms: 0,
        dictate_only: true,
    };
    const ESC: TapInput = TapInput::Cancel {
        at_ms: 0,
        dictate_only: false,
    };

    fn drained(inputs: &[TapInput]) -> Fake {
        let mut fake = Fake::default();
        apply(inputs.iter().copied(), &mut fake);
        fake
    }

    #[test]
    fn hold_down_esc_up_in_one_drain_pauses_and_inserts_nothing() {
        let fake = drained(&[DOWN, ESC_HELD, UP]);
        assert_eq!(fake.controller.phase(), Phase::Paused);
        assert_eq!(fake.commands, [Command::Start, Command::Pause]);
        assert!(!fake.inserted());
        // The same with Right ⌥ (Parley), whose Esc is the shared cancel key.
        let fake = drained(&[DOWN, ESC, UP]);
        assert_eq!(fake.controller.phase(), Phase::Paused);
        assert!(!fake.inserted());
        assert!(fake.annotate.is_empty(), "Annotate never sees it");
    }

    #[test]
    fn hold_down_esc_up_down_in_one_drain_resumes() {
        let fake = drained(&[DOWN, ESC_HELD, UP, DOWN]);
        assert_eq!(fake.controller.phase(), Phase::Listening);
        assert_eq!(
            fake.commands,
            [Command::Start, Command::Pause, Command::Resume]
        );
    }

    #[test]
    fn hold_down_esc_esc_up_in_one_drain_cancels_and_inserts_nothing() {
        let fake = drained(&[DOWN, ESC_HELD, ESC_HELD, UP]);
        assert_eq!(fake.controller.phase(), Phase::Idle);
        assert_eq!(
            fake.commands,
            [Command::Start, Command::Pause, Command::Cancel]
        );
        assert!(!fake.inserted());
    }

    #[test]
    fn tap_mode_tap_esc_down_pauses_then_the_next_tap_resumes() {
        let tap_down = TapInput::DictateKey(Edge::Down, PressMode::Tap);
        let tap_up = TapInput::DictateKey(Edge::Up { clean: true }, PressMode::Tap);
        let fake = drained(&[tap_down, tap_up, ESC, tap_down]);
        assert_eq!(fake.controller.phase(), Phase::Paused);
        assert_eq!(fake.commands, [Command::Start, Command::Pause]);
        let mut fake = fake;
        apply([tap_up], &mut fake);
        assert_eq!(fake.controller.phase(), Phase::Listening);
        assert_eq!(fake.commands.last(), Some(&Command::Resume));
    }

    #[test]
    fn esc_then_down_with_no_dictation_starts_one_normally() {
        let fake = drained(&[ESC, DOWN]);
        assert_eq!(fake.controller.phase(), Phase::Listening);
        assert_eq!(fake.commands, [Command::Start]);
        // An Esc before any dictation is Annotate's; one with the held key is nobody's.
        assert_eq!(fake.annotate, ["cancel"]);
        let fake = drained(&[ESC_HELD, DOWN]);
        assert!(fake.annotate.is_empty());
        assert_eq!(fake.commands, [Command::Start]);
    }

    #[test]
    fn the_capture_shortcut_keeps_its_place_among_dictate_inputs() {
        // Release (insert) before the shortcut: the words go in, then Annotate takes the bar.
        let fake = drained(&[DOWN, UP, TapInput::CaptureShortcut]);
        assert!(fake.inserted());
        // The shortcut before the release: the dictation is dropped, the release inserts nothing.
        let fake = drained(&[DOWN, TapInput::CaptureShortcut, UP]);
        assert_eq!(fake.commands, [Command::Start, Command::Cancel]);
        assert!(!fake.inserted());
        // The shortcut before the press: Annotate has the bar, no dictation starts.
        let fake = drained(&[TapInput::CaptureShortcut, DOWN, UP]);
        assert!(fake.commands.is_empty());
    }
}

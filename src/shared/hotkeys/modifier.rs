//! A lone modifier key as a trigger: Right Option or Right Control, tapped or held. Carbon
//! cannot register a lone modifier, so the key event tap (`crate::capture::macos`) hands each
//! modifier change, key press and click to the registry (`super::modifier_flags`,
//! `super::other_input`), and `Machine` tells a press of the key alone from a chord such as
//! Right Option + E (an accented letter), which stays the app's.

/// The key: the right-hand Option or Control, told from the left one by its device bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SideModifier {
    RightOption,
    RightControl,
}

/// `CGEventFlags` bits (`IOLLEvent.h`).
const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CONTROL: u64 = 1 << 18;
const FLAG_ALTERNATE: u64 = 1 << 19;
const FLAG_COMMAND: u64 = 1 << 20;
const FLAG_FN: u64 = 1 << 23;
const DEVICE_LEFT_CONTROL: u64 = 0x0000_0001;
const DEVICE_LEFT_OPTION: u64 = 0x0000_0020;
const DEVICE_RIGHT_OPTION: u64 = 0x0000_0040;
const DEVICE_RIGHT_CONTROL: u64 = 0x0000_2000;

impl SideModifier {
    pub const ALL: [Self; 2] = [Self::RightOption, Self::RightControl];

    /// The virtual key code its flags-changed events carry.
    pub const fn key_code(self) -> u16 {
        match self {
            Self::RightOption => 61,
            Self::RightControl => 62,
        }
    }

    /// The device-specific flag bit that is set while it is down.
    const fn device_bit(self) -> u64 {
        match self {
            Self::RightOption => DEVICE_RIGHT_OPTION,
            Self::RightControl => DEVICE_RIGHT_CONTROL,
        }
    }

    /// The generic flag it sets, which the same key on the left side sets too.
    const fn generic_bit(self) -> u64 {
        match self {
            Self::RightOption => FLAG_ALTERNATE,
            Self::RightControl => FLAG_CONTROL,
        }
    }

    /// The left-hand twin's device bit.
    const fn twin_bit(self) -> u64 {
        match self {
            Self::RightOption => DEVICE_LEFT_OPTION,
            Self::RightControl => DEVICE_LEFT_CONTROL,
        }
    }

    pub fn is_down(self, flags: u64) -> bool {
        flags & self.device_bit() != 0
    }

    /// Whether `flags` hold any other modifier: ⇧, ⌘, fn, the other of ⌃ and ⌥, or this key's
    /// left twin.
    pub fn others_held(self, flags: u64) -> bool {
        let others = (FLAG_SHIFT | FLAG_CONTROL | FLAG_ALTERNATE | FLAG_COMMAND | FLAG_FN)
            & !self.generic_bit();
        flags & others != 0 || flags & self.twin_bit() != 0
    }

    /// `flags` with this key taken out, when it is down and its left twin is not: what the
    /// rest of a key press held. Esc pressed with the held Dictate key reads as Esc alone.
    pub fn without(self, flags: u64) -> u64 {
        if self.is_down(flags) && flags & self.twin_bit() == 0 {
            flags & !(self.device_bit() | self.generic_bit())
        } else {
            flags
        }
    }

    /// As the bar and Settings name it.
    pub fn label(self) -> &'static str {
        match self {
            Self::RightOption => "Right ⌥",
            Self::RightControl => "Right ⌃",
        }
    }

    /// As the config stores it (`dictateKey`).
    pub fn id(self) -> &'static str {
        match self {
            Self::RightOption => "rightOption",
            Self::RightControl => "rightControl",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "rightOption" => Some(Self::RightOption),
            "rightControl" => Some(Self::RightControl),
            _ => None,
        }
    }
}

/// How a press works the trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PressMode {
    /// A tap starts, a second tap stops.
    #[default]
    Tap,
    /// Down starts, up stops: hold to talk.
    Hold,
}

impl PressMode {
    pub const ALL: [Self; 2] = [Self::Tap, Self::Hold];

    /// As the config stores it (`dictateMode`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Tap => "tap",
            Self::Hold => "hold",
        }
    }

    /// As Settings names it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Tap => "Tap",
            Self::Hold => "Hold",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "tap" => Some(Self::Tap),
            "hold" => Some(Self::Hold),
            _ => None,
        }
    }
}

/// A lone modifier key and how a press of it works.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModifierTrigger {
    pub key: SideModifier,
    pub press: PressMode,
}

/// What a press of the key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The key went down with no other modifier held.
    Down,
    /// Another key, a click or another modifier joined a clean press: it is a chord. Once a
    /// press.
    Chord,
    /// The key came up. `clean`: nothing joined the press.
    Up { clean: bool },
}

/// One key's presses, from the events the key tap sees.
#[derive(Debug, Default)]
pub struct Machine {
    down: bool,
    chorded: bool,
}

impl Machine {
    /// A flags-changed event: `code` is the modifier that changed, `flags` the flags now.
    pub fn flags_changed(&mut self, key: SideModifier, code: u16, flags: u64) -> Option<Edge> {
        let down = key.is_down(flags);
        if code == key.key_code() {
            return match (self.down, down) {
                (false, true) => {
                    self.down = true;
                    self.chorded = key.others_held(flags);
                    (!self.chorded).then_some(Edge::Down)
                }
                (true, false) => Some(self.release()),
                _ => None,
            };
        }
        if self.down && !down {
            // The key's own release was never seen: the press ends here, as no tap.
            self.chorded = true;
            return Some(self.release());
        }
        if self.down && key.others_held(flags) {
            return self.chord();
        }
        None
    }

    /// The key is down (a press under way, chord or not).
    pub fn is_down(&self) -> bool {
        self.down
    }

    /// A key press or a click anywhere while the key is down makes the press a chord.
    pub fn other_input(&mut self) -> Option<Edge> {
        if self.down { self.chord() } else { None }
    }

    /// Forgets a press, as when the registry stops answering.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn chord(&mut self) -> Option<Edge> {
        if self.chorded {
            return None;
        }
        self.chorded = true;
        Some(Edge::Chord)
    }

    fn release(&mut self) -> Edge {
        let clean = !self.chorded;
        *self = Self::default();
        Edge::Up { clean }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT_OPTION: u64 = FLAG_ALTERNATE | DEVICE_RIGHT_OPTION;
    const ROPT: SideModifier = SideModifier::RightOption;

    #[test]
    fn a_press_alone_is_down_then_a_clean_up() {
        let mut m = Machine::default();
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION), Some(Edge::Down));
        // The same flags again (a companion event) change nothing.
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION), None);
        assert_eq!(m.flags_changed(ROPT, 61, 0), Some(Edge::Up { clean: true }));
        assert_eq!(m.flags_changed(ROPT, 61, 0), None);
    }

    #[test]
    fn right_option_with_a_letter_or_a_click_is_a_chord_once() {
        let mut m = Machine::default();
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION), Some(Edge::Down));
        assert_eq!(m.other_input(), Some(Edge::Chord));
        assert_eq!(m.other_input(), None);
        assert_eq!(m.flags_changed(ROPT, 61, 0), Some(Edge::Up { clean: false }));
        // No press: a key alone is nothing.
        assert_eq!(m.other_input(), None);
    }

    #[test]
    fn another_modifier_makes_it_a_chord_before_or_during_the_press() {
        let mut m = Machine::default();
        // ⇧ held first: the press never starts.
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION | FLAG_SHIFT), None);
        assert_eq!(
            m.flags_changed(ROPT, 56, FLAG_SHIFT),
            Some(Edge::Up { clean: false })
        );
        // ⌘ joins during the press.
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION), Some(Edge::Down));
        assert_eq!(
            m.flags_changed(ROPT, 55, RIGHT_OPTION | FLAG_COMMAND),
            Some(Edge::Chord)
        );
        assert_eq!(m.flags_changed(ROPT, 61, FLAG_COMMAND), Some(Edge::Up { clean: false }));
        // Left Option with Right Option.
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION), Some(Edge::Down));
        assert_eq!(
            m.flags_changed(ROPT, 58, RIGHT_OPTION | DEVICE_LEFT_OPTION),
            Some(Edge::Chord)
        );
    }

    #[test]
    fn without_takes_out_only_the_held_right_key() {
        let rctl = SideModifier::RightControl;
        let right_control = FLAG_CONTROL | DEVICE_RIGHT_CONTROL;
        assert_eq!(rctl.without(right_control), 0);
        assert_eq!(ROPT.without(RIGHT_OPTION | FLAG_SHIFT), FLAG_SHIFT);
        // Left Control held as well: a real ⌃ chord stays one.
        let both = right_control | DEVICE_LEFT_CONTROL;
        assert_eq!(rctl.without(both), both);
        // Left Control alone is not the key.
        let left = FLAG_CONTROL | DEVICE_LEFT_CONTROL;
        assert_eq!(rctl.without(left), left);
        assert_eq!(ROPT.without(right_control), right_control);
    }

    #[test]
    fn left_option_alone_is_not_the_key() {
        let mut m = Machine::default();
        assert_eq!(m.flags_changed(ROPT, 58, FLAG_ALTERNATE | DEVICE_LEFT_OPTION), None);
        assert_eq!(m.flags_changed(ROPT, 58, 0), None);
    }

    #[test]
    fn right_control_is_told_from_left_control() {
        let rctl = SideModifier::RightControl;
        let mut m = Machine::default();
        assert_eq!(m.flags_changed(rctl, 59, FLAG_CONTROL | DEVICE_LEFT_CONTROL), None);
        assert_eq!(m.flags_changed(rctl, 59, 0), None);
        assert_eq!(
            m.flags_changed(rctl, 62, FLAG_CONTROL | DEVICE_RIGHT_CONTROL),
            Some(Edge::Down)
        );
        assert_eq!(m.flags_changed(rctl, 62, 0), Some(Edge::Up { clean: true }));
    }

    #[test]
    fn a_lost_release_ends_the_press_as_no_tap() {
        let mut m = Machine::default();
        assert_eq!(m.flags_changed(ROPT, 61, RIGHT_OPTION), Some(Edge::Down));
        // ⇧ goes down and the flags no longer hold Right Option.
        assert_eq!(
            m.flags_changed(ROPT, 56, FLAG_SHIFT),
            Some(Edge::Up { clean: false })
        );
    }

    #[test]
    fn names_parse_back() {
        for key in [SideModifier::RightOption, SideModifier::RightControl] {
            assert_eq!(SideModifier::parse(key.id()), Some(key));
        }
        assert_eq!(SideModifier::parse("fn"), None);
        assert_eq!(PressMode::parse("hold"), Some(PressMode::Hold));
        assert_eq!(PressMode::parse("tap"), Some(PressMode::Tap));
        assert_eq!(PressMode::parse("double"), None);
        assert_eq!(PressMode::default(), PressMode::Tap);
    }
}

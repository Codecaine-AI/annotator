//! Dictate's trigger: a list of keys, each of which starts and stops a dictation, tapped or
//! held (`dictateKeys`, `dictateMode`). A key is a lone right-hand modifier (Right ⌥, Right ⌃),
//! the fn (globe) key, or a function key from F13 to F20 (often sent by a remap or a pedal).
//!
//! `Listener` turns the key tap's events into each key's presses (`Edge`), as a pure function
//! of the events, so tests drive it with made-up events:
//!
//! - Right ⌥ and Right ⌃: their flags-changed events, as `modifier::Machine` tells them.
//! - fn: its flags-changed event (key code 63, the secondary-fn flag). Only that event is the
//!   key: arrows, Home and the F-keys carry the fn flag on their key presses without fn being
//!   down. Any key press, click, system key (media, brightness) or other modifier during the
//!   press makes it a chord (fn + ↑, fn + F1, fn + E), which never toggles. A key press with
//!   fn's own key code (some keyboards send one) is ignored, so one press fires once.
//! - F13 to F20: their key-down and key-up events, swallowed so the front app never sees them.
//!   A repeat while held is swallowed and does nothing. With ⌘, ⌃, ⌥ or ⇧ held the key is not
//!   Dictate's and goes on to the app.
//!
//! A key that is not in the list is never touched.

use super::modifier::{Edge, Machine, PressMode, SideModifier};

/// One key that can be in Dictate's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriggerKey {
    RightOption,
    RightControl,
    Fn,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
}

/// `kVK_Function`: fn's key code on its flags-changed events.
pub const FN_KEY_CODE: u16 = 63;
/// The Globe key's code on some newer keyboards.
const GLOBE_KEY_CODE: u16 = 179;

const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CONTROL: u64 = 1 << 18;
const FLAG_ALTERNATE: u64 = 1 << 19;
const FLAG_COMMAND: u64 = 1 << 20;
/// `kCGEventFlagMaskSecondaryFn`.
const FLAG_FN: u64 = 1 << 23;
const STRONG: u64 = FLAG_SHIFT | FLAG_CONTROL | FLAG_ALTERNATE | FLAG_COMMAND;

impl TriggerKey {
    pub const ALL: [Self; 11] = [
        Self::RightOption,
        Self::RightControl,
        Self::Fn,
        Self::F13,
        Self::F14,
        Self::F15,
        Self::F16,
        Self::F17,
        Self::F18,
        Self::F19,
        Self::F20,
    ];

    /// The virtual key code (`kVK_*`) its events carry.
    pub const fn key_code(self) -> u16 {
        match self {
            Self::RightOption => 61,
            Self::RightControl => 62,
            Self::Fn => FN_KEY_CODE,
            Self::F13 => 105,
            Self::F14 => 107,
            Self::F15 => 113,
            Self::F16 => 106,
            Self::F17 => 64,
            Self::F18 => 79,
            Self::F19 => 80,
            Self::F20 => 90,
        }
    }

    /// As the config stores it (`dictateKeys`): `rightOption`, `fn`, `f18`.
    pub fn id(self) -> &'static str {
        match self {
            Self::RightOption => "rightOption",
            Self::RightControl => "rightControl",
            Self::Fn => "fn",
            Self::F13 => "f13",
            Self::F14 => "f14",
            Self::F15 => "f15",
            Self::F16 => "f16",
            Self::F17 => "f17",
            Self::F18 => "f18",
            Self::F19 => "f19",
            Self::F20 => "f20",
        }
    }

    /// As the bar and Settings name it: `Right ⌥`, `fn`, `F18`.
    pub fn label(self) -> &'static str {
        match self {
            Self::RightOption => "Right ⌥",
            Self::RightControl => "Right ⌃",
            Self::Fn => "fn",
            Self::F13 => "F13",
            Self::F14 => "F14",
            Self::F15 => "F15",
            Self::F16 => "F16",
            Self::F17 => "F17",
            Self::F18 => "F18",
            Self::F19 => "F19",
            Self::F20 => "F20",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        let id = id.trim();
        Self::ALL.into_iter().find(|key| key.id() == id)
    }

    /// The key whose press Settings saw, by its key code.
    pub fn from_key_code(code: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.key_code() == code)
    }

    /// The right-hand modifier it is, if it is one.
    pub fn side(self) -> Option<SideModifier> {
        match self {
            Self::RightOption => Some(SideModifier::RightOption),
            Self::RightControl => Some(SideModifier::RightControl),
            _ => None,
        }
    }

    /// A function key, pressed and released like any key (F13 to F20).
    pub fn is_function_key(self) -> bool {
        !matches!(self, Self::RightOption | Self::RightControl | Self::Fn)
    }
}

impl From<SideModifier> for TriggerKey {
    fn from(key: SideModifier) -> Self {
        match key {
            SideModifier::RightOption => Self::RightOption,
            SideModifier::RightControl => Self::RightControl,
        }
    }
}

/// Dictate's keys, in the order Settings shows them, and how a press of each works.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyTrigger {
    keys: Vec<TriggerKey>,
    pub press: PressMode,
}

impl KeyTrigger {
    /// `keys` without repeats, in order. `None` for no key: the list is never empty.
    pub fn new(keys: impl IntoIterator<Item = TriggerKey>, press: PressMode) -> Option<Self> {
        let mut list = Vec::new();
        for key in keys {
            if !list.contains(&key) {
                list.push(key);
            }
        }
        (!list.is_empty()).then_some(Self { keys: list, press })
    }

    /// One key.
    pub fn one(key: TriggerKey, press: PressMode) -> Self {
        Self {
            keys: vec![key],
            press,
        }
    }

    pub fn keys(&self) -> &[TriggerKey] {
        &self.keys
    }

    /// `fn F20 F18`, as the menu bar and the tour name them.
    pub fn label(&self) -> String {
        self.keys
            .iter()
            .map(|key| key.label())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// What the key tap does with a key press or release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyVerdict {
    /// A key of the list: the front app never sees it.
    Swallow,
    /// fn's own key code: it goes on, and it is no other key (no chord).
    Ignore,
    /// Any other key: it goes on, and a held key of the list becomes a chord.
    Other,
}

/// One press under way of a key that is not a side modifier.
#[derive(Debug, Default)]
struct Press {
    down: bool,
    chorded: bool,
}

impl Press {
    fn down(&mut self, chorded: bool) -> Option<Edge> {
        if self.down {
            return None;
        }
        self.down = true;
        self.chorded = chorded;
        (!chorded).then_some(Edge::Down)
    }

    fn chord(&mut self) -> Option<Edge> {
        if !self.down || self.chorded {
            return None;
        }
        self.chorded = true;
        Some(Edge::Chord)
    }

    fn up(&mut self) -> Option<Edge> {
        if !self.down {
            return None;
        }
        let clean = !self.chorded;
        *self = Self::default();
        Some(Edge::Up { clean })
    }
}

#[derive(Debug)]
enum State {
    Side(SideModifier, Machine),
    Fn(Press),
    Function(u16, Press),
}

/// The presses of every key in a `KeyTrigger`, from the key tap's events.
#[derive(Debug)]
pub struct Listener {
    trigger: KeyTrigger,
    states: Vec<State>,
}

impl Listener {
    pub fn new(trigger: KeyTrigger) -> Self {
        let states = trigger
            .keys()
            .iter()
            .map(|&key| match key.side() {
                Some(side) => State::Side(side, Machine::default()),
                None if key == TriggerKey::Fn => State::Fn(Press::default()),
                None => State::Function(key.key_code(), Press::default()),
            })
            .collect();
        Self { trigger, states }
    }

    pub fn trigger(&self) -> &KeyTrigger {
        &self.trigger
    }

    /// A flags-changed event: `code` is the modifier that changed, `flags` the flags now.
    pub fn flags_changed(&mut self, code: u16, flags: u64) -> Vec<Edge> {
        let mut edges = Vec::new();
        for state in &mut self.states {
            let edge = match state {
                State::Side(key, machine) => machine.flags_changed(*key, code, flags),
                State::Fn(press) => {
                    let fn_down = flags & FLAG_FN != 0;
                    if (code == FN_KEY_CODE || code == GLOBE_KEY_CODE) && fn_down {
                        press.down(flags & STRONG != 0)
                    } else if press.down && !fn_down {
                        // fn's release, or a release that was never seen: unclean then.
                        if code != FN_KEY_CODE && code != GLOBE_KEY_CODE {
                            press.chorded = true;
                        }
                        press.up()
                    } else if flags & STRONG != 0 {
                        press.chord()
                    } else {
                        None
                    }
                }
                // A modifier going down while F18 is held changes nothing: F18 is no modifier.
                State::Function(..) => None,
            };
            edges.extend(edge);
        }
        edges
    }

    /// A key press (`down`) or release. `repeat`: the key is held and repeating. `cancel`: it
    /// is the cancel key (Esc), which pauses a dictation and is no chord.
    pub fn key(
        &mut self,
        code: u16,
        flags: u64,
        down: bool,
        repeat: bool,
        cancel: bool,
    ) -> (KeyVerdict, Vec<Edge>) {
        if code == FN_KEY_CODE || code == GLOBE_KEY_CODE {
            return (KeyVerdict::Ignore, Vec::new());
        }
        let mut edges = Vec::new();
        let mut verdict = KeyVerdict::Other;
        for state in &mut self.states {
            match state {
                State::Function(own, press) if *own == code => {
                    if down {
                        // Held: the repeats are the same press. With ⌘⌃⌥⇧ it is the app's key.
                        if press.down {
                            verdict = KeyVerdict::Swallow;
                        } else if !repeat && flags & STRONG == 0 {
                            verdict = KeyVerdict::Swallow;
                            edges.extend(press.down(false));
                        }
                    } else if press.down {
                        verdict = KeyVerdict::Swallow;
                        edges.extend(press.up());
                    }
                }
                _ => {}
            }
        }
        // Any key but the cancel key that goes down while fn or Right ⌥ is held (F18 included,
        // but not its repeats) makes that press a chord.
        if down && !cancel && (verdict == KeyVerdict::Other || !repeat) {
            edges.extend(self.chord_presses());
        }
        (verdict, edges)
    }

    /// A click, a system key (media, brightness) or a key press the key tap hands on: a held
    /// modifier key of the list was a chord. Function keys are never chords.
    pub fn other_input(&mut self) -> Vec<Edge> {
        self.chord_presses()
    }

    fn chord_presses(&mut self) -> Vec<Edge> {
        let mut edges = Vec::new();
        for state in &mut self.states {
            let edge = match state {
                State::Side(_, machine) => machine.other_input(),
                State::Fn(press) => press.chord(),
                State::Function(..) => None,
            };
            edges.extend(edge);
        }
        edges
    }

    /// The right-hand modifier of the list that is down now, if any (the cancel key's rule).
    pub fn held_side(&self) -> Option<SideModifier> {
        self.states.iter().find_map(|state| match state {
            State::Side(key, machine) if machine.is_down() => Some(*key),
            _ => None,
        })
    }

    /// Forgets every press, as when the registry stops answering.
    pub fn reset(&mut self) {
        *self = Self::new(self.trigger.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Edge = Edge::Up { clean: true };
    const CHORDED: Edge = Edge::Up { clean: false };
    const F18: u16 = 79;
    const F20: u16 = 90;
    const UP_ARROW: u16 = 126;
    const RIGHT_OPTION: u64 = FLAG_ALTERNATE | 0x40;

    /// Ford's list from Transcriber: fn, F20 and F18.
    fn ford() -> Listener {
        let keys = [TriggerKey::Fn, TriggerKey::F20, TriggerKey::F18];
        Listener::new(KeyTrigger::new(keys, PressMode::Tap).unwrap())
    }

    /// One whole press of a function key, with the repeats a held key sends.
    fn press_function_key(
        l: &mut Listener,
        code: u16,
        repeats: usize,
    ) -> Vec<(KeyVerdict, Vec<Edge>)> {
        let mut out = vec![l.key(code, 0, true, false, false)];
        for _ in 0..repeats {
            out.push(l.key(code, 0, true, true, false));
        }
        out.push(l.key(code, 0, false, false, false));
        out
    }

    #[test]
    fn each_function_key_of_the_list_is_one_swallowed_press_however_long_it_repeats() {
        let mut l = ford();
        for code in [F20, F18] {
            let events = press_function_key(&mut l, code, 3);
            assert!(
                events
                    .iter()
                    .all(|(verdict, _)| *verdict == KeyVerdict::Swallow)
            );
            let edges: Vec<Edge> = events.into_iter().flat_map(|(_, e)| e).collect();
            assert_eq!(edges, [Edge::Down, UP]);
        }
    }

    #[test]
    fn a_tap_of_fn_alone_is_one_press_even_with_a_key_event_of_its_own() {
        let mut l = ford();
        assert_eq!(l.flags_changed(63, FLAG_FN), [Edge::Down]);
        // Some keyboards also send fn's key code as a key press: no second press, no chord.
        assert_eq!(
            l.key(63, FLAG_FN, true, false, false),
            (KeyVerdict::Ignore, vec![])
        );
        assert_eq!(
            l.key(63, FLAG_FN, false, false, false),
            (KeyVerdict::Ignore, vec![])
        );
        assert_eq!(l.flags_changed(63, 0), [UP]);
        assert_eq!(l.flags_changed(63, 0), []);
    }

    #[test]
    fn fn_held_with_another_key_or_a_media_key_is_a_chord_and_never_a_tap() {
        let mut l = ford();
        // fn + ↑ (Page Up): the arrow goes on to the app.
        assert_eq!(l.flags_changed(63, FLAG_FN), [Edge::Down]);
        assert_eq!(
            l.key(UP_ARROW, FLAG_FN, true, false, false),
            (KeyVerdict::Other, vec![Edge::Chord])
        );
        assert_eq!(
            l.key(UP_ARROW, FLAG_FN, false, false, false),
            (KeyVerdict::Other, vec![])
        );
        assert_eq!(l.flags_changed(63, 0), [CHORDED]);
        // fn + brightness: a system-defined event, no key press.
        assert_eq!(l.flags_changed(63, FLAG_FN), [Edge::Down]);
        assert_eq!(l.other_input(), [Edge::Chord]);
        assert_eq!(l.flags_changed(63, 0), [CHORDED]);
        // ⌃ joins fn.
        assert_eq!(l.flags_changed(63, FLAG_FN), [Edge::Down]);
        assert_eq!(l.flags_changed(59, FLAG_FN | FLAG_CONTROL), [Edge::Chord]);
        assert_eq!(l.flags_changed(63, FLAG_CONTROL), [CHORDED]);
    }

    #[test]
    fn an_arrow_s_fn_flag_is_not_a_press_of_fn() {
        let mut l = ford();
        assert_eq!(
            l.key(UP_ARROW, FLAG_FN, true, false, false),
            (KeyVerdict::Other, vec![])
        );
        assert_eq!(
            l.key(UP_ARROW, FLAG_FN, false, false, false),
            (KeyVerdict::Other, vec![])
        );
        // ⇧ goes down and up with no fn: nothing.
        assert_eq!(l.flags_changed(56, FLAG_SHIFT), []);
        assert_eq!(l.flags_changed(56, 0), []);
    }

    #[test]
    fn a_function_key_with_a_modifier_held_is_the_app_s_key() {
        let mut l = ford();
        assert_eq!(
            l.key(F18, FLAG_COMMAND, true, false, false),
            (KeyVerdict::Other, vec![])
        );
        assert_eq!(
            l.key(F18, FLAG_COMMAND, false, false, false),
            (KeyVerdict::Other, vec![])
        );
    }

    #[test]
    fn a_key_not_in_the_list_does_nothing_and_reaches_the_app() {
        let keys = [TriggerKey::F20];
        let mut l = Listener::new(KeyTrigger::new(keys, PressMode::Tap).unwrap());
        assert_eq!(
            l.key(F18, 0, true, false, false),
            (KeyVerdict::Other, vec![])
        );
        assert_eq!(
            l.key(F18, 0, false, false, false),
            (KeyVerdict::Other, vec![])
        );
        assert_eq!(l.flags_changed(63, FLAG_FN), []);
        assert_eq!(l.flags_changed(61, RIGHT_OPTION), []);
        assert_eq!(l.held_side(), None);
    }

    #[test]
    fn right_option_in_a_list_keeps_its_chord_and_cancel_rules() {
        let keys = [TriggerKey::RightOption, TriggerKey::F18];
        let mut l = Listener::new(KeyTrigger::new(keys, PressMode::Hold).unwrap());
        assert_eq!(l.flags_changed(61, RIGHT_OPTION), [Edge::Down]);
        assert_eq!(l.held_side(), Some(SideModifier::RightOption));
        // Esc, the cancel key, is no chord: it pauses the dictation instead.
        assert_eq!(
            l.key(53, RIGHT_OPTION, true, false, true),
            (KeyVerdict::Other, vec![])
        );
        // Right ⌥ + E is an é: a chord.
        assert_eq!(
            l.key(14, RIGHT_OPTION, true, false, false),
            (KeyVerdict::Other, vec![Edge::Chord])
        );
        assert_eq!(l.flags_changed(61, 0), [CHORDED]);
    }

    #[test]
    fn a_list_drops_repeats_and_is_never_empty() {
        let keys = [TriggerKey::F18, TriggerKey::Fn, TriggerKey::F18];
        let trigger = KeyTrigger::new(keys, PressMode::Tap).unwrap();
        assert_eq!(trigger.keys(), [TriggerKey::F18, TriggerKey::Fn]);
        assert_eq!(trigger.label(), "F18 fn");
        assert_eq!(KeyTrigger::new([], PressMode::Tap), None);
    }
}

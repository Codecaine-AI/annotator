//! The one registry of Parley's global hotkeys. Each mode has a `HotkeyKind` and a trigger
//! (`crate::capture::Trigger`):
//!
//! - a chord, as a Carbon hotkey (`RegisterEventHotKey`), which needs no permission: Annotate's
//!   Record (⌥⇧S, ⌃⌥S in Parley Dev) and Capture (⌥⇧C, ⌃⌥C in Parley Dev);
//! - a lone modifier key, tapped or held (`modifier`), seen by the key event tap, which needs
//!   Accessibility: Dictate (Right Option, Right Control in Parley Dev).
//!
//! The defaults and the stored chords are `crate::capture::ShortcutKind`'s and
//! `crate::settings::Shortcuts`'s; this module only registers what it is given and calls the
//! kind's handler on a press.
//!
//! Every chord of every kind is registered again whenever one kind changes, so a change never
//! leaves another kind's chord behind. While Settings records a new shortcut (`pause`), none is
//! registered.

#[cfg(target_os = "macos")]
mod carbon;
pub mod modifier;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use self::modifier::{Edge, Machine, ModifierTrigger, SideModifier};

/// What a global chord starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HotkeyKind {
    /// Annotate: start, finish or resume a recording.
    Record,
    /// Capture: one app shot of the front window, posted to Intake.
    Capture,
    /// Dictate: start, stop or resume a dictation into the focused field.
    Dictate,
}

impl HotkeyKind {
    /// The first Carbon hotkey id of this kind. A kind has ids from here up to the next kind's.
    const fn first_id(self) -> u32 {
        match self {
            Self::Record => 1,
            Self::Capture => 100,
            Self::Dictate => 200,
        }
    }
}

/// The Carbon hotkey id of `kind`'s combo number `index`: Record keeps the ids it always had
/// (1 for its own chord, 4 and up for its aliases), Capture's start at 100.
pub fn hotkey_id(kind: HotkeyKind, index: usize) -> u32 {
    match (kind, index) {
        (HotkeyKind::Record, 0) => 1,
        (HotkeyKind::Record, i) => 3 + i as u32,
        (kind, i) => kind.first_id() + i as u32,
    }
}

/// Which kind a pressed hotkey id belongs to.
pub fn kind_of(id: u32) -> Option<HotkeyKind> {
    match id {
        0 => None,
        1..100 => Some(HotkeyKind::Record),
        100..200 => Some(HotkeyKind::Capture),
        200..300 => Some(HotkeyKind::Dictate),
        _ => None,
    }
}

/// One Carbon hotkey to register: a key code and Carbon modifier bits, under an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registration {
    pub kind: HotkeyKind,
    pub id: u32,
    pub code: u32,
    pub mods: u32,
}

/// The combos each kind has now: its own chord first, then its aliases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chords(BTreeMap<HotkeyKind, Vec<(u32, u32)>>);

impl Chords {
    pub fn set(&mut self, kind: HotkeyKind, combos: Vec<(u32, u32)>) {
        self.0.insert(kind, combos);
    }

    /// Every hotkey to register, kind by kind. A combo an earlier kind holds is not registered
    /// twice: macOS would refuse it, and the first kind keeps it.
    pub fn registrations(&self) -> Vec<Registration> {
        let mut out: Vec<Registration> = Vec::new();
        for (&kind, combos) in &self.0 {
            for (index, &(code, mods)) in combos.iter().enumerate() {
                if out.iter().any(|r| r.code == code && r.mods == mods) {
                    continue;
                }
                out.push(Registration {
                    kind,
                    id: hotkey_id(kind, index),
                    code,
                    mods,
                });
            }
        }
        out
    }
}

type Handler = Arc<dyn Fn() + Send + Sync>;
type EdgeHandler = Arc<dyn Fn(Edge, ModifierTrigger) + Send + Sync>;

struct Registry {
    chords: Chords,
    handlers: BTreeMap<HotkeyKind, Handler>,
    /// The kinds whose trigger is a lone modifier, each with its presses so far.
    modifiers: BTreeMap<HotkeyKind, (ModifierTrigger, Machine)>,
    edge_handlers: BTreeMap<HotkeyKind, EdgeHandler>,
    installed: bool,
    paused: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    chords: Chords(BTreeMap::new()),
    handlers: BTreeMap::new(),
    modifiers: BTreeMap::new(),
    edge_handlers: BTreeMap::new(),
    installed: false,
    paused: false,
});

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a press of `kind`'s chord does. It runs on the thread that gets the hotkey event (the
/// main thread), so it must only hand the press on.
pub fn set_handler(kind: HotkeyKind, handler: impl Fn() + Send + Sync + 'static) {
    registry().handlers.insert(kind, Arc::new(handler));
}

/// A press of the hotkey `id`: its kind's handler, if it has one.
pub fn pressed(id: u32) {
    let Some(kind) = kind_of(id) else {
        return;
    };
    let handler = registry().handlers.get(&kind).cloned();
    if let Some(handler) = handler {
        handler();
    }
}

/// What each press of `kind`'s lone modifier does (`modifier::Edge`). It runs on the key tap's
/// thread, so it must only hand the edge on.
pub fn set_edge_handler(kind: HotkeyKind, handler: impl Fn(Edge, ModifierTrigger) + Send + Sync + 'static) {
    registry().edge_handlers.insert(kind, Arc::new(handler));
}

/// Makes `kind`'s trigger a lone modifier key, or takes it away (`None`). A press under way is
/// forgotten.
pub fn set_modifier(kind: HotkeyKind, trigger: Option<ModifierTrigger>) {
    let mut registry = registry();
    match trigger {
        Some(trigger) => {
            registry.modifiers.insert(kind, (trigger, Machine::default()));
        }
        None => {
            registry.modifiers.remove(&kind);
        }
    }
}

/// `kind`'s lone modifier, if its trigger is one.
pub fn modifier(kind: HotkeyKind) -> Option<ModifierTrigger> {
    registry().modifiers.get(&kind).map(|(trigger, _)| *trigger)
}

/// A flags-changed event at the key tap: `code` is the modifier that changed, `flags` the
/// `CGEventFlags` now. Each lone-modifier kind's handler gets what it made of it.
pub fn modifier_flags(code: u16, flags: u64) {
    feed(|trigger, machine| machine.flags_changed(trigger.key, code, flags));
}

/// The lone modifier key that is down now, if any (Dictate's, while it is held).
pub fn held_modifier() -> Option<SideModifier> {
    let registry = registry();
    if registry.paused {
        return None;
    }
    registry
        .modifiers
        .values()
        .find(|(_, machine)| machine.is_down())
        .map(|(trigger, _)| trigger.key)
}

/// A key press or a click at the key tap: a lone modifier held through it was a chord.
pub fn other_input() {
    feed(|_, machine| machine.other_input());
}

fn feed(step: impl Fn(&ModifierTrigger, &mut Machine) -> Option<Edge>) {
    let mut fired = Vec::new();
    {
        let mut registry = registry();
        let paused = registry.paused;
        let Registry {
            modifiers,
            edge_handlers,
            ..
        } = &mut *registry;
        for (kind, (trigger, machine)) in modifiers.iter_mut() {
            if paused {
                machine.reset();
                continue;
            }
            if let Some(edge) = step(trigger, machine)
                && let Some(handler) = edge_handlers.get(kind)
            {
                fired.push((Arc::clone(handler), edge, *trigger));
            }
        }
    }
    for (handler, edge, trigger) in fired {
        handler(edge, trigger);
    }
}

/// Installs the Carbon event handler once and registers every chord set so far.
pub fn install() {
    #[cfg(target_os = "macos")]
    carbon::install_handler();
    let mut registry = registry();
    registry.installed = true;
    let _ = apply(&registry);
}

/// Sets `kind`'s combos (its own chord first) and registers every kind's again. `Err` when
/// macOS refused that kind's own chord (another app may hold it); the other combos stay
/// registered. Before `install`, or while paused, they are kept and registered later.
pub fn set_chords(kind: HotkeyKind, combos: Vec<(u32, u32)>) -> Result<(), HotkeyKind> {
    let mut registry = registry();
    registry.chords.set(kind, combos);
    match apply(&registry) {
        Err(refused) if refused.contains(&kind) => Err(kind),
        _ => Ok(()),
    }
}

/// While Settings records a shortcut, no chord or lone modifier answers; after, every one does
/// again.
pub fn pause(paused: bool) {
    let mut registry = registry();
    registry.paused = paused;
    let _ = apply(&registry);
}

/// Registers what `registry` holds, or nothing while it is paused or not installed. `Err`
/// names each kind whose own chord macOS refused.
fn apply(registry: &Registry) -> Result<(), Vec<HotkeyKind>> {
    let wanted = if registry.installed && !registry.paused {
        registry.chords.registrations()
    } else {
        Vec::new()
    };
    #[cfg(target_os = "macos")]
    {
        let refused = carbon::register_all(&wanted);
        let own_refused: Vec<HotkeyKind> = refused
            .into_iter()
            .filter(|r| r.id == hotkey_id(r.kind, 0))
            .map(|r| r.kind)
            .collect();
        if !own_refused.is_empty() {
            return Err(own_refused);
        }
    }
    let _ = wanted;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPT_SHIFT: u32 = (1 << 11) | (1 << 9);
    const CTRL_OPT: u32 = (1 << 12) | (1 << 11);

    #[test]
    fn annotate_and_capture_chords_register_side_by_side_under_their_own_ids() {
        let mut chords = Chords::default();
        chords.set(
            HotkeyKind::Record,
            vec![(1, OPT_SHIFT), (1, CTRL_OPT | (1 << 9))],
        );
        chords.set(HotkeyKind::Capture, vec![(8, OPT_SHIFT)]);
        let registered = chords.registrations();
        assert_eq!(
            registered,
            vec![
                Registration {
                    kind: HotkeyKind::Record,
                    id: 1,
                    code: 1,
                    mods: OPT_SHIFT
                },
                Registration {
                    kind: HotkeyKind::Record,
                    id: 4,
                    code: 1,
                    mods: CTRL_OPT | (1 << 9)
                },
                Registration {
                    kind: HotkeyKind::Capture,
                    id: 100,
                    code: 8,
                    mods: OPT_SHIFT
                },
            ]
        );
        for r in &registered {
            assert_eq!(kind_of(r.id), Some(r.kind));
        }
    }

    /// Dictate's lone modifier answers through the same registry as the chords: one handler
    /// per kind, and nothing while Settings records a shortcut.
    #[test]
    fn a_lone_modifier_kind_gets_its_edges_and_none_while_paused() {
        use super::modifier::{PressMode, SideModifier};
        use std::sync::Mutex as M;
        static SEEN: M<Vec<Edge>> = M::new(Vec::new());
        let trigger = ModifierTrigger {
            key: SideModifier::RightControl,
            press: PressMode::Hold,
        };
        set_modifier(HotkeyKind::Dictate, Some(trigger));
        set_edge_handler(HotkeyKind::Dictate, |edge, got| {
            assert_eq!(got.press, PressMode::Hold);
            SEEN.lock().unwrap().push(edge);
        });
        assert_eq!(modifier(HotkeyKind::Dictate), Some(trigger));
        let down = (1 << 18) | 0x2000;
        modifier_flags(62, down);
        other_input();
        modifier_flags(62, 0);
        pause(true);
        modifier_flags(62, down);
        modifier_flags(62, 0);
        pause(false);
        set_modifier(HotkeyKind::Dictate, None);
        modifier_flags(62, down);
        assert_eq!(
            *SEEN.lock().unwrap(),
            [Edge::Down, Edge::Chord, Edge::Up { clean: false }]
        );
        assert_eq!(kind_of(hotkey_id(HotkeyKind::Dictate, 0)), Some(HotkeyKind::Dictate));
    }

    #[test]
    fn a_capture_chord_on_record_s_combo_never_takes_it_from_record() {
        let mut chords = Chords::default();
        chords.set(HotkeyKind::Record, vec![(1, OPT_SHIFT)]);
        chords.set(HotkeyKind::Capture, vec![(1, OPT_SHIFT)]);
        let registered = chords.registrations();
        assert_eq!(registered.len(), 1);
        assert_eq!(registered[0].kind, HotkeyKind::Record);
    }
}

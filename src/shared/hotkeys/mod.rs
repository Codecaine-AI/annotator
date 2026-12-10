//! The one registry of Parley's global hotkeys: Carbon chords (`RegisterEventHotKey`), which
//! need no permission. Each mode that starts from a chord has a `HotkeyKind`: Annotate's Record
//! (⌥⇧S, ⌃⌥S in Parley Dev) and Capture (⌥⇧C, ⌃⌥C in Parley Dev). The defaults and the stored
//! chords are `crate::capture::ShortcutKind`'s and `crate::settings::Shortcuts`'s; this module
//! only registers the key codes it is given and calls the kind's handler on a press.
//!
//! Every chord of every kind is registered again whenever one kind changes, so a change never
//! leaves another kind's chord behind. While Settings records a new shortcut (`pause`), none is
//! registered.

#[cfg(target_os = "macos")]
mod carbon;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// What a global chord starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HotkeyKind {
    /// Annotate: start, finish or resume a recording.
    Record,
    /// Capture: one app shot of the front window, posted to Intake.
    Capture,
}

impl HotkeyKind {
    /// The first Carbon hotkey id of this kind. A kind has ids from here up to the next kind's.
    const fn first_id(self) -> u32 {
        match self {
            Self::Record => 1,
            Self::Capture => 100,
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

struct Registry {
    chords: Chords,
    handlers: BTreeMap<HotkeyKind, Handler>,
    installed: bool,
    paused: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    chords: Chords(BTreeMap::new()),
    handlers: BTreeMap::new(),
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

/// While Settings records a shortcut, no chord answers; after, every one does again.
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

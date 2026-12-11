//! The Settings window. It is SwiftUI in `parley-helper settings` and, like onboarding, only
//! draws what this module sends it (`View`) and reports what was clicked or typed (`Action`).
//! Everything is decided and written here: `~/.config/parley/config.json` keeps its other keys
//! and its `0600` mode (it holds the ingest token).
//!
//! One window for every mode. Panes: General (launch at login, sending dev-site captures, the
//! bar's position), Shortcuts (the keys of all three modes: Dictate's keys and how they are
//! pressed; Annotate's Record, Draw, Undo stroke and Cancel recording; Capture's chord, the
//! dictation after a Capture and the server it posts to), Recording (microphone, transcriber,
//! video export), Storage (how long recordings are kept), Permissions (the onboarding
//! checklist, to fix things later), Agents (`parley` on PATH, the skill's install command) and
//! About.
//!
//! The keys of the modes are in the one config file (`crate::shared::settings`): Annotate's and
//! Capture's chords under `"shortcuts"` (`{"record": {"keyCode", "modifiers", "label"}}`,
//! Carbon modifier bits, and the same for `"undo"` and `"capture"`; `"draw": "option"` and
//! `"cancel": "f5"` name the other two), Dictate's as `"dictateKeys"` (a list: `["fn", "f20",
//! "f18"]`; an older one-key `"dictateKey"` still loads) and `"dictateMode"`.
//! Absent means the default. A `"paste"` key left by an older version (the removed paste
//! shortcut) is ignored. A change is registered at once (`Host::set_shortcuts`), and a key
//! another row uses is refused with that row named. While the window records one, Parley's
//! hotkeys are paused (`capture::pause_shortcuts`) so the current combo reaches the recorder.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app_identity::Variant;
use crate::capture::{
    CARBON_CMD_KEY, CARBON_CONTROL_KEY, CARBON_OPTION_KEY, CARBON_SHIFT_KEY, ShortcutConfig,
    ShortcutKind, modifier_symbols, shortcut_label,
};
use crate::onboarding::{Grants, Permission, Status};
use crate::shared::hotkeys::modifier::PressMode;
use crate::shared::hotkeys::trigger::{KeyTrigger, TriggerKey};
use crate::shared::settings::StoredChord;

// MARK: Shortcuts in the config

/// The keys of Parley's three modes, each a row of Settings › Shortcuts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcuts {
    /// Annotate: start, finish or resume a recording (`shortcuts.record`).
    pub record: ShortcutConfig,
    /// Annotate, while recording: take back the last stroke (`shortcuts.undo`).
    pub undo: ShortcutConfig,
    /// Capture: one app shot of the front window (`shortcuts.capture`).
    pub capture: ShortcutConfig,
    pub draw: DrawModifier,
    pub cancel: CancelKey,
    /// Dictate: a list of lone keys, each tapped or held (`dictateKeys`, `dictateMode`).
    pub dictate: KeyTrigger,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            record: ShortcutConfig::default_record(),
            undo: ShortcutConfig::default_undo(),
            capture: ShortcutConfig::default_capture(),
            draw: DrawModifier::default(),
            cancel: CancelKey::default(),
            dictate: default_dictate(),
        }
    }
}

/// The running app's Dictate key (Right Option, Right Control in Parley Dev), tapped.
pub fn default_dictate() -> KeyTrigger {
    KeyTrigger::one(default_dictate_key(Variant::current()), PressMode::default())
}

/// `variant`'s one Dictate key when none is set.
fn default_dictate_key(variant: Variant) -> TriggerKey {
    variant.dictate_key().into()
}

/// The modifier held to draw while recording: alone it shows the laser, with a drag it inks,
/// with a click it drops a pin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DrawModifier {
    #[default]
    Shift,
    Option,
    Control,
    Command,
}

impl DrawModifier {
    pub const ALL: [Self; 4] = [Self::Shift, Self::Option, Self::Control, Self::Command];

    pub fn carbon(self) -> u32 {
        match self {
            Self::Shift => CARBON_SHIFT_KEY,
            Self::Option => CARBON_OPTION_KEY,
            Self::Control => CARBON_CONTROL_KEY,
            Self::Command => CARBON_CMD_KEY,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Shift => "shift",
            Self::Option => "option",
            Self::Control => "control",
            Self::Command => "command",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// The key alone: `⇧`.
    pub fn symbol(self) -> String {
        modifier_symbols(self.carbon())
    }

    fn name(self) -> &'static str {
        match self {
            Self::Shift => "Shift",
            Self::Option => "Option",
            Self::Control => "Control",
            Self::Command => "Command",
        }
    }

    /// What the menu shows: `⇧ Shift`.
    pub fn title(self) -> String {
        format!("{} {}", self.symbol(), self.name())
    }
}

/// The draw modifier as the config file has it now, for a reader outside the app's own state:
/// the ingest server names it to dev pages (`crate::web`). Tests see the default, never the
/// config file.
pub fn draw_modifier() -> DrawModifier {
    if cfg!(test) {
        return DrawModifier::default();
    }
    Shortcuts::load_from(&crate::handoff::default_config_path(), &legacy_path())
        .0
        .draw
}

/// The key that stops a recording and throws it away: Esc, or F1 to F12.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CancelKey(u8);

impl CancelKey {
    pub const ESCAPE: Self = Self(0);

    pub fn all() -> impl Iterator<Item = Self> {
        (0..=12).map(Self)
    }

    /// `escape`, `f1` … `f12`, as the config and the window name it.
    pub fn id(self) -> String {
        match self.0 {
            0 => "escape".to_owned(),
            n => format!("f{n}"),
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::all().find(|key| key.id() == id)
    }

    pub fn key_code(self) -> u32 {
        match self.0 {
            0 => KEY_ESCAPE,
            n => FUNCTION_KEYS[usize::from(n) - 1].0,
        }
    }

    /// `Esc`, `F1` … `F12`.
    pub fn label(self) -> String {
        match self.0 {
            0 => "Esc".to_owned(),
            n => format!("F{n}"),
        }
    }
}

/// One row of Settings › Shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Shortcut(ShortcutKind),
    Draw,
    Cancel,
    /// Dictate's keys and how they are pressed.
    Dictate,
}

impl Control {
    pub const ALL: [Self; 6] = [
        Self::Dictate,
        Self::Shortcut(ShortcutKind::Record),
        Self::Shortcut(ShortcutKind::Undo),
        Self::Draw,
        Self::Cancel,
        Self::Shortcut(ShortcutKind::Capture),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Shortcut(kind) => kind.name(),
            Self::Draw => "Draw",
            Self::Cancel => "Cancel recording",
            Self::Dictate => "Dictate key",
        }
    }

    /// The mode whose key this is.
    pub fn mode(self) -> crate::shared::settings::Mode {
        use crate::shared::settings::Mode;
        match self {
            Self::Dictate => Mode::Dictate,
            Self::Shortcut(ShortcutKind::Capture) => Mode::Capture,
            Self::Shortcut(_) | Self::Draw | Self::Cancel => Mode::Annotate,
        }
    }

    /// The row as a refusal names it: `Annotate › Record`, `Capture`.
    pub fn title(self) -> String {
        let mode = self.mode().name();
        match self {
            Self::Dictate | Self::Shortcut(ShortcutKind::Capture) => mode.to_owned(),
            _ => format!("{mode} › {}", self.name()),
        }
    }
}

/// Whether two rows of `shortcuts` answer to the same keys, and the keys they share: a combo
/// (Record's aliases count), a combo on the cancel key (with any modifiers, or
/// Undo on ⌥F5 would pause a recording whose cancel key is F5), or a combo whose only modifier
/// is the draw modifier (holding it would start drawing).
/// `variant`'s aliases count: the live app's defaults have them, Parley Dev's don't.
fn clash(variant: Variant, shortcuts: &Shortcuts, a: Control, b: Control) -> Option<String> {
    let combos =
        |kind: ShortcutKind| crate::capture::hotkey_combos_in(variant, kind, shortcuts.get(kind));
    let cancel = shortcuts.cancel.key_code();
    let draw = shortcuts.draw.carbon();
    match (a, b) {
        (Control::Shortcut(x), Control::Shortcut(y)) if x != y => {
            let (cx, cy) = (shortcuts.get(x), shortcuts.get(y));
            let (ax, ay) = (combos(x), combos(y));
            if cx.label == cy.label || ay.contains(&(cx.key_code, cx.carbon_modifiers)) {
                Some(cx.label.clone())
            } else if ax.contains(&(cy.key_code, cy.carbon_modifiers)) {
                Some(cy.label.clone())
            } else {
                ax.iter()
                    .find(|combo| ay.contains(combo))
                    .map(|&(_, mods)| shortcut_label(mods, cx.key_label()))
            }
        }
        // Whatever the combo's modifiers: a press of the cancel key counts with ⌥ or ⇧ held
        // (`SharedCaptureTelemetry::is_cancel`) and, in the picker, with anything held.
        (Control::Shortcut(kind), Control::Cancel) => combos(kind)
            .iter()
            .any(|&(key, _)| key == cancel)
            .then(|| shortcuts.cancel.label()),
        (Control::Cancel, Control::Shortcut(kind)) => combos(kind)
            .iter()
            .any(|&(key, _)| key == cancel)
            .then(|| shortcuts.get(kind).label.clone()),
        (Control::Shortcut(kind), Control::Draw) => (shortcuts.get(kind).carbon_modifiers == draw)
            .then(|| shortcuts.draw.symbol()),
        (Control::Draw, Control::Shortcut(kind)) => (shortcuts.get(kind).carbon_modifiers == draw)
            .then(|| shortcuts.get(kind).label.clone()),
        // A function key of Dictate's list (F13 to F16 can also be a chord's key) is Dictate's
        // whatever is held with it: the key tap keeps the bare key from everyone else.
        (Control::Shortcut(kind), Control::Dictate) => combos(kind)
            .iter()
            .find_map(|&(key, _)| dictate_function_key(shortcuts, key))
            .map(|key| key.label().to_owned()),
        (Control::Dictate, Control::Shortcut(kind)) => combos(kind)
            .iter()
            .any(|&(key, _)| dictate_function_key(shortcuts, key).is_some())
            .then(|| shortcuts.get(kind).label.clone()),
        // Dictate's other keys are lone modifiers (Right ⌥, Right ⌃, fn), which no chord,
        // function key or draw modifier is: a chord needs another key, and with that key down
        // the Dictate key is a chord too (`hotkeys::modifier::Edge::Chord`), not a tap. While
        // Annotate records, the Dictate keys do nothing (`ParleyCoordinator::dictate_key`).
        _ => None,
    }
}

/// The function key of Dictate's list whose key code is `key_code`, if one is.
fn dictate_function_key(shortcuts: &Shortcuts, key_code: u32) -> Option<TriggerKey> {
    shortcuts
        .dictate
        .keys()
        .iter()
        .copied()
        .find(|key| key.is_function_key() && u32::from(key.key_code()) == key_code)
}

/// Checks the row that changed against the other three, naming the first it clashes with.
pub fn check(shortcuts: &Shortcuts, changed: Control) -> Result<(), Rejection> {
    check_in(Variant::current(), shortcuts, changed)
}

fn check_in(variant: Variant, shortcuts: &Shortcuts, changed: Control) -> Result<(), Rejection> {
    for other in Control::ALL {
        if other == changed {
            continue;
        }
        if let Some(label) = clash(variant, shortcuts, changed, other) {
            return Err(Rejection::Taken { label, by: other });
        }
    }
    Ok(())
}

impl Shortcuts {
    /// What starts a Record, from the stored `record` chord. A new `Trigger` kind is read here.
    pub fn trigger(&self) -> crate::capture::Trigger {
        crate::capture::Trigger::Chord(self.record.clone())
    }

    pub fn get(&self, kind: ShortcutKind) -> &ShortcutConfig {
        match kind {
            ShortcutKind::Record => &self.record,
            ShortcutKind::Undo => &self.undo,
            ShortcutKind::Capture => &self.capture,
        }
    }

    pub fn set(&mut self, kind: ShortcutKind, cfg: ShortcutConfig) {
        match kind {
            ShortcutKind::Record => self.record = cfg,
            ShortcutKind::Undo => self.undo = cfg,
            ShortcutKind::Capture => self.capture = cfg,
        }
    }

    /// These shortcuts with `kind` set to `cfg`.
    pub fn with(&self, kind: ShortcutKind, cfg: ShortcutConfig) -> Self {
        let mut next = self.clone();
        next.set(kind, cfg);
        next
    }

    /// From `~/.config/parley/config.json`, moving a shortcut saved by 0.3.x (its own file
    /// under Application Support) across the first time.
    pub fn load() -> Self {
        let path = crate::handoff::default_config_path();
        let legacy = legacy_path();
        let (shortcuts, migrated, dropped) = Self::read(&path, &legacy);
        if migrated && save_shortcut_in(&path, ShortcutKind::Record, &shortcuts.record).is_ok() {
            let _ = std::fs::remove_file(&legacy);
        }
        // The app loads them more than once; the log says it once.
        static LOGGED: std::sync::Once = std::sync::Once::new();
        LOGGED.call_once(|| {
            for dropped in &dropped {
                crate::capture::parley_log(format!(
                    "Shortcuts: {}",
                    dropped.note(shortcuts.get(dropped.kind))
                ));
            }
        });
        shortcuts
    }

    /// The shortcuts in `path` (`read`).
    pub fn load_from(path: &Path, legacy: &Path) -> (Self, bool) {
        let (shortcuts, migrated, _) = Self::read(path, legacy);
        (shortcuts, migrated)
    }

    /// The shortcuts in `path` that `load_from` moves (a saved one on the cancel key, a
    /// default on a saved one's key), for Settings to say so.
    pub fn dropped_in(path: &Path) -> Vec<Dropped> {
        Self::read(path, Path::new("")).2
    }

    /// The shortcuts in `path`, else a custom record shortcut from the old file at `legacy`
    /// (returning `true` when that one should be moved across), and the shortcuts that moved:
    /// a saved one on the cancel key, a default on a saved one's key. Nothing is written: the
    /// same file reads the same each time.
    fn read(path: &Path, legacy: &Path) -> (Self, bool, Vec<Dropped>) {
        let (mut shortcuts, migrated, saved) = Self::stored_in(path, legacy);
        let mut dropped = shortcuts.free_cancel_key();
        dropped.extend(shortcuts.free_saved_keys(&saved));
        (shortcuts, migrated, dropped)
    }

    /// Moves each shortcut the config does not hold (its default fills the gap) off a key that
    /// a saved shortcut holds: a config saved before Capture had a key can hold Record on
    /// Capture's default, and the hotkeys would keep Record and drop Capture without a word.
    /// The saved one keeps its key. The other gets its default with one more modifier, the
    /// first that is free (⌥⇧C becomes ⌃⌥⇧C), and its row says so.
    fn free_saved_keys(&mut self, saved: &[ShortcutKind]) -> Vec<Dropped> {
        let variant = Variant::current();
        let mut dropped = Vec::new();
        for kind in ShortcutKind::ALL {
            if saved.contains(&kind) {
                continue;
            }
            let row = Control::Shortcut(kind);
            let Err(Rejection::Taken {
                by: Control::Shortcut(taker),
                ..
            }) = check_in(variant, self, row)
            else {
                continue;
            };
            let was = self.get(kind).clone();
            let free = [
                CARBON_CONTROL_KEY,
                CARBON_SHIFT_KEY,
                CARBON_CMD_KEY,
                CARBON_OPTION_KEY,
            ]
            .into_iter()
            .filter(|&extra| was.carbon_modifiers & extra == 0)
            .map(|extra| {
                let modifiers = was.carbon_modifiers | extra;
                ShortcutConfig {
                    key_code: was.key_code,
                    carbon_modifiers: modifiers,
                    label: shortcut_label(modifiers, was.key_label()),
                }
            })
            .find(|cfg| check_in(variant, &self.with(kind, cfg.clone()), row).is_ok());
            if let Some(cfg) = free {
                self.set(kind, cfg);
            }
            dropped.push(Dropped {
                kind,
                was: was.label,
                taken_by: Some(taker),
                was_saved: false,
            });
        }
        dropped
    }

    /// Takes every shortcut off the cancel key, as `clash` would have refused it: a config
    /// saved before that rule (Cancel on F6, Undo on ⇧F6) would undo and pause on one press.
    /// The shortcut goes back to its default; when another row has that default, the other row
    /// goes back to its own.
    fn free_cancel_key(&mut self) -> Vec<Dropped> {
        let mut dropped = Vec::new();
        for kind in ShortcutKind::ALL {
            let row = Control::Shortcut(kind);
            if clash(Variant::current(), self, row, Control::Cancel).is_none() {
                continue;
            }
            let was = self.get(kind).label.clone();
            self.set(kind, kind.default_config());
            dropped.push(Dropped {
                kind,
                was,
                taken_by: None,
                was_saved: true,
            });
            match check(self, row) {
                Ok(()) => {}
                // No shortcut can be off, so the row saved on its default moves instead.
                Err(Rejection::Taken {
                    by: Control::Shortcut(other),
                    ..
                }) => {
                    let was = self.get(other).label.clone();
                    self.set(other, other.default_config());
                    dropped.push(Dropped {
                        kind: other,
                        was,
                        taken_by: Some(kind),
                        was_saved: true,
                    });
                }
                Err(_) => {}
            }
        }
        dropped
    }

    /// What `path` holds as it was saved, else the old file's record shortcut, and the kinds
    /// whose chord was saved.
    fn stored_in(path: &Path, legacy: &Path) -> (Self, bool, Vec<ShortcutKind>) {
        let config = crate::shared::settings::read_config(path);
        let mut shortcuts = Self::default();
        shortcuts.dictate = crate::shared::settings::dictate_in(path, Variant::current());
        let stored = crate::shared::settings::shortcuts_in(&config);
        let mut saved = Vec::new();
        for kind in ShortcutKind::STORED {
            if let Some(cfg) = crate::shared::settings::chord_in(&config, kind_key(kind))
                .and_then(|s| from_stored(kind, s))
            {
                shortcuts.set(kind, cfg);
                saved.push(kind);
            }
        }
        let name = |key: &str| {
            stored
                .and_then(|s| s.get(key))
                .and_then(serde_json::Value::as_str)
        };
        if let Some(draw) = name("draw").and_then(DrawModifier::parse) {
            shortcuts.draw = draw;
        }
        if let Some(cancel) = name("cancel").and_then(CancelKey::parse) {
            shortcuts.cancel = cancel;
        }
        if stored.is_some() {
            return (shortcuts, false, saved);
        }
        let old = crate::shared::settings::read_config(legacy);
        let old = (
            old.get("key_code").and_then(serde_json::Value::as_u64),
            old.get("carbon_modifiers")
                .and_then(serde_json::Value::as_u64),
            old.get("label").and_then(serde_json::Value::as_str),
        );
        if let (Some(key_code), Some(modifiers), Some(label)) = old
            && let Some(cfg) = from_stored(
                ShortcutKind::Record,
                StoredChord {
                    key_code: key_code as u32,
                    modifiers: modifiers as u32,
                    label: label.to_owned(),
                },
            )
            // 0.3.x saved its default too, and ⌃⌥⇧S was an older default.
            && !cfg.is_default_for(ShortcutKind::Record)
            && cfg.label != "⌃⌥⇧S"
        {
            shortcuts.record = cfg;
            return (shortcuts, true, vec![ShortcutKind::Record]);
        }
        (shortcuts, false, saved)
    }
}

/// A shortcut that moved at load: a saved one on the cancel key (`Shortcuts::free_cancel_key`),
/// or a default on a saved one's key (`Shortcuts::free_saved_keys`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub kind: ShortcutKind,
    /// Its label as saved (`⇧F6`), or its default's when it was not saved.
    pub was: String,
    /// The row that holds its key, else `None` (it was on the cancel key itself).
    pub taken_by: Option<ShortcutKind>,
    /// Whether `was` was saved; `false` for a default on a saved row's key.
    pub was_saved: bool,
}

impl Dropped {
    /// One line for the log and for the row in Settings; `now` is what the row has instead.
    pub fn note(&self, now: &ShortcutConfig) -> String {
        let (was, cancel, name) = (&self.was, Control::Cancel.name(), self.kind.name());
        if let (Some(taker), false) = (self.taken_by, self.was_saved) {
            let taker = taker.name();
            if now.label == *was {
                return format!("{was} is {taker}'s, so {name} has no key. Pick another key.");
            }
            let now = &now.label;
            return format!("{was} is {taker}'s, so {name} is {now}. Pick another key.");
        }
        if let Some(taker) = self.taken_by {
            let (taker, now) = (taker.name(), &now.label);
            return format!(
                "{was} went back to {taker}, so {name} is {now} again. Pick another key."
            );
        }
        let now = &now.label;
        format!("{was} is the {cancel} key, so {name} is {now} again. Pick another key.")
    }

    /// Writes what each dropped row has now (`shortcuts`) over what `path` saved for it, so
    /// the file holds what is in use and the note goes. `only`: just that row.
    fn settle(path: &Path, shortcuts: &Shortcuts, only: Option<Control>) {
        for dropped in Shortcuts::dropped_in(path) {
            let row = Control::Shortcut(dropped.kind);
            if only.is_some_and(|only| only != row) {
                continue;
            }
            if let Err(error) = save_shortcut_in(path, dropped.kind, shortcuts.get(dropped.kind)) {
                crate::capture::parley_log(format!("Saving the shortcut failed: {error:#}"));
            }
        }
    }
}

fn kind_key(kind: ShortcutKind) -> &'static str {
    match kind {
        ShortcutKind::Record => "record",
        ShortcutKind::Undo => "undo",
        ShortcutKind::Capture => "capture",
    }
}

/// A stored default is read as the default, so it follows the active layout's key.
fn from_stored(kind: ShortcutKind, stored: StoredChord) -> Option<ShortcutConfig> {
    let cfg = ShortcutConfig {
        key_code: stored.key_code,
        carbon_modifiers: stored.modifiers,
        label: stored.label,
    };
    if cfg.label.is_empty() || cfg.key_label().is_empty() {
        return None;
    }
    Some(if cfg.is_default_for(kind) {
        kind.default_config()
    } else {
        cfg
    })
}

fn legacy_path() -> PathBuf {
    crate::handoff::builtin_captures_dir()
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        .join("config.json")
}

/// Saves one shortcut; a default is removed rather than written.
pub fn save_shortcut(kind: ShortcutKind, cfg: &ShortcutConfig) {
    if let Err(error) = save_shortcut_in(&crate::handoff::default_config_path(), kind, cfg) {
        crate::capture::parley_log(format!("Saving the {kind:?} shortcut failed: {error:#}"));
    }
}

pub fn save_shortcut_in(
    path: &Path,
    kind: ShortcutKind,
    cfg: &ShortcutConfig,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        !cfg.label.is_empty(),
        "the {kind:?} shortcut can't be turned off"
    );
    let value = if cfg.is_default_for(kind) {
        None
    } else {
        Some(serde_json::to_value(StoredChord {
            key_code: cfg.key_code,
            modifiers: cfg.carbon_modifiers,
            label: cfg.label.clone(),
        })?)
    };
    crate::shared::settings::save_shortcut_entry_in(path, kind_key(kind), value)
}

/// Saves the row `control` of `shortcuts`; a default is removed rather than written.
pub fn save_control_in(path: &Path, control: Control, shortcuts: &Shortcuts) -> anyhow::Result<()> {
    match control {
        Control::Shortcut(kind) => save_shortcut_in(path, kind, shortcuts.get(kind)),
        Control::Draw => crate::shared::settings::save_shortcut_entry_in(
            path,
            "draw",
            (shortcuts.draw != DrawModifier::default()).then(|| shortcuts.draw.id().into()),
        ),
        Control::Cancel => crate::shared::settings::save_shortcut_entry_in(
            path,
            "cancel",
            (shortcuts.cancel != CancelKey::default()).then(|| shortcuts.cancel.id().into()),
        ),
        Control::Dictate => crate::shared::settings::save_dictate_in(
            path,
            &shortcuts.dictate,
            default_dictate_key(Variant::current()),
        ),
    }
}


// MARK: The modes and their keys, as the menu bar and onboarding name them

/// `mode`'s key as it is now: `⌥⇧S`, `⌥⇧C`, `Right ⌥` or `fn F20 F18` (with "hold" when it
/// is held).
pub fn mode_key(mode: crate::shared::settings::Mode, shortcuts: &Shortcuts) -> String {
    use crate::shared::settings::Mode;
    match mode {
        Mode::Annotate => shortcuts.record.label.clone(),
        Mode::Capture => shortcuts.capture.label.clone(),
        Mode::Dictate => match shortcuts.dictate.press {
            PressMode::Tap => shortcuts.dictate.label(),
            PressMode::Hold => format!("{} (hold)", shortcuts.dictate.label()),
        },
    }
}

/// The status menu's item of `mode`: its name, then its key.
pub fn menu_title(mode: crate::shared::settings::Mode, shortcuts: &Shortcuts) -> String {
    use crate::shared::settings::Mode;
    let name = match mode {
        Mode::Annotate => "Annotate Screen",
        Mode::Capture => "Capture App Shot",
        Mode::Dictate => "Dictate",
    };
    format!("{name}  {}", mode_key(mode, shortcuts))
}

// MARK: Recording a shortcut

/// A key combination pressed in the recorder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pressed {
    pub key_code: u32,
    /// Carbon modifier bits (⌘ 1<<8, ⇧ 1<<9, ⌥ 1<<11, ⌃ 1<<12).
    pub modifiers: u32,
    /// The key as the active layout types it, without modifiers ("r", "5", "/").
    #[serde(default)]
    pub key: String,
    /// macOS has this combination as one of its own shortcuts (Keyboard Shortcuts settings).
    #[serde(default)]
    pub reserved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// Only ⇧, or nothing, with a key that isn't a function key.
    NoModifier,
    /// A key Parley can't name or that the recorder uses (Esc).
    UnsupportedKey,
    /// macOS or every app already uses it.
    Reserved(String),
    /// Another row of Settings › Shortcuts (of any mode) already answers to `label`.
    Taken { label: String, by: Control },
    /// `RegisterEventHotKey` refused it.
    Refused,
    /// Not a key Dictate can use: only Right ⌥, Right ⌃, fn and F13 to F20 are.
    NotADictateKey,
    /// Taking away Dictate's last key: the list is never empty.
    LastDictateKey,
}

impl Rejection {
    pub fn message(&self) -> String {
        match self {
            Self::NoModifier => "Hold ⌘, ⌥ or ⌃ with the key.".to_owned(),
            Self::UnsupportedKey => {
                "Parley can't use that key. Try a letter or number.".to_owned()
            }
            Self::Reserved(label) if label.starts_with('⌘') && !label.contains(['⌃', '⌥']) => {
                format!("Apps use {label}. Add ⌥ or ⌃.")
            }
            Self::Reserved(label) => format!("macOS uses {label}."),
            Self::Taken { label, by } => {
                format!("{label} is already {}. Pick another key.", by.title())
            }
            Self::Refused => "Another app has this shortcut.".to_owned(),
            Self::NotADictateKey => "Use fn, Right ⌥, Right ⌃ or F13 to F20.".to_owned(),
            Self::LastDictateKey => "Dictate needs at least one key.".to_owned(),
        }
    }
}

/// macOS virtual key codes (`kVK_*`).
const FUNCTION_KEYS: [(u32, &str); 16] = [
    (122, "F1"),
    (120, "F2"),
    (99, "F3"),
    (118, "F4"),
    (96, "F5"),
    (97, "F6"),
    (98, "F7"),
    (100, "F8"),
    (101, "F9"),
    (109, "F10"),
    (103, "F11"),
    (111, "F12"),
    (105, "F13"),
    (107, "F14"),
    (113, "F15"),
    (106, "F16"),
];

const NAMED_KEYS: [(u32, &str); 8] = [
    (49, "Space"),
    (36, "↩"),
    (48, "⇥"),
    (51, "⌫"),
    (123, "←"),
    (124, "→"),
    (125, "↓"),
    (126, "↑"),
];

const KEY_ESCAPE: u32 = 53;

/// The name a key is shown with: a function key, a named key, or the typed character in capitals.
pub fn key_label(key_code: u32, typed: &str) -> Option<String> {
    if let Some((_, name)) = FUNCTION_KEYS
        .iter()
        .chain(NAMED_KEYS.iter())
        .find(|(code, _)| *code == key_code)
    {
        return Some((*name).to_owned());
    }
    if key_code == KEY_ESCAPE {
        return None;
    }
    let mut chars = typed
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace());
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(ch.to_uppercase().collect())
}

fn is_function_key(key_code: u32) -> bool {
    FUNCTION_KEYS.iter().any(|(code, _)| *code == key_code)
}

/// Combinations macOS or nearly every app keeps for itself, as (Carbon modifiers, key label).
/// Turned-off system shortcuts are allowed; `Pressed::reserved` covers the enabled ones,
/// including any Kit set up himself. Without `apps`, the combinations an app's menus use (⌘Z,
/// Ctrl+Z) are free: Undo only listens and hands the key on.
fn reserved(modifiers: u32, key: &str, apps: bool) -> bool {
    const CMD: u32 = CARBON_CMD_KEY;
    const SHIFT: u32 = CARBON_SHIFT_KEY;
    const OPT: u32 = CARBON_OPTION_KEY;
    const CTRL: u32 = CARBON_CONTROL_KEY;
    // ⌘ with one key is an app's menu shortcut somewhere (⌘Q, ⌘W, ⌘R…).
    if apps && modifiers == CMD
        || modifiers == CMD | SHIFT && ["3", "4", "5", "6", "Q", "/"].contains(&key)
    {
        return true;
    }
    [
        (CTRL | CMD, "Q"),
        (CTRL | CMD, "F"),
        (CTRL | CMD, "Space"),
        (CTRL | CMD, "D"),
        (CTRL, "Space"),
        (CTRL | OPT, "Space"),
        (OPT | CMD, "Space"),
        (CMD | SHIFT, "Space"),
        (OPT | CMD, "D"),
        (OPT | CMD, "H"),
        (OPT | CMD, "M"),
        (OPT | CMD, "W"),
        (CMD | SHIFT, "⇥"),
        (CTRL, "⇥"),
    ]
    .contains(&(modifiers, key))
}

/// Checks a pressed combination for `kind` against the keys and against `current`'s other four
/// rows, and names it.
pub fn validate(
    kind: ShortcutKind,
    pressed: &Pressed,
    current: &Shortcuts,
) -> Result<ShortcutConfig, Rejection> {
    let modifiers = pressed.modifiers
        & (CARBON_CMD_KEY | CARBON_CONTROL_KEY | CARBON_OPTION_KEY | CARBON_SHIFT_KEY);
    let key = key_label(pressed.key_code, &pressed.key).ok_or(Rejection::UnsupportedKey)?;
    let strong = modifiers & (CARBON_CMD_KEY | CARBON_CONTROL_KEY | CARBON_OPTION_KEY) != 0;
    if !strong && !is_function_key(pressed.key_code) {
        return Err(Rejection::NoModifier);
    }
    let label = format!("{}{key}", modifier_symbols(modifiers));
    if pressed.reserved || reserved(modifiers, &key, kind != ShortcutKind::Undo) {
        return Err(Rejection::Reserved(label));
    }
    let cfg = ShortcutConfig {
        key_code: pressed.key_code,
        carbon_modifiers: modifiers,
        label,
    };
    let cfg = if cfg.is_default_for(kind) {
        kind.default_config()
    } else {
        cfg
    };
    check(&current.with(kind, cfg.clone()), Control::Shortcut(kind))?;
    Ok(cfg)
}

// MARK: Launch at login (SMAppService on macOS 13+, the Run key on Windows)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItem {
    Off,
    On,
    /// Registered, waiting for the user in System Settings › Login Items (on Windows: switched
    /// off in Settings › Apps › Startup).
    NeedsApproval,
    /// Not running from Parley.app (a development build).
    Unavailable,
}

pub use self::login::{login_item, open_login_items_settings, set_login_item};

mod login {
    use super::LoginItem;

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    fn main_app_service() -> Option<objc2::rc::Retained<objc2::runtime::AnyObject>> {
        use objc2::runtime::{AnyClass, AnyObject};
        let class = AnyClass::get(c"SMAppService")?;
        let exe = std::env::current_exe().ok()?;
        // SMAppService registers the bundle this executable is in; outside one it can't.
        exe.ancestors()
            .find(|p| p.extension().is_some_and(|ext| ext == "app"))?;
        unsafe {
            let service: *mut AnyObject = objc2::msg_send![class, mainAppService];
            objc2::rc::Retained::retain(service)
        }
    }

    fn login_item_from_status(status: isize) -> LoginItem {
        match status {
            1 => LoginItem::On,
            2 => LoginItem::NeedsApproval,
            _ => LoginItem::Off,
        }
    }

    pub fn login_item() -> LoginItem {
        let Some(service) = main_app_service() else {
            return LoginItem::Unavailable;
        };
        let status: isize = unsafe { objc2::msg_send![&*service, status] };
        login_item_from_status(status)
    }

    pub fn set_login_item(on: bool) -> anyhow::Result<()> {
        use objc2::runtime::Bool;
        use objc2_foundation::NSError;
        let service =
            main_app_service().ok_or_else(|| anyhow::anyhow!("not running from Parley.app"))?;
        let mut error: Option<objc2::rc::Retained<NSError>> = None;
        let ok: Bool = unsafe {
            if on {
                objc2::msg_send![&*service, registerAndReturnError: &mut error]
            } else {
                objc2::msg_send![&*service, unregisterAndReturnError: &mut error]
            }
        };
        if ok.as_bool() {
            Ok(())
        } else {
            anyhow::bail!(
                "{}",
                error.map_or_else(
                    || "unknown error".to_owned(),
                    |e| e.localizedDescription().to_string()
                )
            )
        }
    }

    pub fn open_login_items_settings() {
        use objc2::runtime::AnyClass;
        if let Some(class) = AnyClass::get(c"SMAppService") {
            let _: () = unsafe { objc2::msg_send![class, openSystemSettingsLoginItems] };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn login_item_statuses_keep_the_toggle_available() {
            assert_eq!(login_item_from_status(0), LoginItem::Off);
            assert_eq!(login_item_from_status(1), LoginItem::On);
            assert_eq!(login_item_from_status(2), LoginItem::NeedsApproval);
            assert_eq!(login_item_from_status(3), LoginItem::Off);
            assert_eq!(login_item_from_status(99), LoginItem::Off);
        }
    }
}

// MARK: What the window shows

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pane {
    General,
    Recording,
    Shortcuts,
    Storage,
    Permissions,
    Agents,
    About,
}

/// What `bunx skills add` installs: `skills/parley/SKILL.md` from this repository.
pub const SKILL_COMMAND: &str = "bunx skills add Codecaine-AI/parley";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub version: String,
    pub login: LoginView,
    pub auto_send: bool,
    /// Where the one bar sits: `"bottom"` or `"top"` (`barPosition`).
    pub bar_position: &'static str,
    /// Settings › Shortcuts: Record, Undo stroke and Capture.
    pub shortcuts: Vec<ShortcutView>,
    /// Settings › Shortcuts › Dictate: the keys (`dictateKeys`).
    pub dictate_keys: DictateKeysView,
    /// Settings › Shortcuts › Dictate: tap or hold (`dictateMode`).
    pub dictate_mode: ChoiceView,
    /// Settings › Shortcuts › Capture: a dictation into the new thread (`captureDictates`).
    pub capture_dictates: bool,
    /// Settings › Shortcuts › Capture: where app shots go (`captureServer`).
    pub capture_server: CaptureServerView,
    /// Settings › Shortcuts › Draw: the modifier menu.
    pub draw: ChoiceView,
    /// Settings › Shortcuts › Cancel recording: Esc or F1 to F12.
    pub cancel: ChoiceView,
    pub microphone: MicrophoneView,
    /// Show what the microphone hears while recording (`liveAudio`).
    pub live_audio: bool,
    /// Also show the words as they're said (`liveWords`).
    pub live_words: bool,
    /// Save app state with each capture (`appState`, `handoff::app_state`).
    pub app_state: bool,
    pub transcriber: TranscriberView,
    pub lower_playback: bool,
    pub playback_level: u8,
    pub video_export: bool,
    pub retention: RetentionView,
    /// How much the captures folder takes, once measured.
    pub captures_size: Option<String>,
    pub captures_dir: CapturesDirView,
    pub permissions: Vec<PermissionView>,
    pub command_line: CommandLineView,
    pub skill_command: &'static str,
}

/// The "Command-line tool" row.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandLineView {
    /// Where `parley` is linked, once it is.
    pub path: Option<String>,
    /// "install", "uninstall", or none.
    pub button: Option<&'static str>,
    pub enabled: bool,
    pub caption: String,
    pub error: bool,
}

impl CommandLineView {
    fn new(state: &crate::command_line::State, error: Option<&str>) -> Self {
        use crate::command_line::{State, tilde, usually_on_path};
        let folder = |link: &std::path::Path| link.parent().map_or_else(String::new, tilde);
        let mut view = Self {
            path: None,
            button: Some("install"),
            enabled: true,
            caption: String::new(),
            error: false,
        };
        match state {
            State::Installed { link, homebrew } => {
                view.path = Some(tilde(link));
                view.caption = "Agents and your terminal can run parley to read captures, zoom \
                                into a moment and export video."
                    .to_owned();
                if *homebrew {
                    view.button = None;
                    view.caption = "Installed with Homebrew. Agents and your terminal can run \
                                    parley to read captures, zoom into a moment and export video."
                        .to_owned();
                } else {
                    view.button = Some("uninstall");
                    if !usually_on_path(link) {
                        view.caption = format!(
                            "If your shell can't find parley, add {} to your PATH.",
                            folder(link)
                        );
                    }
                }
            }
            State::Missing { link } => {
                view.caption = format!(
                    "Links parley into {}, so agents and your terminal can run it.",
                    folder(link)
                );
            }
            State::Stale { link } => {
                view.caption = format!(
                    "{} points to another copy of Parley. Install links it to this one.",
                    tilde(link)
                );
            }
            State::Taken { link } => {
                view.button = None;
                view.error = true;
                view.caption = format!(
                    "{} is another program, so Parley leaves it alone.",
                    tilde(link)
                );
            }
            State::Nowhere => {
                view.enabled = false;
                view.error = true;
                view.caption =
                    "There's no folder on your PATH that Parley can write to.".to_owned();
            }
            State::Unavailable => {
                view.enabled = false;
                view.caption =
                    "The command-line tool works in the installed Parley.app.".to_owned();
            }
        }
        if let Some(error) = error {
            view.error = true;
            view.caption = error.to_owned();
        }
        view
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginView {
    pub on: bool,
    pub available: bool,
    pub needs_approval: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutView {
    pub kind: ShortcutKind,
    pub title: &'static str,
    pub label: String,
    pub key: String,
    pub shift: bool,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    pub is_default: bool,
    /// The running variant's default (`⌥⇧S`, or `⌃⌥S` in Parley Dev), for Reset.
    pub default_label: String,

    /// The recorder is waiting for a new combination.
    pub recording: bool,
    /// Why the last combination was turned down.
    pub error: Option<String>,
}

/// A shortcut row chosen from a menu (Draw, Cancel recording, the Dictate key and its mode).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceView {
    pub selected: String,
    /// What the row's keycap shows (`⇧`, `Esc`).
    pub label: String,
    pub default: String,
    pub default_label: String,
    pub options: Vec<MenuOptionView>,
    /// Why the last choice was turned down, else a note on the choice.
    pub error: Option<String>,
}

/// Settings › Shortcuts › Dictate keys: a key cap for each key of the list, a ＋ that listens
/// for the next key, and a remove on each cap while there is more than one.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictateKeysView {
    pub keys: Vec<DictateKeyView>,
    /// The list is the running app's one default key.
    pub is_default: bool,
    /// That default (`rightOption`, `rightControl` in Parley Dev), for Reset.
    pub default: String,
    pub default_label: String,
    /// The ＋ is waiting for a key.
    pub recording: bool,
    /// Why the last key was turned down, else a note on the list.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictateKeyView {
    pub id: &'static str,
    pub label: &'static str,
}

/// Settings › Shortcuts › Capture › Server: `captureServer`, else where app shots go now.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureServerView {
    /// `captureServer` as saved, or "" when none is.
    pub value: String,
    /// The address a press posts to now (`features::capture::server_in_use`).
    pub in_use: String,
    /// Why the last address was turned down.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MicrophoneView {
    /// `"default"` or the chosen device's id.
    pub selected: String,
    /// What the popup says.
    pub value: String,
    /// "System default (…)", a separator (`id` "-"), then each input; a chosen device that
    /// isn't connected comes last, disabled.
    pub options: Vec<MenuOptionView>,
    /// Why another device is recording.
    pub note: Option<String>,
    /// The device whose level the window shows, only once Microphone is allowed.
    pub meter: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuOptionView {
    pub id: String,
    pub title: String,
    pub enabled: bool,
}

fn microphone_view(
    choice: Option<&crate::mic::Choice>,
    inputs: Option<&crate::mic::Inputs>,
    allowed: bool,
) -> MicrophoneView {
    use crate::mic::Pick;
    let option = |id: &str, title: String, enabled: bool| MenuOptionView {
        id: id.to_owned(),
        title,
        enabled,
    };
    let empty = crate::mic::Inputs::default();
    let pick = Pick::new(choice, inputs.unwrap_or(&empty));
    let default_title = match inputs.and_then(crate::mic::Inputs::default_input) {
        Some(input) => format!("System default ({})", input.name),
        None => "System default".to_owned(),
    };
    let mut options = vec![option("default", default_title, true)];
    if let Some(inputs) = inputs.filter(|i| !i.devices.is_empty()) {
        options.push(option("-", String::new(), false));
        options.extend(
            inputs
                .devices
                .iter()
                .map(|input| option(&input.id, input.name.clone(), true)),
        );
    }
    // Until the first list arrives, a choice is shown as it was saved, not as missing.
    let loaded = inputs.is_some();
    if let (Some(choice), true, Pick::Missing { .. }) = (choice, loaded, &pick) {
        options.push(option(
            &choice.id,
            format!("{} (not connected)", choice.name),
            false,
        ));
    }
    MicrophoneView {
        selected: choice.map_or_else(|| "default".to_owned(), |c| c.id.clone()),
        value: match (choice, &pick) {
            (_, Pick::Chosen(input)) => input.name.clone(),
            (Some(choice), _) => choice.name.clone(),
            (None, _) => "System default".to_owned(),
        },
        options,
        note: if loaded { pick.note() } else { None },
        meter: pick
            .device()
            .filter(|_| allowed && loaded)
            .map(|input| input.id.clone()),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriberView {
    /// What recordings use now: "deepgram", "apple", "hex" or "command".
    pub engine: &'static str,
    pub hex_title: &'static str,
    pub hex_enabled: bool,
    pub language: String,
    pub apple_locale: String,
    pub models: Vec<ModelView>,
    /// The program's file name while `transcribeCommand` is usable (read, never run); Command
    /// is offered only then.
    pub command: Option<String>,
    /// The engine the shared speech path uses now (`shared::speech::status`): Dictate always,
    /// Annotate when it is on Deepgram or Apple Speech. "Deepgram nova-3" or "Apple Speech".
    pub in_use: &'static str,
    /// Why that is Apple Speech although Deepgram was chosen (no key on this Mac), or why the
    /// last transcript fell back.
    pub fallback: Option<String>,
    /// Whether a Deepgram key is on this Mac. Never the key.
    pub deepgram_key: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelView {
    pub id: String,
    pub title: String,
    pub chosen: bool,
}

/// Settings › Storage › Location: where new captures go (`"capturesDir"`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturesDirView {
    /// The folder, with the home folder as `~`.
    pub path: String,
    /// Chosen in Settings rather than the built-in folder, so Reset shows.
    pub custom: bool,
}

impl CapturesDirView {
    fn new(config: &crate::handoff::Config) -> Self {
        let chosen = config
            .captures_dir
            .as_deref()
            .and_then(crate::handoff::configured_captures_dir);
        Self {
            custom: chosen.is_some(),
            path: crate::command_line::tilde(
                &chosen.unwrap_or_else(crate::handoff::builtin_captures_dir),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RetentionView {
    /// The chosen preset, or `None` for a policy written by hand.
    pub preset: Option<&'static str>,
    pub options: Vec<OptionView>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OptionView {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionView {
    pub permission: Permission,
    pub status: Status,
    pub required: bool,
    pub requested: bool,
    /// Granted, but on only after Parley reopens.
    pub relaunch: bool,
}

fn preset_id(preset: crate::retention::Preset) -> &'static str {
    match preset {
        crate::retention::Preset::Week => "week",
        crate::retention::Preset::Month => "month",
        crate::retention::Preset::Forever => "forever",
    }
}

fn retention_note(policy: &crate::retention::Policy) -> String {
    let days = |n: u32| {
        if n == 1 {
            "1 day".to_owned()
        } else {
            format!("{n} days")
        }
    };
    let bin = "Trash";
    match (policy.media_days, policy.bundle_days) {
        (None, None) => String::new(),
        (Some(media), Some(bundle)) => format!(
            "Video and audio go to the {bin} after {}, the rest of each capture after {}.",
            days(media),
            days(bundle)
        ),
        (Some(media), None) => format!("Video and audio go to the {bin} after {}.", days(media)),
        (None, Some(bundle)) => format!("Captures go to the {bin} after {}.", days(bundle)),
    }
}

/// The Dictate keys row. In Parley Dev, the live app's default key is allowed with a note:
/// both apps would answer to it.
fn dictate_keys_view(
    trigger: &KeyTrigger,
    variant: Variant,
    recording: bool,
    error: Option<&String>,
) -> DictateKeysView {
    let default = default_dictate_key(variant);
    let live = default_dictate_key(Variant::Live);
    let shared = variant != Variant::Live && trigger.keys().contains(&live);
    DictateKeysView {
        keys: trigger
            .keys()
            .iter()
            .map(|key| DictateKeyView {
                id: key.id(),
                label: key.label(),
            })
            .collect(),
        is_default: trigger.keys() == [default],
        default: default.id().to_owned(),
        default_label: default.label().to_owned(),
        recording,
        error: error.cloned().or_else(|| {
            shared.then(|| format!("Parley also uses {}. Both apps will dictate.", live.label()))
        }),
    }
}

fn shortcut_view(
    kind: ShortcutKind,
    cfg: &ShortcutConfig,
    recording: bool,
    error: Option<&String>,
) -> ShortcutView {
    let mods = cfg.carbon_modifiers;
    ShortcutView {
        kind,
        title: kind.name(),
        label: cfg.label.clone(),
        key: cfg.key_label().to_owned(),
        shift: mods & CARBON_SHIFT_KEY != 0,
        control: mods & CARBON_CONTROL_KEY != 0,
        option: mods & CARBON_OPTION_KEY != 0,
        command: mods & CARBON_CMD_KEY != 0,
        is_default: cfg.is_default_for(kind),
        default_label: kind.default_config().label,

        recording,
        error: error.cloned(),
    }
}

// MARK: The window's logic

/// What the window can ask for.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum Action {
    /// A settings control: `launchAtLogin`, `autoSend`, `videoExport`, `lowerPlayback`,
    /// `liveAudio`, `liveWords`, `appState`, `captureDictates` (bool), `barPosition`
    /// ("bottom"/"top"), `captureServer` (an http or https address, "" for none),
    /// `playbackLevel` (u8), `microphone` ("default" or a device id), `transcriber`
    /// ("apple"/"hex"/"command"), `hexModel` (an id), `hexLanguage` (a code), `appleLocale`
    /// (a locale id or "auto"), `retention` (a preset id).
    Set {
        key: String,
        value: serde_json::Value,
    },
    /// The recorder for `kind` was clicked.
    RecordShortcut {
        kind: ShortcutKind,
    },
    /// A combination was pressed while recording.
    Shortcut {
        kind: ShortcutKind,
        #[serde(flatten)]
        pressed: Pressed,
    },
    /// Esc, a click elsewhere, or the window losing focus.
    CancelShortcut,
    ResetShortcut {
        kind: ShortcutKind,
    },

    /// The Draw menu: `shift`, `option`, `control` or `command`.
    SetDraw {
        modifier: String,
    },
    /// The Cancel recording menu: `escape` or `f1` … `f12`.
    SetCancel {
        key: String,
    },
    /// The Dictate keys' Reset: the list becomes this one key (`rightOption`, `fn`, `f18`).
    SetDictateKey {
        key: String,
    },
    /// The Dictate keys' ＋ was clicked: listen for the next key.
    RecordDictateKey,
    /// A key went down while the ＋ listens: fn, Right ⌥ and Right ⌃ by their flags-changed
    /// event, any other key by its key press (`kVK_*` code).
    DictateKey {
        #[serde(rename = "keyCode")]
        key_code: u16,
    },
    /// The remove on a Dictate key's cap.
    RemoveDictateKey {
        key: String,
    },
    /// The Dictate press menu: `tap` or `hold`.
    SetDictateMode {
        mode: String,
    },
    /// A permission row's button.
    Grant {
        permission: Permission,
    },
    /// Reopen Parley so a Screen Recording grant takes.
    Reopen,
    ShowCaptures,
    /// "Show Welcome Tour" on About.
    Tour,
    /// Link `parley` into a folder on PATH, or remove that link.
    InstallCli,
    UninstallCli,
    Close,
}

/// What the app does with an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Ask macOS (the system prompt): the first press on a row that was never asked.
    Request(Permission),
    /// Already asked or denied: its System Settings pane.
    OpenSettings(Permission),
    OpenLoginItems,
    ShowCaptures,
    /// The captures folder may have changed size.
    Measure,
    /// The Apple Speech language changed.
    SpeechModel,
    Relaunch,
    Tour,
    Close,
}

/// The outside world the window changes: Parley's hotkeys and the config file.
pub trait Host {
    fn shortcuts(&self) -> Shortcuts;
    /// Registers the keys of every mode at once (Record's and Capture's chords, Dictate's lone
    /// modifier) and takes the keys used while recording, keeping a chord's old combo if macOS
    /// refuses the new one.
    fn set_shortcuts(&mut self, shortcuts: &Shortcuts) -> Result<(), ShortcutKind>;
    fn pause_shortcuts(&mut self, paused: bool);
    fn config_path(&self) -> PathBuf;
    fn set_login_item(&mut self, on: bool) -> anyhow::Result<()>;
    /// Parley's binary and the folders `parley` may be linked into.
    fn command_line(&self) -> crate::command_line::Places;
}

/// The window's own state: what it's recording, what failed, what was asked for.
#[derive(Debug, Default)]
pub struct Panel {
    recording: Option<ShortcutKind>,
    /// The Dictate keys' ＋ is listening for a key.
    recording_dictate: bool,
    error: Option<(Control, String)>,
    /// Why the last `captureServer` was turned down.
    server_error: Option<String>,
    /// Why the last Install or Uninstall failed.
    cli_error: Option<String>,
    requested: BTreeSet<Permission>,
    grants: Option<Grants>,
    captures_size: Option<u64>,
    /// The connected microphones, once listed (`mic::Watch` keeps them fresh).
    inputs: Option<crate::mic::Inputs>,
}

impl Panel {
    #[cfg(test)]
    pub fn recording(&self) -> Option<ShortcutKind> {
        self.recording
    }

    pub fn set_grants(&mut self, grants: Grants) {
        self.grants = Some(grants);
    }

    pub fn set_captures_size(&mut self, bytes: u64) {
        self.captures_size = Some(bytes);
    }

    pub fn set_inputs(&mut self, inputs: crate::mic::Inputs) {
        self.inputs = Some(inputs);
    }

    pub fn on(&mut self, action: Action, host: &mut dyn Host) -> Effect {
        match action {
            Action::Set { key, value } => self.set(&key, &value, host),
            Action::RecordShortcut { kind } => {
                self.error = None;
                // One recorder at a time: this one takes over from the other, and the hotkeys
                // pause only when none was listening. Both sides always run (no `||`).
                let was_chord = self.recording.replace(kind).is_some();
                let was_dictate = std::mem::take(&mut self.recording_dictate);
                let was = was_chord || was_dictate;
                if !was {
                    host.pause_shortcuts(true);
                }
                Effect::None
            }
            Action::RecordDictateKey => {
                self.error = None;
                let was_chord = self.recording.take().is_some();
                let was_dictate = std::mem::replace(&mut self.recording_dictate, true);
                let was = was_chord || was_dictate;
                if !was {
                    host.pause_shortcuts(true);
                }
                Effect::None
            }
            Action::DictateKey { key_code } => {
                if !self.recording_dictate {
                    return Effect::None;
                }
                self.stop_recording(host);
                match TriggerKey::from_key_code(key_code) {
                    Some(key) => {
                        let mut next = host.shortcuts();
                        let keys = next.dictate.keys().iter().copied().chain([key]);
                        next.dictate = KeyTrigger::new(keys, next.dictate.press)
                            .expect("a list with a key");
                        self.apply(Control::Dictate, next, host);
                    }
                    None => {
                        self.error =
                            Some((Control::Dictate, Rejection::NotADictateKey.message()));
                    }
                }
                Effect::None
            }
            Action::RemoveDictateKey { key } => {
                self.stop_recording(host);
                if let Some(key) = TriggerKey::parse(&key) {
                    let mut next = host.shortcuts();
                    let keys = next.dictate.keys().iter().copied().filter(|k| *k != key);
                    match KeyTrigger::new(keys, next.dictate.press) {
                        Some(trigger) => {
                            next.dictate = trigger;
                            self.apply(Control::Dictate, next, host);
                        }
                        None => {
                            self.error =
                                Some((Control::Dictate, Rejection::LastDictateKey.message()));
                        }
                    }
                }
                Effect::None
            }
            Action::CancelShortcut => {
                self.stop_recording(host);
                Effect::None
            }
            Action::Shortcut { kind, pressed } => {
                if self.recording != Some(kind) {
                    return Effect::None;
                }
                self.stop_recording(host);
                let shortcuts = host.shortcuts();
                let control = Control::Shortcut(kind);
                match validate(kind, &pressed, &shortcuts) {
                    Ok(cfg) => self.apply(control, shortcuts.with(kind, cfg), host),
                    Err(rejection) => self.error = Some((control, rejection.message())),
                }
                Effect::None
            }
            Action::ResetShortcut { kind } => {
                self.stop_recording(host);
                let next = host.shortcuts().with(kind, kind.default_config());
                self.apply(Control::Shortcut(kind), next, host);
                Effect::None
            }

            Action::SetDraw { modifier } => {
                self.stop_recording(host);
                if let Some(draw) = DrawModifier::parse(&modifier) {
                    let mut next = host.shortcuts();
                    next.draw = draw;
                    self.apply(Control::Draw, next, host);
                }
                Effect::None
            }
            Action::SetCancel { key } => {
                self.stop_recording(host);
                if let Some(cancel) = CancelKey::parse(&key) {
                    let mut next = host.shortcuts();
                    next.cancel = cancel;
                    self.apply(Control::Cancel, next, host);
                }
                Effect::None
            }
            Action::SetDictateKey { key } => {
                self.stop_recording(host);
                if let Some(key) = TriggerKey::parse(&key) {
                    let mut next = host.shortcuts();
                    next.dictate = KeyTrigger::one(key, next.dictate.press);
                    self.apply(Control::Dictate, next, host);
                }
                Effect::None
            }
            Action::SetDictateMode { mode } => {
                self.stop_recording(host);
                if let Some(press) = PressMode::parse(&mode) {
                    let mut next = host.shortcuts();
                    next.dictate.press = press;
                    self.apply(Control::Dictate, next, host);
                }
                Effect::None
            }
            Action::Grant { permission } => self.grant(permission),
            Action::Reopen => {
                if self.screen_relaunch() {
                    Effect::Relaunch
                } else {
                    Effect::None
                }
            }
            Action::ShowCaptures => Effect::ShowCaptures,
            Action::Tour => Effect::Tour,
            Action::InstallCli => {
                let result = crate::command_line::install(&host.command_line());
                self.note_cli("install", result.map(drop));
                Effect::None
            }
            Action::UninstallCli => {
                let result = crate::command_line::uninstall(&host.command_line());
                self.note_cli("uninstall", result);
                Effect::None
            }
            Action::Close => {
                self.stop_recording(host);
                Effect::Close
            }
        }
    }

    fn note_cli(&mut self, verb: &str, result: anyhow::Result<()>) {
        self.cli_error = result.err().map(|error| {
            crate::capture::parley_log(format!("Command-line tool: {verb}: {error:#}"));
            format!("Couldn't {verb} it: {error}.")
        });
    }

    fn stop_recording(&mut self, host: &mut dyn Host) {
        let was = self.recording.take().is_some() | std::mem::take(&mut self.recording_dictate);
        if was {
            host.pause_shortcuts(false);
        }
    }

    /// Takes `next`, in which only `changed` differs from the current shortcuts, unless it
    /// clashes with another row or macOS refuses it.
    fn apply(&mut self, changed: Control, next: Shortcuts, host: &mut dyn Host) {
        self.error = None;
        // A shortcut dropped at load (`Shortcuts::free_cancel_key`) is still in the config.
        // Picking its row's key again keeps what the row has, and any change that is taken
        // settles every such row, so a later launch can't bring the old one back.
        if host.shortcuts() == next {
            Dropped::settle(&host.config_path(), &next, Some(changed));
            return;
        }
        if let Err(rejection) = check(&next, changed) {
            self.error = Some((changed, rejection.message()));
            return;
        }
        match host.set_shortcuts(&next) {
            Ok(()) => {
                Dropped::settle(&host.config_path(), &next, None);
                if let Err(error) = save_control_in(&host.config_path(), changed, &next) {
                    crate::capture::parley_log(format!("Saving the shortcut failed: {error:#}"));
                }
            }
            Err(refused) => {
                self.error = Some((Control::Shortcut(refused), Rejection::Refused.message()));
            }
        }
    }

    fn set(&mut self, key: &str, value: &serde_json::Value, host: &mut dyn Host) -> Effect {
        let path = host.config_path();
        let write = |key: &str, value: serde_json::Value| {
            if let Err(error) = crate::handoff::set_config_value_in(&path, key, value) {
                crate::capture::parley_log(format!("Saving {key} failed: {error:#}"));
            }
        };
        match (key, value) {
            ("launchAtLogin", serde_json::Value::Bool(on)) => {
                if let Err(error) = host.set_login_item(*on) {
                    crate::capture::parley_log(format!("Launch at login: {error:#}"));
                }
                if *on && login_item() == LoginItem::NeedsApproval {
                    return Effect::OpenLoginItems;
                }
            }
            (
                "autoSend" | "videoExport" | "lowerPlayback" | "liveAudio" | "liveWords"
                | "appState" | "captureDictates",
                serde_json::Value::Bool(on),
            ) => write(key, (*on).into()),
            // The bar reads it each time it shows (`BarPosition::current`); bottom is the
            // default, so it is removed rather than written.
            ("barPosition", serde_json::Value::String(position)) => {
                match crate::native::pill::BarPosition::from_str_opt(position) {
                    Some(crate::native::pill::BarPosition::Top) => write(key, "top".into()),
                    Some(crate::native::pill::BarPosition::Bottom) => {
                        write(key, serde_json::Value::Null);
                    }
                    None => crate::capture::parley_log(format!("Settings: ignoring {key}")),
                }
            }
            // Each Capture press reads it (`features::capture::server_in_use`). "" removes it.
            ("captureServer", serde_json::Value::String(address)) => {
                self.server_error = None;
                if address.trim().is_empty() {
                    write(key, serde_json::Value::Null);
                } else if let Some(address) =
                    crate::features::capture::intake::valid_server(address)
                {
                    write(key, address.into());
                } else {
                    // The address is not logged: it was typed, and may hold anything.
                    crate::capture::parley_log("Settings: ignoring captureServer");
                    self.server_error = Some(
                        "Use an http:// or https:// address, like https://knowledge.lascari.dev."
                            .to_owned(),
                    );
                }
            }
            ("playbackLevel", serde_json::Value::Number(level))
                if level.as_u64().is_some_and(|n| n <= 100) =>
            {
                write(key, value.clone());
            }
            ("microphone", serde_json::Value::String(id)) => {
                let inputs = self.inputs.clone().unwrap_or_default();
                if let Err(error) = crate::mic::save_in(&path, id, &inputs) {
                    crate::capture::parley_log(format!("Saving microphone failed: {error:#}"));
                }
            }
            ("transcriber", serde_json::Value::String(name)) => {
                if let Some(engine) = crate::transcribe::Engine::parse(name) {
                    write("transcriber", engine.name().into());
                }
            }
            ("hexModel", serde_json::Value::String(model)) if !model.trim().is_empty() => {
                // Picking a Hex model is choosing Hex.
                write("hexModel", model.trim().into());
                write("transcriber", "hex".into());
            }
            ("hexLanguage", serde_json::Value::String(language)) => {
                if let Some(language) = crate::hex::language_code(language) {
                    write("hexLanguage", language.into());
                }
            }
            ("appleLocale", serde_json::Value::String(locale)) => {
                let locale = locale.trim();
                if locale.is_empty() || locale.eq_ignore_ascii_case("auto") {
                    write("appleLocale", serde_json::Value::Null);
                    return Effect::SpeechModel;
                }
                if let Some(locale) = crate::speech_model::locale_id(locale) {
                    write("appleLocale", locale.into());
                    return Effect::SpeechModel;
                }
            }
            // An absolute folder from the helper's open panel; "" or null is the built-in one.
            // Captures already made stay where they are.
            ("capturesDir", serde_json::Value::Null) => {
                write(key, serde_json::Value::Null);
                return Effect::Measure;
            }
            ("capturesDir", serde_json::Value::String(dir)) => {
                if dir.trim().is_empty() {
                    write(key, serde_json::Value::Null);
                    return Effect::Measure;
                }
                if crate::handoff::configured_captures_dir(dir).is_some() {
                    write(key, dir.trim().into());
                    return Effect::Measure;
                }
                crate::capture::parley_log(format!("Settings: ignoring capturesDir={dir}"));
            }
            ("retention", serde_json::Value::String(id)) => {
                if let Some(preset) = crate::retention::Preset::ALL
                    .into_iter()
                    .find(|p| preset_id(*p) == id)
                {
                    if let Err(error) = preset.policy().save_to(&path) {
                        crate::capture::parley_log(format!("Saving retention failed: {error:#}"));
                    }
                    return Effect::Measure;
                }
            }
            _ => crate::capture::parley_log(format!("Settings: ignoring {key}={value}")),
        }
        Effect::None
    }

    fn status(&self, permission: Permission) -> Status {
        self.grants
            .as_ref()
            .map_or(Status::NotDetermined, |g| g.status(permission))
    }

    fn screen_relaunch(&self) -> bool {
        self.grants
            .as_ref()
            .is_some_and(|g| g.granted(Permission::ScreenRecording) && g.screen_needs_relaunch)
    }

    /// Like onboarding: the first press asks macOS, later ones (or a denied one) open the
    /// System Settings pane.
    fn grant(&mut self, permission: Permission) -> Effect {
        let status = self.status(permission);
        if status == Status::Granted {
            return Effect::None;
        }
        if self.requested.insert(permission) && status != Status::Denied {
            Effect::Request(permission)
        } else {
            Effect::OpenSettings(permission)
        }
    }

    fn error_for(&self, control: Control) -> Option<&String> {
        self.error
            .as_ref()
            .filter(|(c, _)| *c == control)
            .map(|(_, e)| e)
    }

    pub fn view(&self, host: &dyn Host) -> View {
        let config = crate::handoff::load_config_from(&host.config_path());
        let shortcuts = host.shortcuts();
        // A saved shortcut that was on the cancel key: its row says what became of it.
        let dropped = Shortcuts::dropped_in(&host.config_path());
        let dropped_note = |kind: ShortcutKind| {
            dropped
                .iter()
                .find(|dropped| dropped.kind == kind)
                .map(|dropped| dropped.note(shortcuts.get(kind)))
        };
        let hex = crate::hex::cached_status();
        let engine = config
            .transcriber
            .as_deref()
            .and_then(crate::transcribe::Engine::parse)
            .unwrap_or_default();
        let menu = crate::transcribe::menu_state(engine, hex.as_ref(), config.hex_model.as_deref());
        // Only Apple chosen in the config keeps the shared path off Deepgram.
        let speech = crate::shared::speech::status(engine != crate::transcribe::Engine::Apple);
        let command = crate::command_transcriber::Program::load_from(&host.config_path())
            .ok()
            .map(|program| program.name());
        let policy = crate::retention::Policy::load_from(&host.config_path());
        let login = login_item();
        let order: &[Permission] = &[
            Permission::ScreenRecording,
            Permission::Microphone,
            Permission::Accessibility,
            Permission::Camera,
            Permission::SpeechRecognition,
        ];
        View {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            login: LoginView {
                on: matches!(login, LoginItem::On | LoginItem::NeedsApproval),
                available: login != LoginItem::Unavailable,
                needs_approval: login == LoginItem::NeedsApproval,
            },
            auto_send: config.auto_send.unwrap_or(true),
            bar_position: match config.bar_position_setting() {
                crate::native::pill::BarPosition::Top => "top",
                crate::native::pill::BarPosition::Bottom => "bottom",
            },
            dictate_keys: dictate_keys_view(
                &shortcuts.dictate,
                Variant::current(),
                self.recording_dictate,
                self.error_for(Control::Dictate),
            ),
            dictate_mode: ChoiceView {
                selected: shortcuts.dictate.press.id().to_owned(),
                label: shortcuts.dictate.press.label().to_owned(),
                default: PressMode::default().id().to_owned(),
                default_label: PressMode::default().label().to_owned(),
                options: PressMode::ALL
                    .into_iter()
                    .map(|press| MenuOptionView {
                        id: press.id().to_owned(),
                        title: press.label().to_owned(),
                        enabled: true,
                    })
                    .collect(),
                error: None,
            },
            capture_dictates: config.dictates_after_capture(),
            capture_server: CaptureServerView {
                value: config.capture_server.clone().unwrap_or_default(),
                in_use: crate::features::capture::server_in_use(
                    config.capture_server.as_deref(),
                ),
                error: self.server_error.clone(),
            },
            shortcuts: ShortcutKind::ALL
                .into_iter()
                .map(|kind| {
                    shortcut_view(
                        kind,
                        shortcuts.get(kind),
                        self.recording == Some(kind),
                        self.error_for(Control::Shortcut(kind))
                            .cloned()
                            .or_else(|| dropped_note(kind))
                            .as_ref(),
                    )
                })
                .collect(),
            draw: ChoiceView {
                selected: shortcuts.draw.id().to_owned(),
                label: shortcuts.draw.symbol(),
                default: DrawModifier::default().id().to_owned(),
                default_label: DrawModifier::default().symbol(),
                options: DrawModifier::ALL
                    .into_iter()
                    .map(|m| MenuOptionView {
                        id: m.id().to_owned(),
                        title: m.title(),
                        enabled: true,
                    })
                    .collect(),
                error: self.error_for(Control::Draw).cloned(),
            },
            cancel: ChoiceView {
                selected: shortcuts.cancel.id(),
                label: shortcuts.cancel.label(),
                default: CancelKey::default().id(),
                default_label: CancelKey::default().label(),
                options: CancelKey::all()
                    .map(|key| MenuOptionView {
                        id: key.id(),
                        title: key.label(),
                        enabled: true,
                    })
                    .collect(),
                error: self.error_for(Control::Cancel).cloned(),
            },
            microphone: microphone_view(
                crate::mic::choice_in(&host.config_path()).as_ref(),
                self.inputs.as_ref(),
                self.status(Permission::Microphone) == Status::Granted,
            ),
            live_audio: config.shows_live_audio(),
            live_words: config.shows_live_words(),
            app_state: config.saves_app_state(),
            lower_playback: config.lower_playback.unwrap_or(false),
            playback_level: config.recording_volume(),
            transcriber: TranscriberView {
                engine: match engine {
                    crate::transcribe::Engine::Command if command.is_some() => "command",
                    crate::transcribe::Engine::Deepgram => "deepgram",
                    _ if menu.hex_checked => "hex",
                    _ => "apple",
                },
                hex_title: menu.hex_title,
                hex_enabled: menu.hex_enabled,
                language: crate::handoff::hex_language_from(&config),
                apple_locale: crate::handoff::apple_locale_from(&config)
                    .unwrap_or_else(|| "auto".into()),
                models: menu
                    .models
                    .into_iter()
                    .map(|(id, title, chosen)| ModelView { id, title, chosen })
                    .collect(),
                command,
                in_use: speech.in_use.title(),
                fallback: speech.fallback,
                deepgram_key: crate::shared::speech::key_on_device(),
            },
            video_export: config.video_export.unwrap_or(false),
            retention: RetentionView {
                preset: policy.preset().map(preset_id),
                options: crate::retention::Preset::ALL
                    .into_iter()
                    .map(|p| OptionView {
                        id: preset_id(p),
                        label: p.label(),
                    })
                    .collect(),
                note: retention_note(&policy),
            },
            captures_size: self.captures_size.map(crate::retention::format_bytes),
            captures_dir: CapturesDirView::new(&config),
            permissions: order
                .iter()
                .filter(|p| p.asked(self.grants.as_ref()))
                .map(|&permission| PermissionView {
                    permission,
                    status: self.status(permission),
                    required: permission.required(),
                    requested: self.requested.contains(&permission),
                    relaunch: permission == Permission::ScreenRecording && self.screen_relaunch(),
                })
                .collect(),
            command_line: CommandLineView::new(
                &crate::command_line::state(&host.command_line()),
                self.cli_error.as_deref(),
            ),
            skill_command: SKILL_COMMAND,
        }
    }
}

// MARK: The live window

/// The real hotkeys and config file.
pub struct AppHost<'a> {
    pub telemetry: &'a crate::capture::SharedCaptureTelemetry,
}

impl Host for AppHost<'_> {
    fn shortcuts(&self) -> Shortcuts {
        self.telemetry.controls()
    }

    fn set_shortcuts(&mut self, shortcuts: &Shortcuts) -> Result<(), ShortcutKind> {
        let old = self.telemetry.controls();
        crate::capture::set_shortcuts(self.telemetry, shortcuts.trigger())?;
        // Only a changed chord is registered again, so a Capture chord another app held at
        // launch does not turn down a change of another row.
        if shortcuts.capture != old.capture {
            crate::capture::set_capture_shortcut(&old.capture, &shortcuts.capture)?;
        }
        if shortcuts.dictate != old.dictate {
            crate::capture::set_dictate_trigger(shortcuts.dictate.clone());
        }
        self.telemetry.set_recording_keys(shortcuts);
        Ok(())
    }

    fn pause_shortcuts(&mut self, paused: bool) {
        crate::capture::pause_shortcuts(self.telemetry, paused);
    }

    fn config_path(&self) -> PathBuf {
        crate::handoff::default_config_path()
    }

    fn set_login_item(&mut self, on: bool) -> anyhow::Result<()> {
        set_login_item(on)
    }

    fn command_line(&self) -> crate::command_line::Places {
        crate::command_line::Places::system()
    }
}

/// From the window's helper process and its pollers.
#[derive(Clone, Debug)]
pub enum Event {
    Action(Action),
    Grants(Grants),
    CapturesSize(u64),
    Microphones(crate::mic::Inputs),
    /// Something outside the window may have changed (Hex, the login item): redraw.
    Tick,
    Exited,
}

/// An action as the log says it. A typed address is not logged, only that it came.
fn log_line(action: &Action) -> String {
    match action {
        Action::Set { key, .. } if key == "captureServer" => format!("Set {{ key: {key:?} }}"),
        action => format!("{action:?}"),
    }
}

/// Where the window runs: the SwiftUI helper.
enum Transport {
    Helper {
        child: std::process::Child,
        stdin: Option<std::process::ChildStdin>,
    },
}

/// The open Settings window.
pub struct Session {
    panel: Panel,
    transport: Transport,
    polling: std::sync::Arc<std::sync::atomic::AtomicBool>,
    events: std::sync::Arc<dyn Fn(Event) + Send + Sync>,
    last_view: String,
    _microphones: crate::mic::Watch,
}

impl Session {
    pub fn open(
        pane: Option<Pane>,
        grants: Option<Grants>,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        use std::sync::atomic::{AtomicBool, Ordering};

        let events: std::sync::Arc<dyn Fn(Event) + Send + Sync> = std::sync::Arc::new(events);
        let transport = Self::spawn_helper(pane, std::sync::Arc::clone(&events))?;

        let polling = std::sync::Arc::new(AtomicBool::new(true));
        let alive = std::sync::Arc::clone(&polling);
        let poll = std::sync::Arc::clone(&events);
        std::thread::spawn(move || {
            let mut n = 0_u32;
            while alive.load(Ordering::Acquire) {
                // Hex and the size on open (`hex::watch` keeps Hex fresh) and every 30 s; the
                // grants and the login item every second.
                if n % 30 == 0 {
                    crate::hex::refresh_in_background();
                    let size =
                        crate::retention::captures_size(&crate::handoff::default_captures_dir());
                    poll(Event::CapturesSize(size));
                }
                if let Some(grants) = crate::onboarding::read_grants()
                    && alive.load(Ordering::Acquire)
                {
                    poll(Event::Grants(grants));
                } else {
                    poll(Event::Tick);
                }
                n += 1;
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });

        let list = std::sync::Arc::clone(&events);
        let microphones =
            crate::mic::Watch::start(move || list(Event::Microphones(crate::mic::inputs())));

        let mut panel = Panel::default();
        if let Some(grants) = grants {
            panel.set_grants(grants);
        }
        Ok(Self {
            panel,
            transport,
            polling,
            events,
            last_view: String::new(),
            _microphones: microphones,
        })
    }

    /// `parley-helper settings`, reading its actions off stdout.
    fn spawn_helper(
        pane: Option<Pane>,
        events: std::sync::Arc<dyn Fn(Event) + Send + Sync>,
    ) -> anyhow::Result<Transport> {
        use std::io::BufRead;
        use std::process::{Command, Stdio};

        let mut command = Command::new(crate::helper::path()?);
        command.arg("settings");
        if let Some(serde_json::Value::String(pane)) = pane.map(serde_json::to_value).transpose()? {
            command.args(["--pane", &pane]);
        }
        let dev_icon = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/AppIcon-1024.png");
        if Path::new(dev_icon).is_file() {
            command.args(["--icon", dev_icon]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();

        std::thread::spawn(move || {
            if let Some(stdout) = stdout {
                for line in std::io::BufReader::new(stdout)
                    .lines()
                    .map_while(Result::ok)
                {
                    match serde_json::from_str::<Action>(&line) {
                        Ok(action) => events(Event::Action(action)),
                        Err(error) => {
                            crate::capture::parley_log(format!("settings: {error}: {line}"))
                        }
                    }
                }
            }
            events(Event::Exited);
        });
        Ok(Transport::Helper { child, stdin })
    }

    /// Feeds an event in, redraws, and returns what the app must do (`Relaunch`, `Tour`,
    /// `Close`); the rest is done here.
    pub fn event(&mut self, event: Event, host: &mut dyn Host) -> Effect {
        let effect = match event {
            Event::Action(action) => {
                crate::capture::parley_log(format!("settings: {}", log_line(&action)));
                self.panel.on(action, host)
            }
            Event::Grants(grants) => {
                self.panel.set_grants(grants);
                Effect::None
            }
            Event::CapturesSize(bytes) => {
                self.panel.set_captures_size(bytes);
                Effect::None
            }
            Event::Microphones(inputs) => {
                self.panel.set_inputs(inputs);
                Effect::None
            }
            Event::Tick => Effect::None,
            Event::Exited => {
                self.panel.on(Action::Close, host);
                return Effect::Close;
            }
        };
        let result = match effect {
            // Attributed to whichever process asks, so Parley itself asks.
            Effect::Request(Permission::ScreenRecording) => {
                crate::capture::request_screen_capture();
                Effect::None
            }
            Effect::Request(permission) => {
                self.send(&serde_json::json!({"type": "request", "permission": permission}));
                Effect::None
            }
            Effect::OpenSettings(permission) => {
                self.send(&serde_json::json!({"type": "open-settings", "permission": permission}));
                Effect::None
            }
            Effect::OpenLoginItems => {
                open_login_items_settings();
                Effect::None
            }
            Effect::ShowCaptures => {
                let dir = crate::handoff::default_captures_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = crate::handoff::open_path(&dir);
                Effect::None
            }
            Effect::Measure => {
                crate::retention::nudge();
                let events = std::sync::Arc::clone(&self.events);
                std::thread::spawn(move || {
                    let size =
                        crate::retention::captures_size(&crate::handoff::default_captures_dir());
                    events(Event::CapturesSize(size));
                });
                Effect::None
            }
            Effect::SpeechModel => {
                crate::speech_model::restart();
                Effect::None
            }
            other => other,
        };
        self.sync(host);
        result
    }

    pub fn show(&mut self, pane: Option<Pane>) {
        self.send(&serde_json::json!({"type": "show", "pane": pane}));
    }

    pub fn sync(&mut self, host: &dyn Host) {
        let mut view = serde_json::to_value(self.panel.view(host)).unwrap_or_default();
        view["type"] = "state".into();
        // Switched from Hex to Apple Speech: get its model now, not at the first capture.
        let speech = crate::speech_model::current();
        // Deepgram falls back to Apple Speech, so it needs the model too.
        if (view["transcriber"]["engine"] == "apple" || view["transcriber"]["engine"] == "deepgram")
            && speech.state == crate::speech_model::State::Unknown
        {
            crate::speech_model::ensure();
        }
        view["transcriber"]["speech"] = serde_json::to_value(speech).unwrap_or_default();
        let text = view.to_string();
        if text != self.last_view {
            self.send(&view);
            self.last_view = text;
        }
    }

    fn send(&mut self, message: &serde_json::Value) {
        use std::io::Write;
        match &mut self.transport {
            Transport::Helper { stdin, .. } => {
                if let Some(pipe) = stdin.as_mut()
                    && writeln!(pipe, "{message}")
                        .and_then(|()| pipe.flush())
                        .is_err()
                {
                    *stdin = None;
                }
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.polling
            .store(false, std::sync::atomic::Ordering::Release);
        self.send(&serde_json::json!({"type": "close"}));
        match &mut self.transport {
            Transport::Helper { child, stdin } => {
                *stdin = None;
                let _ = child.wait();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Key codes: macOS `kVK_*` (ANSI).
    const R: u32 = 15;
    const V: u32 = 9;
    const F1: u32 = 122;
    const F5: u32 = 96;
    const ESC: u32 = 53;
    const SPACE: u32 = 49;
    const SLASH: u32 = 44;
    const OPT_SHIFT: u32 = CARBON_OPTION_KEY | CARBON_SHIFT_KEY;
    const CTRL_OPT: u32 = CARBON_CONTROL_KEY | CARBON_OPTION_KEY;

    /// A shortcut's label on this platform: `⌃⌥R` on macOS, `Ctrl+Alt+R` on Windows.
    fn label(modifiers: u32, key: &str) -> String {
        crate::capture::shortcut_label(modifiers, key)
    }

    struct Fake {
        shortcuts: Shortcuts,
        path: PathBuf,
        paused: Vec<bool>,
        refuse: Option<String>,
        cli: crate::command_line::Places,
    }

    impl Host for Fake {
        fn shortcuts(&self) -> Shortcuts {
            self.shortcuts.clone()
        }
        fn set_shortcuts(&mut self, shortcuts: &Shortcuts) -> Result<(), ShortcutKind> {
            for kind in ShortcutKind::ALL {
                if self.refuse.as_deref() == Some(shortcuts.get(kind).label.as_str()) {
                    return Err(kind);
                }
            }
            self.shortcuts = shortcuts.clone();
            Ok(())
        }
        fn pause_shortcuts(&mut self, paused: bool) {
            self.paused.push(paused);
        }
        fn config_path(&self) -> PathBuf {
            self.path.clone()
        }
        fn set_login_item(&mut self, _on: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn command_line(&self) -> crate::command_line::Places {
            self.cli.clone()
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "parley-settings-{name}-{}-{}",
                std::process::id(),
                crate::now_epoch_ms()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn pressed(key_code: u32, modifiers: u32, key: &str) -> Pressed {
        Pressed {
            key_code,
            modifiers,
            key: key.to_owned(),
            reserved: false,
        }
    }

    fn fake(dir: &TempDir) -> Fake {
        Fake {
            shortcuts: Shortcuts::default(),
            path: dir.0.join("config.json"),
            paused: Vec::new(),
            refuse: None,
            cli: crate::command_line::Places {
                target: None,
                install: vec![dir.0.join("bin")],
                also: Vec::new(),
            },
        }
    }

    #[test]
    fn a_shortcut_needs_a_real_modifier_and_a_free_key() {
        let current = Shortcuts::default();
        let ok = validate(ShortcutKind::Record, &pressed(R, CTRL_OPT, "r"), &current).unwrap();
        assert_eq!(ok.label, label(CTRL_OPT, "R"));
        assert_eq!(ok.key_label(), "R");
        // Labels follow the platform's order whatever order the bits come in.
        let ok = validate(
            ShortcutKind::Record,
            &pressed(
                R,
                CARBON_CMD_KEY | CARBON_SHIFT_KEY | CARBON_CONTROL_KEY | CARBON_OPTION_KEY,
                "r",
            ),
            &current,
        )
        .unwrap();
        assert_eq!(ok.label, "⌃⌥⇧⌘R");
        let no = |p: Pressed| validate(ShortcutKind::Record, &p, &current).unwrap_err();
        assert_eq!(no(pressed(R, 0, "r")), Rejection::NoModifier);
        assert_eq!(no(pressed(R, CARBON_SHIFT_KEY, "r")), Rejection::NoModifier);
        // A function key may stand alone.
        assert_eq!(
            validate(ShortcutKind::Record, &pressed(F5, 0, ""), &current)
                .unwrap()
                .label,
            "F5"
        );
        assert_eq!(
            no(pressed(ESC, CARBON_OPTION_KEY, "\u{1b}")),
            Rejection::UnsupportedKey
        );
        let mut system = pressed(R, CTRL_OPT, "r");
        system.reserved = true;
        assert_eq!(no(system), Rejection::Reserved(label(CTRL_OPT, "R")));
        // Parley's other shortcut.
        let mut taken = current.clone();
        taken.undo = ShortcutConfig {
            key_code: V,
            carbon_modifiers: OPT_SHIFT,
            label: label(OPT_SHIFT, "V"),
        };
        assert_eq!(
            validate(ShortcutKind::Record, &pressed(V, OPT_SHIFT, "v"), &taken).unwrap_err(),
            Rejection::Taken {
                label: label(OPT_SHIFT, "V"),
                by: Control::Shortcut(ShortcutKind::Undo)
            }
        );
    }

    #[test]
    fn apps_and_macos_keep_their_shortcuts() {
        let current = Shortcuts::default();
        let no = |p: Pressed| validate(ShortcutKind::Record, &p, &current).unwrap_err();
        // ⌘ and one key belongs to apps; macOS's own combinations are refused.
        assert_eq!(
            no(pressed(R, CARBON_CMD_KEY, "r")),
            Rejection::Reserved("⌘R".into())
        );
        assert_eq!(
            no(pressed(R, CARBON_CMD_KEY, "r")).message(),
            "Apps use ⌘R. Add ⌥ or ⌃."
        );
        assert_eq!(
            no(pressed(21, CARBON_CMD_KEY | CARBON_SHIFT_KEY, "4")),
            Rejection::Reserved("⇧⌘4".into())
        );
        assert_eq!(
            no(pressed(SPACE, CARBON_CONTROL_KEY, " ")).message(),
            "macOS uses ⌃Space."
        );
        assert_eq!(
            Rejection::NoModifier.message(),
            "Hold ⌘, ⌥ or ⌃ with the key."
        );
    }

    #[test]
    fn keys_are_named_for_the_layout_in_use() {
        assert_eq!(
            key_label(41, "s").as_deref(),
            Some("S"),
            "the typed letter names the key (Dvorak S sits on ANSI ;)"
        );
        assert_eq!(key_label(SPACE, " ").as_deref(), Some("Space"));
        assert_eq!(key_label(F1, "").as_deref(), Some("F1"));
        assert_eq!(key_label(SLASH, "/").as_deref(), Some("/"));
        assert_eq!(key_label(ESC, "\u{1b}"), None);
        assert_eq!(key_label(0, ""), None);
    }

    #[test]
    fn shortcuts_round_trip_through_the_config_keeping_other_keys_and_0600() {
        let dir = TempDir::new("round-trip");
        let path = dir.0.join("config.json");
        let legacy = dir.0.join("legacy.json");
        std::fs::write(&path, r#"{"ingestToken":"secret","autoSend":false}"#).unwrap();
        assert_eq!(
            Shortcuts::load_from(&path, &legacy),
            (Shortcuts::default(), false)
        );
        let custom = ShortcutConfig {
            key_code: R,
            carbon_modifiers: CARBON_CONTROL_KEY | CARBON_OPTION_KEY,
            label: "⌃⌥R".into(),
        };
        save_shortcut_in(&path, ShortcutKind::Record, &custom).unwrap();
        let (loaded, _) = Shortcuts::load_from(&path, &legacy);
        assert_eq!(loaded.record, custom);
        assert_eq!(loaded.undo, ShortcutConfig::default_undo());
        let config = crate::shared::settings::read_config(&path);
        assert_eq!(config["ingestToken"], "secret");
        assert_eq!(config["autoSend"], false);
        assert_eq!(config["shortcuts"]["record"]["label"], "⌃⌥R");
        assert!(
            config["shortcuts"].get("undo").is_none(),
            "defaults aren't written"
        );
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Back to the default removes it.
        save_shortcut_in(
            &path,
            ShortcutKind::Record,
            &ShortcutConfig::default_record(),
        )
        .unwrap();
        assert!(crate::shared::settings::read_config(&path)["shortcuts"].get("record").is_none());
        assert_eq!(crate::shared::settings::read_config(&path)["ingestToken"], "secret");
    }

    #[test]
    fn a_custom_shortcut_from_0_3_moves_across_once() {
        let dir = TempDir::new("legacy");
        let path = dir.0.join("config.json");
        let legacy = dir.0.join("legacy.json");
        // 0.3.x wrote its default too: that stays the default (on the active layout's S).
        std::fs::write(
            &legacy,
            r#"{"key_code":41,"carbon_modifiers":2560,"label":"⌥⇧S"}"#,
        )
        .unwrap();
        assert_eq!(
            Shortcuts::load_from(&path, &legacy),
            (Shortcuts::default(), false)
        );
        std::fs::write(
            &legacy,
            r#"{"key_code":15,"carbon_modifiers":6144,"label":"⌃⌥R"}"#,
        )
        .unwrap();
        let (loaded, migrate) = Shortcuts::load_from(&path, &legacy);
        assert!(migrate);
        assert_eq!(loaded.record.label, "⌃⌥R");
        // Once the new config has shortcuts, the old file is ignored.
        save_shortcut_in(
            &path,
            ShortcutKind::Record,
            &ShortcutConfig::default_record(),
        )
        .unwrap();
        assert_eq!(
            Shortcuts::load_from(&path, &legacy),
            (Shortcuts::default(), false)
        );
    }

    #[test]
    fn recording_pauses_the_hotkeys_and_a_good_combo_is_saved() {
        let dir = TempDir::new("record");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        panel.on(
            Action::RecordShortcut {
                kind: ShortcutKind::Record,
            },
            &mut host,
        );
        assert_eq!(panel.recording(), Some(ShortcutKind::Record));
        assert_eq!(host.paused, [true]);
        // A key for the other recorder does nothing.
        panel.on(
            Action::Shortcut {
                kind: ShortcutKind::Undo,
                pressed: pressed(R, CARBON_CONTROL_KEY | CARBON_OPTION_KEY, "r"),
            },
            &mut host,
        );
        assert_eq!(host.shortcuts, Shortcuts::default());
        panel.on(
            Action::Shortcut {
                kind: ShortcutKind::Record,
                pressed: pressed(R, CARBON_CONTROL_KEY | CARBON_OPTION_KEY, "r"),
            },
            &mut host,
        );
        assert_eq!(host.paused, [true, false]);
        assert_eq!(panel.recording(), None);
        assert_eq!(host.shortcuts.record.label, label(CTRL_OPT, "R"));
        assert_eq!(
            crate::shared::settings::read_config(&host.path)["shortcuts"]["record"]["label"],
            label(CTRL_OPT, "R")
        );
        let view = panel.view(&host);
        let record = &view.shortcuts[0];
        assert_eq!(
            (
                record.key.as_str(),
                record.control,
                record.option,
                record.shift
            ),
            ("R", true, true, false)
        );
        assert!(!record.is_default && record.error.is_none());
        // Reset puts the default back and removes it from the config.
        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Record,
            },
            &mut host,
        );
        assert!(host.shortcuts.record.is_default_for(ShortcutKind::Record));
        assert!(crate::shared::settings::read_config(&host.path)["shortcuts"].get("record").is_none());
    }

    #[test]
    fn a_bad_or_refused_combo_keeps_the_old_one_and_says_why() {
        let dir = TempDir::new("refused");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let press = |panel: &mut Panel, host: &mut Fake, p: Pressed| {
            panel.on(
                Action::RecordShortcut {
                    kind: ShortcutKind::Undo,
                },
                host,
            );
            panel.on(
                Action::Shortcut {
                    kind: ShortcutKind::Undo,
                    pressed: p,
                },
                host,
            );
        };
        press(&mut panel, &mut host, pressed(R, 0, "r"));
        assert_eq!(host.shortcuts, Shortcuts::default());
        assert_eq!(
            panel.view(&host).shortcuts[1].error,
            Some(Rejection::NoModifier.message())
        );
        host.refuse = Some(label(CTRL_OPT, "R"));
        press(
            &mut panel,
            &mut host,
            pressed(R, CARBON_CONTROL_KEY | CARBON_OPTION_KEY, "r"),
        );
        assert_eq!(host.shortcuts, Shortcuts::default());
        assert_eq!(
            panel.view(&host).shortcuts[1].error.as_deref(),
            Some("Another app has this shortcut.")
        );
        assert!(!dir.0.join("config.json").exists(), "nothing saved");
        // Esc cancels and resumes the hotkeys; the old message goes when recording starts again.
        panel.on(
            Action::RecordShortcut {
                kind: ShortcutKind::Undo,
            },
            &mut host,
        );
        assert!(panel.view(&host).shortcuts[1].error.is_none());
        panel.on(Action::CancelShortcut, &mut host);
        assert_eq!(host.paused.last(), Some(&false));
        assert_eq!(panel.recording(), None);
        // Closing the window while recording resumes them too.
        panel.on(
            Action::RecordShortcut {
                kind: ShortcutKind::Record,
            },
            &mut host,
        );
        assert_eq!(panel.on(Action::Close, &mut host), Effect::Close);
        assert_eq!(host.paused.last(), Some(&false));
    }

    #[test]
    fn delete_while_recording_never_turns_a_shortcut_off_and_a_legacy_paste_key_is_ignored() {
        let dir = TempDir::new("clear-delete");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let delete = 51;
        for kind in ShortcutKind::ALL {
            act(&mut panel, &mut host, kind, pressed(delete, 0, ""));
            assert_eq!(host.shortcuts, Shortcuts::default());
            assert_eq!(
                error(&panel, &host, Control::Shortcut(kind)),
                Some(Rejection::NoModifier.message())
            );
        }
        assert!(!host.path.exists(), "nothing saved");
        let off = ShortcutConfig {
            key_code: u32::MAX,
            carbon_modifiers: 0,
            label: String::new(),
        };
        assert!(save_shortcut_in(&host.path, ShortcutKind::Record, &off).is_err());
        // A `null` record shortcut written by hand is read as the default.
        std::fs::write(&host.path, r#"{"shortcuts":{"record":null}}"#).unwrap();
        let (loaded, _) = Shortcuts::load_from(&host.path, &dir.0.join("legacy.json"));
        assert_eq!(loaded, Shortcuts::default());

        // The removed paste shortcut's key, as older versions saved it (a combo or `null`), is
        // ignored, and saving another shortcut keeps it and the rest of the config.
        for paste in [
            serde_json::json!({"keyCode": 9, "modifiers": 2560, "label": "⌥⇧V"}),
            serde_json::Value::Null,
        ] {
            let config = serde_json::json!({"ingestToken": "secret", "shortcuts": {"paste": paste}});
            std::fs::write(&host.path, config.to_string()).unwrap();
            let (loaded, _) = Shortcuts::load_from(&host.path, &dir.0.join("legacy.json"));
            assert_eq!(loaded, Shortcuts::default());
            assert!(Shortcuts::dropped_in(&host.path).is_empty());
            act(
                &mut panel,
                &mut host,
                ShortcutKind::Record,
                pressed(R, CARBON_CONTROL_KEY | CARBON_OPTION_KEY, "r"),
            );
            assert_eq!(host.shortcuts.record.label, label(CTRL_OPT, "R"));
            let saved = crate::shared::settings::read_config(&host.path);
            assert_eq!(saved["ingestToken"], "secret");
            assert_eq!(saved["shortcuts"]["paste"], paste);
            panel.on(
                Action::ResetShortcut {
                    kind: ShortcutKind::Record,
                },
                &mut host,
            );
        }
        assert_eq!(panel.recording(), None);
        assert_eq!(host.paused.last(), Some(&false));
    }

    #[test]
    fn toggles_and_popups_write_their_keys() {
        let dir = TempDir::new("set");
        let mut host = fake(&dir);
        std::fs::write(&host.path, r#"{"ingestToken":"secret"}"#).unwrap();
        let mut panel = Panel::default();
        let set = |panel: &mut Panel, host: &mut Fake, key: &str, value: serde_json::Value| {
            panel.on(
                Action::Set {
                    key: key.into(),
                    value,
                },
                host,
            )
        };
        assert!(panel.view(&host).auto_send);
        assert!(!panel.view(&host).lower_playback);
        assert_eq!(panel.view(&host).playback_level, 20);
        set(&mut panel, &mut host, "lowerPlayback", true.into());
        set(&mut panel, &mut host, "playbackLevel", 35.into());
        set(&mut panel, &mut host, "playbackLevel", 101.into());
        set(&mut panel, &mut host, "playbackLevel", (-1).into());
        set(&mut panel, &mut host, "playbackLevel", 0.5.into());
        assert!(Panel::default().view(&host).lower_playback);
        assert_eq!(Panel::default().view(&host).playback_level, 35);
        assert!(panel.view(&host).live_audio);
        assert!(!panel.view(&host).live_words);
        set(&mut panel, &mut host, "liveAudio", false.into());
        assert!(!Panel::default().view(&host).live_audio);
        set(&mut panel, &mut host, "liveAudio", "yes".into());
        assert!(!Panel::default().view(&host).live_audio);
        set(&mut panel, &mut host, "liveAudio", true.into());
        assert!(Panel::default().view(&host).live_audio);
        set(&mut panel, &mut host, "liveWords", true.into());
        assert!(Panel::default().view(&host).live_words);
        set(&mut panel, &mut host, "liveWords", "yes".into());
        assert!(Panel::default().view(&host).live_words);
        set(&mut panel, &mut host, "liveWords", false.into());
        assert!(!Panel::default().view(&host).live_words);
        assert!(!panel.view(&host).app_state, "Save app state starts off");
        set(&mut panel, &mut host, "appState", false.into());
        assert!(!Panel::default().view(&host).app_state);
        set(&mut panel, &mut host, "appState", "yes".into());
        assert!(!Panel::default().view(&host).app_state);
        set(&mut panel, &mut host, "appState", true.into());
        assert!(Panel::default().view(&host).app_state);
        set(&mut panel, &mut host, "autoSend", false.into());
        set(&mut panel, &mut host, "videoExport", true.into());
        set(&mut panel, &mut host, "transcriber", "hex".into());
        assert_eq!(
            set(&mut panel, &mut host, "retention", "month".into()),
            Effect::Measure
        );
        set(&mut panel, &mut host, "transcriber", "nonsense".into());
        let view = panel.view(&host);
        assert!(!view.auto_send && view.video_export);
        assert_eq!(view.retention.preset, Some("month"));
        assert_eq!(
            view.retention.note,
            format!(
                "Video and audio go to the {} after 30 days, the rest of each capture after 90 days.",
                "Trash"
            )
        );
        let config = crate::shared::settings::read_config(&host.path);
        assert_eq!(config["transcriber"], "hex");
        assert_eq!(config["ingestToken"], "secret");
        set(&mut panel, &mut host, "hexModel", "parakeet".into());
        assert_eq!(crate::shared::settings::read_config(&host.path)["hexModel"], "parakeet");
        assert_eq!(panel.view(&host).transcriber.language, "en");
        set(&mut panel, &mut host, "hexLanguage", " NL ".into());
        assert_eq!(panel.view(&host).transcriber.language, "nl");
        set(
            &mut panel,
            &mut host,
            "hexLanguage",
            "nl&language=en".into(),
        );
        assert_eq!(crate::shared::settings::read_config(&host.path)["hexLanguage"], "nl");
        set(&mut panel, &mut host, "hexLanguage", "auto".into());
        assert_eq!(panel.view(&host).transcriber.language, "auto");
        set(&mut panel, &mut host, "hexLanguage", "".into());
        assert_eq!(panel.view(&host).transcriber.language, "en");
        assert_eq!(panel.view(&host).transcriber.apple_locale, "auto");
        assert_eq!(
            set(&mut panel, &mut host, "appleLocale", "zh-TW".into()),
            Effect::SpeechModel
        );
        assert_eq!(crate::shared::settings::read_config(&host.path)["appleLocale"], "zh-TW");
        assert_eq!(panel.view(&host).transcriber.apple_locale, "zh-TW");
        assert_eq!(
            set(
                &mut panel,
                &mut host,
                "appleLocale",
                "zh-TW --install".into()
            ),
            Effect::None
        );
        assert_eq!(crate::shared::settings::read_config(&host.path)["appleLocale"], "zh-TW");
        assert_eq!(
            set(&mut panel, &mut host, "appleLocale", "auto".into()),
            Effect::SpeechModel
        );
        assert!(crate::shared::settings::read_config(&host.path).get("appleLocale").is_none());
        assert_eq!(panel.view(&host).transcriber.apple_locale, "auto");
        set(&mut panel, &mut host, "retention", "forever".into());
        // "Forever" says it all; no caption.
        assert_eq!(panel.view(&host).retention.note, "");
    }

    #[test]
    fn the_captures_folder_can_be_chosen_and_reset() {
        let dir = TempDir::new("captures-dir");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let set = |panel: &mut Panel, host: &mut Fake, value: serde_json::Value| {
            panel.on(
                Action::Set {
                    key: "capturesDir".into(),
                    value,
                },
                host,
            )
        };
        let chosen = dir.0.join("My Captures").display().to_string();

        assert_eq!(
            set(&mut panel, &mut host, chosen.clone().into()),
            Effect::Measure
        );
        assert_eq!(crate::shared::settings::read_config(&host.path)["capturesDir"], chosen.as_str());
        // A relative folder is turned down and the chosen one kept.
        assert_eq!(set(&mut panel, &mut host, "captures".into()), Effect::None);
        assert_eq!(crate::shared::settings::read_config(&host.path)["capturesDir"], chosen.as_str());

        let view = panel.view(&host).captures_dir;
        assert!(view.custom);
        assert_eq!(
            view.path,
            crate::command_line::tilde(&dir.0.join("My Captures"))
        );

        assert_eq!(set(&mut panel, &mut host, "".into()), Effect::Measure);
        assert!(crate::shared::settings::read_config(&host.path).get("capturesDir").is_none());
        let view = panel.view(&host).captures_dir;
        assert!(!view.custom);
        assert_eq!(
            view.path,
            crate::command_line::tilde(&crate::handoff::builtin_captures_dir())
        );
    }

    #[test]
    fn the_microphone_popup_follows_what_is_plugged_in() {
        use crate::mic::{Input, Inputs};
        let dir = TempDir::new("mic");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let built_in = Input {
            id: "BuiltInMicrophoneDevice".into(),
            name: "MacBook Pro Microphone".into(),
        };
        let shure = Input {
            id: "usb-1".into(),
            name: "Shure MV7".into(),
        };
        let both = Inputs {
            devices: vec![built_in.clone(), shure.clone()],
            default: Some(built_in.id.clone()),
        };
        let pick = |panel: &mut Panel, host: &mut Fake, id: &str| {
            panel.on(
                Action::Set {
                    key: "microphone".into(),
                    value: id.into(),
                },
                host,
            )
        };

        let mic = panel.view(&host).microphone;
        assert_eq!(
            (mic.selected.as_str(), mic.value.as_str()),
            ("default", "System default")
        );
        assert_eq!((mic.note, mic.meter), (None, None), "nothing listed yet");

        panel.set_inputs(both.clone());
        let mic = panel.view(&host).microphone;
        let titles: Vec<_> = mic.options.iter().map(|o| o.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "System default (MacBook Pro Microphone)",
                "",
                "MacBook Pro Microphone",
                "Shure MV7"
            ]
        );
        assert_eq!(mic.options[1].id, "-");
        assert_eq!(mic.meter, None, "no level before Microphone is allowed");

        let mut grants = Grants::default();
        grants
            .statuses
            .insert(Permission::Microphone, Status::Granted);
        panel.set_grants(grants);
        assert_eq!(
            panel.view(&host).microphone.meter.as_deref(),
            Some("BuiltInMicrophoneDevice")
        );

        pick(&mut panel, &mut host, "usb-1");
        assert_eq!(
            crate::shared::settings::read_config(&host.path)["microphone"],
            serde_json::json!({"id": "usb-1", "name": "Shure MV7"})
        );
        let mic = panel.view(&host).microphone;
        assert_eq!(
            (mic.selected.as_str(), mic.value.as_str()),
            ("usb-1", "Shure MV7")
        );
        assert_eq!(mic.meter.as_deref(), Some("usb-1"));

        // Unplugged: still chosen, said once in the caption, and the default stands in.
        panel.set_inputs(Inputs {
            devices: vec![built_in.clone()],
            default: Some(built_in.id.clone()),
        });
        let mic = panel.view(&host).microphone;
        assert_eq!(mic.value, "Shure MV7");
        assert_eq!(
            mic.note.as_deref(),
            Some("Shure MV7 isn't connected. Using MacBook Pro Microphone.")
        );
        let last = mic.options.last().unwrap();
        assert_eq!(
            (last.id.as_str(), last.title.as_str(), last.enabled),
            ("usb-1", "Shure MV7 (not connected)", false)
        );
        assert_eq!(mic.meter.as_deref(), Some("BuiltInMicrophoneDevice"));

        panel.set_inputs(both);
        assert_eq!(panel.view(&host).microphone.note, None, "back again");
        pick(&mut panel, &mut host, "default");
        assert_eq!(crate::shared::settings::read_config(&host.path).get("microphone"), None);
        assert_eq!(panel.view(&host).microphone.selected, "default");
    }

    #[test]
    fn command_shows_only_while_it_is_configured() {
        let dir = TempDir::new("command");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        std::fs::write(&host.path, r#"{"transcriber":"command"}"#).unwrap();
        let view = panel.view(&host).transcriber;
        assert_eq!((view.engine, view.command), ("apple", None));

        std::fs::write(
            &host.path,
            r#"{"transcriber":"apple","transcribeCommand":["/opt/stt/whisper-parley","{audio}"]}"#,
        )
        .unwrap();
        let view = panel.view(&host).transcriber;
        assert_eq!(view.engine, "apple");
        assert_eq!(view.command.as_deref(), Some("whisper-parley"));

        panel.on(
            Action::Set {
                key: "transcriber".into(),
                value: "command".into(),
            },
            &mut host,
        );
        assert_eq!(crate::shared::settings::read_config(&host.path)["transcriber"], "command");
        assert_eq!(panel.view(&host).transcriber.engine, "command");
    }

    #[test]
    fn transcribe_engine_is_deepgram_by_default_on_macos_and_can_be_picked() {
        let dir = TempDir::new("deepgram");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        std::fs::write(&host.path, "{}").unwrap();
        assert_eq!(panel.view(&host).transcriber.engine, "deepgram");
        panel.on(
            Action::Set {
                key: "transcriber".into(),
                value: "apple".into(),
            },
            &mut host,
        );
        let view = panel.view(&host).transcriber;
        assert_eq!(
            (view.engine, view.in_use, view.fallback),
            ("apple", "Apple Speech", None)
        );
        panel.on(
            Action::Set {
                key: "transcriber".into(),
                value: "deepgram".into(),
            },
            &mut host,
        );
        assert_eq!(crate::shared::settings::read_config(&host.path)["transcriber"], "deepgram");
        assert_eq!(panel.view(&host).transcriber.engine, "deepgram");
    }

    #[test]
    fn permission_rows_ask_once_then_open_settings() {
        let dir = TempDir::new("grant");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let mut grants = Grants::default();
        grants
            .statuses
            .insert(Permission::Microphone, Status::Granted);
        grants.statuses.insert(Permission::Camera, Status::Denied);
        panel.set_grants(grants.clone());
        let grant = |panel: &mut Panel, host: &mut Fake, permission| {
            panel.on(Action::Grant { permission }, host)
        };
        assert_eq!(
            grant(&mut panel, &mut host, Permission::Microphone),
            Effect::None
        );
        assert_eq!(
            grant(&mut panel, &mut host, Permission::Accessibility),
            Effect::Request(Permission::Accessibility)
        );
        assert_eq!(
            grant(&mut panel, &mut host, Permission::Accessibility),
            Effect::OpenSettings(Permission::Accessibility)
        );
        assert_eq!(
            grant(&mut panel, &mut host, Permission::Camera),
            Effect::OpenSettings(Permission::Camera)
        );
        let view = panel.view(&host);
        let order: Vec<_> = view.permissions.iter().map(|p| p.permission).collect();
        assert_eq!(
            order,
            [
                Permission::ScreenRecording,
                Permission::Microphone,
                Permission::Accessibility,
                Permission::Camera
            ],
            "no Input Monitoring"
        );
        assert!(view.permissions[..3].iter().all(|p| p.required));
        assert!(!view.permissions[3].required);
        // Screen Recording granted but not yet usable: Reopen relaunches.
        assert_eq!(panel.on(Action::Reopen, &mut host), Effect::None);
        grants
            .statuses
            .insert(Permission::ScreenRecording, Status::Granted);
        grants.screen_needs_relaunch = true;
        panel.set_grants(grants);
        assert!(panel.view(&host).permissions[0].relaunch);
        assert_eq!(panel.on(Action::Reopen, &mut host), Effect::Relaunch);
    }

    #[test]
    fn helper_lines_parse_into_actions() {
        let parse = |line: &str| serde_json::from_str::<Action>(line).unwrap();
        assert_eq!(
            parse(
                r#"{"action":"shortcut","kind":"undo","keyCode":15,"modifiers":6144,"key":"r","reserved":false}"#
            ),
            Action::Shortcut {
                kind: ShortcutKind::Undo,
                pressed: pressed(15, CARBON_CONTROL_KEY | CARBON_OPTION_KEY, "r")
            }
        );
        assert_eq!(
            parse(r#"{"action":"set","key":"autoSend","value":true}"#),
            Action::Set {
                key: "autoSend".into(),
                value: true.into()
            }
        );
        assert_eq!(
            parse(r#"{"action":"record-shortcut","kind":"record"}"#),
            Action::RecordShortcut {
                kind: ShortcutKind::Record
            }
        );
        assert_eq!(
            parse(r#"{"action":"grant","permission":"camera"}"#),
            Action::Grant {
                permission: Permission::Camera
            }
        );
        assert_eq!(parse(r#"{"action":"install-cli"}"#), Action::InstallCli);
        assert_eq!(parse(r#"{"action":"uninstall-cli"}"#), Action::UninstallCli);
    }

    /// Links are a unix thing; Windows has no Parley.app to link (`State::Unavailable`).
    #[test]
    fn the_command_line_row_installs_uninstalls_and_says_why_not() {
        let dir = TempDir::new("cli");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        // A development build has nothing to link.
        let row = panel.view(&host).command_line;
        assert_eq!((row.button, row.enabled), (Some("install"), false));
        assert_eq!(
            row.caption,
            "The command-line tool works in the installed Parley.app."
        );
        assert_eq!(
            panel.view(&host).skill_command,
            "bunx skills add Codecaine-AI/parley"
        );

        let macos = dir.0.join("Parley.app/Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(macos.join("parley"), "").unwrap();
        host.cli.target = Some(std::fs::canonicalize(macos.join("parley")).unwrap());
        let row = panel.view(&host).command_line;
        assert_eq!(
            (row.button, row.enabled, row.path),
            (Some("install"), true, None)
        );
        assert!(
            row.caption.starts_with("Links parley into "),
            "{}",
            row.caption
        );

        panel.on(Action::InstallCli, &mut host);
        let link = dir.0.join("bin/parley");
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            host.cli.target.clone().unwrap()
        );
        let row = panel.view(&host).command_line;
        assert_eq!(row.button, Some("uninstall"));
        assert_eq!(row.path.as_deref(), Some(link.to_str().unwrap()));
        // Not Homebrew's or /usr/local's bin, so it may not be on PATH.
        assert!(row.caption.contains("to your PATH"), "{}", row.caption);
        assert!(!row.error);

        panel.on(Action::UninstallCli, &mut host);
        assert!(link.symlink_metadata().is_err());
        assert_eq!(panel.view(&host).command_line.button, Some("install"));

        // Someone else's parley stays, and the row says so.
        std::fs::write(&link, "other").unwrap();
        let row = panel.view(&host).command_line;
        assert_eq!((row.button, row.error), (None, true));
        assert!(
            row.caption
                .ends_with("is another program, so Parley leaves it alone.")
        );
        panel.on(Action::InstallCli, &mut host);
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "other");
        let row = panel.view(&host).command_line;
        assert!(
            row.error && row.caption.starts_with("Couldn't install it: "),
            "{}",
            row.caption
        );
    }

    fn act(panel: &mut Panel, host: &mut Fake, kind: ShortcutKind, p: Pressed) {
        panel.on(Action::RecordShortcut { kind }, host);
        panel.on(Action::Shortcut { kind, pressed: p }, host);
    }

    fn error(panel: &Panel, host: &Fake, row: Control) -> Option<String> {
        let view = panel.view(host);
        match row {
            Control::Shortcut(kind) => view
                .shortcuts
                .into_iter()
                .find(|s| s.kind == kind)
                .and_then(|s| s.error),
            Control::Draw => view.draw.error,
            Control::Cancel => view.cancel.error,
            Control::Dictate => view.dictate_keys.error,
        }
    }

    #[test]
    fn a_key_another_row_uses_is_refused_naming_that_row_in_either_order() {
        let dir = TempDir::new("clash");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let undo = Control::Shortcut(ShortcutKind::Undo);
        let record_label = ShortcutConfig::default_record().label;

        // Undo on Record's keys.
        let s_key = ShortcutConfig::default_record().key_code;
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(s_key, OPT_SHIFT, "s"),
        );
        assert_eq!(
            error(&panel, &host, undo),
            Some(format!(
                "{record_label} is already Annotate › Record. Pick another key."
            ))
        );
        assert_eq!(host.shortcuts, Shortcuts::default());

        // One of the live Record default's aliases (⌃⌥⌘S) is Record's too.
        let alias = CARBON_CONTROL_KEY | CARBON_OPTION_KEY | CARBON_CMD_KEY;
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(s_key, alias, "s"),
        );
        assert_eq!(
            error(&panel, &host, undo),
            Some("⌃⌥⌘S is already Annotate › Record. Pick another key.".into())
        );
        // The other order: with Record changed, Undo may take it, and then Record's
        // Reset is refused, naming Undo.
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Record,
            pressed(R, CTRL_OPT, "r"),
        );
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(s_key, alias, "s"),
        );
        assert_eq!(host.shortcuts.undo.label, "⌃⌥⌘S");
        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Record,
            },
            &mut host,
        );
        assert_eq!(host.shortcuts.record.label, "⌃⌥R");
        assert_eq!(
            error(&panel, &host, Control::Shortcut(ShortcutKind::Record)),
            Some("⌃⌥⌘S is already Annotate › Undo stroke. Pick another key.".into())
        );
        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Undo,
            },
            &mut host,
        );
        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Record,
            },
            &mut host,
        );
        assert_eq!(host.shortcuts, Shortcuts::default());

        // The cancel key against a shortcut that is that key alone, both ways.
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Record,
            pressed(F5, 0, ""),
        );
        assert_eq!(host.shortcuts.record.label, "F5");
        panel.on(Action::SetCancel { key: "f5".into() }, &mut host);
        assert_eq!(host.shortcuts.cancel, CancelKey::ESCAPE);
        assert_eq!(
            error(&panel, &host, Control::Cancel),
            Some("F5 is already Annotate › Record. Pick another key.".into())
        );
        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Record,
            },
            &mut host,
        );
        panel.on(Action::SetCancel { key: "f5".into() }, &mut host);
        assert_eq!(host.shortcuts.cancel.label(), "F5");
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(F5, 0, ""),
        );
        assert_eq!(
            error(&panel, &host, Control::Shortcut(ShortcutKind::Undo)),
            Some("F5 is already Annotate › Cancel recording. Pick another key.".into())
        );

        // The draw modifier against a shortcut whose only modifier it is, both ways.
        let undo_label = ShortcutConfig::default_undo().label;
        let undo_draw = "command";
        panel.on(
            Action::SetDraw {
                modifier: undo_draw.into(),
            },
            &mut host,
        );
        assert_eq!(host.shortcuts.draw, DrawModifier::Shift);
        assert_eq!(
            error(&panel, &host, Control::Draw),
            Some(format!(
                "{undo_label} is already Annotate › Undo stroke. Pick another key."
            ))
        );
        panel.on(
            Action::SetDraw {
                modifier: "option".into(),
            },
            &mut host,
        );
        assert_eq!(host.shortcuts.draw, DrawModifier::Option);
        assert_eq!(error(&panel, &host, Control::Draw), None);
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(R, CARBON_OPTION_KEY, "r"),
        );
        assert_eq!(
            error(&panel, &host, Control::Shortcut(ShortcutKind::Undo)),
            Some(format!(
                "{} is already Annotate › Draw. Pick another key.",
                DrawModifier::Option.symbol()
            ))
        );
        assert!(host.shortcuts.undo.is_default_for(ShortcutKind::Undo));
    }

    /// The cancel key still pauses with ⌥ or ⇧ held (`SharedCaptureTelemetry::is_cancel`) and
    /// closes the picker whatever is held, so no shortcut may sit on that key, whatever its
    /// modifiers:
    /// Undo on ⌥F5 with F5 as the cancel key would pause the recording, and discard it on the
    /// second quick Undo.
    #[test]
    fn a_shortcut_on_the_cancel_key_is_refused_whatever_its_modifiers() {
        let dir = TempDir::new("cancel-key");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let undo = Control::Shortcut(ShortcutKind::Undo);
        let opt_f5 = label(CARBON_OPTION_KEY, "F5");

        // Undo onto the cancel key.
        panel.on(Action::SetCancel { key: "f5".into() }, &mut host);
        assert_eq!(host.shortcuts.cancel.label(), "F5");
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(F5, CARBON_OPTION_KEY, ""),
        );
        assert_eq!(
            error(&panel, &host, undo),
            Some("F5 is already Annotate › Cancel recording. Pick another key.".into())
        );
        assert!(host.shortcuts.undo.is_default_for(ShortcutKind::Undo));

        // The other order: the cancel key onto Undo's key.
        panel.on(
            Action::SetCancel {
                key: "escape".into(),
            },
            &mut host,
        );
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(F5, CARBON_OPTION_KEY, ""),
        );
        assert_eq!(host.shortcuts.undo.label, opt_f5);
        panel.on(Action::SetCancel { key: "f5".into() }, &mut host);
        assert_eq!(host.shortcuts.cancel, CancelKey::ESCAPE);
        assert_eq!(
            error(&panel, &host, Control::Cancel),
            Some(format!(
                "{opt_f5} is already Annotate › Undo stroke. Pick another key."
            ))
        );

        // Every row and every set of modifiers, the ones the key tap lets through or not.
        let mut shortcuts = Shortcuts::default();
        shortcuts.draw = DrawModifier::Control;
        shortcuts.cancel = CancelKey::parse("f5").unwrap();
        for kind in ShortcutKind::ALL {
            for modifiers in [
                0,
                CARBON_SHIFT_KEY,
                CARBON_OPTION_KEY,
                OPT_SHIFT,
                CARBON_CMD_KEY,
                CTRL_OPT,
            ] {
                let on_cancel = shortcuts.with(
                    kind,
                    ShortcutConfig {
                        key_code: F5,
                        carbon_modifiers: modifiers,
                        label: label(modifiers, "F5"),
                    },
                );
                let taken = Err(Rejection::Taken {
                    label: "F5".into(),
                    by: Control::Cancel,
                });
                assert_eq!(
                    check_in(Variant::Dev, &on_cancel, Control::Shortcut(kind)),
                    taken,
                    "{kind:?} on {}",
                    label(modifiers, "F5")
                );
                assert!(check_in(Variant::Dev, &on_cancel, Control::Cancel).is_err());
            }
        }
        // Another key with the same modifiers is free.
        shortcuts.undo = ShortcutConfig {
            key_code: F1,
            carbon_modifiers: CARBON_OPTION_KEY,
            label: label(CARBON_OPTION_KEY, "F1"),
        };
        assert_eq!(check_in(Variant::Dev, &shortcuts, undo), Ok(()));
    }

    /// Freeing the cancel key must not make a second clash: a saved Record on the cancel key
    /// goes back to its default, and when another row was saved on that default, the other
    /// row moves to its own default and its row says why. No shortcut can be off.
    #[test]
    fn a_record_default_taken_by_another_row_moves_that_row_at_load() {
        let dir = TempDir::new("saved-clash-record");
        let host = fake(&dir);
        let legacy = dir.0.join("legacy.json");
        let f6 = CancelKey::parse("f6").unwrap().key_code();
        let stored = |cfg: &ShortcutConfig| {
            serde_json::json!({
                "keyCode": cfg.key_code, "modifiers": cfg.carbon_modifiers, "label": cfg.label,
            })
        };
        let option_f6 = ShortcutConfig {
            key_code: f6,
            carbon_modifiers: CARBON_OPTION_KEY,
            label: label(CARBON_OPTION_KEY, "F6"),
        };
        let record_default = ShortcutKind::Record.default_config();
        std::fs::write(
            dir.0.join("config.json"),
            serde_json::json!({"shortcuts": {
                "cancel": "f6",
                "record": stored(&option_f6),
                "undo": stored(&record_default),
            }})
            .to_string(),
        )
        .unwrap();
        let (loaded, _) = Shortcuts::load_from(&host.path, &legacy);
        assert!(
            loaded.record.is_default_for(ShortcutKind::Record),
            "{:?}",
            loaded.record
        );
        assert!(
            loaded.undo.is_default_for(ShortcutKind::Undo),
            "Undo still shares Record's key: {:?}",
            loaded.undo
        );
        for row in Control::ALL {
            assert_eq!(check(&loaded, row), Ok(()), "{row:?} clashes after load");
        }
        let dropped = Shortcuts::dropped_in(&host.path);
        let undo = dropped
            .iter()
            .find(|d| d.kind == ShortcutKind::Undo)
            .expect("Undo is reported as moved");
        let note = undo.note(loaded.get(ShortcutKind::Undo));
        assert!(note.contains(ShortcutKind::Record.name()), "{note}");
    }

    /// A config saved before Capture had a key can hold Record on ⌥⇧C, Capture's new default,
    /// and no Capture entry. Record keeps the key it was saved on. Capture moves off it, onto
    /// a free chord, and its row in Settings says why.
    #[test]
    fn a_saved_record_on_capture_s_default_keeps_its_key_and_capture_moves() {
        let dir = TempDir::new("saved-on-capture");
        let host = fake(&dir);
        let legacy = dir.0.join("legacy.json");
        std::fs::write(
            dir.0.join("config.json"),
            serde_json::json!({"shortcuts": {
                "record": {"keyCode": 8, "modifiers": 2560, "label": "⌥⇧C"},
            }})
            .to_string(),
        )
        .unwrap();
        let (loaded, _) = Shortcuts::load_from(&host.path, &legacy);
        assert_eq!(
            (loaded.record.key_code, loaded.record.carbon_modifiers),
            (8, 2560)
        );
        assert_eq!(loaded.capture.label, "⌃⌥⇧C");
        for row in Control::ALL {
            assert_eq!(check(&loaded, row), Ok(()), "{row:?} clashes after load");
        }
        let dropped = Shortcuts::dropped_in(&host.path);
        let capture = dropped
            .iter()
            .find(|d| d.kind == ShortcutKind::Capture)
            .expect("Capture is reported as moved");
        assert_eq!(
            capture.note(&loaded.capture),
            "⌥⇧C is Record's, so Capture is ⌃⌥⇧C. Pick another key."
        );
    }

    /// A config saved before Settings refused a shortcut on the cancel key is checked when it
    /// is loaded: Cancel on F6 with Undo on ⇧F6 would undo and pause on one press, and throw
    /// the recording away on two. The shortcut goes back to its default, and its row in
    /// Settings says so until a key is picked there.
    #[test]
    fn a_saved_shortcut_on_the_cancel_key_is_dropped_at_load_and_settings_says_so() {
        let dir = TempDir::new("saved-clash");
        let mut host = fake(&dir);
        let legacy = dir.0.join("legacy.json");
        let f6 = CancelKey::parse("f6").unwrap().key_code();
        let stored = |cfg: &ShortcutConfig| {
            serde_json::json!({
                "keyCode": cfg.key_code, "modifiers": cfg.carbon_modifiers, "label": cfg.label,
            })
        };
        let on_f6 = |modifiers: u32| ShortcutConfig {
            key_code: f6,
            carbon_modifiers: modifiers,
            label: label(modifiers, "F6"),
        };
        let undo = Control::Shortcut(ShortcutKind::Undo);
        let record_row = Control::Shortcut(ShortcutKind::Record);
        let save = |shortcuts: serde_json::Value| {
            std::fs::write(
                dir.0.join("config.json"),
                serde_json::json!({"ingestToken": "secret", "shortcuts": shortcuts}).to_string(),
            )
            .unwrap();
        };
        let file = || std::fs::read_to_string(dir.0.join("config.json")).unwrap();

        // Undo on ⇧F6: back to its default, and that press is the cancel key's alone.
        let shift_f6 = on_f6(CARBON_SHIFT_KEY);
        save(serde_json::json!({"cancel": "f6", "undo": stored(&shift_f6)}));
        let (loaded, _) = Shortcuts::load_from(&host.path, &legacy);
        assert_eq!(loaded.cancel.label(), "F6");
        assert!(
            loaded.undo.is_default_for(ShortcutKind::Undo),
            "{:?}",
            loaded.undo
        );
        let telemetry = crate::capture::SharedCaptureTelemetry::new(flume::unbounded().0);
        telemetry.set_recording_keys(&loaded);
        assert!(telemetry.is_cancel(f6 as u16, CARBON_SHIFT_KEY));
        assert!(!telemetry.is_undo(f6 as u16, CARBON_SHIFT_KEY));
        // Loading changes nothing on disk, and says the same each time.
        assert!(file().contains(&shift_f6.label));
        assert_eq!(Shortcuts::load_from(&host.path, &legacy).0, loaded);
        host.shortcuts = loaded.clone();
        let mut panel = Panel::default();
        let undo_note = format!(
            "{} is the Cancel recording key, so Undo stroke is {} again. Pick another key.",
            shift_f6.label,
            ShortcutConfig::default_undo().label
        );
        assert_eq!(error(&panel, &host, undo), Some(undo_note.clone()));
        assert_eq!(error(&panel, &host, record_row), None);
        // Picking its key again keeps it: the old one leaves the config and the note goes.
        let z = ShortcutConfig::default_undo();
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(z.key_code, z.carbon_modifiers, "z"),
        );
        assert_eq!(error(&panel, &host, undo), None);
        assert!(!file().contains(&shift_f6.label) && file().contains("ingestToken"));
        assert_eq!(Shortcuts::load_from(&host.path, &legacy).0, loaded);

        // Moving the cancel key away settles it too, rather than bring ⇧F6 back at next launch.
        save(serde_json::json!({"cancel": "f6", "undo": stored(&shift_f6)}));
        assert_eq!(error(&panel, &host, undo), Some(undo_note));
        panel.on(Action::SetCancel { key: "f7".into() }, &mut host);
        assert_eq!(host.shortcuts.cancel.label(), "F7");
        assert_eq!(error(&panel, &host, undo), None);
        assert_eq!(Shortcuts::load_from(&host.path, &legacy).0, host.shortcuts);
        assert!(host.shortcuts.undo.is_default_for(ShortcutKind::Undo));

        // A shortcut on another key loads as it is, with no note.
        let opt_f5 = ShortcutConfig {
            key_code: F5,
            carbon_modifiers: CARBON_OPTION_KEY,
            label: label(CARBON_OPTION_KEY, "F5"),
        };
        save(serde_json::json!({"cancel": "f6", "undo": stored(&opt_f5)}));
        let (loaded, _) = Shortcuts::load_from(&host.path, &legacy);
        assert_eq!(loaded.undo, opt_f5);
        host.shortcuts = loaded;
        assert_eq!(error(&panel, &host, undo), None);
    }

    #[test]
    fn only_the_live_app_s_defaults_claim_their_aliases() {
        let key = |modifiers: u32, key: &str| ShortcutConfig {
            key_code: u32::from(crate::capture::KEY_S),
            carbon_modifiers: modifiers,
            label: label(modifiers, key),
        };
        let mut shortcuts = Shortcuts::default();
        // Parley Dev's default Record is ⌃⌥S, with no aliases: ⌃⌥⌘S is free for Undo.
        shortcuts.record = key(CTRL_OPT, "S");
        shortcuts.undo = key(CTRL_OPT | CARBON_CMD_KEY, "S");
        let undo = Control::Shortcut(ShortcutKind::Undo);
        assert_eq!(check_in(Variant::Dev, &shortcuts, undo), Ok(()));
        // The live default ⌥⇧S answers to ⌃⌥⌘S too.
        shortcuts.record = key(OPT_SHIFT, "S");
        assert!(matches!(
            check_in(Variant::Live, &shortcuts, undo),
            Err(Rejection::Taken {
                by: Control::Shortcut(ShortcutKind::Record),
                ..
            })
        ));
        assert!(check_in(Variant::Dev, &shortcuts, undo).is_ok());
    }

    #[test]
    fn undo_may_be_an_app_s_menu_shortcut_but_needs_a_modifier() {
        let current = Shortcuts::default();
        let undo = |p: Pressed| validate(ShortcutKind::Undo, &p, &current);
        let menu = CARBON_CMD_KEY;
        assert_eq!(
            undo(pressed(R, menu, "r")).map(|c| c.label),
            Ok(label(menu, "R"))
        );
        assert!(validate(ShortcutKind::Record, &pressed(R, menu, "r"), &current).is_err());
        assert_eq!(undo(pressed(R, 0, "r")), Err(Rejection::NoModifier));
        let mut system = pressed(R, menu | CARBON_OPTION_KEY, "r");
        system.reserved = true;
        assert!(matches!(undo(system), Err(Rejection::Reserved(_))));
    }

    #[test]
    fn undo_draw_and_cancel_are_saved_shown_and_reset() {
        let dir = TempDir::new("controls");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let legacy = dir.0.join("legacy.json");
        std::fs::write(&host.path, r#"{"ingestToken":"secret"}"#).unwrap();
        let view = panel.view(&host);
        assert_eq!(
            view.shortcuts.iter().map(|s| s.kind).collect::<Vec<_>>(),
            ShortcutKind::ALL
        );
        assert_eq!(view.shortcuts[0].default_label, label(OPT_SHIFT, "S"));
        assert_eq!(
            view.shortcuts[1].default_label,
            ShortcutConfig::default_undo().label
        );
        assert_eq!(
            (view.draw.selected.as_str(), view.draw.default.as_str()),
            ("shift", "shift")
        );
        assert_eq!(view.cancel.label, "Esc");
        assert_eq!(view.cancel.options.len(), 13);

        panel.on(
            Action::SetDraw {
                modifier: "option".into(),
            },
            &mut host,
        );
        panel.on(Action::SetCancel { key: "f12".into() }, &mut host);
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Undo,
            pressed(R, CTRL_OPT, "r"),
        );
        let config = crate::shared::settings::read_config(&host.path);
        assert_eq!(config["shortcuts"]["draw"], "option");
        assert_eq!(config["shortcuts"]["cancel"], "f12");
        assert_eq!(config["shortcuts"]["undo"]["label"], label(CTRL_OPT, "R"));
        assert_eq!(config["ingestToken"], "secret");
        let (loaded, _) = Shortcuts::load_from(&host.path, &legacy);
        assert_eq!(loaded, host.shortcuts);
        assert_eq!(loaded.draw, DrawModifier::Option);
        assert_eq!(loaded.cancel.label(), "F12");
        let view = panel.view(&host);
        assert_eq!(view.draw.selected, "option");
        assert_eq!(view.cancel.selected, "f12");
        assert!(!view.shortcuts[1].is_default);

        panel.on(
            Action::SetDraw {
                modifier: "shift".into(),
            },
            &mut host,
        );
        panel.on(
            Action::SetCancel {
                key: "escape".into(),
            },
            &mut host,
        );
        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Undo,
            },
            &mut host,
        );
        assert_eq!(host.shortcuts, Shortcuts::default());
        assert_eq!(crate::shared::settings::read_config(&host.path)["shortcuts"], serde_json::json!({}));

        // Values the window can't make are ignored.
        panel.on(
            Action::SetDraw {
                modifier: "hyper".into(),
            },
            &mut host,
        );
        panel.on(Action::SetCancel { key: "f13".into() }, &mut host);
        assert_eq!(host.shortcuts, Shortcuts::default());
        std::fs::write(
            &host.path,
            r#"{"shortcuts":{"draw":"hyper","cancel":"tab"}}"#,
        )
        .unwrap();
        assert_eq!(
            Shortcuts::load_from(&host.path, &legacy).0,
            Shortcuts::default()
        );
    }

    /// One config holds the keys of all three modes. A config saved before Dictate and
    /// Capture had keys (only Annotate's) loads with their defaults and loses no key.
    #[test]
    fn an_old_config_with_only_annotate_s_keys_loads_dictate_and_capture_defaults() {
        let dir = TempDir::new("old-config");
        let host = fake(&dir);
        let legacy = dir.0.join("legacy.json");
        let record = ShortcutConfig {
            key_code: R,
            carbon_modifiers: CTRL_OPT,
            label: label(CTRL_OPT, "R"),
        };
        std::fs::write(
            &host.path,
            serde_json::json!({"ingestToken": "secret", "shortcuts": {
                "record": {"keyCode": R, "modifiers": CTRL_OPT, "label": record.label},
                "cancel": "f5",
            }})
            .to_string(),
        )
        .unwrap();
        let (loaded, _) = Shortcuts::load_from(&host.path, &legacy);
        assert_eq!(loaded.record, record);
        assert_eq!(loaded.cancel.label(), "F5");
        assert_eq!(loaded.capture, ShortcutConfig::default_capture());
        assert_eq!(loaded.dictate, default_dictate());
        for row in Control::ALL {
            assert_eq!(check(&loaded, row), Ok(()), "{row:?}");
        }
        let view = Panel::default().view(&Fake {
            shortcuts: loaded,
            ..fake(&dir)
        });
        let capture = view
            .shortcuts
            .iter()
            .find(|s| s.kind == ShortcutKind::Capture)
            .expect("a Capture row");
        assert!(capture.is_default);
        assert!(view.dictate_keys.is_default);
        assert_eq!(view.dictate_mode.selected, "tap");
        assert!(view.capture_dictates);
        assert_eq!(view.bar_position, "bottom");
    }

    /// A chord another mode uses is refused, naming that mode's row, and nothing is
    /// registered or saved. A free one is registered and saved at once, and Reset removes it.
    #[test]
    fn capture_s_chord_is_checked_against_annotate_s_keys_saved_and_reset() {
        let dir = TempDir::new("capture-chord");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        std::fs::write(&host.path, r#"{"ingestToken":"secret"}"#).unwrap();
        let capture = Control::Shortcut(ShortcutKind::Capture);
        let record = ShortcutConfig::default_record();

        // Capture on Annotate's Record: refused.
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Capture,
            pressed(record.key_code, record.carbon_modifiers, "s"),
        );
        assert_eq!(
            error(&panel, &host, capture),
            Some(format!(
                "{} is already Annotate › Record. Pick another key.",
                record.label
            ))
        );
        assert_eq!(host.shortcuts, Shortcuts::default());
        assert!(
            crate::shared::settings::read_config(&host.path)
                .get("shortcuts")
                .is_none()
        );

        // Record on Capture's chord: refused, naming Capture.
        let chord = ShortcutConfig::default_capture();
        act(
            &mut panel,
            &mut host,
            ShortcutKind::Record,
            pressed(chord.key_code, chord.carbon_modifiers, "c"),
        );
        assert_eq!(
            error(&panel, &host, Control::Shortcut(ShortcutKind::Record)),
            Some(format!("{} is already Capture. Pick another key.", chord.label))
        );

        // Capture on the cancel key: refused.
        panel.on(Action::SetCancel { key: "f5".into() }, &mut host);
        act(&mut panel, &mut host, ShortcutKind::Capture, pressed(F5, CTRL_OPT, ""));
        assert_eq!(
            error(&panel, &host, capture),
            Some("F5 is already Annotate › Cancel recording. Pick another key.".into())
        );

        // A free chord: registered and saved, the other keys kept.
        act(&mut panel, &mut host, ShortcutKind::Capture, pressed(R, CTRL_OPT, "r"));
        assert_eq!(error(&panel, &host, capture), None);
        assert_eq!(host.shortcuts.capture.label, label(CTRL_OPT, "R"));
        let config = crate::shared::settings::read_config(&host.path);
        assert_eq!(config["shortcuts"]["capture"]["label"], label(CTRL_OPT, "R"));
        assert_eq!(config["shortcuts"]["capture"]["keyCode"], R);
        assert_eq!(config["ingestToken"], "secret");
        let legacy = dir.0.join("legacy.json");
        assert_eq!(Shortcuts::load_from(&host.path, &legacy).0, host.shortcuts);
        assert!(!panel.view(&host).shortcuts[2].is_default);

        // macOS refuses one: the old chord stays and the row says why.
        host.refuse = Some(label(CTRL_OPT, "V"));
        act(&mut panel, &mut host, ShortcutKind::Capture, pressed(V, CTRL_OPT, "v"));
        assert_eq!(
            error(&panel, &host, capture),
            Some("Another app has this shortcut.".into())
        );
        assert_eq!(host.shortcuts.capture.label, label(CTRL_OPT, "R"));

        panel.on(
            Action::ResetShortcut {
                kind: ShortcutKind::Capture,
            },
            &mut host,
        );
        assert_eq!(host.shortcuts.capture, ShortcutConfig::default_capture());
        let config = crate::shared::settings::read_config(&host.path);
        assert!(config["shortcuts"].get("capture").is_none());
    }

    fn dictate_ids(host: &Fake) -> Vec<&'static str> {
        host.shortcuts.dictate.keys().iter().map(|key| key.id()).collect()
    }

    /// The ＋ listens with Parley's keys paused, adds each key pressed (fn by its flags-changed
    /// code, F18 and F20 by their key codes), saves the list and the mode, and Reset brings back
    /// the one default key, removing both from the config.
    #[test]
    fn dictate_keys_are_added_saved_and_reset() {
        let dir = TempDir::new("dictate");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let legacy = dir.0.join("legacy.json");
        std::fs::write(&host.path, r#"{"ingestToken":"secret","shortcuts":{"draw":"option"}}"#)
            .unwrap();
        let default_id = default_dictate().keys()[0].id();
        for key_code in [63, 90, 79] {
            panel.on(Action::RecordDictateKey, &mut host);
            assert!(panel.view(&host).dictate_keys.recording);
            panel.on(Action::DictateKey { key_code }, &mut host);
        }
        assert_eq!(host.paused, [true, false, true, false, true, false]);
        panel.on(
            Action::SetDictateMode {
                mode: "hold".into(),
            },
            &mut host,
        );
        assert_eq!(dictate_ids(&host), [default_id, "fn", "f20", "f18"]);
        assert_eq!(host.shortcuts.dictate.press, PressMode::Hold);
        let config = crate::shared::settings::read_config(&host.path);
        assert_eq!(
            config["dictateKeys"],
            serde_json::json!([default_id, "fn", "f20", "f18"])
        );
        assert_eq!(config["dictateMode"], "hold");
        assert_eq!(config["shortcuts"]["draw"], "option");
        assert_eq!(Shortcuts::load_from(&host.path, &legacy).0.dictate, host.shortcuts.dictate);
        let view = panel.view(&host);
        assert!(!view.dictate_keys.is_default && !view.dictate_keys.recording);
        assert_eq!(view.dictate_keys.keys[1].label, "fn");
        let first = default_dictate().keys()[0].label();
        assert_eq!(
            mode_key(crate::shared::settings::Mode::Dictate, &host.shortcuts),
            format!("{first} fn F20 F18 (hold)")
        );

        // A key pressed again changes nothing; a key Dictate can't use is refused, and a key
        // with no ＋ listening does nothing.
        panel.on(Action::RecordDictateKey, &mut host);
        panel.on(Action::DictateKey { key_code: 63 }, &mut host);
        assert_eq!(dictate_ids(&host), [default_id, "fn", "f20", "f18"]);
        panel.on(Action::RecordDictateKey, &mut host);
        panel.on(Action::DictateKey { key_code: 0 }, &mut host);
        assert_eq!(
            error(&panel, &host, Control::Dictate),
            Some("Use fn, Right ⌥, Right ⌃ or F13 to F20.".into())
        );
        panel.on(Action::DictateKey { key_code: 80 }, &mut host);
        assert_eq!(dictate_ids(&host), [default_id, "fn", "f20", "f18"]);

        // Reset: the one default key, tapped once the mode is back, and nothing in the config.
        panel.on(
            Action::SetDictateKey {
                key: default_id.into(),
            },
            &mut host,
        );
        panel.on(Action::SetDictateMode { mode: "tap".into() }, &mut host);
        assert_eq!(host.shortcuts.dictate, default_dictate());
        let config = crate::shared::settings::read_config(&host.path);
        assert!(config.get("dictateKeys").is_none() && config.get("dictateMode").is_none());
    }

    /// A key comes off the list with its ✕, but the last one stays: the list is never empty.
    #[test]
    fn a_dictate_key_is_removed_but_never_the_last() {
        let dir = TempDir::new("dictate-remove");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        host.shortcuts.dictate =
            KeyTrigger::new([TriggerKey::Fn, TriggerKey::F18], PressMode::Tap).unwrap();
        panel.on(Action::RemoveDictateKey { key: "fn".into() }, &mut host);
        assert_eq!(dictate_ids(&host), ["f18"]);
        assert_eq!(
            crate::shared::settings::read_config(&host.path)["dictateKeys"],
            serde_json::json!(["f18"])
        );
        panel.on(Action::RemoveDictateKey { key: "f18".into() }, &mut host);
        assert_eq!(dictate_ids(&host), ["f18"]);
        assert_eq!(
            error(&panel, &host, Control::Dictate),
            Some("Dictate needs at least one key.".into())
        );
    }

    /// Switching between a chord's recorder and the Dictate keys' ＋ keeps exactly one
    /// listening, and Parley's hotkeys come back once none is: after a key, Esc or closing.
    #[test]
    fn switching_recorders_keeps_one_listening_and_always_resumes_the_hotkeys() {
        let dir = TempDir::new("dictate-switch");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let capture = ShortcutKind::Capture;

        // A chord's recorder, then ＋: the ＋ listens and its key resumes the hotkeys.
        panel.on(Action::RecordShortcut { kind: capture }, &mut host);
        panel.on(Action::RecordDictateKey, &mut host);
        assert_eq!(panel.recording(), None);
        assert!(panel.view(&host).dictate_keys.recording);
        panel.on(Action::DictateKey { key_code: 79 }, &mut host);
        assert_eq!(host.paused, [true, false]);
        assert_eq!(dictate_ids(&host).last(), Some(&"f18"));

        // ＋, then a chord's recorder: the chord listens and Esc resumes the hotkeys.
        panel.on(Action::RecordDictateKey, &mut host);
        panel.on(Action::RecordShortcut { kind: capture }, &mut host);
        assert_eq!(panel.recording(), Some(capture));
        assert!(!panel.view(&host).dictate_keys.recording);
        panel.on(Action::CancelShortcut, &mut host);
        assert_eq!(host.paused, [true, false, true, false]);

        // Closing the window while either listens resumes them too.
        panel.on(Action::RecordShortcut { kind: capture }, &mut host);
        panel.on(Action::RecordDictateKey, &mut host);
        assert_eq!(panel.on(Action::Close, &mut host), Effect::Close);
        assert_eq!(host.paused, [true, false, true, false, true, false]);
    }

    /// A function key is Dictate's or a chord's, never both: either change is refused with
    /// the other row named, and nothing is saved.
    #[test]
    fn a_function_key_of_dictate_and_a_chord_on_it_refuse_each_other() {
        const F13: u32 = 105;
        let dir = TempDir::new("dictate-clash");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        let capture = Control::Shortcut(ShortcutKind::Capture);
        act(&mut panel, &mut host, ShortcutKind::Capture, pressed(F13, CTRL_OPT, ""));
        assert_eq!(error(&panel, &host, capture), None);
        let chord = host.shortcuts.capture.label.clone();

        panel.on(Action::RecordDictateKey, &mut host);
        panel.on(Action::DictateKey { key_code: 105 }, &mut host);
        assert_eq!(
            error(&panel, &host, Control::Dictate),
            Some(format!("{chord} is already Capture. Pick another key."))
        );
        assert_eq!(host.shortcuts.dictate, default_dictate());

        // The other way round: F14 in Dictate's list first, then a chord on it.
        panel.on(Action::RecordDictateKey, &mut host);
        panel.on(Action::DictateKey { key_code: 107 }, &mut host);
        act(&mut panel, &mut host, ShortcutKind::Record, pressed(107, CTRL_OPT, ""));
        assert_eq!(
            error(&panel, &host, Control::Shortcut(ShortcutKind::Record)),
            Some("F14 is already Dictate. Pick another key.".into())
        );
        assert_eq!(host.shortcuts.record, ShortcutConfig::default_record());
        assert!(
            crate::shared::settings::read_config(&host.path)["dictateKeys"]
                .as_array()
                .is_some_and(|keys| keys.len() == 2)
        );
    }

    /// Parley Dev allows the live app's Dictate key with a note, as both apps would answer.
    #[test]
    fn the_dictate_keys_note_a_key_the_live_app_also_uses() {
        let live = TriggerKey::from(Variant::Live.dictate_key());
        let dev = TriggerKey::from(Variant::Dev.dictate_key());
        let both = KeyTrigger::new([dev, live], PressMode::Tap).unwrap();
        let view = dictate_keys_view(&both, Variant::Dev, false, None);
        assert_eq!(view.default, dev.id());
        assert!(view.error.as_deref().is_some_and(|note| note.contains(live.label())));
        assert_eq!(dictate_keys_view(&both, Variant::Live, false, None).error, None);
        let alone = KeyTrigger::one(dev, PressMode::Tap);
        assert_eq!(dictate_keys_view(&alone, Variant::Dev, false, None).error, None);
    }

    #[test]
    fn the_bar_position_the_dictation_after_capture_and_the_server_are_saved() {
        let dir = TempDir::new("mode-settings");
        let mut host = fake(&dir);
        let mut panel = Panel::default();
        std::fs::write(&host.path, r#"{"ingestToken":"secret"}"#).unwrap();
        let set = |panel: &mut Panel, host: &mut Fake, key: &str, value: serde_json::Value| {
            panel.on(
                Action::Set {
                    key: key.into(),
                    value,
                },
                host,
            );
        };
        let config = |host: &Fake| crate::handoff::load_config_from(&host.path);

        set(&mut panel, &mut host, "barPosition", "top".into());
        assert_eq!(
            config(&host).bar_position_setting(),
            crate::native::pill::BarPosition::Top
        );
        assert_eq!(panel.view(&host).bar_position, "top");
        set(&mut panel, &mut host, "barPosition", "left".into());
        assert_eq!(panel.view(&host).bar_position, "top");
        set(&mut panel, &mut host, "barPosition", "bottom".into());
        assert!(
            crate::shared::settings::read_config(&host.path)
                .get("barPosition")
                .is_none()
        );

        set(&mut panel, &mut host, "captureDictates", false.into());
        assert!(!config(&host).dictates_after_capture());
        assert!(!panel.view(&host).capture_dictates);
        set(&mut panel, &mut host, "captureDictates", true.into());
        assert!(panel.view(&host).capture_dictates);

        set(
            &mut panel,
            &mut host,
            "captureServer",
            " https://ks.example.ts.net/ ".into(),
        );
        let view = panel.view(&host).capture_server;
        assert_eq!(view.value, "https://ks.example.ts.net");
        assert_eq!(view.in_use, "https://ks.example.ts.net");
        assert_eq!(view.error, None);
        // A bad address is refused with a message, and the saved one stays.
        for bad in ["ks.example", "ftp://ks", "http://user:pw@ks", "http://", "http://a b"] {
            set(&mut panel, &mut host, "captureServer", bad.into());
            let view = panel.view(&host).capture_server;
            assert!(view.error.is_some(), "{bad}");
            assert_eq!(view.value, "https://ks.example.ts.net", "{bad}");
        }
        set(&mut panel, &mut host, "captureServer", "".into());
        let view = panel.view(&host).capture_server;
        assert_eq!((view.value.as_str(), view.error), ("", None));
        assert_eq!(
            view.in_use,
            crate::features::capture::intake::DEFAULT_SERVER
        );
        let saved = crate::shared::settings::read_config(&host.path);
        assert!(saved.get("captureServer").is_none());
        assert_eq!(saved["ingestToken"], "secret");
    }

    /// The window shows only whether a Deepgram key is there, and tests never look for it.
    #[test]
    fn privacy_settings_shows_only_whether_a_deepgram_key_is_there() {
        let dir = TempDir::new("deepgram-key");
        let host = fake(&dir);
        let view = serde_json::to_value(Panel::default().view(&host)).unwrap();
        assert_eq!(view["transcriber"]["deepgramKey"], false);
        // No field of the view holds a key's value.
        let text = view.to_string().to_lowercase();
        assert!(!text.contains("token\":\"") && !text.contains("apikey"));
    }

    #[test]
    fn a_typed_server_address_is_never_logged() {
        let line = log_line(&Action::Set {
            key: "captureServer".into(),
            value: "http://secret.example".into(),
        });
        assert!(!line.contains("secret.example"), "{line}");
        let line = log_line(&Action::Set {
            key: "autoSend".into(),
            value: false.into(),
        });
        assert!(line.contains("autoSend"));
    }

    /// The menu bar and the tour name the three modes with their keys as they are now.
    #[test]
    fn the_menu_and_the_tour_name_the_three_modes_with_their_keys() {
        use crate::shared::settings::Mode;
        let mut shortcuts = Shortcuts::default();
        shortcuts.dictate = KeyTrigger::one(TriggerKey::RightOption, PressMode::Tap);
        assert_eq!(
            menu_title(Mode::Annotate, &shortcuts),
            format!("Annotate Screen  {}", shortcuts.record.label)
        );
        assert_eq!(
            menu_title(Mode::Capture, &shortcuts),
            format!("Capture App Shot  {}", shortcuts.capture.label)
        );
        assert_eq!(menu_title(Mode::Dictate, &shortcuts), "Dictate  Right ⌥");
        shortcuts.capture = ShortcutConfig {
            key_code: R,
            carbon_modifiers: CTRL_OPT,
            label: label(CTRL_OPT, "R"),
        };
        assert_eq!(
            crate::onboarding::mode_args(&shortcuts),
            ["--capture", &label(CTRL_OPT, "R"), "--dictate", "Right ⌥"]
        );
    }

    #[test]
    fn the_shortcuts_pane_opens_by_name() {
        assert_eq!(
            serde_json::to_value(Pane::Shortcuts).unwrap(),
            serde_json::json!("shortcuts")
        );
    }
}

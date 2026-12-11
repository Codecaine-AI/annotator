//! The keys of Parley's three modes, in the one config file (`~/.config/parley/config.json`,
//! `~/.config/parley-dev/config.json` in Parley Dev). Every mode reads its key from there, and
//! the Settings window (`crate::settings`) writes it there, through this module:
//!
//! | Mode     | Key                         | Config                                   |
//! |----------|-----------------------------|------------------------------------------|
//! | Dictate  | a list of lone keys, tap or hold | `dictateKeys`, `dictateMode`         |
//! | Annotate | a chord (⌥⇧S, ⌃⌥S in Dev)    | `shortcuts.record` (`undo`, `draw`, `cancel`) |
//! | Capture  | a chord (⌥⇧C, ⌃⌥C in Dev)    | `shortcuts.capture`                      |
//!
//! A key that is absent is the running app's default, so a config saved before Capture and
//! Dictate had keys (only `shortcuts.record`) loads with their defaults, and a default is
//! removed rather than written. A config saved before Dictate had a list holds its one key as
//! `dictateKey`: it loads as a list of that one key, and the next save of the list writes
//! `dictateKeys` and removes `dictateKey`. Each write keeps the file's other keys and its `0600` mode
//! (`handoff::set_config_value_in`).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::shared::hotkeys::modifier::PressMode;
use crate::shared::hotkeys::trigger::{KeyTrigger, TriggerKey};

/// Parley's three modes, as the menu bar, onboarding and Settings name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dictate,
    Annotate,
    Capture,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Dictate => "Dictate",
            Self::Annotate => "Annotate",
            Self::Capture => "Capture",
        }
    }
}

/// One chord as `shortcuts.<name>` stores it: `{"keyCode", "modifiers", "label"}`, Carbon
/// modifier bits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredChord {
    pub key_code: u32,
    pub modifiers: u32,
    pub label: String,
}

/// The config at `path` as JSON, else `{}` (missing, unreadable or not an object).
pub fn read_config(path: &Path) -> serde_json::Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

/// `shortcuts` in `config`, when it is an object.
pub fn shortcuts_in(config: &serde_json::Value) -> Option<&serde_json::Value> {
    config.get("shortcuts").filter(|value| value.is_object())
}

/// The chord `shortcuts.<name>` in `config`, when it is one.
pub fn chord_in(config: &serde_json::Value, name: &str) -> Option<StoredChord> {
    shortcuts_in(config)
        .and_then(|shortcuts| shortcuts.get(name))
        .and_then(|value| serde_json::from_value(value.clone()).ok())
}

/// Writes `shortcuts.<name>`, or removes it for `None`, keeping the rest of the config.
pub fn save_shortcut_entry_in(
    path: &Path,
    name: &str,
    value: Option<serde_json::Value>,
) -> anyhow::Result<()> {
    let mut shortcuts = shortcuts_in(&read_config(path))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let map = shortcuts.as_object_mut().expect("an object");
    match value {
        Some(value) => map.insert(name.to_owned(), value),
        None => map.remove(name),
    };
    crate::handoff::set_config_value_in(path, "shortcuts", shortcuts)
}

/// Dictate's keys and how they are pressed, from the config at `path`: each its default when
/// missing or unknown (`variant`'s key, a tap), by the config's one reader
/// (`handoff::Config::dictate_trigger_in`).
pub fn dictate_in(path: &Path, variant: crate::app_identity::Variant) -> KeyTrigger {
    crate::handoff::load_config_from(path).dictate_trigger_in(variant)
}

/// Writes Dictate's keys and mode as `dictateKeys` (`["fn", "f20", "f18"]`) and `dictateMode`,
/// removing each that is its default (`[default_key]`, a tap) and the old one-key `dictateKey`.
pub fn save_dictate_in(
    path: &Path,
    trigger: &KeyTrigger,
    default_key: TriggerKey,
) -> anyhow::Result<()> {
    let keys = (trigger.keys() != [default_key]).then(|| {
        serde_json::Value::from(
            trigger
                .keys()
                .iter()
                .map(|key| key.id())
                .collect::<Vec<_>>(),
        )
    });
    let mode = (trigger.press != PressMode::default()).then(|| trigger.press.id().into());
    crate::handoff::set_config_value_in(path, "dictateKeys", keys.unwrap_or_default())?;
    crate::handoff::set_config_value_in(path, "dictateKey", serde_json::Value::Null)?;
    // `dictateMode`: "tap" or "hold".
    crate::handoff::set_config_value_in(path, "dictateMode", mode.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "parley-shared-settings-{name}-{}-{}",
                std::process::id(),
                crate::now_epoch_ms()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn config(&self) -> std::path::PathBuf {
            self.0.join("config.json")
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn hold(keys: &[TriggerKey]) -> KeyTrigger {
        KeyTrigger::new(keys.iter().copied(), PressMode::Hold).unwrap()
    }

    /// A config from before Dictate and Capture had keys holds only Annotate's: Dictate and
    /// Capture read as their defaults, and the stored chord is kept as it was.
    #[test]
    fn an_old_config_with_only_annotate_s_shortcuts_gives_dictate_and_capture_their_defaults() {
        let temp = Temp::new("old");
        let config = serde_json::json!({
            "ingestToken": "secret",
            "shortcuts": {"record": {"keyCode": 15, "modifiers": 6144, "label": "⌃⌥R"}},
        });
        std::fs::write(temp.config(), config.to_string()).unwrap();
        assert_eq!(
            dictate_in(&temp.config(), crate::app_identity::Variant::Dev),
            KeyTrigger::one(TriggerKey::RightControl, PressMode::Tap)
        );
        assert_eq!(chord_in(&config, "capture"), None);
        assert_eq!(
            chord_in(&config, "record"),
            Some(StoredChord {
                key_code: 15,
                modifiers: 6144,
                label: "⌃⌥R".into()
            })
        );
    }

    /// The one-key `dictateKey` of earlier versions loads as a list of that one key, a list
    /// wins over it, and a bad value drops only itself.
    #[test]
    fn dictate_reads_the_list_else_the_old_one_key_and_drops_only_a_bad_value() {
        let temp = Temp::new("bad");
        let read = |text: &str| {
            std::fs::write(temp.config(), text).unwrap();
            dictate_in(&temp.config(), crate::app_identity::Variant::Live)
        };
        let hold_right_option = hold(&[TriggerKey::RightOption]);
        let hold_right_control = hold(&[TriggerKey::RightControl]);
        assert_eq!(read(r#"{"dictateKey":"rightControl","dictateMode":"hold"}"#), hold_right_control);
        assert_eq!(read(r#"{"dictateKey":"leftShift","dictateMode":"hold"}"#), hold_right_option);
        assert_eq!(read(r#"{"dictateKey":7,"dictateMode":"hold"}"#), hold_right_option);
        assert_eq!(read(r#"{"dictateMode":"twice"}"#).press, PressMode::Tap);
        assert_eq!(
            read(r#"{"dictateKeys":["fn","f20","f18"],"dictateKey":"rightControl","dictateMode":"hold"}"#),
            hold(&[TriggerKey::Fn, TriggerKey::F20, TriggerKey::F18])
        );
        // Unknown names are skipped; a list of none, or not a list, leaves the one key.
        assert_eq!(
            read(r#"{"dictateKeys":["f18","capsLock"],"dictateMode":"hold"}"#),
            hold(&[TriggerKey::F18])
        );
        assert_eq!(
            read(r#"{"dictateKeys":["capsLock"],"dictateKey":"rightControl","dictateMode":"hold"}"#),
            hold_right_control
        );
        assert_eq!(
            read(r#"{"dictateKeys":"fn","dictateKey":"rightControl","dictateMode":"hold"}"#),
            hold_right_control
        );
    }

    /// The window writes the keys the app reads, keeps the other keys and the `0600` mode,
    /// replaces the old one-key `dictateKey` with the list, and removes a default rather than
    /// writing it.
    #[test]
    fn a_dictate_list_round_trips_and_a_default_is_removed() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("dictate");
        let path = temp.config();
        std::fs::write(
            &path,
            r#"{"ingestToken":"secret","barPosition":"top","dictateKey":"rightOption"}"#,
        )
        .unwrap();
        let ford = hold(&[TriggerKey::Fn, TriggerKey::F20, TriggerKey::F18]);
        save_dictate_in(&path, &ford, TriggerKey::RightControl).unwrap();
        let config = read_config(&path);
        assert_eq!(config["dictateKeys"], serde_json::json!(["fn", "f20", "f18"]));
        assert!(config.get("dictateKey").is_none());
        assert_eq!(config["dictateMode"], "hold");
        assert_eq!(config["ingestToken"], "secret");
        assert_eq!(config["barPosition"], "top");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(dictate_in(&path, crate::app_identity::Variant::Dev), ford);

        let defaults = KeyTrigger::one(TriggerKey::RightControl, PressMode::Tap);
        save_dictate_in(&path, &defaults, TriggerKey::RightControl).unwrap();
        let config = read_config(&path);
        assert!(config.get("dictateKeys").is_none() && config.get("dictateMode").is_none());
        assert_eq!(config["ingestToken"], "secret");
        assert_eq!(dictate_in(&path, crate::app_identity::Variant::Dev), defaults);
    }

    #[test]
    fn a_shortcut_entry_is_written_under_shortcuts_and_removed_for_none() {
        let temp = Temp::new("entry");
        let path = temp.config();
        std::fs::write(
            &path,
            r#"{"ingestToken":"secret","shortcuts":{"draw":"option"}}"#,
        )
        .unwrap();
        let chord = StoredChord {
            key_code: 8,
            modifiers: 6144,
            label: "⌃⌥C".into(),
        };
        save_shortcut_entry_in(&path, "capture", Some(serde_json::to_value(&chord).unwrap()))
            .unwrap();
        let config = read_config(&path);
        assert_eq!(chord_in(&config, "capture"), Some(chord));
        assert_eq!(config["shortcuts"]["draw"], "option");
        save_shortcut_entry_in(&path, "capture", None).unwrap();
        let config = read_config(&path);
        assert_eq!(config["shortcuts"], serde_json::json!({"draw": "option"}));
        assert_eq!(config["ingestToken"], "secret");
    }
}

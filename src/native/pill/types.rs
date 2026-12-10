//! The native pill's values shared with the coordinator, on every platform.

use super::model::Pres;
use crate::ui::{SelectionMode, motion};

/// Capsule visual style (`pillStyle: "black" | "glass"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PillStyle {
    #[default]
    Black,
    Glass,
}

#[allow(dead_code)]
impl PillStyle {
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "glass" | "liquid" | "liquid-glass" | "1" | "true" => Some(Self::Glass),
            "black" | "dark" | "metal" | "0" | "false" => Some(Self::Black),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Glass => "glass",
        }
    }

    /// Resolves the active `PillStyle` from `PARLEY_PILL_STYLE`, `tune.json`, or `config.json`.
    pub fn current() -> Self {
        if let Ok(env) = crate::app_identity::env_var("PARLEY_PILL_STYLE")
            && let Some(style) = Self::from_str_opt(&env)
        {
            return style;
        }
        if let Some(style) = motion::tune().pill_style_override() {
            return style;
        }
        crate::handoff::pill_style()
    }
}

/// The Parley mode the bar speaks for: a recording names it beside its timer, a message names
/// it before its text. Each mode (Annotate, Capture and Dictate) shares the one bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BarMode {
    #[default]
    Annotate,
    /// One app shot of the front window: the bar says how its post went (`Pres::Message`).
    Capture,
    /// A dictation: listening and paused as a recording, working as Processing, failed as a
    /// message (`features::dictate`).
    Dictate,
}

impl BarMode {
    /// Every mode, so the bar can draw each name ahead of time.
    pub const ALL: [Self; 3] = [Self::Annotate, Self::Capture, Self::Dictate];

    /// The name the bar shows.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Annotate => "Annotate",
            Self::Capture => "Capture",
            Self::Dictate => "Dictate",
        }
    }
}

/// Where the bar sits on the screen of the recording (`barPosition: "bottom" | "top"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarPosition {
    /// Centred above the Dock.
    #[default]
    Bottom,
    /// Centred below the menu bar and the notch.
    Top,
}

impl BarPosition {
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bottom" => Some(Self::Bottom),
            "top" => Some(Self::Top),
            _ => None,
        }
    }

    /// The configured position (`barPosition` in `config.json`, default bottom).
    pub fn current() -> Self {
        crate::handoff::bar_position()
    }
}

/// User actions emitted by clicking or pressing keys on the native pill (macOS only, so
/// elsewhere nothing makes them).
#[derive(Clone, Copy, Debug)]
pub enum PillAction {
    SelectMode(SelectionMode),
    SwitchRecording(SelectionMode),
    RecordSelected,
    /// The Cancel button or ✕.
    Cancel,
    /// The cancel key pressed while the pill has the keys: the picker closes; a running
    /// recording pauses and a paused one is cancelled (`crate::pause`).
    CancelKey,
    /// The Pause or Resume button.
    TogglePause,
    Finish,
    /// Copy the contact sheet to the clipboard as a PNG.
    CopyImage,
    Inspect,
    DismissCompleted,
}

/// Coordinator state snapshot synced to `NativePill`.
#[derive(Clone, Debug, PartialEq)]
pub struct PillSnapshot {
    pub pres: Pres,
    pub clock: String,
    pub reduced_motion: bool,
    pub style: PillStyle,
    /// The cancel key's code (Settings › Shortcuts): pressed on the pill, it is `CancelKey`.
    pub cancel_key: u16,
}

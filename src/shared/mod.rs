//! What more than one Parley mode uses. Annotate (`crate::capture`, `crate::appshot`,
//! `crate::ax`) and Capture (`crate::features::capture`) both build on these, and nothing here
//! reaches into a mode.
//!
//! - `ax`: the Accessibility tree, a window's outline, the selected text and a browser's URL.
//! - `privacy`: what may be read and kept: sensitive apps, field rules, key masks, URLs.
//! - `screen`: one PNG of one window, by ScreenCaptureKit.
//! - `hotkeys`: the one registry of Parley's Carbon chords (Annotate's Record, Capture).
//! - `settings`: the keys of all three modes in the one config file.
//! - `log`: the log file.
//! - `hub`: the work trail sender: each dictation, annotation and app shot to the Hub.
//! - `t3code`: T3 Code in front with the focus in a thread's composer, the seam where Capture
//!   hands a new thread to a dictation.

pub mod ax;
pub mod hotkeys;
pub mod hub;
pub mod log;
pub mod privacy;
pub mod screen;
pub mod settings;
pub mod speech;
pub mod t3code;

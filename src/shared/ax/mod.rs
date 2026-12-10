//! The Accessibility tree as the modes read it.
//!
//! - `tree`: owned values and `MacTree`, the real `privacy::Tree`.
//! - `walk`: one window's outline and URL, and which Accessibility window is the window
//!   server's window. Popovers and AutoFill panels are skipped.
//! - `window`: an app's Accessibility windows and the Electron switch.
//! - `front`: the front window as Capture reads it: by its window id, with the selected text.
//! - `browser`: a browser's front tab URL, by AppleScript.

pub mod browser;
pub mod front;
pub mod tree;
pub mod walk;
pub mod window;

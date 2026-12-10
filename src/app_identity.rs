//! Which Parley this process is: the live app or Parley Dev. It is read once, from the
//! bundle id of the `.app` that holds this executable, and every per-app path, port, shortcut and
//! command name comes from it, so the two apps can run at the same time without sharing state.
//!
//! Only the live bundle id gives `Live`. Parley Dev.app, `target/debug/parley` and anything
//! else give `Dev`, so a development build never reads or writes the live app's state. Tests see
//! `Live` (the values the rest of the suite asserts) and test `Dev` through its methods.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::capture::{CARBON_CONTROL_KEY, CARBON_OPTION_KEY, CARBON_SHIFT_KEY};

pub const LIVE_BUNDLE_ID: &str = "ai.codecaine.parley";
pub const DEV_BUNDLE_ID: &str = "ai.codecaine.parley.dev";

/// The extension of a capture bundle folder. Bundles made before the rename end in `.scrawl`.
pub const BUNDLE_EXT: &str = "parley";
pub const OLD_BUNDLE_EXT: &str = "scrawl";
/// The manifest inside a bundle. Bundles made before the rename hold `scrawl.json`.
pub const MANIFEST: &str = "parley.json";
pub const OLD_MANIFEST: &str = "scrawl.json";

/// Whether `path` ends in a bundle extension, new (`.parley`) or old (`.scrawl`).
pub fn is_bundle_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == BUNDLE_EXT || ext == OLD_BUNDLE_EXT)
}

/// Whether `name` is a manifest file name, new or old.
pub fn is_manifest_name(name: &std::ffi::OsStr) -> bool {
    name == MANIFEST || name == OLD_MANIFEST
}

/// The manifest of the bundle `dir`: `parley.json`, or `scrawl.json` in a bundle made before the
/// rename. A bundle with neither (one being built) gets `parley.json`. Reads and rewrites both go
/// through this, so an old bundle keeps its one manifest.
pub fn manifest_path(dir: &Path) -> PathBuf {
    let new = dir.join(MANIFEST);
    if new.is_file() {
        return new;
    }
    let old = dir.join(OLD_MANIFEST);
    if old.is_file() { old } else { new }
}

/// The environment variable `name` (`PARLEY_…`), else its name before the rename (`SCRAWL_…`).
pub fn env_os(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).or_else(|| std::env::var_os(old_env_name(name)?))
}

/// `env_os` as a `String`, like `std::env::var`.
pub fn env_var(name: &str) -> Result<String, std::env::VarError> {
    match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => match old_env_name(name) {
            Some(old) => std::env::var(old),
            None => Err(std::env::VarError::NotPresent),
        },
        found => found,
    }
}

fn old_env_name(name: &str) -> Option<String> {
    name.strip_prefix("PARLEY_")
        .map(|rest| format!("SCRAWL_{rest}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// `/Applications/Parley.app`, the app used every day.
    Live,
    /// `~/Applications/Parley Dev.app` or a build run from `target/`.
    Dev,
}

impl Variant {
    /// The variant for this process, read once.
    pub fn current() -> Self {
        static CURRENT: OnceLock<Variant> = OnceLock::new();
        *CURRENT.get_or_init(|| {
            if cfg!(test) {
                return Self::Live;
            }
            let exe = std::env::current_exe().and_then(std::fs::canonicalize).ok();
            Self::from_bundle_id(exe.and_then(|exe| bundle_id_of_executable(&exe)).as_deref())
        })
    }

    pub fn from_bundle_id(bundle_id: Option<&str>) -> Self {
        if bundle_id == Some(LIVE_BUNDLE_ID) {
            Self::Live
        } else {
            Self::Dev
        }
    }

    pub fn bundle_id(self) -> &'static str {
        match self {
            Self::Live => LIVE_BUNDLE_ID,
            Self::Dev => DEV_BUNDLE_ID,
        }
    }

    /// The folder name under `~/.config` and `~/Library/Application Support`.
    pub fn state_folder(self) -> &'static str {
        match self {
            Self::Live => "parley",
            Self::Dev => "parley-dev",
        }
    }

    /// The folder name under `~/Library/Logs` and `~/Movies`.
    pub fn output_folder(self) -> &'static str {
        match self {
            Self::Live => "Parley",
            Self::Dev => "Parley Dev",
        }
    }

    /// `state_folder` before the rename.
    fn old_state_folder(self) -> &'static str {
        match self {
            Self::Live => "scrawl",
            Self::Dev => "scrawl-dev",
        }
    }

    /// `output_folder` before the rename.
    fn old_output_folder(self) -> &'static str {
        match self {
            Self::Live => "Scrawl",
            Self::Dev => "Scrawl Dev",
        }
    }

    /// Each folder of the old name and its Parley name, which `migrate` copies once: config,
    /// Application Support (the captures and the rest of the app's state) and logs. Exports in
    /// `~/Movies` are the person's files and stay where they are.
    pub fn renamed_folders(self, home: &Path) -> Vec<(PathBuf, PathBuf)> {
        let support = home.join("Library/Application Support");
        let logs = home.join("Library/Logs");
        vec![
            (
                home.join(".config").join(self.old_state_folder()),
                home.join(".config").join(self.state_folder()),
            ),
            (
                support.join(self.old_state_folder()),
                support.join(self.state_folder()),
            ),
            (
                logs.join(self.old_output_folder()),
                logs.join(self.output_folder()),
            ),
        ]
    }

    /// The command-line link name (Settings › Agents and the install script).
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Live => "parley",
            Self::Dev => "parley-dev",
        }
    }

    /// The ParleyKit ingest and `sdk.js` server port.
    pub fn ingest_port(self) -> u16 {
        match self {
            Self::Live => 47777,
            Self::Dev => 47778,
        }
    }

    /// The Carbon modifiers of the default Record (S) shortcut. The live default
    /// ⌥⇧ also registers ⌃⌥⇧, ⌘⌥⇧ and ⌃⌥⌘, so Dev uses ⌃⌥, which none of those hold.
    pub fn shortcut_modifiers(self) -> u32 {
        match self {
            Self::Live => CARBON_OPTION_KEY | CARBON_SHIFT_KEY,
            Self::Dev => CARBON_CONTROL_KEY | CARBON_OPTION_KEY,
        }
    }

    /// Whether a default shortcut also answers to its aliases. Only the live app has them: Dev's
    /// aliases would be the live app's keys.
    pub fn shortcut_aliases(self) -> bool {
        self == Self::Live
    }

    /// The default Dictate key: Right Option in the live app, Right Control in Parley Dev, so the
    /// two apps never share it.
    pub fn dictate_key(self) -> crate::shared::hotkeys::modifier::SideModifier {
        use crate::shared::hotkeys::modifier::SideModifier;
        match self {
            Self::Live => SideModifier::RightOption,
            Self::Dev => SideModifier::RightControl,
        }
    }

    /// `~/Library/Application Support/<state folder>/dictations`: the local queue of dictations
    /// (`features::dictate::queue`).
    pub fn dictations_dir(self, home: &Path) -> PathBuf {
        home.join("Library/Application Support")
            .join(self.state_folder())
            .join("dictations")
    }

    /// `~/.config/<state folder>/<file>`.
    pub fn config_file(self, home: &Path, file: &str) -> PathBuf {
        home.join(".config").join(self.state_folder()).join(file)
    }

    /// `~/Library/Application Support/<state folder>/captures`.
    pub fn captures_dir(self, home: &Path) -> PathBuf {
        home.join("Library/Application Support")
            .join(self.state_folder())
            .join("captures")
    }

    pub fn log_dir(self, home: &Path) -> PathBuf {
        home.join("Library/Logs").join(self.output_folder())
    }

    pub fn movies_dir(self, home: &Path) -> PathBuf {
        home.join("Movies").join(self.output_folder())
    }
}

/// The bundle id of the `.app` that holds `exe` (a real path), from its `Contents/Info.plist`.
fn bundle_id_of_executable(exe: &Path) -> Option<String> {
    let app = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))?;
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    bundle_id_in_plist(&plist).map(str::to_owned)
}

/// `CFBundleIdentifier` in an XML property list (`install-app.sh` writes XML).
fn bundle_id_in_plist(plist: &str) -> Option<&str> {
    let (_, rest) = plist.split_once("<key>CFBundleIdentifier</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    let (id, _) = rest.split_once("</string>")?;
    Some(id.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_live_bundle_id_is_live() {
        assert_eq!(Variant::from_bundle_id(Some(LIVE_BUNDLE_ID)), Variant::Live);
        assert_eq!(Variant::from_bundle_id(Some(DEV_BUNDLE_ID)), Variant::Dev);
        assert_eq!(
            Variant::from_bundle_id(Some("dev.kit.scrawl")),
            Variant::Dev
        );
        assert_eq!(Variant::from_bundle_id(None), Variant::Dev, "target/debug");
    }

    #[test]
    fn live_keeps_its_paths_and_dev_gets_its_own() {
        let home = Path::new("/Users/me");
        let live = Variant::Live;
        let dev = Variant::Dev;
        assert_eq!(
            live.config_file(home, "config.json"),
            Path::new("/Users/me/.config/parley/config.json")
        );
        assert_eq!(
            dev.config_file(home, "config.json"),
            Path::new("/Users/me/.config/parley-dev/config.json")
        );
        assert_eq!(
            live.captures_dir(home),
            Path::new("/Users/me/Library/Application Support/parley/captures")
        );
        assert_eq!(
            dev.captures_dir(home),
            Path::new("/Users/me/Library/Application Support/parley-dev/captures")
        );
        assert_eq!(
            live.log_dir(home),
            Path::new("/Users/me/Library/Logs/Parley")
        );
        assert_eq!(
            dev.log_dir(home),
            Path::new("/Users/me/Library/Logs/Parley Dev")
        );
        assert_eq!(live.movies_dir(home), Path::new("/Users/me/Movies/Parley"));
        assert_eq!(
            dev.movies_dir(home),
            Path::new("/Users/me/Movies/Parley Dev")
        );
    }

    #[test]
    fn dev_has_its_own_names_and_port() {
        assert_eq!(Variant::Live.bundle_id(), "ai.codecaine.parley");
        assert_eq!(Variant::Dev.bundle_id(), "ai.codecaine.parley.dev");
        assert_eq!(Variant::Live.command_name(), "parley");
        assert_eq!(Variant::Dev.command_name(), "parley-dev");
        assert_eq!(Variant::Live.ingest_port(), 47777);
        assert_eq!(Variant::Dev.ingest_port(), 47778);
    }

    #[test]
    fn each_old_folder_maps_to_its_parley_name() {
        let home = Path::new("/Users/me");
        let pairs = |variant: Variant| {
            variant
                .renamed_folders(home)
                .into_iter()
                .map(|(old, new)| {
                    (
                        old.display().to_string().replace("/Users/me/", ""),
                        new.display().to_string().replace("/Users/me/", ""),
                    )
                })
                .collect::<Vec<_>>()
        };
        let owned = |list: &[(&str, &str)]| {
            list.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pairs(Variant::Live),
            owned(&[
                (".config/scrawl", ".config/parley"),
                ("Library/Application Support/scrawl", "Library/Application Support/parley"),
                ("Library/Logs/Scrawl", "Library/Logs/Parley"),
            ])
        );
        assert_eq!(
            pairs(Variant::Dev),
            owned(&[
                (".config/scrawl-dev", ".config/parley-dev"),
                (
                    "Library/Application Support/scrawl-dev",
                    "Library/Application Support/parley-dev"
                ),
                ("Library/Logs/Scrawl Dev", "Library/Logs/Parley Dev"),
            ])
        );
    }

    #[test]
    fn an_old_bundle_keeps_its_old_manifest_and_a_new_one_gets_the_new_name() {
        let root = std::env::temp_dir().join(format!("parley-manifest-{}", std::process::id()));
        let old = root.join("a.scrawl");
        let new = root.join("b.parley");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join(OLD_MANIFEST), "{}").unwrap();
        assert_eq!(manifest_path(&old), old.join("scrawl.json"));
        assert_eq!(manifest_path(&new), new.join("parley.json"));
        assert!(is_bundle_path(&old) && is_bundle_path(&new));
        assert!(!is_bundle_path(&root.join("c.zip")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_parley_variable_falls_back_to_its_scrawl_name() {
        assert_eq!(
            old_env_name("PARLEY_CAPTURES_DIR").as_deref(),
            Some("SCRAWL_CAPTURES_DIR")
        );
        assert_eq!(old_env_name("HOME"), None);
        // A name only this test sets, so the parallel suite never sees it.
        let name = format!("PARLEY_FALLBACK_TEST_{}", std::process::id());
        let old = format!("SCRAWL_FALLBACK_TEST_{}", std::process::id());
        assert_eq!(env_var(&name), Err(std::env::VarError::NotPresent));
        unsafe { std::env::set_var(&old, "old") };
        assert_eq!(env_var(&name).as_deref(), Ok("old"));
        assert_eq!(env_os(&name).as_deref(), Some(std::ffi::OsStr::new("old")));
        unsafe { std::env::set_var(&name, "new") };
        assert_eq!(env_var(&name).as_deref(), Ok("new"));
        unsafe {
            std::env::remove_var(&name);
            std::env::remove_var(&old);
        }
    }

    #[test]
    fn the_bundle_id_comes_from_the_app_holding_the_executable() {
        let root = std::env::temp_dir().join(format!("parley-identity-{}", std::process::id()));
        let app = root.join("Parley Dev.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            "<plist><dict>\n  <key>CFBundleExecutable</key>\n  <string>parley</string>\n  \
             <key>CFBundleIdentifier</key>\n  <string>ai.codecaine.parley.dev</string>\n</dict></plist>",
        )
        .unwrap();
        assert_eq!(
            bundle_id_of_executable(&app.join("Contents/MacOS/parley")).as_deref(),
            Some(DEV_BUNDLE_ID)
        );
        assert_eq!(
            bundle_id_of_executable(&root.join("target/debug/parley")),
            None
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

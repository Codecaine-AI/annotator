//! Copies the folders of the old name (Scrawl) to their Parley names, once.
//!
//! Each pair is copied, never moved: the old folder stays whole (upstream Scrawl.app may still use
//! it), and Parley starts on its own copy. A start that finds the Parley folder does nothing, so
//! the copy runs only on the first start after the rename. The copy goes to a temporary folder
//! beside the new one and becomes the new folder in one `rename`, so a crash or a failed copy
//! never leaves a half-filled Parley folder: the next start removes the leftover and copies again.

use std::io;
use std::path::{Path, PathBuf};

use crate::app_identity::Variant;

/// What `migrate_folder` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The Parley folder was already there.
    AlreadyThere,
    /// There is no old folder to copy.
    NothingToCopy,
    /// The old folder was copied to the Parley name.
    Copied,
}

/// Copies each old folder of this app to its Parley name. Runs first thing at every start, before
/// anything reads or makes a Parley folder. A pair that fails is logged to stderr and left for the
/// next start; the app then starts on an empty Parley folder for that pair.
pub fn run_at_start() {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    for (old, new) in Variant::current().renamed_folders(&home) {
        if let Err(error) = migrate_folder(&old, &new) {
            eprintln!(
                "parley: could not copy {} to {}: {error}",
                old.display(),
                new.display()
            );
        }
    }
}

/// The temporary folder beside `new` that a copy goes to before it takes the Parley name.
fn temp_for(new: &Path) -> PathBuf {
    let mut name = new.file_name().unwrap_or_default().to_owned();
    name.push(".migrating");
    new.with_file_name(name)
}

/// Copies `old` to `new` once:
/// 1. If `new` exists, do nothing.
/// 2. Copy `old` to a temporary folder beside `new` (a leftover from a crash is removed first).
/// 3. Rename the temporary folder to `new` in one step.
/// 4. Keep `old`.
///
/// A failed copy removes the temporary folder and leaves `old` whole and no `new`.
pub fn migrate_folder(old: &Path, new: &Path) -> io::Result<Outcome> {
    migrate_folder_with(old, new, copy_tree)
}

fn migrate_folder_with(
    old: &Path,
    new: &Path,
    copy: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<Outcome> {
    if new.symlink_metadata().is_ok() {
        return Ok(Outcome::AlreadyThere);
    }
    if !old.is_dir() {
        return Ok(Outcome::NothingToCopy);
    }
    let temp = temp_for(new);
    if temp.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&temp)?;
    }
    if let Some(parent) = new.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Err(error) = copy(old, &temp) {
        let _ = std::fs::remove_dir_all(&temp);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&temp, new) {
        let _ = std::fs::remove_dir_all(&temp);
        // Another Parley process finished the same copy first.
        if new.is_dir() {
            return Ok(Outcome::AlreadyThere);
        }
        return Err(error);
    }
    Ok(Outcome::Copied)
}

/// Copies the folder `from` to `to` (which must not exist): folders, files and symlinks, with
/// their permissions. `fs::copy` clones each file on APFS, so a large captures folder takes little
/// time and no extra space until one side changes.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir(to)?;
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let dest = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&source)?, &dest)?;
        } else if kind.is_dir() {
            copy_tree(&source, &dest)?;
        } else {
            std::fs::copy(&source, &dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "parley-migrate-{name}-{}-{}",
                std::process::id(),
                crate::make_bundle_id()
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        /// An old folder with a config file and a capture bundle.
        fn old_folder(&self) -> PathBuf {
            let old = self.0.join("scrawl");
            std::fs::create_dir_all(old.join("captures/a.scrawl")).unwrap();
            std::fs::write(old.join("config.json"), r#"{"agentHost":"studio"}"#).unwrap();
            std::fs::write(old.join("captures/a.scrawl/scrawl.json"), "{}").unwrap();
            old
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn assert_old_folder_whole(old: &Path) {
        assert_eq!(
            std::fs::read_to_string(old.join("config.json")).unwrap(),
            r#"{"agentHost":"studio"}"#
        );
        assert!(old.join("captures/a.scrawl/scrawl.json").is_file());
    }

    #[test]
    fn the_first_start_copies_the_old_folder_and_keeps_it() {
        let root = Root::new("fresh");
        let old = root.old_folder();
        let new = root.0.join("parley");
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::Copied);
        assert_eq!(
            std::fs::read_to_string(new.join("config.json")).unwrap(),
            r#"{"agentHost":"studio"}"#
        );
        assert!(new.join("captures/a.scrawl/scrawl.json").is_file());
        assert_old_folder_whole(&old);
        assert!(!temp_for(&new).exists());
    }

    #[test]
    fn a_later_start_changes_nothing() {
        let root = Root::new("again");
        let old = root.old_folder();
        let new = root.0.join("parley");
        migrate_folder(&old, &new).unwrap();
        std::fs::write(new.join("config.json"), "{}").unwrap();
        std::fs::write(old.join("config.json"), r#"{"later":true}"#).unwrap();
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::AlreadyThere);
        assert_eq!(std::fs::read_to_string(new.join("config.json")).unwrap(), "{}");
    }

    #[test]
    fn a_leftover_temp_folder_from_a_crash_is_replaced_by_a_full_copy() {
        let root = Root::new("crash");
        let old = root.old_folder();
        let new = root.0.join("parley");
        let temp = temp_for(&new);
        std::fs::create_dir_all(temp.join("captures")).unwrap();
        std::fs::write(temp.join("half-written"), "x").unwrap();
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::Copied);
        assert!(!new.join("half-written").exists());
        assert!(new.join("captures/a.scrawl/scrawl.json").is_file());
        assert!(!temp.exists());
        assert_old_folder_whole(&old);
    }

    #[test]
    fn a_failed_copy_leaves_the_old_folder_whole_and_no_parley_folder() {
        let root = Root::new("fail");
        let old = root.old_folder();
        let new = root.0.join("parley");
        let half_copy = |from: &Path, to: &Path| {
            std::fs::create_dir(to)?;
            std::fs::copy(from.join("config.json"), to.join("config.json"))?;
            Err(io::Error::other("disk full"))
        };
        assert!(migrate_folder_with(&old, &new, half_copy).is_err());
        assert!(!new.exists());
        assert!(!temp_for(&new).exists());
        assert_old_folder_whole(&old);
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::Copied, "the next start");
    }

    #[test]
    fn an_existing_parley_folder_is_kept_as_it_is() {
        let root = Root::new("present");
        let old = root.old_folder();
        let new = root.0.join("parley");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("config.json"), r#"{"mine":1}"#).unwrap();
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::AlreadyThere);
        assert_eq!(
            std::fs::read_to_string(new.join("config.json")).unwrap(),
            r#"{"mine":1}"#
        );
        assert!(!new.join("captures").exists());
    }

    #[test]
    fn no_old_folder_makes_no_parley_folder() {
        let root = Root::new("none");
        let new = root.0.join("parley");
        assert_eq!(
            migrate_folder(&root.0.join("scrawl"), &new).unwrap(),
            Outcome::NothingToCopy
        );
        assert!(!new.exists());
    }

    #[test]
    fn symlinks_are_copied_as_links() {
        let root = Root::new("links");
        let old = root.old_folder();
        std::os::unix::fs::symlink("captures/a.scrawl", old.join("latest")).unwrap();
        let new = root.0.join("parley");
        migrate_folder(&old, &new).unwrap();
        assert_eq!(
            std::fs::read_link(new.join("latest")).unwrap(),
            Path::new("captures/a.scrawl")
        );
    }
}

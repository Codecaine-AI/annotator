//! Copies the folders of the old name (Scrawl) to their Parley names, once.
//!
//! Each pair is copied, never moved: the old folder stays whole (upstream Scrawl.app may still use
//! it), and Parley starts on its own copy. A start that finds the Parley folder does nothing, so
//! the copy runs only on the first start after the rename. The copy goes to a temporary folder
//! beside the new one and becomes the new folder in one exclusive `rename`, so a crash or a failed
//! copy never leaves a half-filled Parley folder: the next start removes the leftover and copies
//! again. A lock file beside the new folder lets only one process copy a pair at a time.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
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

/// A pair that could not be copied.
#[derive(Debug)]
pub struct Failure {
    pub old: PathBuf,
    pub new: PathBuf,
    pub error: io::Error,
    /// Whether the start must stop: see `stops_the_start`.
    pub fatal: bool,
}

impl Failure {
    /// The text the command line prints and the app's alert shows.
    pub fn message(&self) -> String {
        format!(
            "Parley could not copy {} to {}: {}\n\nParley did not start. Your Scrawl data is unchanged.",
            self.old.display(),
            self.new.display(),
            self.error
        )
    }
}

/// Copies each old folder of this app to its Parley name, and returns the pairs that failed.
/// Runs first thing at every start, before anything reads or makes a Parley folder.
///
/// A failed config or Application Support pair is fatal (`stops_the_start`): the caller stops the
/// start before anything makes that Parley folder, because a Parley folder made then would stop
/// every later start from copying the old data. A failed log pair is only printed to stderr:
/// logs are disposable, and the app starts on a new log folder.
pub fn run_at_start() -> Vec<Failure> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut failures = Vec::new();
    for (old, new) in Variant::current().renamed_folders(&home) {
        if let Err(error) = migrate_folder(&old, &new) {
            eprintln!(
                "parley: could not copy {} to {}: {error}",
                old.display(),
                new.display()
            );
            let fatal = stops_the_start(&new, &home);
            failures.push(Failure {
                old,
                new,
                error,
                fatal,
            });
        }
    }
    failures
}

/// Whether a failed copy to `new` must stop the start: every pair but the logs.
fn stops_the_start(new: &Path, home: &Path) -> bool {
    !new.starts_with(home.join("Library/Logs"))
}

/// `new` with `suffix` added to its file name, beside it.
fn beside(new: &Path, suffix: &str) -> PathBuf {
    let mut name = new.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    new.with_file_name(name)
}

/// The temporary folder beside `new` that a copy goes to before it takes the Parley name.
fn temp_for(new: &Path) -> PathBuf {
    beside(new, ".migrating")
}

/// Copies `old` to `new` once:
/// 1. Take the pair's lock (`<new>.migrating.lock`), waiting for another process that holds it.
/// 2. If `new` exists, do nothing.
/// 3. Copy `old` to a temporary folder beside `new` (a leftover from a crash is removed first).
/// 4. Rename the temporary folder to `new` in one step that fails if `new` exists.
/// 5. Keep `old`.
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
    // Checked before the lock too, so a later start makes no lock file.
    if new.symlink_metadata().is_ok() {
        return Ok(Outcome::AlreadyThere);
    }
    if !old.is_dir() {
        return Ok(Outcome::NothingToCopy);
    }
    if let Some(parent) = new.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _lock = lock(&beside(new, ".migrating.lock"))?;
    // Another process may have finished the copy while this one waited.
    if new.symlink_metadata().is_ok() {
        return Ok(Outcome::AlreadyThere);
    }
    // Only the lock holder gets here, so a temp folder now is a leftover from a crash.
    let temp = temp_for(new);
    if temp.symlink_metadata().is_ok() {
        remove_tree(&temp)?;
    }
    if let Err(error) = copy(old, &temp) {
        let _ = remove_tree(&temp);
        return Err(error);
    }
    if let Err(error) = rename_exclusive(&temp, new) {
        let _ = remove_tree(&temp);
        return Err(error);
    }
    Ok(Outcome::Copied)
}

/// An exclusive advisory lock (`flock`) on `path`, held until the file is dropped.
fn lock(path: &Path) -> io::Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(file);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Renames `from` to `to`, failing if `to` exists in any form (`renamex_np` with `RENAME_EXCL`):
/// a plain `rename` would replace an empty folder that appeared at `to`.
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Removes the folder `path`, giving each folder in it write permission first, so a read-only
/// folder copied from the old folder can't keep a leftover alive.
fn remove_tree(path: &Path) -> io::Result<()> {
    make_writable(path);
    std::fs::remove_dir_all(path)
}

fn make_writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = path.symlink_metadata() else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    let mode = meta.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o700));
    }
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            make_writable(&entry.path());
        }
    }
}

/// Copies the folder `from` to `to` (which must not exist): folders, files and symlinks, with
/// their permissions and their modified and created times (History and Recent Captures order
/// bundles by them). A folder gets its permissions and times after its entries are in, so a
/// read-only folder copies too. `fs::copy` clones each file on APFS, so a large captures folder
/// takes little time and no extra space until one side changes.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir(to)?;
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
            copy_times(&source, &dest)?;
        }
    }
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    copy_times(from, to)
}

/// Gives `to` the modified, accessed and created times of `from`.
fn copy_times(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::macos::fs::FileTimesExt;
    let meta = std::fs::metadata(from)?;
    let mut times = std::fs::FileTimes::new()
        .set_modified(meta.modified()?)
        .set_accessed(meta.accessed()?);
    if let Ok(created) = meta.created() {
        times = times.set_created(created);
    }
    File::open(to)?.set_times(times)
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
            let _ = remove_tree(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn only_a_failed_config_or_support_copy_stops_the_start() {
        let home = Path::new("/Users/me");
        let stops = |variant: Variant| {
            variant
                .renamed_folders(home)
                .iter()
                .map(|(_, new)| stops_the_start(new, home))
                .collect::<Vec<_>>()
        };
        // Config, Application Support, logs.
        assert_eq!(stops(Variant::Live), [true, true, false]);
        assert_eq!(stops(Variant::Dev), [true, true, false]);
    }

    #[test]
    fn two_processes_starting_at_once_copy_the_pair_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};
        let root = Root::new("race");
        let old = root.old_folder();
        let new = root.0.join("parley");
        let copies = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(2));
        let starts: Vec<_> = (0..2)
            .map(|_| {
                let (old, new) = (old.clone(), new.clone());
                let (copies, barrier) = (Arc::clone(&copies), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    let slow_copy = |from: &Path, to: &Path| {
                        copies.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        copy_tree(from, to)
                    };
                    barrier.wait();
                    migrate_folder_with(&old, &new, slow_copy).unwrap()
                })
            })
            .collect();
        let mut outcomes: Vec<_> = starts.into_iter().map(|t| t.join().unwrap()).collect();
        outcomes.sort_by_key(|o| format!("{o:?}"));
        assert_eq!(outcomes, [Outcome::AlreadyThere, Outcome::Copied]);
        assert_eq!(copies.load(Ordering::SeqCst), 1);
        assert!(new.join("captures/a.scrawl/scrawl.json").is_file());
        assert_eq!(
            std::fs::read_to_string(new.join("config.json")).unwrap(),
            r#"{"agentHost":"studio"}"#
        );
        assert!(!temp_for(&new).exists());
        assert_old_folder_whole(&old);
    }

    #[test]
    fn a_read_only_folder_is_copied_with_its_permissions() {
        let root = Root::new("readonly");
        let old = root.old_folder();
        std::fs::create_dir(old.join("locked")).unwrap();
        std::fs::write(old.join("locked/kept.txt"), "kept").unwrap();
        set_mode(&old.join("locked"), 0o555);
        let new = root.0.join("parley");
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::Copied);
        assert_eq!(
            std::fs::read_to_string(new.join("locked/kept.txt")).unwrap(),
            "kept"
        );
        assert_eq!(mode(&new.join("locked")), 0o555);
        assert_eq!(mode(&old.join("locked")), 0o555);
    }

    #[test]
    fn a_leftover_holding_a_read_only_folder_is_removed() {
        let root = Root::new("readonly-leftover");
        let old = root.old_folder();
        let new = root.0.join("parley");
        let stuck = temp_for(&new).join("locked");
        std::fs::create_dir_all(&stuck).unwrap();
        std::fs::write(stuck.join("half"), "x").unwrap();
        set_mode(&stuck, 0o555);
        assert_eq!(migrate_folder(&old, &new).unwrap(), Outcome::Copied);
        assert!(!new.join("locked").exists());
        assert!(!temp_for(&new).exists());
    }

    #[test]
    fn a_copy_keeps_the_times_bundles_are_ordered_by() {
        use std::os::macos::fs::FileTimesExt;
        let root = Root::new("times");
        let old = root.old_folder();
        let bundle = old.join("captures/a.scrawl");
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000);
        let times = std::fs::FileTimes::new()
            .set_modified(then)
            .set_created(then);
        File::open(&bundle).unwrap().set_times(times).unwrap();
        File::open(bundle.join("scrawl.json"))
            .unwrap()
            .set_times(times)
            .unwrap();
        let new = root.0.join("parley");
        migrate_folder(&old, &new).unwrap();
        for path in ["captures/a.scrawl", "captures/a.scrawl/scrawl.json"] {
            let meta = std::fs::metadata(new.join(path)).unwrap();
            assert_eq!(meta.modified().unwrap(), then, "{path}");
            assert_eq!(meta.created().unwrap(), then, "{path}");
        }
    }

    #[test]
    fn the_final_rename_never_replaces_a_folder_that_appeared() {
        let root = Root::new("exclusive");
        let from = root.0.join("from");
        let to = root.0.join("to");
        std::fs::create_dir(&from).unwrap();
        std::fs::create_dir(&to).unwrap();
        assert!(rename_exclusive(&from, &to).is_err());
        assert!(from.is_dir());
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

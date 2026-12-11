//! Where app shots stay: `~/Library/Caches/<bundle id>/capture/shot-<ms>/` with `shot.json`
//! and `window.png`, so Parley and Parley Dev keep their own. An app shot is kept for
//! `KEEP` after it was taken, whether its post worked or not, and then deleted (`sweep`),
//! unless the caller still needs it: the cache is also the Hub sender's queue of app shots.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long an app shot stays in the cache. The alignment names no time; 7 days is the plan's
/// default.
pub const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often a running Parley sweeps the cache, besides at launch and on each press.
pub const SWEEP_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

const PREFIX: &str = "shot-";

/// The cache folder of this copy of Parley, by its bundle id.
pub fn root(home: &Path, bundle_id: &str) -> PathBuf {
    home.join("Library/Caches").join(bundle_id).join("capture")
}

fn millis(at: SystemTime) -> u128 {
    at.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// A new, empty folder for one app shot taken at `now` (mode 0700). A second shot in the same
/// millisecond gets the next free name.
pub fn new_shot_dir(root: &Path, now: SystemTime) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    let base = millis(now);
    for n in 0..1_000_u128 {
        let dir = root.join(format!("{PREFIX}{}", base + n));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("no free app shot folder"))
}

/// When an app shot folder was made: the time in its name, else its modified time.
fn taken_at(dir: &Path) -> Option<SystemTime> {
    let named = dir
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(PREFIX))
        .and_then(|ms| ms.parse::<u64>().ok())
        .map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
    named.or_else(|| std::fs::metadata(dir).and_then(|m| m.modified()).ok())
}

/// Deletes every app shot in `root` taken more than `KEEP` before `now`, except one that `keep`
/// holds on to (an app shot the Hub has not taken yet). Returns how many went.
/// Anything in `root` that is not an app shot folder is left alone.
pub fn sweep(root: &Path, now: SystemTime, keep: impl Fn(&Path) -> bool) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let dir = entry.path();
        let is_shot = dir.is_dir()
            && dir
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(PREFIX));
        if !is_shot {
            continue;
        }
        let expired = taken_at(&dir)
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age > KEEP);
        if expired && !keep(&dir) && std::fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "parley-capture-cache-{name}-{}-{}",
            std::process::id(),
            millis(SystemTime::now())
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn app_shots_stay_seven_days_and_then_go_while_other_files_stay() {
        let root = temp("sweep");
        let day = Duration::from_secs(24 * 60 * 60);
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let old = new_shot_dir(&root, now - 8 * day).unwrap();
        std::fs::write(old.join("shot.json"), "{}").unwrap();
        let recent = new_shot_dir(&root, now - 6 * day).unwrap();
        let stranger = root.join("notes");
        std::fs::create_dir_all(&stranger).unwrap();

        assert_eq!(sweep(&root, now, |_| false), 1);
        assert!(!old.exists());
        assert!(recent.exists());
        assert!(stranger.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_shots_in_one_millisecond_get_two_folders() {
        let root = temp("same-ms");
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let a = new_shot_dir(&root, now).unwrap();
        let b = new_shot_dir(&root, now).unwrap();
        assert_ne!(a, b);
        let _ = std::fs::remove_dir_all(&root);
    }
}

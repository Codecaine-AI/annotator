//! The local queue of dictations: one JSON file each in `~/Library/Application Support/parley/
//! dictations/` (`parley-dev` in Parley Dev), mode 0600 in a 0700 folder. Each one waits there,
//! oldest first, until the Hub takes it (`shared::hub` sends it, then `remove`s it). With no
//! Hub nothing takes it, so it stays.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How the words reached the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Delivery {
    /// Written into the focused field by Accessibility.
    Accessibility,
    /// Pasted, the field showed the words, and the clipboard was put back.
    Paste,
    /// Pasted into a web or Electron field that shows neither caret nor length, so taken as
    /// done; the clipboard was put back.
    PasteUnverified,
    /// No field took them: they were left on the clipboard.
    Clipboard,
    /// Not inserted (the insert failed).
    None,
}

/// One dictation as the queue keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dictation {
    pub id: String,
    /// Unix ms when it started.
    pub started_at_ms: u64,
    /// The time heard, pauses left out.
    pub duration_ms: u64,
    pub text: String,
    /// `deepgram` or `apple` (`shared::speech::Engine::id`).
    pub engine: String,
    /// Why Apple Speech made it although Deepgram was preferred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// The bundle id of the app it went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    pub delivery: Delivery,
}

/// Adds `dictation` to the queue in `dir`. The file appears whole or not at all.
pub fn enqueue(dir: &Path, dictation: &Dictation) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let name = file_name(dictation);
    let path = dir.join(&name);
    let partial = dir.join(format!(".{name}.partial"));
    let bytes = serde_json::to_vec_pretty(dictation).map_err(std::io::Error::other)?;
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&partial)
        .and_then(|mut file| {
            std::io::Write::write_all(&mut file, &bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written.map(|()| path)
}

/// `<started ms>-<id>.json`: the names sort oldest first.
fn file_name(dictation: &Dictation) -> String {
    let id: String = dictation
        .id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("{:013}-{id}.json", dictation.started_at_ms)
}

/// Every dictation that waits in `dir`, oldest first. A file that cannot be read is skipped.
pub fn pending(dir: &Path) -> Vec<(PathBuf, Dictation)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|e| e == "json")
                && !path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let dictation = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            Some((path, dictation))
        })
        .collect()
}

/// Takes the dictation `id` out of the queue, once the Hub has it. Whether it was there.
#[cfg_attr(not(test), allow(dead_code))] // The sender removes the file it posted by its path.
pub fn remove(dir: &Path, id: &str) -> bool {
    pending(dir)
        .into_iter()
        .find(|(_, dictation)| dictation.id == id)
        .is_some_and(|(path, _)| std::fs::remove_file(path).is_ok())
}

/// This copy of Parley's queue folder.
pub fn root() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    crate::app_identity::Variant::current().dictations_dir(&home)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "parley-dictate-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    }

    pub(crate) fn dictation(id: &str, started_at_ms: u64) -> Dictation {
        Dictation {
            id: id.into(),
            started_at_ms,
            duration_ms: 2_000,
            text: format!("words of {id}"),
            engine: "deepgram".into(),
            fallback: None,
            app: Some("com.apple.TextEdit".into()),
            delivery: Delivery::Accessibility,
        }
    }

    #[test]
    fn dictations_wait_oldest_first_until_taken() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("queue");
        let newer = dictation("b2", 1_800_000_002_000);
        let older = dictation("a1", 1_800_000_001_000);
        let path = enqueue(&dir, &newer).unwrap();
        enqueue(&dir, &older).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let waiting: Vec<Dictation> = pending(&dir).into_iter().map(|(_, d)| d).collect();
        assert_eq!(waiting, [older.clone(), newer.clone()]);
        // Nothing takes them but the Hub.
        assert_eq!(pending(&dir).len(), 2);
        assert!(remove(&dir, "a1"));
        assert!(!remove(&dir, "a1"));
        assert_eq!(pending(&dir).into_iter().map(|(_, d)| d).collect::<Vec<_>>(), [newer]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_or_partial_file_is_skipped_and_an_id_cannot_leave_the_folder() {
        let dir = temp("broken");
        enqueue(&dir, &dictation("../../x", 5)).unwrap();
        std::fs::write(dir.join("0000000000001-bad.json"), b"{").unwrap();
        std::fs::write(dir.join(".0000000000002-p.json.partial"), b"{}").unwrap();
        let waiting = pending(&dir);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].0, dir.join("0000000000005-x.json"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_queue_folder_is_an_empty_queue() {
        assert!(pending(&temp("none")).is_empty());
    }
}

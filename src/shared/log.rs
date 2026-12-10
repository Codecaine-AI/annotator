//! Parley's log: `~/Library/Logs/Parley/parley.log` (`Parley Dev` in Parley Dev), and stderr.

use std::path::PathBuf;

/// `~/Library/Logs/Parley` (`Parley Dev` in Parley Dev).
pub fn log_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| crate::app_identity::Variant::current().log_dir(&home))
}

/// One line with the time in ms, to stderr and the log file. Tests write only to stderr.
pub fn parley_log(msg: impl AsRef<str>) {
    use std::io::Write;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let line = format!("[{ts}] {}\n", msg.as_ref());
    eprint!("{line}");
    // Tests log fixture failures on purpose; keep them out of the user's real log.
    if cfg!(test) {
        return;
    }
    let Some(dir) = log_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("parley.log"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

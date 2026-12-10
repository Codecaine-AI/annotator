//! The front tab's URL of a browser, through AppleScript. Annotate's dev-site routing and
//! Capture both ask here. The first time macOS asks whether Parley may control the browser
//! (Automation); a denial or no answer in time gives no URL, never an error.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::shared::log::parley_log;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    /// Chrome, Brave, Arc, Edge, Vivaldi, Chromium: `URL of active tab of front window`.
    Chromium,
    /// Safari: `URL of current tab of front window`.
    Safari,
}

pub fn browser_kind(bundle_id: &str) -> Option<Browser> {
    const CHROMIUM: [&str; 6] = [
        "com.google.chrome",
        "com.brave.browser",
        "company.thebrowser.browser",
        "com.microsoft.edgemac",
        "com.vivaldi.vivaldi",
        "org.chromium.chromium",
    ];
    let id = bundle_id.to_ascii_lowercase();
    if id == "com.apple.safari" || id == "com.apple.safaritechnologypreview" {
        return Some(Browser::Safari);
    }
    // Beta, dev, nightly, and canary channels add a suffix.
    CHROMIUM
        .iter()
        .any(|base| id == *base || id.strip_prefix(base).is_some_and(|s| s.starts_with('.')))
        .then_some(Browser::Chromium)
}

pub fn safe_bundle_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
}

/// The front tab's URL in the browser `bundle_id`, through AppleScript. The first time macOS
/// asks whether Parley may control the browser; while that prompt is up this waits a few
/// seconds, then gives up for this capture. A denial just returns `None`.
pub fn browser_tab_url(bundle_id: &str) -> Option<String> {
    let kind = browser_kind(bundle_id)?;
    if !safe_bundle_id(bundle_id) {
        return None;
    }
    let tab = match kind {
        Browser::Chromium => "active tab",
        Browser::Safari => "current tab",
    };
    let script = format!(
        "tell application id \"{bundle_id}\"\nif (count of windows) is 0 then return \"\"\nreturn URL of {tab} of front window\nend tell"
    );
    let output = run_with_timeout(
        Command::new("/usr/bin/osascript").args(["-e", &script]),
        Duration::from_secs(6),
    )?;
    if !output.status.success() {
        parley_log(format!(
            "browser: couldn't read the {bundle_id} tab ({})",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
        return None;
    }
    let url = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!url.is_empty()).then_some(url)
}

pub(crate) fn run_with_timeout(
    command: &mut Command,
    timeout: Duration,
) -> Option<std::process::Output> {
    use std::io::Read as _;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    // Read as it's written: output larger than a pipe's buffer would otherwise stall the child.
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Some(std::process::Output {
                    status,
                    stdout: stdout.join().ok()?,
                    stderr: stderr.join().ok()?,
                });
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                parley_log("gave up waiting on a subprocess");
                return None;
            }
        }
    }
}

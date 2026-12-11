//! Capture, Parley's app-shot mode. One press of its chord (⌥⇧C, ⌃⌥C in Parley Dev) or the
//! menu's Capture item:
//!
//! 1. The front app: a sensitive app (`privacy::is_sensitive_app`) ends here with only its app
//!    name. Nothing is read from it and no image is taken.
//! 2. `shared::ax::front`: the front window by its window id, its title, document, outline and
//!    selected text. Popovers, AutoFill panels and sheets are skipped. No proven window gives
//!    an app shot with only the app name.
//! 3. A browser's tab URL by AppleScript (`shared::ax::browser`); a denied Automation grant
//!    gives no URL, not a failed press.
//! 4. `shared::screen::window_png`: one PNG of that window alone, only for an app shot that
//!    withholds nothing.
//! 5. `shot.json` and `window.png` go to the cache (`cache`), and the AppShotItem is posted
//!    (`intake`).
//! 6. T3 Code opens on the new intake thread (`intake::thread_link`). The outcome names that
//!    thread (`Outcome::opened`) so the coordinator can start a dictation into its composer
//!    (`shared::t3code`). A failed post, a link with no thread, a sensitive app and a browser's
//!    own page name none: no dictation follows them.
//!
//! A press while one runs does nothing (`Press`): one press opens at most one link, and the
//! server merges overlapping posts of the same window and selection into one Intake. A failed
//! capture or post keeps the app shot in the cache and says so in the bar; so does a good one.
//! A message that comes while Annotate has the bar waits for it.
//!
//! Capture builds only on `crate::shared`, never on Annotate's modules.

pub mod cache;
pub mod intake;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::shared::ax::front::WindowRead;
use crate::shared::ax::walk::window_url;
use crate::shared::log::parley_log;
use crate::shared::privacy;
use crate::shared::screen::FrontApp;
use crate::shared::t3code::OpenedThread;

use self::intake::{AppShotItem, Launched, PostFailed};

/// What one press read of the front window, as `shot.json` keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppShot {
    pub app: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bundle_id: String,
    #[serde(default)]
    pub title: String,
    /// `AXSelectedText` of the focused element, at most 8,000 characters. Left out in a field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    /// The browser tab's URL, else the web area's, without query and fragment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// `AXDocument` as a file path (a Preview PDF).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// The visible text outline, one element a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<String>,
    /// `window.png` beside this file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    /// Why fields are missing: `sensitive app`, `no window`, `browser page`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld: Option<String>,
    /// Why only the image is missing: `sheet` (a sheet or a drawer, such as a sign-in or
    /// password dialog, may be attached to the window). The text stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_withheld: Option<String>,
}

/// The file path of a `file://` URL, without its query and fragment, else `None`. They are cut
/// before the path is decoded, so a `%3F` or `%23` in a file name stays in it.
fn file_path(document: &str) -> Option<String> {
    let rest = document.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut out = Vec::new();
    let bytes = path.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[at] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(at + 1).copied().and_then(hex),
                bytes.get(at + 2).copied().and_then(hex),
            )
        {
            out.push((hi * 16 + lo) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok().filter(|p| p.starts_with('/'))
}

fn is_web(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// The app shot of the front app from what was read, under the privacy policy's last word.
/// A sensitive app, or an app with no proven window, gives its name and bundle id only. A
/// browser's own page (by its tab URL, its document or its top web area, never a frame in a
/// page) keeps its title and URL and loses its outline, selection and image. A window that may
/// have a sheet attached loses its image only.
pub fn shot_of(front: &FrontApp, read: WindowRead, tab_url: Option<String>) -> AppShot {
    let bundle_id = front.bundle_id.clone().unwrap_or_default();
    let mut shot = AppShot {
        app: privacy::text(&front.name).unwrap_or_default(),
        bundle_id: bundle_id.clone(),
        ..AppShot::default()
    };
    let bundle = front.bundle_id.as_deref();
    if privacy::is_sensitive_app(bundle) {
        shot.withheld = Some("sensitive app".into());
        return shot;
    }
    if read.window.is_none() {
        shot.withheld = Some("no window".into());
        return shot;
    }
    let raw_title = read
        .window
        .as_ref()
        .map(|w| w.title.clone())
        .filter(|t| !t.trim().is_empty())
        .or(read.title.clone())
        .unwrap_or_default();
    shot.title = privacy::window_title(bundle, &raw_title);
    let web_document = read.document.as_deref().filter(|d| is_web(d));
    let ax_url = window_url(web_document, &read.outline.urls).filter(|u| is_web(u));
    shot.url = tab_url
        .clone()
        .or(ax_url)
        .as_deref()
        .and_then(privacy::url)
        .filter(|u| !u.is_empty());
    shot.document = read
        .document
        .as_deref()
        .and_then(file_path)
        .and_then(|p| privacy::clip(&p, privacy::MAX_CHARS));
    let internal = tab_url
        .iter()
        .chain(read.document.iter())
        .chain(read.outline.urls.first())
        .any(|u| privacy::is_internal_url(u));
    if internal {
        shot.withheld = Some("browser page".into());
        return shot;
    }
    if read.sheet {
        shot.image_withheld = Some("sheet".into());
    }
    shot.selection = read.selection.as_deref().and_then(privacy::selection);
    if !read.outline.lines.is_empty() {
        shot.outline = Some(read.outline.lines.join("\n"));
    }
    shot
}

/// The item posted for `shot` saved at `shot_path`: only an http or https URL goes.
pub fn item_of(shot: &AppShot, shot_path: &Path) -> AppShotItem {
    AppShotItem {
        app: shot.app.clone(),
        bundle_id: shot.bundle_id.clone(),
        title: shot.title.clone(),
        url: shot.url.clone().filter(|u| is_web(u)),
        selection: shot.selection.clone().filter(|s| !s.trim().is_empty()),
        shot_path: Some(shot_path.to_string_lossy().into_owned()),
    }
}

/// What a press ended with, as the bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// One short line for the bar.
    pub message: String,
    pub failed: bool,
    /// The app shot's folder in the cache, when one was written.
    pub shot_dir: Option<PathBuf>,
    /// The new intake thread T3 Code opened on, when a dictation may follow (`follows_up`).
    pub opened: Option<OpenedThread>,
}

impl Outcome {
    fn failed(message: impl Into<String>, shot_dir: Option<PathBuf>) -> Self {
        Self {
            message: message.into(),
            failed: true,
            shot_dir,
            opened: None,
        }
    }
}

/// Whether a dictation may follow the app shot `shot`: not after a sensitive app or a browser's
/// own page (a password manager's page), so the microphone never opens on the heels of one.
pub fn follows_up(shot: &AppShot) -> bool {
    !matches!(
        shot.withheld.as_deref(),
        Some("sensitive app" | "browser page")
    )
}

/// What a press asks of the Mac, the server and T3 Code. `Live` is the real one.
pub trait Outside {
    fn front_app(&self) -> Option<FrontApp>;
    /// The front window of the app `pid`.
    fn read_window(&self, pid: i32) -> WindowRead;
    /// The front tab's URL when `bundle_id` is a browser; `None` when Automation is denied.
    fn tab_url(&self, bundle_id: &str) -> Option<String>;
    fn window_png(&self, window_id: u32) -> Result<Vec<u8>, String>;
    fn post(&self, item: &AppShotItem) -> Result<Launched, PostFailed>;
    /// Opens a `t3code://` link in T3 Code.
    fn open(&self, link: &str) -> Result<(), String>;
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    std::io::Write::write_all(&mut file, bytes)
}

/// One press: reads the front window, writes its app shot to `cache_root`, posts it and opens
/// its thread. Expired app shots are swept first, except those `keep` holds on to.
pub fn run(
    outside: &dyn Outside,
    cache_root: &Path,
    now: SystemTime,
    keep: &dyn Fn(&Path) -> bool,
) -> Outcome {
    let swept = cache::sweep(cache_root, now, keep);
    if swept > 0 {
        parley_log(format!("Capture: deleted {swept} expired app shots"));
    }
    let Some(front) = outside.front_app() else {
        return Outcome::failed("Nothing to capture: no app is in front", None);
    };
    let sensitive = privacy::is_sensitive_app(front.bundle_id.as_deref());
    let read = if sensitive {
        WindowRead::default()
    } else {
        outside.read_window(front.pid)
    };
    let window_id = read.window.as_ref().map(|w| w.id);
    // A tab URL only for a window that gives an app shot: none for a sensitive app or no window.
    let tab_url = match (&front.bundle_id, window_id) {
        (Some(bundle_id), Some(_)) if !sensitive => outside.tab_url(bundle_id),
        _ => None,
    };
    let mut shot = shot_of(&front, read, tab_url);
    let dir = match cache::new_shot_dir(cache_root, now) {
        Ok(dir) => dir,
        Err(error) => {
            parley_log(format!("Capture: no cache folder: {error}"));
            return Outcome::failed("Not captured: the cache folder could not be made", None);
        }
    };
    // Only a shot that withholds nothing has an image: not a sensitive app, an app with no
    // proven window, a browser's own page, nor a window that may have a sheet attached.
    if let (None, None, Some(id)) = (&shot.withheld, &shot.image_withheld, window_id) {
        match outside.window_png(id) {
            Ok(png) => {
                let path = dir.join("window.png");
                match write_private(&path, &png) {
                    Ok(()) => shot.image_path = Some(path.to_string_lossy().into_owned()),
                    Err(error) => parley_log(format!("Capture: window.png not saved: {error}")),
                }
            }
            Err(error) => parley_log(format!("Capture: no window image: {error}")),
        }
    }
    let shot_path = dir.join("shot.json");
    let json = serde_json::to_vec_pretty(&shot).unwrap_or_default();
    if let Err(error) = write_private(&shot_path, &json) {
        parley_log(format!("Capture: shot.json not saved: {error}"));
        return Outcome::failed("Not captured: the app shot could not be saved", Some(dir));
    }
    // The work trail sender takes it from the cache to the Hub.
    crate::shared::hub::nudge();
    if shot.bundle_id.is_empty() {
        return Outcome::failed(
            format!("Not sent: {} has no bundle id", shot.app),
            Some(dir),
        );
    }
    let launched = match outside.post(&item_of(&shot, &shot_path)) {
        Ok(launched) => launched,
        Err(failed) => {
            parley_log(format!(
                "Capture: post failed, kept {}: {}",
                dir.display(),
                failed.detail()
            ));
            return Outcome::failed(failed.short(), Some(dir));
        }
    };
    let link = intake::thread_link(&launched);
    parley_log(format!(
        "Capture: Intake {} thread {} opens {link}",
        launched.intake_id, launched.thread_id
    ));
    if let Err(error) = outside.open(&link) {
        parley_log(format!("Capture: T3 Code did not open: {error}"));
        return Outcome::failed("Sent to Intake, but T3 Code did not open", Some(dir));
    }
    // Only a link to the thread itself: `t3code://app` opens whatever thread was open last.
    let opened = launched
        .environment_id
        .clone()
        .filter(|_| follows_up(&shot))
        .map(|environment_id| OpenedThread {
            link,
            environment_id,
            thread_id: launched.thread_id.clone(),
        });
    Outcome {
        message: if launched.environment_id.is_some() {
            "Sent to Intake".into()
        } else {
            "Sent to Intake: find its thread in T3 Code".into()
        },
        failed: false,
        shot_dir: Some(dir),
        opened,
    }
}

/// Lets one press run at a time: a second press while one runs gets `None`, so a double press
/// opens one thread link, never two.
pub struct Press;

static RUNNING: AtomicBool = AtomicBool::new(false);

impl Press {
    pub fn begin() -> Option<Self> {
        (!RUNNING.swap(true, Ordering::AcqRel)).then_some(Self)
    }
}

impl Drop for Press {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

/// Where a press posts its app shot now (`intake::server_address`), with `configured` as
/// Parley's `captureServer`: else `KS_API_URL` from the environment or the machine env file.
/// Tests read neither.
pub fn server_in_use(configured: Option<&str>) -> String {
    if cfg!(test) {
        return intake::server_address(configured, None, None);
    }
    let env = std::env::var("KS_API_URL").ok();
    let file = dirs::home_dir()
        .and_then(|home| std::fs::read_to_string(home.join(intake::MACHINE_ENV_IN_HOME)).ok());
    intake::server_address(configured, env.as_deref(), file.as_deref())
}

#[cfg(target_os = "macos")]
pub use live::{cache_root, run_live};

#[cfg(target_os = "macos")]
mod live {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use super::intake::{self, AppShotItem, Launched, PostFailed};
    use super::{Outcome, Outside, run};
    use crate::shared::ax::front::WindowRead;
    use crate::shared::screen::FrontApp;

    /// The real Mac, Knowledge server and T3 Code.
    pub struct Live {
        pub server: String,
    }

    impl Live {
        /// With the server address from the config, the environment or the machine env file.
        pub fn new() -> Self {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
            let config_path = crate::app_identity::env_os("PARLEY_CONFIG")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    crate::app_identity::Variant::current().config_file(&home, "config.json")
                });
            let config = std::fs::read(&config_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .unwrap_or_default();
            let configured = config.get("captureServer").and_then(|v| v.as_str());
            Self {
                server: super::server_in_use(configured),
            }
        }
    }

    impl Outside for Live {
        fn front_app(&self) -> Option<FrontApp> {
            crate::shared::screen::front_app()
        }

        fn read_window(&self, pid: i32) -> WindowRead {
            let raw = objc2::rc::autoreleasepool(|_| crate::shared::screen::raw_windows());
            crate::shared::ax::front::read(pid, &raw)
        }

        fn tab_url(&self, bundle_id: &str) -> Option<String> {
            crate::shared::ax::browser::browser_kind(bundle_id)?;
            crate::shared::ax::browser::browser_tab_url(bundle_id)
        }

        fn window_png(&self, window_id: u32) -> Result<Vec<u8>, String> {
            crate::shared::screen::window_png(window_id)
        }

        fn post(&self, item: &AppShotItem) -> Result<Launched, PostFailed> {
            intake::post(&self.server, item)
        }

        fn open(&self, link: &str) -> Result<(), String> {
            let output = std::process::Command::new("/usr/bin/open")
                .arg(link)
                .output()
                .map_err(|e| e.to_string())?;
            if output.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
            }
        }
    }

    /// This copy of Parley's cache folder (`cache::root`, by its bundle id).
    pub fn cache_root() -> PathBuf {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        super::cache::root(&home, crate::app_identity::Variant::current().bundle_id())
    }

    /// One press on the real Mac. Runs off the main thread: the read, the image and the post
    /// can take seconds.
    pub fn run_live() -> Outcome {
        run(
            &Live::new(),
            &cache_root(),
            SystemTime::now(),
            &crate::shared::hub::shot_waits(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::ax::walk::Outline;
    use crate::shared::screen::RawWindow;
    use std::cell::RefCell;
    use std::time::{Duration, UNIX_EPOCH};

    /// A front app and its window, a server that answers `post`, and a record of what was asked.
    struct Fake {
        front: FrontApp,
        read: WindowRead,
        tab: Option<String>,
        post: Result<Launched, PostFailed>,
        asked: RefCell<Vec<String>>,
        posted: RefCell<Vec<AppShotItem>>,
    }

    impl Fake {
        fn new(name: &str, bundle_id: &str, read: WindowRead) -> Self {
            Self {
                front: FrontApp {
                    pid: 42,
                    name: name.into(),
                    bundle_id: Some(bundle_id.into()),
                },
                read,
                tab: None,
                post: Ok(Launched {
                    intake_id: "int_1".into(),
                    thread_id: "thread_1".into(),
                    environment_id: Some("env".into()),
                }),
                asked: RefCell::default(),
                posted: RefCell::default(),
            }
        }
    }

    impl Outside for Fake {
        fn front_app(&self) -> Option<FrontApp> {
            Some(self.front.clone())
        }
        fn read_window(&self, _: i32) -> WindowRead {
            self.asked.borrow_mut().push("read".into());
            self.read.clone()
        }
        fn tab_url(&self, _: &str) -> Option<String> {
            self.asked.borrow_mut().push("tab".into());
            self.tab.clone()
        }
        fn window_png(&self, _: u32) -> Result<Vec<u8>, String> {
            self.asked.borrow_mut().push("png".into());
            Ok(b"PNG".to_vec())
        }
        fn post(&self, item: &AppShotItem) -> Result<Launched, PostFailed> {
            self.posted.borrow_mut().push(item.clone());
            self.post.clone()
        }
        fn open(&self, link: &str) -> Result<(), String> {
            self.asked.borrow_mut().push(format!("open {link}"));
            Ok(())
        }
    }

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "parley-capture-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    }

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    fn browser_window() -> WindowRead {
        WindowRead {
            window: Some(RawWindow {
                id: 7,
                pid: 42,
                owner: "Google Chrome".into(),
                title: "All Code Is Slop - YouTube".into(),
                bounds: [0.0, 25.0, 1200.0, 800.0],
                layer: 0,
                alpha: 1.0,
            }),
            title: None,
            document: Some("https://www.youtube.com/watch?v=abc".into()),
            outline: Outline {
                lines: vec!["web area".into(), "  heading \"All Code Is Slop\"".into()],
                nodes: 2,
                truncated: None,
                urls: vec!["https://www.youtube.com/watch?v=abc".into()],
                sheet: false,
            },
            selection: Some("small diff gates".into()),
            sheet: false,
        }
    }

    fn saved(outcome: &Outcome) -> AppShot {
        let dir = outcome.shot_dir.as_ref().expect("a shot folder");
        serde_json::from_slice(&std::fs::read(dir.join("shot.json")).unwrap()).unwrap()
    }

    #[test]
    fn one_press_saves_the_app_shot_posts_it_and_opens_its_thread() {
        let root = temp("press");
        let mut fake = Fake::new("Google Chrome", "com.google.Chrome", browser_window());
        fake.tab = Some("https://www.youtube.com/watch?v=abc&t=10#c".into());
        let outcome = run(&fake, &root, now(), &|_| false);
        assert!(!outcome.failed, "{outcome:?}");
        let dir = outcome.shot_dir.clone().unwrap();
        let shot = saved(&outcome);
        assert_eq!(
            shot,
            AppShot {
                app: "Google Chrome".into(),
                bundle_id: "com.google.Chrome".into(),
                title: "All Code Is Slop - YouTube".into(),
                selection: Some("small diff gates".into()),
                url: Some("https://www.youtube.com/watch".into()),
                document: None,
                outline: Some("web area\n  heading \"All Code Is Slop\"".into()),
                image_path: Some(dir.join("window.png").to_string_lossy().into_owned()),
                withheld: None,
                image_withheld: None,
            }
        );
        assert_eq!(std::fs::read(dir.join("window.png")).unwrap(), b"PNG");
        assert_eq!(
            fake.posted.borrow().as_slice(),
            [AppShotItem {
                app: "Google Chrome".into(),
                bundle_id: "com.google.Chrome".into(),
                title: "All Code Is Slop - YouTube".into(),
                url: Some("https://www.youtube.com/watch".into()),
                selection: Some("small diff gates".into()),
                shot_path: Some(dir.join("shot.json").to_string_lossy().into_owned()),
            }]
        );
        assert_eq!(
            fake.asked.borrow().last().unwrap(),
            "open t3code://threads/env/thread_1"
        );
        assert_eq!(
            outcome.opened,
            Some(OpenedThread {
                link: "t3code://threads/env/thread_1".into(),
                environment_id: "env".into(),
                thread_id: "thread_1".into(),
            }),
            "a dictation may follow"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn privacy_no_dictation_follows_a_sensitive_app_a_browsers_own_page_or_a_failed_post() {
        let root = temp("no-follow-up");
        let fake = Fake::new("1Password", "com.1password.1password", browser_window());
        let outcome = run(&fake, &root, now(), &|_| false);
        assert!(!outcome.failed, "the name alone is still sent");
        assert_eq!(outcome.opened, None);

        let mut fake = Fake::new("Google Chrome", "com.google.Chrome", browser_window());
        fake.tab = Some("chrome://password-manager/passwords".into());
        let outcome = run(&fake, &root, now() + Duration::from_millis(1), &|_| false);
        assert_eq!(outcome.opened, None);

        let mut fake = Fake::new("Google Chrome", "com.google.Chrome", browser_window());
        fake.post = Err(PostFailed::NotLaunched {
            intake_id: "int_1".into(),
            error: "T3 Code is not running".into(),
        });
        let outcome = run(&fake, &root, now() + Duration::from_millis(2), &|_| false);
        assert!(outcome.failed);
        assert_eq!(outcome.opened, None);

        // A launch that names no environment opens the app, not the thread: no dictation.
        let mut fake = Fake::new("Google Chrome", "com.google.Chrome", browser_window());
        fake.post = Ok(Launched {
            intake_id: "int_1".into(),
            thread_id: "thread_1".into(),
            environment_id: None,
        });
        let outcome = run(&fake, &root, now() + Duration::from_millis(3), &|_| false);
        assert!(!outcome.failed);
        assert_eq!(outcome.opened, None);

        // A window with no proven window is no privacy withhold: a dictation may follow.
        let fake = Fake::new(
            "Finder",
            "com.apple.finder",
            WindowRead {
                window: None,
                ..browser_window()
            },
        );
        let outcome = run(&fake, &root, now() + Duration::from_millis(4), &|_| false);
        assert!(outcome.opened.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn privacy_a_sensitive_app_gives_only_its_name_no_read_and_no_image() {
        let root = temp("sensitive");
        let fake = Fake::new("1Password", "com.1password.1password", browser_window());
        let outcome = run(&fake, &root, now(), &|_| false);
        assert_eq!(
            saved(&outcome),
            AppShot {
                app: "1Password".into(),
                bundle_id: "com.1password.1password".into(),
                withheld: Some("sensitive app".into()),
                ..AppShot::default()
            }
        );
        assert!(!outcome.shot_dir.unwrap().join("window.png").exists());
        assert!(
            !fake
                .asked
                .borrow()
                .iter()
                .any(|a| a == "read" || a == "png" || a == "tab"),
            "{:?}",
            fake.asked.borrow()
        );
        let posted = fake.posted.borrow();
        assert_eq!(
            (
                posted[0].title.as_str(),
                &posted[0].selection,
                &posted[0].url
            ),
            ("", &None, &None)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_denied_automation_grant_still_gives_an_app_shot_with_the_pages_own_address() {
        let root = temp("no-automation");
        let fake = Fake::new("Google Chrome", "com.google.Chrome", browser_window());
        let outcome = run(&fake, &root, now(), &|_| false);
        assert!(!outcome.failed);
        assert_eq!(
            saved(&outcome).url.as_deref(),
            Some("https://www.youtube.com/watch")
        );

        let mut read = browser_window();
        read.document = None;
        read.outline.urls.clear();
        let fake = Fake::new("Google Chrome", "com.google.Chrome", read);
        let outcome = run(&fake, &root, now() + Duration::from_millis(1), &|_| false);
        assert!(!outcome.failed);
        assert_eq!(saved(&outcome).url, None);
        assert_eq!(fake.posted.borrow()[0].url, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_post_says_so_and_keeps_the_app_shot_without_opening_anything() {
        let root = temp("failed");
        let mut fake = Fake::new(
            "Preview",
            "com.apple.Preview",
            WindowRead {
                document: Some("file:///Users/kit/Deck%20v2.pdf".into()),
                ..browser_window()
            },
        );
        fake.post = Err(PostFailed::Unreachable("connection refused".into()));
        let outcome = run(&fake, &root, now(), &|_| false);
        assert!(outcome.failed);
        assert_eq!(
            outcome.message,
            "Not sent: the Knowledge server did not answer"
        );
        let dir = outcome.shot_dir.clone().unwrap();
        assert!(dir.join("shot.json").exists() && dir.join("window.png").exists());
        assert_eq!(
            saved(&outcome).document.as_deref(),
            Some("/Users/kit/Deck v2.pdf")
        );
        assert!(!fake.asked.borrow().iter().any(|a| a.starts_with("open")));
        assert_eq!(outcome.opened, None, "a failed post starts no dictation");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn privacy_a_browsers_own_page_keeps_no_outline_or_selection() {
        let mut read = browser_window();
        read.document = Some("chrome://password-manager/passwords".into());
        let shot = shot_of(
            &FrontApp {
                pid: 42,
                name: "Google Chrome".into(),
                bundle_id: Some("com.google.Chrome".into()),
            },
            read,
            None,
        );
        assert_eq!(shot.withheld.as_deref(), Some("browser page"));
        assert_eq!((shot.outline, shot.selection), (None, None));
    }

    fn chrome() -> FrontApp {
        FrontApp {
            pid: 42,
            name: "Google Chrome".into(),
            bundle_id: Some("com.google.Chrome".into()),
        }
    }

    #[test]
    fn privacy_a_browsers_own_page_by_its_tab_url_has_no_outline_selection_or_image() {
        let root = temp("internal-tab");
        for (at, page) in [
            "chrome://settings/passwords",
            "edge://wallet",
            "about:preferences",
            "safari-resource:/ErrorPage.html",
        ]
        .into_iter()
        .enumerate()
        {
            let mut fake = Fake::new("Google Chrome", "com.google.Chrome", browser_window());
            fake.tab = Some(page.into());
            let outcome = run(
                &fake,
                &root,
                now() + Duration::from_millis(at as u64),
                &|_| false,
            );
            let shot = saved(&outcome);
            assert_eq!(shot.withheld.as_deref(), Some("browser page"), "{page}");
            assert_eq!(
                (&shot.outline, &shot.selection, &shot.image_path),
                (&None, &None, &None),
                "{page}"
            );
            assert!(!fake.asked.borrow().iter().any(|a| a == "png"), "{page}");
            assert_eq!(fake.posted.borrow()[0].selection, None, "{page}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn privacy_an_app_with_no_proven_window_gives_only_its_name_and_no_image() {
        let root = temp("no-window");
        let read = WindowRead {
            window: None,
            ..browser_window()
        };
        let mut fake = Fake::new("Google Chrome", "com.google.Chrome", read);
        fake.tab = Some("https://www.youtube.com/watch?v=abc".into());
        let outcome = run(&fake, &root, now(), &|_| false);
        assert_eq!(
            saved(&outcome),
            AppShot {
                app: "Google Chrome".into(),
                bundle_id: "com.google.Chrome".into(),
                withheld: Some("no window".into()),
                ..AppShot::default()
            }
        );
        assert!(!fake.asked.borrow().iter().any(|a| a == "png"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_documents_query_and_fragment_go_before_its_path_is_decoded() {
        let shot = |document: &str| {
            let read = WindowRead {
                document: Some(document.into()),
                ..browser_window()
            };
            shot_of(&chrome(), read, None).document
        };
        assert_eq!(
            shot("file:///Users/kit/a.html?token=my%20SECRET").as_deref(),
            Some("/Users/kit/a.html")
        );
        assert_eq!(
            shot("file:///Users/kit/My%20File#SECRET").as_deref(),
            Some("/Users/kit/My File")
        );
        assert_eq!(
            shot("file:///Users/kit/Why%3F%20%23notes.md").as_deref(),
            Some("/Users/kit/Why? #notes.md")
        );
    }

    #[test]
    fn privacy_a_selection_is_masked_again_whatever_reads_it() {
        let read = WindowRead {
            selection: Some(format!("key ghp_{}", "a".repeat(36))),
            ..browser_window()
        };
        assert_eq!(
            shot_of(&chrome(), read, None).selection.as_deref(),
            Some("key [***]")
        );
    }

    #[test]
    fn privacy_a_window_with_a_sheet_keeps_its_text_but_gives_no_image() {
        let root = temp("sheet");
        let read = WindowRead {
            sheet: true,
            ..browser_window()
        };
        let fake = Fake::new("Google Chrome", "com.google.Chrome", read);
        let outcome = run(&fake, &root, now(), &|_| false);
        assert!(!outcome.failed, "{outcome:?}");
        let shot = saved(&outcome);
        assert_eq!(
            (shot.withheld.as_deref(), shot.image_withheld.as_deref()),
            (None, Some("sheet"))
        );
        assert_eq!(shot.image_path, None);
        assert_eq!(shot.selection.as_deref(), Some("small diff gates"));
        assert!(shot.outline.is_some() && shot.url.is_some());
        assert!(!outcome.shot_dir.unwrap().join("window.png").exists());
        assert!(!fake.asked.borrow().iter().any(|a| a == "png"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_blank_frame_in_a_page_does_not_make_it_a_browsers_own_page() {
        let mut read = browser_window();
        read.outline.urls.push("about:blank".into());
        read.outline.urls.push("about:srcdoc".into());
        let shot = shot_of(&chrome(), read, None);
        assert_eq!(shot.withheld, None);
        assert_eq!(shot.selection.as_deref(), Some("small diff gates"));

        for page in [
            "brave://wallet",
            "vivaldi://settings",
            "chrome-extension://abc/vault.html",
            "arc://settings",
            "safari-web-extension://abc/popup.html",
        ] {
            let shot = shot_of(&chrome(), browser_window(), Some(page.into()));
            assert_eq!(shot.withheld.as_deref(), Some("browser page"), "{page}");
        }
    }

    #[test]
    fn an_app_with_no_proven_window_is_not_asked_for_its_tab() {
        let root = temp("no-window-tab");
        let read = WindowRead {
            window: None,
            ..browser_window()
        };
        let fake = Fake::new("Google Chrome", "com.google.Chrome", read);
        run(&fake, &root, now(), &|_| false);
        assert!(!fake.asked.borrow().iter().any(|a| a == "tab"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_second_press_while_one_runs_starts_nothing() {
        let first = Press::begin().expect("the first press runs");
        assert!(Press::begin().is_none());
        drop(first);
        assert!(Press::begin().is_some());
    }
}

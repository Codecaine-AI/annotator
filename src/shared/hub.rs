//! The work trail: Parley sends each dictation (a transcript), each annotation (a finished capture
//! bundle) and each app shot to the Hub (`server/` in this repo) with `POST /v1/records`, from the
//! local copies it keeps anyway, and tries again while the Hub is away.
//!
//! | Kind       | Waits in                                  | Sent once it is              | Then             |
//! |------------|-------------------------------------------|------------------------------|------------------|
//! | transcript | the dictation queue (`dictate::queue`)    | queued                       | taken off the queue |
//! | appshot    | the app shot cache (`capture::cache`)     | in the cache (7 days, longer while it waits for a set Hub) | marked as sent   |
//! | annotation | the captures folder                       | made after the sender first ran, and finished | marked as sent |
//!
//! The client id of each record is the id Parley gave it (the dictation id, the `shot-<ms>`
//! folder, the bundle id), so a post that is sent twice makes one record on the Hub.
//!
//! Where it goes (`target_in`): `hubUrl` in Parley's config, else (in Parley, not Parley Dev)
//! the addresses of the Transcriber Hub client in `~/.config/transcriber-hub-client/config.json`.
//! The device token is that folder's `token` file (mode 600), or the file `hubTokenFile` names.
//! An https address needs the client's `hub-cert.pem` and its public-key pin; plain http is taken
//! only for a loopback address (`server/`'s `bun dev`). With no address or no token, or with
//! `hubUrl` set to `"off"`, the sender is off: it logs why once, and Parley runs as before.
//!
//! `curl` posts each record. Its `--config` comes on stdin and holds the Authorization header, so
//! the token is never on a command line; the body is a mode-600 file in the sender's folder.

use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::app_identity::Variant;
use crate::shared::log::parley_log;

/// The Transcriber Hub client's folder under the home folder: `config.json`, `hub-cert.pem`,
/// `token`.
pub const CLIENT_DIR_IN_HOME: &str = ".config/transcriber-hub-client";
/// How often the sender looks for new records while the Hub answers.
pub const EVERY: Duration = Duration::from_secs(60);
/// The longest wait between tries while the Hub is away.
pub const MOST_WAIT: Duration = Duration::from_secs(30 * 60);
/// The most bytes of files one annotation sends, before base64. The Hub takes a body of up to
/// 512 MiB; base64 makes 300 MB into 400 MB. A bundle over it goes without its video, then its
/// audio, then its frames.
pub const MOST_FILE_BYTES: u64 = 300_000_000;
/// A bundle whose manifest changed this recently may still be written.
pub const SETTLE: Duration = Duration::from_secs(30);

/// Where and how to reach the Hub. `Debug` leaves out the token.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    /// Base URLs in the order to try, without a trailing slash.
    pub addresses: Vec<String>,
    pub token: String,
    /// The Hub certificate, for https addresses.
    pub ca: Option<PathBuf>,
    /// `sha256//<base64>` as curl's `--pinnedpubkey` takes it, for https addresses.
    pub pin: Option<String>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("addresses", &self.addresses)
            .field("ca", &self.ca)
            .field("pin", &self.pin)
            .finish_non_exhaustive()
    }
}

/// Why the sender is off. Never holds the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Off {
    /// `hubUrl` is `"off"`.
    TurnedOff,
    NoAddress,
    NoToken(String),
    NoUsableAddress(String),
}

impl Off {
    pub fn reason(&self) -> String {
        match self {
            Self::TurnedOff => "hubUrl is \"off\"".into(),
            Self::NoAddress => {
                "no Hub address (hubUrl, or the Transcriber Hub client's config)".into()
            }
            Self::NoToken(why) => format!("no device token: {why}"),
            Self::NoUsableAddress(why) => format!("no usable Hub address: {why}"),
        }
    }
}

fn is_loopback(host: &str) -> bool {
    let host = host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// The Hub target from Parley's `config`, the variant and the Hub client folder. Each value is
/// read from these, so tests give their own.
pub fn target_in(config: &Value, variant: Variant, client_dir: &Path) -> Result<Target, Off> {
    let client: Value = std::fs::read(client_dir.join("config.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let hub_url = config.get("hubUrl").and_then(Value::as_str);
    if hub_url.is_some_and(|text| text.trim() == "off") {
        return Err(Off::TurnedOff);
    }
    let configured: Vec<String> = hub_url
        .map(|text| {
            text.split(',')
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty())
                .collect()
        })
        .unwrap_or_default();
    // Parley Dev never sends to the live Hub on its own: only to the hubUrl its config names.
    let addresses = if !configured.is_empty() {
        configured
    } else if variant == Variant::Live {
        client["addresses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    if addresses.is_empty() {
        return Err(Off::NoAddress);
    }
    let token_file = config.get("hubTokenFile").and_then(Value::as_str);
    // `~/…` or an absolute path, as `capturesDir` takes it.
    let token_path = token_file
        .and_then(crate::handoff::configured_captures_dir)
        .unwrap_or_else(|| client_dir.join("token"));
    let token = read_token(&token_path)?;
    let ca = client_dir.join("hub-cert.pem");
    let ca = ca.is_file().then_some(ca);
    let pin = client["pin"]
        .as_str()
        .and_then(|pin| pin.strip_prefix("sha256/"))
        .filter(|b64| {
            b64.len() == 44
                && b64.ends_with('=')
                && b64
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))
        })
        .map(|b64| format!("sha256//{b64}"));
    let mut usable = Vec::new();
    let mut refused = Vec::new();
    for address in addresses {
        let Some(address) = crate::features::capture::intake::valid_server(&address) else {
            refused.push(format!("{address} is not an http or https address"));
            continue;
        };
        let host = address
            .split_once("://")
            .map(|(_, rest)| rest.split('/').next().unwrap_or_default())
            .unwrap_or_default();
        if address.starts_with("https://") {
            if ca.is_none() || pin.is_none() {
                refused.push(format!("{address} needs the Hub certificate and pin"));
                continue;
            }
        } else if !is_loopback(host) {
            refused.push(format!("{address} is plain http and not this Mac"));
            continue;
        }
        usable.push(address);
    }
    if usable.is_empty() {
        return Err(Off::NoUsableAddress(refused.join("; ")));
    }
    Ok(Target {
        addresses: usable,
        token,
        ca,
        pin,
    })
}

fn read_token(path: &Path) -> Result<String, Off> {
    use std::os::unix::fs::PermissionsExt;
    let name = path.display();
    let meta = std::fs::metadata(path).map_err(|_| Off::NoToken(format!("{name} is missing")))?;
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(Off::NoToken(format!("{name} must be mode 600")));
    }
    let token = std::fs::read_to_string(path)
        .map_err(|_| Off::NoToken(format!("{name} cannot be read")))?
        .trim()
        .to_owned();
    if token.is_empty() || !token.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err(Off::NoToken(format!("{name} holds no token")));
    }
    Ok(token)
}

// ---------------------------------------------------------------- the post

/// How the Hub answered one post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 200: the Hub has the record.
    Stored(Value),
    /// No address answered.
    Unreachable(String),
    /// Any other status, with the Hub's error code.
    Status { status: u16, code: String },
}

impl Answer {
    /// A refusal of this record that a later try would get again: it is set aside.
    fn refused(&self) -> bool {
        matches!(self, Self::Status { status, .. } if matches!(status, 400 | 403 | 404 | 409 | 413 | 422))
    }
}

/// curl's `--config` text: the Authorization header, quoted as curl's config reads it.
fn curl_config(token: &str) -> String {
    let quoted = token.replace('\\', "\\\\").replace('"', "\\\"");
    format!("header = \"authorization: Bearer {quoted}\"\n")
}

/// curl's arguments for posting `body` to `address`.
pub fn curl_args(target: &Target, address: &str, body: &Path) -> Vec<String> {
    let mut args: Vec<String> = [
        "--silent",
        "--show-error",
        "--max-time",
        "900",
        "--connect-timeout",
        "5",
        "--config",
        "-",
        "--request",
        "POST",
        "--header",
        "content-type: application/json",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push("--data-binary".into());
    args.push(format!("@{}", body.display()));
    if address.starts_with("https://") {
        if let Some(ca) = &target.ca {
            args.push("--cacert".into());
            args.push(ca.display().to_string());
        }
        if let Some(pin) = &target.pin {
            args.push("--pinnedpubkey".into());
            args.push(pin.clone());
        }
    }
    args.push("--write-out".into());
    args.push("\n%{http_code}".into());
    args.push(format!("{address}/v1/records"));
    args
}

fn read_answer(output: &str) -> Answer {
    let (answer, status) = output.rsplit_once('\n').unwrap_or(("", output));
    let status: u16 = status.trim().parse().unwrap_or(0);
    if status == 0 {
        return Answer::Unreachable("no answer".into());
    }
    let json: Value = serde_json::from_str(answer).unwrap_or_default();
    if status == 200 {
        return Answer::Stored(json);
    }
    let code = json["error"]
        .as_str()
        .map_or_else(|| format!("HTTP {status}"), str::to_owned);
    Answer::Status { status, code }
}

/// Posts the body file to the first address of `target` that answers.
pub fn post(target: &Target, body: &Path) -> Answer {
    let mut last = Answer::Unreachable("no address".into());
    for address in &target.addresses {
        let spawned = Command::new("/usr/bin/curl")
            .args(curl_args(target, address, body))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => return Answer::Unreachable(format!("curl did not start: {error}")),
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(curl_config(&target.token).as_bytes());
        }
        let Ok(output) = child.wait_with_output() else {
            last = Answer::Unreachable("curl did not finish".into());
            continue;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        let answer = read_answer(&text);
        if let Answer::Unreachable(_) = answer {
            // curl's own message names the address and the TLS or connect error, never the token.
            let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            last = Answer::Unreachable(if why.is_empty() {
                "no answer".into()
            } else {
                why
            });
            continue;
        }
        return answer;
    }
    last
}

// ---------------------------------------------------------------- bodies

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.len();
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let v = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= n {
                out.push(B64[((v >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A Unix time in ms as an ISO 8601 UTC time with ms (`2026-12-10T09:30:00.123Z`).
pub fn iso_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        ms % 1000
    )
}

/// One file of a record, read from disk only while the body is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileOut {
    pub name: String,
    pub role: &'static str,
    pub content_type: &'static str,
    pub path: PathBuf,
    pub bytes: u64,
}

impl FileOut {
    fn of(dir: &Path, name: &str, role: &'static str, content_type: &'static str) -> Option<Self> {
        let path = dir.join(name);
        let meta = std::fs::symlink_metadata(&path).ok()?;
        meta.is_file().then(|| Self {
            name: name.to_owned(),
            role,
            content_type,
            path,
            bytes: meta.len(),
        })
    }
}

/// Writes `{...head, "files": [...]}` to `out`, each file's bytes as base64, read in pieces.
fn write_body(
    out: &mut impl std::io::Write,
    head: &Value,
    files: &[FileOut],
) -> std::io::Result<()> {
    let text = serde_json::to_string(head).map_err(std::io::Error::other)?;
    // The files list goes after the head's last key.
    let open = text
        .strip_suffix('}')
        .filter(|open| open.starts_with('{') && open.len() > 1)
        .ok_or_else(|| std::io::Error::other("the head is not a JSON object with keys"))?;
    out.write_all(open.as_bytes())?;
    out.write_all(b",\"files\":[")?;
    for (i, file) in files.iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        let meta = json!({"name": file.name, "role": file.role, "content_type": file.content_type});
        let meta = serde_json::to_string(&meta).map_err(std::io::Error::other)?;
        out.write_all(meta.strip_suffix('}').unwrap_or(&meta).as_bytes())?;
        out.write_all(b",\"base64\":\"")?;
        let mut reader = std::fs::File::open(&file.path)?;
        let mut buf = vec![0_u8; 3 * 64 * 1024];
        loop {
            let mut filled = 0;
            while filled < buf.len() {
                let n = reader.read(&mut buf[filled..])?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled == 0 {
                break;
            }
            out.write_all(base64(&buf[..filled]).as_bytes())?;
            if filled < buf.len() {
                break;
            }
        }
        out.write_all(b"\"}")?;
    }
    out.write_all(b"]}")
}

/// A body file in `dir`, mode 600, that is removed when dropped.
struct BodyFile(PathBuf);

impl BodyFile {
    fn write(dir: &Path, head: &Value, files: &[FileOut]) -> std::io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let path = dir.join(format!(
            ".body-{}-{}.json",
            std::process::id(),
            crate::now_epoch_ms()
        ));
        let _ = std::fs::remove_file(&path);
        let body = Self(path);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&body.0)?;
        let mut out = std::io::BufWriter::new(file);
        write_body(&mut out, head, files)?;
        out.flush()?;
        Ok(body)
    }
}

impl Drop for BodyFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

// ---------------------------------------------------------------- the three kinds

/// The body of a dictation.
pub fn transcript_body(d: &crate::features::dictate::queue::Dictation) -> Value {
    let delivery = serde_json::to_value(d.delivery).unwrap_or(Value::Null);
    json!({
        "kind": "transcript",
        "client_id": d.id,
        "transcript": {
            "recorded_at": iso_ms(d.started_at_ms),
            "duration_seconds": d.duration_ms as f64 / 1000.0,
            "engine": d.engine,
            "text": d.text,
            "app": d.app,
            "delivery": delivery,
            "fallback": d.fallback,
        }
    })
}

/// The ms in an app shot folder's name `shot-<ms>`.
fn shot_ms(dir: &Path) -> Option<u64> {
    dir.file_name()?
        .to_str()?
        .strip_prefix("shot-")?
        .parse()
        .ok()
}

/// The body head and files of the app shot in `dir`, or `None` when it has no readable
/// `shot.json`.
pub fn app_shot_post(dir: &Path) -> Option<(String, Value, Vec<FileOut>)> {
    let ms = shot_ms(dir)?;
    let client = format!("shot-{ms}");
    let shot: crate::features::capture::AppShot =
        serde_json::from_slice(&std::fs::read(dir.join("shot.json")).ok()?).ok()?;
    let head = json!({
        "kind": "appshot",
        "client_id": client,
        "app_shot": {
            "taken_at": iso_ms(ms),
            "app": shot.app,
            "bundle_id": (!shot.bundle_id.is_empty()).then_some(&shot.bundle_id),
            "title": shot.title,
            "url": shot.url,
            "selection": shot.selection,
            "document": shot.document,
            "outline": shot.outline,
            "withheld": shot.withheld,
            "image_withheld": shot.image_withheld,
        }
    });
    let files = FileOut::of(dir, "window.png", "image", "image/png")
        .into_iter()
        .collect();
    Some((client, head, files))
}

/// Whether the bundle in `dir` is finished: a manifest that has settled, and no transcript, crash
/// recovery or build still to come.
fn bundle_ready(dir: &Path, now: std::time::SystemTime) -> bool {
    let manifest = crate::app_identity::manifest_path(dir);
    let settled = std::fs::metadata(&manifest)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| now.duration_since(at).ok())
        .is_some_and(|age| age >= SETTLE);
    settled
        && !dir.join(crate::speech_model::PENDING).exists()
        && !dir.join(crate::recover::UNFINISHED).exists()
        && !dir.join(crate::recover::RECOVERING).exists()
}

/// The content type of a video or audio file Parley writes, by its extension.
fn media_type(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "wav" => Some("audio/wav"),
        _ => None,
    }
}

/// The body head and files of the finished bundle in `dir`: its transcript, marks and summary,
/// and its manifest, summary, contact sheet, frames, audio and video, under `MOST_FILE_BYTES`.
pub fn annotation_post(dir: &Path) -> Option<(String, u64, Value, Vec<FileOut>)> {
    let (dir, bundle) = crate::handoff::load_bundle(dir).ok()?;
    let summary = std::fs::read_to_string(dir.join("summary.md")).ok();
    let head = json!({
        "kind": "annotation",
        "client_id": bundle.id,
        "annotation": {
            "created_at": iso_ms(bundle.created_at_ms),
            "duration_seconds": bundle.duration_ms as f64 / 1000.0,
            "app": bundle.target.app,
            "bundle_id": bundle.target.bundle_id,
            "window_title": bundle.target.window_title,
            "transcript": bundle.transcript.text,
            "marks": bundle.marks,
            "summary": summary,
        }
    });
    let manifest = crate::app_identity::manifest_path(&dir);
    let manifest_name = manifest.file_name()?.to_str()?.to_owned();
    let mut files: Vec<FileOut> = Vec::new();
    files.extend(FileOut::of(
        &dir,
        &manifest_name,
        "manifest",
        "application/json",
    ));
    files.extend(FileOut::of(&dir, "summary.md", "summary", "text/markdown"));
    files.extend(FileOut::of(
        &dir,
        &bundle.contact_sheet,
        "contact-sheet",
        "image/png",
    ));
    let mut frames: Vec<FileOut> = bundle
        .keyframes
        .iter()
        .filter(|k| k.file.ends_with(".png"))
        .filter_map(|k| FileOut::of(&dir, &k.file, "frame", "image/png"))
        .collect();
    frames.sort_by(|a, b| a.name.cmp(&b.name));
    frames.dedup_by(|a, b| a.name == b.name);
    let audio_name = bundle.audio.clone().unwrap_or_else(|| "audio.wav".into());
    let audio = media_type(&audio_name)
        .filter(|t| t.starts_with("audio/"))
        .and_then(|t| FileOut::of(&dir, &audio_name, "audio", t));
    let video_name = bundle
        .video
        .clone()
        .unwrap_or_else(|| "recording.mp4".into());
    let video = media_type(&video_name)
        .filter(|t| t.starts_with("video/"))
        .and_then(|t| FileOut::of(&dir, &video_name, "video", t));
    let total = |files: &[FileOut],
                 frames: &[FileOut],
                 audio: &Option<FileOut>,
                 video: &Option<FileOut>| {
        files
            .iter()
            .chain(frames)
            .chain(audio)
            .chain(video)
            .map(|f| f.bytes)
            .sum::<u64>()
    };
    let (mut audio, mut video) = (audio, video);
    if total(&files, &frames, &audio, &video) > MOST_FILE_BYTES {
        video = None;
    }
    if total(&files, &frames, &audio, &video) > MOST_FILE_BYTES {
        audio = None;
    }
    if total(&files, &frames, &audio, &video) > MOST_FILE_BYTES {
        frames.clear();
    }
    files.extend(frames);
    files.extend(audio);
    files.extend(video);
    // The Hub names a file by a relative path of letters, digits and `. _ -`.
    files.retain(|f| {
        f.name.split('/').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        })
    });
    Some((bundle.id.clone(), bundle.created_at_ms, head, files))
}

// ---------------------------------------------------------------- one pass

/// Counts `step` into `result`; false when the pass must stop.
fn tally(step: Step, result: &mut Pass) -> bool {
    match step {
        Step::Sent => result.sent += 1,
        Step::Rejected => result.rejected += 1,
        Step::Skipped => {}
        Step::Stop(why) => {
            result.stopped = Some(why);
            return false;
        }
    }
    true
}

/// The folders the sender reads and writes.
#[derive(Clone, Debug)]
pub struct Places {
    pub dictations: PathBuf,
    pub shots: PathBuf,
    pub captures: PathBuf,
    /// `~/Library/Application Support/parley/hub` (`parley-dev` in Parley Dev): `since`, `sent/`,
    /// `rejected/` and the body files while they are posted.
    pub state: PathBuf,
}

impl Places {
    /// This copy of Parley's folders.
    pub fn current() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let variant = Variant::current();
        Self {
            dictations: crate::features::dictate::queue::root(),
            shots: crate::features::capture::cache::root(&home, variant.bundle_id()),
            captures: crate::handoff::default_captures_dir(),
            state: home
                .join("Library/Application Support")
                .join(variant.state_folder())
                .join("hub"),
        }
    }

    fn mark(&self, folder: &str, kind: &str, client: &str) -> PathBuf {
        let safe: String = client
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.state.join(folder).join(kind).join(safe)
    }

    fn done(&self, kind: &str, client: &str) -> bool {
        self.mark("sent", kind, client).exists() || self.mark("rejected", kind, client).exists()
    }

    fn record(&self, folder: &str, kind: &str, client: &str, text: &str) {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let path = self.mark(folder, kind, client);
        if let Some(parent) = path.parent() {
            let _ = std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent);
        }
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut f| f.write_all(text.as_bytes()));
    }

    /// When the sender first ran (Unix ms): annotations made before it are not sent. Written on
    /// the first call.
    pub fn since(&self, now_ms: u64) -> u64 {
        let path = self.state.join("since");
        if let Some(ms) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return ms;
        }
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.state);
        let _ = std::fs::write(&path, now_ms.to_string());
        now_ms
    }
}

/// Whether the cache sweep must keep the app shot in `dir`: a Hub is set (`hub` names an
/// address, even one the sender cannot use yet) and the shot has a `shot.json` the sender posts
/// but no sent or rejected mark. With no Hub, or once it is marked, the cache's 7 days apply.
pub fn waits_for_hub(hub: &Result<Target, Off>, places: &Places, dir: &Path) -> bool {
    let set = !matches!(hub, Err(Off::TurnedOff | Off::NoAddress));
    set && app_shot_post(dir).is_some_and(|(client, _, _)| !places.done("appshot", &client))
}

/// `waits_for_hub` for this copy of Parley, with its config and folders as they are now.
pub fn shot_waits() -> impl Fn(&Path) -> bool {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let hub = target_in(
        &config_now(),
        Variant::current(),
        &home.join(CLIENT_DIR_IN_HOME),
    );
    let places = Places::current();
    move |dir| waits_for_hub(&hub, &places, dir)
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    pub sent: usize,
    pub rejected: usize,
    /// Why the pass stopped before the end: the Hub is away, refuses the token or is busy.
    pub stopped: Option<String>,
}

enum Step {
    Sent,
    Rejected,
    /// This record could not be read now (its folder went, a file cannot be read): the pass goes
    /// on, and a later pass tries it again.
    Skipped,
    Stop(String),
}

fn send(
    target: &Target,
    places: &Places,
    kind: &str,
    client: &str,
    head: &Value,
    files: &[FileOut],
) -> Step {
    let body = match BodyFile::write(&places.state.join("outbox"), head, files) {
        Ok(body) => body,
        Err(error) => {
            parley_log(format!(
                "Hub: {kind} {client} not sent now, its body was not written: {error}"
            ));
            return Step::Skipped;
        }
    };
    let answer = post(target, &body.0);
    drop(body);
    match answer {
        Answer::Stored(json) => {
            places.record(
                "sent",
                kind,
                client,
                json["id"].as_str().unwrap_or_default(),
            );
            Step::Sent
        }
        refused if refused.refused() => {
            let Answer::Status { status, code } = &refused else {
                unreachable!()
            };
            parley_log(format!(
                "Hub: {kind} {client} refused ({status} {code}), set aside"
            ));
            places.record("rejected", kind, client, &format!("{status} {code}\n"));
            Step::Rejected
        }
        Answer::Status { status, code } => Step::Stop(format!("HTTP {status} {code}")),
        Answer::Unreachable(why) => Step::Stop(format!("unreachable: {why}")),
    }
}

/// Sends every record that waits, oldest kind first: dictations, app shots, then annotations.
/// It stops at the first answer that a later try may change (the Hub away, a 401, a 503).
pub fn pass(target: &Target, places: &Places, now: std::time::SystemTime) -> Pass {
    use crate::features::dictate::queue;
    let mut result = Pass::default();
    // The annotation cutoff is set before any post, so a first pass that stops early on a
    // dictation or an app shot can never move it past an annotation made while the Hub was away.
    let since = places.since(crate::now_epoch_ms());

    for (path, dictation) in queue::pending(&places.dictations) {
        let step = send(
            target,
            places,
            "transcript",
            &dictation.id,
            &transcript_body(&dictation),
            &[],
        );
        match step {
            Step::Sent => {
                let _ = std::fs::remove_file(&path);
            }
            Step::Rejected => {
                // Kept beside the mark, out of the queue, so it is not posted again.
                let kept = places
                    .mark("rejected", "transcript", &dictation.id)
                    .with_extension("json");
                let _ = std::fs::rename(&path, kept);
            }
            Step::Skipped | Step::Stop(_) => {}
        }
        if !tally(step, &mut result) {
            return result;
        }
    }

    let mut shots: Vec<PathBuf> = std::fs::read_dir(&places.shots)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && shot_ms(p).is_some())
        .collect();
    shots.sort_by_key(|p| shot_ms(p));
    for dir in shots {
        let Some((client, head, files)) = app_shot_post(&dir) else {
            continue;
        };
        if places.done("appshot", &client) {
            continue;
        }
        if !tally(
            send(target, places, "appshot", &client, &head, &files),
            &mut result,
        ) {
            return result;
        }
    }

    let mut bundles: Vec<PathBuf> = std::fs::read_dir(&places.captures)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && bundle_ready(p, now))
        .collect();
    bundles.sort();
    for dir in bundles {
        let Some((client, created_ms, head, files)) = annotation_post(&dir) else {
            continue;
        };
        if created_ms < since || places.done("annotation", &client) {
            continue;
        }
        if !tally(
            send(target, places, "annotation", &client, &head, &files),
            &mut result,
        ) {
            return result;
        }
    }
    result
}

// ---------------------------------------------------------------- the sender thread

static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Asks the sender to look now: a dictation was queued, an app shot or a bundle was written.
pub fn nudge() {
    if let Ok(mut woken) = WAKE.0.lock() {
        *woken = true;
        WAKE.1.notify_all();
    }
}

fn wait(for_: Duration) {
    let Ok(guard) = WAKE.0.lock() else {
        std::thread::sleep(for_);
        return;
    };
    let (mut woken, _) = WAKE
        .1
        .wait_timeout_while(guard, for_, |woken| !*woken)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *woken = false;
}

/// The wait after a pass that stopped `stops` times in a row: `EVERY`, doubling, at most
/// `MOST_WAIT`.
pub fn backoff(stops: u32) -> Duration {
    EVERY.saturating_mul(1_u32 << stops.min(6)).min(MOST_WAIT)
}

/// Parley's config as JSON, from `PARLEY_CONFIG` or this copy's config file.
fn config_now() -> Value {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let path = crate::app_identity::env_os("PARLEY_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| Variant::current().config_file(&home, "config.json"));
    crate::shared::settings::read_config(&path)
}

/// Starts the sender thread. With no Hub address or token it logs why once and looks again on
/// each wait, so setting `hubUrl` or adding the token turns it on without a restart.
pub fn start() {
    let spawned = std::thread::Builder::new()
        .name("parley-hub".into())
        .spawn(|| {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
            let places = Places::current();
            let mut said: Option<String> = None;
            let mut stops = 0_u32;
            loop {
                let target = target_in(
                    &config_now(),
                    Variant::current(),
                    &home.join(CLIENT_DIR_IN_HOME),
                );
                let line = match &target {
                    Ok(target) => format!("Hub: sending to {}", target.addresses.join(", ")),
                    Err(off) => format!("Hub: off, {}", off.reason()),
                };
                if said.as_deref() != Some(line.as_str()) {
                    parley_log(&line);
                    said = Some(line);
                }
                let Ok(target) = target else {
                    wait(MOST_WAIT.min(Duration::from_secs(5 * 60)));
                    continue;
                };
                let done = pass(&target, &places, std::time::SystemTime::now());
                if done.sent > 0 || done.rejected > 0 {
                    parley_log(format!(
                        "Hub: sent {}, set aside {}",
                        done.sent, done.rejected
                    ));
                }
                match done.stopped {
                    Some(why) => {
                        if stops == 0 {
                            parley_log(format!("Hub: stopped, tries again later: {why}"));
                        }
                        wait(backoff(stops));
                        stops = stops.saturating_add(1);
                    }
                    None => {
                        stops = 0;
                        wait(EVERY);
                    }
                }
            }
        });
    if let Err(error) = spawned {
        parley_log(format!("Hub: the sender did not start: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "parley-hub-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn private(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    const PIN: &str = "sha256/VUTo6gmUqB+lra7TrvNoTueGyr9/ul+klTmRiJ1JBdY=";

    /// A client folder as the Transcriber Hub client keeps it, with a made-up token.
    fn client_dir(temp: &Temp) -> PathBuf {
        let dir = temp.0.join("client");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.json"),
            json!({"addresses": ["https://10.0.0.9:8797"], "pin": PIN}).to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("hub-cert.pem"), "cert").unwrap();
        private(&dir.join("token"), "made-up-token\n");
        dir
    }

    #[test]
    fn parley_sends_to_the_hub_client_addresses_with_its_pin_and_dev_only_to_its_own_hub_url() {
        let temp = Temp::new("target");
        let client = client_dir(&temp);
        let live = target_in(&json!({}), Variant::Live, &client).unwrap();
        assert_eq!(live.addresses, ["https://10.0.0.9:8797"]);
        assert_eq!(live.token, "made-up-token");
        assert_eq!(
            live.pin.as_deref(),
            Some("sha256//VUTo6gmUqB+lra7TrvNoTueGyr9/ul+klTmRiJ1JBdY=")
        );
        assert!(!format!("{live:?}").contains("made-up-token"));
        assert_eq!(
            target_in(&json!({}), Variant::Dev, &client),
            Err(Off::NoAddress)
        );
        assert_eq!(
            target_in(&json!({"hubUrl": "off"}), Variant::Live, &client),
            Err(Off::TurnedOff)
        );
        let dev = target_in(
            &json!({"hubUrl": "http://127.0.0.1:18797/"}),
            Variant::Dev,
            &client,
        )
        .unwrap();
        assert_eq!(dev.addresses, ["http://127.0.0.1:18797"]);
    }

    #[test]
    fn no_token_or_an_unsafe_address_turns_the_sender_off() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("off");
        let client = client_dir(&temp);
        assert!(matches!(
            target_in(
                &json!({"hubUrl": "http://10.0.0.9:8797"}),
                Variant::Live,
                &client
            ),
            Err(Off::NoUsableAddress(_))
        ));
        std::fs::remove_file(client.join("hub-cert.pem")).unwrap();
        assert!(matches!(
            target_in(&json!({}), Variant::Live, &client),
            Err(Off::NoUsableAddress(_))
        ));
        std::fs::set_permissions(client.join("token"), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        assert!(matches!(
            target_in(&json!({}), Variant::Live, &client),
            Err(Off::NoToken(_))
        ));
        std::fs::remove_file(client.join("token")).unwrap();
        let off = target_in(
            &json!({"hubUrl": "http://localhost:1"}),
            Variant::Dev,
            &client,
        )
        .unwrap_err();
        assert!(matches!(off, Off::NoToken(_)));
        let other = temp.0.join("dev-token");
        private(&other, "dev");
        let path = other.display().to_string();
        let dev = target_in(
            &json!({"hubUrl": "http://localhost:1", "hubTokenFile": path}),
            Variant::Dev,
            &client,
        )
        .unwrap();
        assert_eq!(dev.token, "dev");
    }

    #[test]
    fn base64_and_iso_times_match_the_hub_s_reading() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
        assert_eq!(iso_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_ms(1_796_872_871_153), "2026-12-10T03:21:11.153Z");
        assert_eq!(iso_ms(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    /// A local Hub that answers each request with the next status in `answers` and hands back
    /// each request's head and body.
    fn hub(
        answers: Vec<(&'static str, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<(String, Value)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, answer) in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let mut stream = stream;
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
                seen.push((head, serde_json::from_slice(&body).unwrap()));
            }
            seen
        });
        (address, handle)
    }

    fn places(temp: &Temp) -> Places {
        Places {
            dictations: temp.0.join("dictations"),
            shots: temp.0.join("shots"),
            captures: temp.0.join("captures"),
            state: temp.0.join("hub"),
        }
    }

    fn local(address: &str) -> Target {
        Target {
            addresses: vec![address.to_owned()],
            token: "made-up-token".into(),
            ca: None,
            pin: None,
        }
    }

    #[test]
    fn a_dictation_and_an_app_shot_go_to_the_hub_once_each_with_the_token_in_a_header() {
        use crate::features::dictate::queue;
        let temp = Temp::new("pass");
        let places = places(&temp);
        queue::enqueue(
            &places.dictations,
            &queue::tests::dictation("d1", 1_796_872_871_153),
        )
        .unwrap();
        let shot = places.shots.join("shot-1796872871999");
        std::fs::create_dir_all(&shot).unwrap();
        std::fs::write(
            shot.join("shot.json"),
            json!({"app": "Messages", "bundleId": "com.apple.MobileSMS", "title": "Reid", "selection": "hi"}).to_string(),
        )
        .unwrap();
        std::fs::write(shot.join("window.png"), [0x89, b'P', b'N', b'G']).unwrap();
        let (address, requests) = hub(vec![
            (
                "200 OK",
                json!({"kind": "transcript", "id": "t-1"}).to_string(),
            ),
            (
                "200 OK",
                json!({"kind": "appshot", "id": "s-1"}).to_string(),
            ),
        ]);
        let done = pass(&local(&address), &places, std::time::SystemTime::now());
        assert_eq!(
            done,
            Pass {
                sent: 2,
                rejected: 0,
                stopped: None
            }
        );
        let seen = requests.join().unwrap();
        for (head, _) in &seen {
            assert!(head.starts_with("POST /v1/records HTTP/1.1\r\n"), "{head}");
            assert!(
                head.to_ascii_lowercase()
                    .contains("authorization: bearer made-up-token\r\n")
            );
        }
        assert_eq!(seen[0].1["kind"], "transcript");
        assert_eq!(seen[0].1["client_id"], "d1");
        assert_eq!(seen[0].1["transcript"]["text"], "words of d1");
        assert_eq!(
            seen[0].1["transcript"]["recorded_at"],
            "2026-12-10T03:21:11.153Z"
        );
        assert_eq!(seen[0].1["transcript"]["delivery"], "accessibility");
        assert_eq!(seen[1].1["client_id"], "shot-1796872871999");
        assert_eq!(seen[1].1["app_shot"]["bundle_id"], "com.apple.MobileSMS");
        assert_eq!(
            seen[1].1["files"],
            json!([{"name": "window.png", "role": "image", "content_type": "image/png", "base64": "iVBORw=="}])
        );
        // The dictation left the queue, the app shot is marked and no body file stays.
        assert!(queue::pending(&places.dictations).is_empty());
        assert!(places.done("appshot", "shot-1796872871999"));
        let outbox: Vec<_> = std::fs::read_dir(places.state.join("outbox"))
            .unwrap()
            .collect();
        assert!(outbox.is_empty());
        // A second pass has nothing to send, so it makes no request.
        assert_eq!(
            pass(
                &local("http://127.0.0.1:1"),
                &places,
                std::time::SystemTime::now()
            ),
            Pass::default()
        );
    }

    /// The app shot cache is the sender's only queue of app shots: one older than the cache's
    /// 7 days stays while a set Hub has not taken it, and goes once it is marked sent, or at
    /// once when no Hub is set.
    #[test]
    fn the_cache_sweep_keeps_an_old_app_shot_until_the_hub_has_it() {
        use crate::features::capture::cache;
        let temp = Temp::new("sweep");
        let places = places(&temp);
        let now = std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let old = now - Duration::from_secs(8 * 24 * 60 * 60);
        let shot = |at| {
            let dir = cache::new_shot_dir(&places.shots, at).unwrap();
            std::fs::write(
                dir.join("shot.json"),
                json!({"app": "Messages"}).to_string(),
            )
            .unwrap();
            dir
        };
        let unsent = shot(old);
        let sent = shot(old + Duration::from_secs(1));
        let client = sent.file_name().unwrap().to_str().unwrap();
        places.record("sent", "appshot", client, "s-1");

        let set: Result<Target, Off> = Ok(local("http://127.0.0.1:1"));
        let swept = cache::sweep(&places.shots, now, |dir| waits_for_hub(&set, &places, dir));
        assert_eq!(swept, 1);
        assert!(unsent.exists(), "an app shot the Hub has not taken went");
        assert!(!sent.exists());

        let none: Result<Target, Off> = Err(Off::NoAddress);
        let swept = cache::sweep(&places.shots, now, |dir| waits_for_hub(&none, &places, dir));
        assert_eq!(swept, 1);
        assert!(!unsent.exists());
    }

    #[test]
    fn the_hub_away_keeps_every_record_and_a_refusal_sets_one_aside() {
        use crate::features::dictate::queue;
        let temp = Temp::new("away");
        let places = places(&temp);
        queue::enqueue(&places.dictations, &queue::tests::dictation("d1", 1)).unwrap();
        queue::enqueue(&places.dictations, &queue::tests::dictation("d2", 2)).unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let done = pass(
            &local(&format!("http://127.0.0.1:{port}")),
            &places,
            std::time::SystemTime::now(),
        );
        assert_eq!(done.sent, 0);
        assert!(done.stopped.unwrap().starts_with("unreachable"));
        assert_eq!(queue::pending(&places.dictations).len(), 2);

        let (address, requests) = hub(vec![
            (
                "400 Bad Request",
                json!({"error": "bad_record"}).to_string(),
            ),
            (
                "503 Service Unavailable",
                json!({"error": "nas_window"}).to_string(),
            ),
        ]);
        let done = pass(&local(&address), &places, std::time::SystemTime::now());
        requests.join().unwrap();
        assert_eq!(done.rejected, 1);
        assert_eq!(done.stopped.as_deref(), Some("HTTP 503 nas_window"));
        let waiting: Vec<String> = queue::pending(&places.dictations)
            .into_iter()
            .map(|(_, d)| d.id)
            .collect();
        assert_eq!(waiting, ["d2"]);
    }

    /// The first pass stops on a queued dictation while the Hub is away. An annotation made after
    /// that is still sent once the Hub answers: the cutoff was set before the first post.
    #[test]
    fn an_annotation_made_while_the_first_pass_waits_on_the_hub_is_sent_later() {
        use crate::features::dictate::queue;
        let temp = Temp::new("cutoff");
        let places = places(&temp);
        queue::enqueue(
            &places.dictations,
            &queue::tests::dictation("d1", 1_796_872_871_153),
        )
        .unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let away = pass(
            &local(&format!("http://127.0.0.1:{port}")),
            &places,
            std::time::SystemTime::now(),
        );
        assert!(away.stopped.unwrap().starts_with("unreachable"));
        assert!(places.state.join("since").is_file());
        std::thread::sleep(Duration::from_millis(5));
        let (_, bundle, _) =
            crate::generate_demo_bundle(Some(places.captures.join("demo.parley"))).unwrap();
        let (address, requests) = hub(vec![
            (
                "200 OK",
                json!({"kind": "transcript", "id": "t-1"}).to_string(),
            ),
            (
                "200 OK",
                json!({"kind": "annotation", "id": "a-1"}).to_string(),
            ),
        ]);
        // A minute on, so the new bundle's manifest has settled.
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        let done = pass(&local(&address), &places, later);
        assert_eq!(
            done,
            Pass {
                sent: 2,
                rejected: 0,
                stopped: None
            }
        );
        let seen = requests.join().unwrap();
        assert_eq!(seen[1].1["kind"], "annotation");
        assert_eq!(seen[1].1["client_id"], bundle.id.as_str());
        assert!(places.done("annotation", &bundle.id));
    }

    #[test]
    fn the_wait_doubles_while_the_hub_is_away_up_to_half_an_hour() {
        assert_eq!(backoff(0), EVERY);
        assert_eq!(backoff(1), EVERY * 2);
        assert_eq!(backoff(20), MOST_WAIT);
    }
}

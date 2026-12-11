//! Posting one app shot to the Knowledge server: `POST /api/intakes` with
//! `{ trigger: "appshot", items: [AppShotItem] }`, the header `x-ks-client: app` and no
//! Origin (the write gate refuses a cross-site one and needs no token). `curl` runs it, with
//! the body on stdin, so nothing of the shot is on a command line. The server answers 201 with
//! `{ intake, launch }` once the intake thread launched; `thread_link` makes the T3 Code link of
//! that thread.
//!
//! The server address (`server_address`): `captureServer` in Parley's config, else
//! `KS_API_URL` from the environment, else from the machine env file
//! `~/.config/codecaine/env` (as `ks upload` finds it), else `https://knowledge.lascari.dev`.

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;

/// The Knowledge server when nothing names one: the central server.
pub const DEFAULT_SERVER: &str = "https://knowledge.lascari.dev";
/// The machine env file under the home folder.
pub const MACHINE_ENV_IN_HOME: &str = ".config/codecaine/env";
/// The server answers once the intake thread launched; past this the press gives up waiting.
/// The server may still make the Intake.
pub const SERVER_WAIT: Duration = Duration::from_secs(90);

/// The one item of an app shot, exactly as the server takes it: any other key is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppShotItem {
    pub app: String,
    pub bundle_id: String,
    /// The front window title, "" for a window with none.
    pub title: String,
    /// http or https only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    /// The absolute path of `shot.json`, with `window.png` beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shot_path: Option<String>,
}

/// The request body.
pub fn body(item: &AppShotItem) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "trigger": "appshot", "items": [item] }))
        .unwrap_or_default()
}

/// The server address, from the first of these that names one: Parley's `captureServer`, the
/// `KS_API_URL` environment variable, `KS_API_URL` in the machine env file's text. No trailing
/// slash.
pub fn server_address(config: Option<&str>, env: Option<&str>, env_file: Option<&str>) -> String {
    let from_file = env_file.and_then(|text| {
        text.lines().find_map(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
            let value = line.strip_prefix("KS_API_URL=")?.trim();
            Some(value.trim_matches(|c| c == '"' || c == '\'').to_owned())
        })
    });
    [config.map(str::to_owned), env.map(str::to_owned), from_file]
        .into_iter()
        .flatten()
        .map(|url| url.trim().to_owned())
        .find(|url| !url.is_empty())
        .unwrap_or_else(|| DEFAULT_SERVER.to_owned())
        .trim_end_matches('/')
        .to_owned()
}

/// `captureServer` as Settings takes it: an `http://` or `https://` address with a host, no
/// user or password and no spaces, without a trailing slash. Anything else is `None`.
pub fn valid_server(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches('/');
    let rest = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let ok = !host.is_empty()
        && !host.contains('@')
        && !text.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| text.to_owned())
}

/// `curl`'s arguments for the post to `server`: the body comes on stdin, and the status code
/// follows the answer on its own last line.
pub fn curl_args(server: &str) -> Vec<String> {
    [
        "--silent",
        "--show-error",
        "--max-time",
        &SERVER_WAIT.as_secs().to_string(),
        "--connect-timeout",
        "5",
        "--request",
        "POST",
        "--header",
        "content-type: application/json",
        "--header",
        "x-ks-client: app",
        "--data-binary",
        "@-",
        "--write-out",
        "\n%{http_code}",
        &format!("{server}/api/intakes"),
    ]
    .map(str::to_owned)
    .to_vec()
}

/// How the intake thread's launch went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launched {
    pub intake_id: String,
    pub thread_id: String,
    pub environment_id: Option<String>,
}

/// Why a post did not give a launched thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostFailed {
    /// Nothing answered: the server is down or the address is wrong.
    Unreachable(String),
    /// The server answered with another status than 201.
    Refused { status: u16, error: String },
    /// The Intake was made, but its thread did not start.
    NotLaunched { intake_id: String, error: String },
    /// A 201 that holds no Intake or launch.
    BadAnswer,
}

impl PostFailed {
    /// One short line for the bar.
    pub fn short(&self) -> String {
        match self {
            Self::Unreachable(_) => "Not sent: the Knowledge server did not answer".into(),
            Self::Refused { status, .. } => format!("Not sent: the server refused it ({status})"),
            Self::NotLaunched { .. } => "Saved to Intake, but its thread did not start".into(),
            Self::BadAnswer => "Not sent: the server's answer was unreadable".into(),
        }
    }

    /// The whole reason, for the log.
    pub fn detail(&self) -> String {
        match self {
            Self::Unreachable(why) => format!("no answer: {why}"),
            Self::Refused { status, error } => format!("HTTP {status}: {error}"),
            Self::NotLaunched { intake_id, error } => {
                format!("Intake {intake_id} saved, thread not started: {error}")
            }
            Self::BadAnswer => "a 201 with no Intake launch".into(),
        }
    }
}

/// Reads curl's output: the answer, then the status code on the last line.
pub fn parse_answer(output: &str) -> Result<Launched, PostFailed> {
    let (answer, status) = output.rsplit_once('\n').unwrap_or(("", output));
    let status: u16 = status
        .trim()
        .parse()
        .map_err(|_| PostFailed::Unreachable("no status code".into()))?;
    if status == 0 {
        return Err(PostFailed::Unreachable("no answer".into()));
    }
    let json: serde_json::Value = serde_json::from_str(answer).unwrap_or_default();
    if status != 201 {
        let error = json["error"]
            .as_str()
            .map_or_else(|| format!("HTTP {status}"), str::to_owned);
        return Err(PostFailed::Refused { status, error });
    }
    let intake_id = json["intake"]["id"]
        .as_str()
        .ok_or(PostFailed::BadAnswer)?
        .to_owned();
    let launch = &json["launch"];
    match launch["launched"].as_bool() {
        Some(true) => Ok(Launched {
            intake_id,
            thread_id: launch["threadId"]
                .as_str()
                .ok_or(PostFailed::BadAnswer)?
                .to_owned(),
            environment_id: launch["environmentId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
        }),
        Some(false) => Err(PostFailed::NotLaunched {
            intake_id,
            error: launch["error"]
                .as_str()
                .unwrap_or("no reason given")
                .to_owned(),
        }),
        None => Err(PostFailed::BadAnswer),
    }
}

/// Posts `item` to `server` with `curl`, and reads the answer.
pub fn post(server: &str, item: &AppShotItem) -> Result<Launched, PostFailed> {
    let mut child = Command::new("/usr/bin/curl")
        .args(curl_args(server))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| PostFailed::Unreachable(format!("curl did not start: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&body(item));
    }
    let output = child
        .wait_with_output()
        .map_err(|e| PostFailed::Unreachable(e.to_string()))?;
    let text = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() && text.trim().is_empty() {
        return Err(PostFailed::Unreachable(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    parse_answer(&text)
}

/// The T3 Code link of a launched thread: `t3code://threads/<environment>/<thread>`. T3 Code
/// opens no thread without its environment, so a launch that names none opens the app
/// (`t3code://app`).
pub fn thread_link(launch: &Launched) -> String {
    match &launch.environment_id {
        Some(environment) => format!(
            "t3code://threads/{}/{}",
            encode(environment),
            encode(&launch.thread_id)
        ),
        None => "t3code://app".into(),
    }
}

/// `encodeURIComponent`: every byte but `A-Z a-z 0-9 - _ . ! ~ * ' ( )` as `%XX`.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_address_is_http_or_https_with_a_host_and_no_user() {
        assert_eq!(
            valid_server(" http://127.0.0.1:4870/ ").as_deref(),
            Some("http://127.0.0.1:4870")
        );
        assert_eq!(
            valid_server("https://ks.example.ts.net/api").as_deref(),
            Some("https://ks.example.ts.net/api")
        );
        for bad in [
            "",
            "127.0.0.1:4870",
            "ftp://ks",
            "http://",
            "https:///path",
            "http://user:pw@ks",
            "http://ks name",
            "javascript:alert(1)",
        ] {
            assert_eq!(valid_server(bad), None, "{bad}");
        }
    }
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    /// A one-request HTTP server on a free local port. It answers `status` and `answer`, and
    /// hands back the request's head and body.
    fn server(
        status: &'static str,
        answer: &'static str,
    ) -> (String, std::thread::JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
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
            (head, String::from_utf8(body).unwrap())
        });
        (address, handle)
    }

    fn item() -> AppShotItem {
        AppShotItem {
            app: "Messages".into(),
            bundle_id: "com.apple.MobileSMS".into(),
            title: "Reid".into(),
            url: None,
            selection: Some("can you send the deck".into()),
            shot_path: Some(
                "/Users/kit/Library/Caches/ai.codecaine.parley/capture/shot-1/shot.json".into(),
            ),
        }
    }

    #[test]
    fn the_post_sends_one_app_shot_as_the_app_and_opens_the_launched_thread() {
        let (address, request) = server(
            "201 Created",
            r#"{"intake":{"id":"int_1"},"launch":{"launched":true,"threadId":"thread/one","environmentId":"Env One"}}"#,
        );
        let launched = post(&address, &item()).unwrap();
        let (head, body) = request.join().unwrap();
        assert!(head.starts_with("POST /api/intakes HTTP/1.1\r\n"), "{head}");
        let head = head.to_ascii_lowercase();
        assert!(head.contains("x-ks-client: app\r\n"));
        assert!(head.contains("content-type: application/json\r\n"));
        assert!(!head.contains("origin:"));
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "trigger": "appshot",
                "items": [{
                    "app": "Messages",
                    "bundleId": "com.apple.MobileSMS",
                    "title": "Reid",
                    "selection": "can you send the deck",
                    "shotPath": "/Users/kit/Library/Caches/ai.codecaine.parley/capture/shot-1/shot.json"
                }]
            })
        );
        assert_eq!(
            thread_link(&launched),
            "t3code://threads/Env%20One/thread%2Fone"
        );
    }

    #[test]
    fn a_refusal_or_an_unstarted_thread_is_a_failed_post_with_the_servers_reason() {
        let (address, request) = server(
            "400 Bad Request",
            r#"{"error":"`items[0].page` is not an app shot field."}"#,
        );
        assert_eq!(
            post(&address, &item()),
            Err(PostFailed::Refused {
                status: 400,
                error: "`items[0].page` is not an app shot field.".into()
            })
        );
        request.join().unwrap();
        assert_eq!(
            parse_answer(
                "{\"intake\":{\"id\":\"int_2\"},\"launch\":{\"launched\":false,\"error\":\"T3 Code is not running\"}}\n201"
            ),
            Err(PostFailed::NotLaunched {
                intake_id: "int_2".into(),
                error: "T3 Code is not running".into()
            })
        );
        let launched = parse_answer(
            "{\"intake\":{\"id\":\"int_3\"},\"launch\":{\"launched\":true,\"threadId\":\"t\"}}\n201",
        )
        .unwrap();
        assert_eq!(thread_link(&launched), "t3code://app");
    }

    #[test]
    fn a_server_that_is_not_running_is_a_failed_post_not_a_crash() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let failed = post(&format!("http://127.0.0.1:{port}"), &item()).unwrap_err();
        assert!(matches!(failed, PostFailed::Unreachable(_)), "{failed:?}");
    }

    #[test]
    fn the_server_address_comes_from_config_then_env_then_the_env_file_then_the_default() {
        let file = "# machine\nexport KS_API_URL=\"https://ks.example.test/\"\n";
        assert_eq!(
            server_address(Some("http://a.test:1/"), Some("http://b.test"), Some(file)),
            "http://a.test:1"
        );
        assert_eq!(
            server_address(Some("  "), Some("http://b.test"), Some(file)),
            "http://b.test"
        );
        assert_eq!(
            server_address(None, None, Some(file)),
            "https://ks.example.test"
        );
        assert_eq!(
            server_address(None, None, Some("OTHER=1")),
            "https://knowledge.lascari.dev"
        );
    }
}

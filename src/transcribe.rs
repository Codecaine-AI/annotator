//! Annotate's transcription: which engine its narration asks. Deepgram nova-3 (the default on
//! macOS) and Apple's SpeechAnalyzer go through the one speech path of every mode
//! (`crate::shared::speech`: measured word times and punctuation, Apple Speech when Deepgram's
//! key is missing or it fails, with the reason). Hex when `"transcriber": "hex"` is set and Hex
//! is connected (`crate::hex`; word times estimated), or a program of the user's when
//! `"transcriber": "command"` (`crate::command_transcriber`), are Annotate's own; any trouble
//! with them falls back to Apple Speech for that recording.

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use anyhow::Result;

use crate::audio::RecordedAudio;
use crate::model::TranscriptData;
use crate::shared::speech;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Apple,
    Hex,
    Command,
    Deepgram,
}

/// Deepgram.
impl Default for Engine {
    fn default() -> Self {
        Self::Deepgram
    }
}

impl Engine {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "apple" => Some(Self::Apple),
            "hex" => Some(Self::Hex),
            "command" => Some(Self::Command),
            "deepgram" => Some(Self::Deepgram),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Apple => "apple",
            Self::Hex => "hex",
            Self::Command => "command",
            Self::Deepgram => "deepgram",
        }
    }

    /// The configured engine: `"transcriber"` in the config file, the default when missing or
    /// unknown.
    pub fn configured() -> Self {
        crate::handoff::transcriber()
            .as_deref()
            .and_then(Self::parse)
            .unwrap_or_default()
    }

    /// What recordings use now: a command-line `--transcriber`, else the configured engine.
    pub fn preferred() -> Self {
        match OVERRIDE.load(Ordering::Relaxed) {
            1 => Self::Apple,
            2 => Self::Hex,
            3 => Self::Command,
            4 => Self::Deepgram,
            _ => Self::configured(),
        }
    }
}

/// The on-device engine's name in menus: Apple's SpeechAnalyzer (`Engine::Apple` in the config).
pub const LOCAL_ENGINE_TITLE: &str = speech::APPLE_TITLE;

static OVERRIDE: AtomicU8 = AtomicU8::new(0);
static LOGGED_NOT_CONNECTED: std::sync::Once = std::sync::Once::new();
static LOGGED_NO_COMMAND: std::sync::Once = std::sync::Once::new();

/// The reason the last transcript that preferred Deepgram fell back to Apple, if it did
/// (`shared::speech::last_fallback`).
pub fn deepgram_fallback() -> Option<String> {
    speech::last_fallback()
}

/// What the Settings window's Transcription controls show. A Hex preference stays saved while Hex
/// is away, but the active choice follows what recordings would really use.
#[derive(Debug, PartialEq, Eq)]
pub struct MenuState {
    pub hex_title: &'static str,
    pub hex_enabled: bool,
    pub hex_checked: bool,
    /// Ready Hex models as `(id, title, chosen)`, empty when Hex is away.
    pub models: Vec<(String, String, bool)>,
}

pub fn menu_state(
    preferred: Engine,
    status: Option<&crate::hex::Status>,
    configured_model: Option<&str>,
) -> MenuState {
    let Some(status) = status else {
        return MenuState {
            hex_title: "Hex (not running)",
            hex_enabled: false,
            hex_checked: false,
            models: Vec::new(),
        };
    };
    let chosen = crate::hex::pick_model(&status.models, configured_model);
    let models: Vec<_> = status
        .usable_models()
        .map(|model| {
            let title = if model.name.is_empty() {
                &model.id
            } else {
                &model.name
            };
            (
                model.id.clone(),
                title.clone(),
                chosen.as_deref() == Some(model.id.as_str()),
            )
        })
        .collect();
    let ready = chosen.is_some();
    MenuState {
        hex_title: if ready { "Hex" } else { "Hex (no model ready)" },
        hex_enabled: ready,
        hex_checked: ready && preferred == Engine::Hex,
        models,
    }
}

/// Pins the engine for this process (`parley reprocess --transcriber`).
pub fn set_override(engine: Engine) {
    OVERRIDE.store(
        match engine {
            Engine::Apple => 1,
            Engine::Hex => 2,
            Engine::Command => 3,
            Engine::Deepgram => 4,
        },
        Ordering::Relaxed,
    );
}

/// Missing microphones and a failed transcriber never prevent saving a bundle.
pub fn transcribe(wav: Option<&Path>, audio: Option<&RecordedAudio>) -> TranscriptData {
    let (Some(wav), Some(audio)) = (wav, audio.filter(|audio| audio.sample_count > 0)) else {
        return TranscriptData {
            source: "none".into(),
            ..Default::default()
        };
    };
    let engine = Engine::preferred();
    heard(audio, || match engine {
        Engine::Apple | Engine::Deepgram => {
            speech::transcribe(wav, engine == Engine::Deepgram).transcript
        }
        Engine::Hex => run("Hex", || try_hex(audio), || speech::apple(wav)),
        Engine::Command => run("Command", || try_command(wav, audio), || speech::apple(wav)),
    })
}

/// What an engine made of `audio`, on the capture clock. Every engine times its words from the
/// first sample it is given, and the microphone heard that sample `audio.offset_ms` into the
/// capture, so this one place moves them all.
fn heard(audio: &RecordedAudio, transcribe: impl FnOnce() -> TranscriptData) -> TranscriptData {
    let mut transcript = transcribe();
    transcript.delay(audio.offset_ms);
    transcript
}

/// Hex or a command, with Apple as the answer to anything it can't do. `other` returns
/// `Ok(None)` when that engine isn't there at all (Hex not connected or without a ready model,
/// no usable `transcribeCommand`).
fn run(
    name: &str,
    other: impl FnOnce() -> Result<Option<TranscriptData>>,
    apple: impl FnOnce() -> TranscriptData,
) -> TranscriptData {
    let mut transcript = match other() {
        Ok(Some(transcript)) => transcript,
        Ok(None) => apple(),
        Err(error) => {
            crate::capture::parley_log(format!(
                "{name} transcription failed, using {LOCAL_ENGINE_TITLE}: {error:#}"
            ));
            apple()
        }
    };
    speech::vocabulary::Vocabulary::load().apply(&mut transcript);
    transcript
}

/// Runs `transcribeCommand`. Its errors are fixed reasons (`command_transcriber::Failure`),
/// never what the program printed or was given.
fn try_command(wav: &Path, audio: &RecordedAudio) -> Result<Option<TranscriptData>> {
    let program = match crate::handoff::transcribe_command() {
        Ok(program) => program,
        Err(unusable) => {
            LOGGED_NO_COMMAND.call_once(|| {
                crate::capture::parley_log(format!(
                    "Command transcriber preferred but {unusable}; using {LOCAL_ENGINE_TITLE}"
                ));
            });
            return Ok(None);
        }
    };
    let transcript =
        crate::command_transcriber::transcribe(&program, wav, audio.sample_count, &mut |line| {
            crate::capture::parley_log(line)
        })?;
    Ok(Some(transcript))
}

fn try_hex(audio: &RecordedAudio) -> Result<Option<TranscriptData>> {
    let not_connected = |reason: String| {
        LOGGED_NOT_CONNECTED.call_once(|| {
            crate::capture::parley_log(format!(
                "Hex preferred but unavailable ({reason}); using {LOCAL_ENGINE_TITLE}"
            ));
        });
        Ok(None)
    };
    let client = match crate::hex::Client::connect() {
        Ok(client) => client,
        Err(error) => return not_connected(format!("{error:#}")),
    };
    let models = client.models()?;
    let configured = crate::handoff::hex_model();
    let Some(model) = crate::hex::pick_model(&models, configured.as_deref()) else {
        return not_connected("no ready model".into());
    };
    crate::hex::transcribe_audio(&client, &model, &crate::handoff::hex_language(), audio).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(source: &str) -> TranscriptData {
        TranscriptData {
            source: source.into(),
            ..Default::default()
        }
    }

    #[test]
    fn engine_names_parse_and_unknown_is_not_an_engine() {
        assert_eq!(Engine::parse("hex"), Some(Engine::Hex));
        assert_eq!(Engine::parse(" Apple "), Some(Engine::Apple));
        assert_eq!(Engine::parse("Command"), Some(Engine::Command));
        assert_eq!(Engine::parse(" Deepgram"), Some(Engine::Deepgram));
        assert_eq!(Engine::parse("whisper"), None);
        assert_eq!(Engine::default(), Engine::Deepgram);
    }

    /// Every engine times its words from the first sample of the WAV, and the microphone heard
    /// that sample `offset_ms` into the capture: a word 1 s into a WAV that started 200 ms
    /// late was said at 1.2 s, where the clicks and the frames of that moment are. Deepgram's
    /// and Apple's come through `shared::speech` with their times unchanged, and land here.
    #[test]
    fn every_engine_s_times_are_put_on_the_capture_clock() {
        use crate::model::{TranscriptSegment, WordTiming};
        let wav = crate::audio::encode_wav_16k(&[0.0; 16]).unwrap();
        let late = |offset_ms| RecordedAudio {
            offset_ms,
            ..crate::audio::recorded_audio_from_wav(wav.clone()).unwrap()
        };
        let timed = |source: &str| TranscriptData {
            source: source.into(),
            text: "hello".into(),
            segments: vec![TranscriptSegment {
                t0: 1_000,
                t1: 1_400,
                text: "hello".into(),
            }],
            words: vec![WordTiming {
                t0: 1_000,
                t1: 1_400,
                text: "hello".into(),
            }],
            ..Default::default()
        };
        let times = |transcript: &TranscriptData| {
            (
                (transcript.words[0].t0, transcript.words[0].t1),
                (transcript.segments[0].t0, transcript.segments[0].t1),
            )
        };
        let deepgram = || {
            speech::hear(
                speech::Choice::Deepgram,
                || Ok(timed("deepgram:nova-3")),
                || panic!("Apple must not be asked"),
            )
            .transcript
        };
        let deepgram_failed = || {
            speech::hear(
                speech::Choice::Deepgram,
                || Err(crate::shared::speech::deepgram::Failure::Timeout),
                || timed("speech-analyzer"),
            )
            .transcript
        };
        for (source, make) in [
            ("deepgram:nova-3", &deepgram as &dyn Fn() -> TranscriptData),
            ("speech-analyzer", &deepgram_failed),
            ("hex:parakeet_v3", &|| run("Hex", || Ok(Some(timed("hex:parakeet_v3"))), || panic!())),
            (
                "command:whisper-parley",
                &|| run("Command", || Ok(Some(timed("command:whisper-parley"))), || panic!()),
            ),
        ] {
            let transcript = heard(&late(200), make);
            assert_eq!(transcript.source, source);
            assert_eq!(
                times(&transcript),
                ((1_200, 1_600), (1_200, 1_600)),
                "{source}"
            );
            // Audio that began with the capture clock (a WAV read back, an iPhone movie's).
            let on_time = heard(&late(0), make);
            assert_eq!(times(&on_time), ((1_000, 1_400), (1_000, 1_400)));
        }
        assert_eq!(
            heard(&late(200), deepgram_failed).fallback.as_deref(),
            Some("no answer within 120 s"),
            "the transcript names why Apple Speech made it"
        );
        // Apple, answering for an engine that failed.
        let fallback = heard(&late(200), || {
            run(
                "Hex",
                || Err(anyhow::anyhow!("took too long")),
                || timed("speech-analyzer"),
            )
        });
        assert_eq!(times(&fallback), ((1_200, 1_600), (1_200, 1_600)));
    }

    #[test]
    fn the_preferred_engine_is_used_when_it_answers() {
        for (name, source) in [("Hex", "hex:parakeet_v3"), ("Command", "command:whisper-parley")] {
            let result = run(
                name,
                || Ok(Some(named(source))),
                || panic!("Apple must not be asked"),
            );
            assert_eq!(result.source, source);
        }
    }

    #[test]
    fn an_unavailable_or_failing_engine_falls_back_to_apple() {
        for name in ["Hex", "Command"] {
            let apple = || named("speech-analyzer");
            assert_eq!(run(name, || Ok(None), apple).source, "speech-analyzer");
            let failed = run(name, || Err(anyhow::anyhow!("took too long")), apple);
            assert_eq!(failed.source, "speech-analyzer");
        }
    }

    #[test]
    fn menu_follows_what_recordings_would_use() {
        use crate::hex::{Model, Status};
        let status = |models: Vec<Model>| Status {
            version: "2.2.0".into(),
            models,
        };
        let ready = |id: &str, name: &str| Model {
            id: id.into(),
            name: name.into(),
            installed: true,
            verified: true,
        };

        let away = menu_state(Engine::Hex, None, None);
        assert!(!away.hex_checked && !away.hex_enabled);
        assert_eq!(away.hex_title, "Hex (not running)");

        let up = status(vec![
            ready("parakeet_v3", "Parakeet v3"),
            ready("qwen3_asr06_b", ""),
        ]);
        let hex = menu_state(Engine::Hex, Some(&up), Some("qwen3_asr06_b"));
        assert!(hex.hex_checked && hex.hex_enabled);
        assert_eq!(
            hex.models,
            vec![
                ("parakeet_v3".into(), "Parakeet v3".into(), false),
                ("qwen3_asr06_b".into(), "qwen3_asr06_b".into(), true),
            ]
        );
        let apple = menu_state(Engine::Apple, Some(&up), None);
        assert!(!apple.hex_checked && apple.hex_enabled);

        let empty = status(vec![Model {
            id: "parakeet_v3".into(),
            name: String::new(),
            installed: false,
            verified: false,
        }]);
        let none = menu_state(Engine::Hex, Some(&empty), None);
        assert!(!none.hex_checked && !none.hex_enabled && none.models.is_empty());
        assert_eq!(none.hex_title, "Hex (no model ready)");
    }

    #[test]
    fn no_audio_is_none_without_asking_any_engine() {
        assert_eq!(transcribe(None, None).source, "none");
    }
}

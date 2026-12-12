//! Speech: the one transcript call of every mode. Annotate's narration
//! (`crate::transcribe`) and Dictate (`crate::features::dictate`) both get their words here.
//!
//! 1. Deepgram nova-3 (`deepgram`) when it is preferred and its key is on this Mac:
//!    `DEEPGRAM_API_KEY` from the environment, else from `~/.config/codecaine/env`. Measured
//!    word times and punctuation.
//! 2. Apple Speech through `parley-helper` when the key is missing, or Deepgram fails, hears no
//!    words or gives no answer in 120 s. Measured word times too.
//!
//! The fallback reason is a fixed text (`deepgram::Failure`), never the key or what Deepgram
//! answered. It goes with the transcript (`TranscriptData::fallback`), and the last one stays
//! for Settings (`status`).
//!
//! `Stream` takes a mode's microphone samples as they come, so a mode feeds only the audio it
//! wants heard (Dictate leaves out its pauses), and transcribes them at the end.

pub mod deepgram;
pub mod mic;
pub(crate) mod vocabulary;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::model::TranscriptData;
use crate::shared::log::parley_log;

/// The on-device engine's name: Apple's SpeechAnalyzer through `parley-helper`.
pub const APPLE_TITLE: &str = "Apple Speech";

/// The engine a transcript came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Deepgram,
    Apple,
}

impl Engine {
    /// The name Settings and the bar show.
    pub fn title(self) -> &'static str {
        match self {
            Self::Deepgram => deepgram::TITLE,
            Self::Apple => APPLE_TITLE,
        }
    }

    /// The name a file stores: `deepgram` or `apple`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Deepgram => "deepgram",
            Self::Apple => "apple",
        }
    }
}

/// Which engine to ask, decided before any call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Deepgram,
    /// Apple Speech. `reason` says why when Deepgram was preferred.
    Apple { reason: Option<String> },
}

/// Deepgram when it is preferred and a key is on this Mac, else Apple Speech. A preference for
/// Apple (`"transcriber": "apple"`) is not a fallback, so it has no reason.
pub fn choose(prefer_deepgram: bool, key_on_device: bool) -> Choice {
    match (prefer_deepgram, key_on_device) {
        (false, _) => Choice::Apple { reason: None },
        (true, false) => Choice::Apple {
            reason: Some(deepgram::Failure::NoKey.to_string()),
        },
        (true, true) => Choice::Deepgram,
    }
}

/// What the engines made of one recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub transcript: TranscriptData,
    pub engine: Engine,
    /// Why Apple Speech answered although Deepgram was preferred.
    pub fallback: Option<String>,
}

/// Asks the engine `choice` names, and Apple Speech when Deepgram fails. The fallback reason
/// goes with the transcript. Word times are the engine's own, from the first sample.
pub fn hear(
    choice: Choice,
    deepgram: impl FnOnce() -> Result<TranscriptData, deepgram::Failure>,
    apple: impl FnOnce() -> TranscriptData,
) -> Heard {
    let reason = match choice {
        Choice::Deepgram => match deepgram() {
            Ok(transcript) => {
                return Heard {
                    transcript,
                    engine: Engine::Deepgram,
                    fallback: None,
                };
            }
            Err(failure) => {
                parley_log(format!(
                    "{} transcription failed, using {APPLE_TITLE}: {failure}",
                    deepgram::TITLE
                ));
                Some(failure.to_string())
            }
        },
        Choice::Apple { reason } => reason,
    };
    let mut transcript = apple();
    transcript.fallback = reason.clone();
    Heard {
        transcript,
        engine: Engine::Apple,
        fallback: reason,
    }
}

/// Whether the modes that only know Deepgram and Apple Speech prefer Deepgram: always, unless
/// the config chose Apple (`"transcriber": "apple"`). Annotate's own engines (Hex, a command)
/// stay Annotate's (`crate::transcribe`).
pub fn prefers_deepgram() -> bool {
    !matches!(
        crate::handoff::transcriber()
            .map(|name| name.trim().to_ascii_lowercase())
            .as_deref(),
        Some("apple")
    )
}

/// The one transcript call: `wav` (16 kHz mono) by Deepgram when preferred and its key is on
/// this Mac, else by Apple Speech. A preferred Deepgram's outcome is kept for `status`.
pub fn transcribe(wav: &Path, prefer_deepgram: bool) -> Heard {
    let choice = choose(prefer_deepgram, deepgram::key().is_some());
    let vocabulary = vocabulary::Vocabulary::load();
    let mut heard = hear(
        choice,
        || deepgram::transcribe(wav, &crate::handoff::hex_language(), &vocabulary.terms),
        || apple(wav),
    );
    vocabulary.apply(&mut heard.transcript);
    if prefer_deepgram {
        note_fallback(heard.fallback.clone());
    }
    heard
}

/// Apple Speech on `wav`. A failure is an empty transcript whose `missing` says why.
pub fn apple(wav: &Path) -> TranscriptData {
    let transcript = crate::helper::transcribe(wav).unwrap_or_else(|error| {
        parley_log(format!("{APPLE_TITLE} failed: {error:#}"));
        TranscriptData {
            source: "offline".into(),
            missing: Some(crate::model::MissingTranscript {
                reason: format!("{APPLE_TITLE} failed ({error:#})."),
                retry: false,
            }),
            ..Default::default()
        }
    });
    if let Some(missing) = &transcript.missing {
        parley_log(format!("No transcript: {}", missing.reason));
        if missing.retry {
            crate::speech_model::ensure();
        }
    }
    transcript
}

/// Why the last transcript that preferred Deepgram came from Apple Speech; cleared by a success.
static LAST_FALLBACK: Mutex<Option<String>> = Mutex::new(None);

fn note_fallback(reason: Option<String>) {
    *LAST_FALLBACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = reason;
}

/// The reason the last transcript that preferred Deepgram fell back, if it did.
pub fn last_fallback() -> Option<String> {
    LAST_FALLBACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// What Settings shows: the engine the next transcript uses and why it is not Deepgram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub in_use: Engine,
    pub fallback: Option<String>,
}

/// The engine in use: Apple when it is preferred or no key is on this Mac (with that reason),
/// else Deepgram, with the reason the last transcript still fell back, if it did.
pub fn status_of(prefer_deepgram: bool, key_on_device: bool, last: Option<String>) -> Status {
    match choose(prefer_deepgram, key_on_device) {
        Choice::Apple { reason } => Status {
            in_use: Engine::Apple,
            fallback: reason,
        },
        Choice::Deepgram => Status {
            in_use: Engine::Deepgram,
            fallback: last,
        },
    }
}

/// `status_of` on this Mac. Says only whether a key is there, never the key. Tests never look
/// for the key.
pub fn status(prefer_deepgram: bool) -> Status {
    status_of(prefer_deepgram, key_on_device(), last_fallback())
}

/// Whether a Deepgram key is on this Mac: a yes or no for Settings, never the key. Tests never
/// look for the key.
pub fn key_on_device() -> bool {
    !cfg!(test) && deepgram::key().is_some()
}

/// A mode's audio, fed as it is heard (16 kHz mono samples) and transcribed at `finish`.
/// What is never pushed is never heard: Dictate does not push the samples of a pause.
#[derive(Debug, Default)]
pub struct Stream {
    samples: Vec<f32>,
}

impl Stream {
    pub fn push(&mut self, samples: &[f32]) {
        self.samples.extend_from_slice(samples);
    }

    /// How many samples it holds.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The samples as a 16 kHz WAV in `dir` (mode 0600), for an engine to read.
    pub fn write_wav(&self, dir: &Path) -> anyhow::Result<PathBuf> {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!(
            "speech-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let bytes = crate::audio::encode_wav_16k(&self.samples)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        Ok(path)
    }

    /// Transcribes what was pushed (`transcribe`), in a WAV in `dir` that is deleted after.
    /// No samples is an empty transcript, with no engine asked.
    pub fn finish(self, dir: &Path, prefer_deepgram: bool) -> anyhow::Result<Heard> {
        if self.is_empty() {
            return Ok(Heard {
                transcript: TranscriptData {
                    source: "none".into(),
                    ..Default::default()
                },
                engine: Engine::Apple,
                fallback: None,
            });
        }
        let wav = self.write_wav(dir)?;
        let heard = transcribe(&wav, prefer_deepgram);
        let _ = std::fs::remove_file(&wav);
        Ok(heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TranscriptSegment, WordTiming};
    use deepgram::Failure;

    fn timed(source: &str) -> TranscriptData {
        TranscriptData {
            source: source.into(),
            text: "hello there".into(),
            segments: vec![TranscriptSegment {
                t0: 1_000,
                t1: 1_900,
                text: "hello there".into(),
            }],
            words: vec![
                WordTiming {
                    t0: 1_000,
                    t1: 1_400,
                    text: "hello".into(),
                },
                WordTiming {
                    t0: 1_500,
                    t1: 1_900,
                    text: "there".into(),
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn deepgram_is_chosen_only_when_preferred_and_its_key_is_on_the_mac() {
        assert_eq!(choose(true, true), Choice::Deepgram);
        assert_eq!(
            choose(true, false),
            Choice::Apple {
                reason: Some("no DEEPGRAM_API_KEY".into())
            }
        );
        // Apple chosen in the config is no fallback, key or not.
        assert_eq!(choose(false, true), Choice::Apple { reason: None });
        assert_eq!(choose(false, false), Choice::Apple { reason: None });
    }

    #[test]
    fn deepgram_keeps_its_measured_word_times() {
        let heard = hear(
            Choice::Deepgram,
            || Ok(timed("deepgram:nova-3")),
            || panic!("Apple must not be asked"),
        );
        assert_eq!(heard.engine, Engine::Deepgram);
        assert_eq!(heard.fallback, None);
        assert_eq!(heard.transcript, timed("deepgram:nova-3"));
    }

    #[test]
    fn a_deepgram_failure_falls_back_to_apple_with_its_fixed_reason() {
        for (failure, reason) in [
            (Failure::NoKey, "no DEEPGRAM_API_KEY"),
            (Failure::Timeout, "no answer within 120 s"),
            (Failure::Status(401), "Deepgram answered HTTP 401"),
            (Failure::Empty, "Deepgram heard no words"),
            (Failure::Curl(Some(6)), "curl failed (exit 6)"),
            (Failure::BadReply, "Deepgram's answer could not be read"),
        ] {
            let heard = hear(
                Choice::Deepgram,
                || Err(failure),
                || timed("speech-analyzer"),
            );
            assert_eq!(heard.engine, Engine::Apple);
            assert_eq!(heard.fallback.as_deref(), Some(reason));
            assert_eq!(heard.transcript.fallback.as_deref(), Some(reason));
            assert_eq!(heard.transcript.source, "speech-analyzer");
            // Apple's own word times stay.
            assert_eq!(heard.transcript.words, timed("x").words);
        }
    }

    #[test]
    fn no_key_asks_apple_and_never_deepgram() {
        let heard = hear(
            choose(true, false),
            || panic!("Deepgram must not be asked"),
            || timed("speech-analyzer"),
        );
        assert_eq!(
            (heard.engine, heard.fallback.as_deref()),
            (Engine::Apple, Some("no DEEPGRAM_API_KEY"))
        );
        let chosen = hear(
            choose(false, true),
            || panic!("Deepgram must not be asked"),
            || timed("speech-analyzer"),
        );
        assert_eq!((chosen.engine, chosen.fallback), (Engine::Apple, None));
    }

    #[test]
    fn settings_names_the_engine_in_use_and_why_it_is_not_deepgram() {
        assert_eq!(
            status_of(true, true, None),
            Status {
                in_use: Engine::Deepgram,
                fallback: None
            }
        );
        assert_eq!(
            status_of(true, false, None),
            Status {
                in_use: Engine::Apple,
                fallback: Some("no DEEPGRAM_API_KEY".into())
            }
        );
        // With a key the next one asks Deepgram again; the last fallback still shows.
        assert_eq!(
            status_of(true, true, Some("Deepgram answered HTTP 500".into())),
            Status {
                in_use: Engine::Deepgram,
                fallback: Some("Deepgram answered HTTP 500".into())
            }
        );
        assert_eq!(
            status_of(false, true, Some("old".into())),
            Status {
                in_use: Engine::Apple,
                fallback: None
            }
        );
        assert_eq!(Engine::Deepgram.title(), "Deepgram nova-3");
        assert_eq!(Engine::Apple.title(), "Apple Speech");
    }

    #[test]
    fn a_stream_holds_only_what_was_pushed_and_an_empty_one_asks_no_engine() {
        let mut stream = Stream::default();
        assert!(stream.is_empty());
        stream.push(&[0.1; 160]);
        stream.push(&[0.2; 80]);
        assert_eq!(stream.len(), 240);
        let dir = std::env::temp_dir().join(format!("parley-speech-{}", std::process::id()));
        let wav = stream.write_wav(&dir).unwrap();
        let samples = crate::audio::decode_wav_16k(&std::fs::read(&wav).unwrap()).unwrap();
        assert_eq!(samples.len(), 240);
        let _ = std::fs::remove_dir_all(&dir);

        let heard = Stream::default().finish(&dir, true).unwrap();
        assert_eq!(heard.transcript.source, "none");
        assert!(heard.transcript.text.is_empty());
        assert!(!dir.exists(), "no WAV was written");
    }
}

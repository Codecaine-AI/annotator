//! One private vocabulary snapshot for a request and its answer, including any fallback.
use std::ops::Range;
use std::path::Path;

use objc2_core_foundation::{CFCharacterSet, CFCharacterSetPredefinedSet};
use serde::Deserialize;

use crate::model::{TranscriptData, TranscriptSegment, WordTiming};

#[derive(Deserialize)]
struct File {
    version: u32,
    terms: Vec<String>,
    #[serde(default)]
    recase: Vec<String>,
    replace: Vec<Replacement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Replacement {
    heard_as: String,
    term: String,
}

#[derive(Default)]
pub(crate) struct Vocabulary {
    pub(super) terms: Vec<String>,
    rules: Vec<Replacement>,
}

impl Vocabulary {
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::read(&crate::handoff::default_config_path().with_file_name("vocabulary.json"))
    }

    fn read(path: &Path) -> Self {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(_) => None,
        };
        bytes.as_deref().and_then(Self::parse).unwrap_or_else(|| {
            crate::shared::log::parley_log("Ignoring invalid vocabulary.json");
            Self::default()
        })
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let File {
            version,
            terms,
            recase,
            mut replace,
        } = serde_json::from_slice(bytes).ok()?;
        let invalid = |s: &str| s.trim().is_empty() || s.trim() != s;
        if !matches!(version, 1 | 2)
            || terms.iter().chain(&recase).any(|t| invalid(t))
            || replace
                .iter()
                .any(|r| invalid(&r.heard_as) || invalid(&r.term))
        {
            return None;
        }
        replace.extend(recase.into_iter().map(|term| Replacement {
            heard_as: term.clone(),
            term,
        }));
        for rule in &mut replace {
            rule.heard_as = rule
                .heard_as
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
        }
        replace.sort_by_cached_key(|rule| std::cmp::Reverse(rule.heard_as.chars().count()));
        Some(Self {
            terms,
            rules: replace,
        })
    }

    pub fn apply(&self, transcript: &mut TranscriptData) {
        if self.rules.is_empty() {
            return;
        }
        let text = &mut transcript.text;
        for (range, term) in self.matches(text).into_iter().rev() {
            text.replace_range(range, term);
        }
        self.timed(
            &mut transcript.words,
            |w| &w.text,
            |first, last, text| WordTiming {
                t0: first.t0,
                t1: last.t1,
                text,
            },
        );
        self.timed(
            &mut transcript.segments,
            |s| &s.text,
            |first, last, text| TranscriptSegment {
                t0: first.t0,
                t1: last.t1,
                text,
            },
        );
    }

    // Match the original once. A replacement must never become input to a later rule.
    fn matches<'a>(&'a self, text: &str) -> Vec<(Range<usize>, &'a str)> {
        let mut edits = Vec::new();
        let mut start = 0;
        while start < text.len() {
            let rest = &text[start..];
            if !text[..start].ends_with(word)
                && let Some((len, term)) = self.rules.iter().find_map(|rule| {
                    prefix(rest, &rule.heard_as).map(|len| (len, rule.term.as_str()))
                })
            {
                if &rest[..len] != term {
                    edits.push((start..start + len, term));
                }
                start += len;
            } else {
                start += rest.chars().next().unwrap().len_utf8();
            }
        }
        edits
    }

    // Match across boundaries, merging only the spans a phrase touches. Work backwards
    // so earlier offsets and indices stay valid even when a later edit changes length.
    fn timed<T>(&self, spans: &mut Vec<T>, text: fn(&T) -> &str, merge: fn(&T, &T, String) -> T) {
        let mut joined = String::new();
        let mut starts = Vec::new();
        for span in spans.iter() {
            if !starts.is_empty() {
                joined.push(' ');
            }
            starts.push(joined.len());
            joined.push_str(text(span));
        }
        for (range, term) in self.matches(&joined).into_iter().rev() {
            let first = starts.partition_point(|&i| i <= range.start) - 1;
            let last = starts.partition_point(|&i| i < range.end) - 1;
            let before = &text(&spans[first])[..range.start - starts[first]];
            let after = &text(&spans[last])[range.end - starts[last]..];
            let updated = merge(
                &spans[first],
                &spans[last],
                format!("{before}{term}{after}"),
            );
            spans.splice(first..=last, [updated]);
        }
    }
}

fn word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '\'' | '’')
        || (!c.is_ascii()
            && CFCharacterSet::predefined(CFCharacterSetPredefinedSet::NonBase)
                .expect("macOS provides the Unicode mark set")
                .is_long_character_member(c as u32))
}

/// Byte length in the original, even when whitespace or case changes the length.
fn prefix(input: &str, spelling: &str) -> Option<usize> {
    let mut rest = input;
    let mut expected = spelling.chars();
    while let Some(next) = expected.next() {
        if next == ' ' {
            let trimmed = rest.trim_start();
            if trimmed.len() == rest.len() {
                return None;
            }
            rest = trimmed;
        } else {
            let c = rest.chars().next()?;
            let mut lower = c.to_lowercase();
            if lower.next() != Some(next) || !lower.all(|ch| expected.next() == Some(ch)) {
                return None;
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    // Apostrophes and Unicode marks join words: don't start inside "I'd comp"
    // or end before a decomposed accent. Only a complete possessive suffix
    // can follow a match, so "codecane's" keeps its suffix after correction.
    let possessive = rest
        .strip_prefix(['\'', '’'])
        .and_then(|tail| tail.strip_prefix(['s', 'S']))
        .is_some_and(|tail| !tail.starts_with(word));
    (!rest.starts_with(word) || possessive).then_some(input.len() - rest.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"{"version":1,"terms":["ZibZap","Zibo"],"recase":["ZibZap"],"replace":[
        {"heardAs":"zib","term":"Zibo"},
        {"heardAs":"zib zap","term":"ZibZap"},
        {"heardAs":"zibo","term":"ZibZap"}
    ]}"#;

    #[test]
    fn only_explicit_recase_entries_change_case_even_at_sentence_start() {
        for version in [1, 2] {
            for (recase, expected) in [
                ("", "Zibs! zibzap ZIBZAP zibo ZiBo."),
                (r#""recase":["zibs"],"#, "zibs! zibzap ZIBZAP zibo ZiBo."),
            ] {
                let file = format!(
                    r#"{{"version":{version},"terms":["ZibZap","zibs"],{recase}
                    "replace":[{{"heardAs":"zeebo","term":"ZiBo"}}]}}"#
                );
                let mut transcript = TranscriptData {
                    text: "Zibs! zibzap ZIBZAP zibo zeebo.".into(),
                    ..Default::default()
                };
                let vocabulary = Vocabulary::parse(file.as_bytes()).unwrap();
                assert_eq!(vocabulary.terms, ["ZibZap", "zibs"]);
                vocabulary.apply(&mut transcript);
                assert_eq!(transcript.text, expected);
            }
        }
    }

    #[test]
    fn apostrophes_and_marks_keep_words_intact_except_for_possessives() {
        let file = br#"{"version":1,"terms":[],"replace":[
            {"heardAs":"d comp","term":"Decomp"},
            {"heardAs":"codecane","term":"Codecaine"},
            {"heardAs":"rene","term":"Renay"}
        ]}"#;
        let mut transcript = TranscriptData {
            text: "I'd comp I’d comp d comp codecane's codecane’s codecane'st rene\u{301}e rene."
                .into(),
            ..Default::default()
        };
        Vocabulary::parse(file).unwrap().apply(&mut transcript);
        assert_eq!(
            transcript.text,
            "I'd comp I’d comp Decomp Codecaine's Codecaine’s codecane'st rene\u{301}e Renay."
        );
    }

    #[test]
    fn longest_whole_spelling_wins_once_and_keeps_punctuation() {
        let mut transcript = TranscriptData {
            text: "“ZiB \t\nZAP,” zib! zibzap? azib zib2 zib_ éxzib zibé.".into(),
            ..Default::default()
        };
        Vocabulary::parse(VALID.as_bytes())
            .unwrap()
            .apply(&mut transcript);
        assert_eq!(
            transcript.text,
            "“ZibZap,” Zibo! ZibZap? azib zib2 zib_ éxzib zibé."
        );
    }

    #[test]
    fn phrase_across_segments_keeps_the_outer_times_and_neighboring_words() {
        let word = |t0, t1, text: &str| WordTiming {
            t0,
            t1,
            text: text.into(),
        };
        let segment = |t0, t1, text: &str| TranscriptSegment {
            t0,
            t1,
            text: text.into(),
        };
        let mut transcript = TranscriptData {
            text: "Try zib zap, zibzap.".into(),
            words: vec![
                word(1, 20, "Try"),
                word(25, 50, "zib"),
                word(60, 85, "zap,"),
                word(90, 110, "zibzap."),
            ],
            segments: vec![segment(1, 50, "Try zib"), segment(60, 110, "zap, zibzap.")],
            ..Default::default()
        };
        Vocabulary::parse(VALID.as_bytes())
            .unwrap()
            .apply(&mut transcript);
        assert_eq!(transcript.text, "Try ZibZap, ZibZap.");
        assert_eq!(
            transcript.words,
            [
                word(1, 20, "Try"),
                word(25, 85, "ZibZap,"),
                word(90, 110, "ZibZap.")
            ]
        );
        assert_eq!(
            transcript.segments,
            [segment(1, 110, "Try ZibZap, ZibZap.")]
        );
    }

    #[test]
    fn missing_or_invalid_file_is_inert_and_a_new_file_takes_effect() {
        let dir = std::env::temp_dir().join(format!("parley-vocabulary-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("vocabulary.json");
        for contents in [
            None,
            Some("{"),
            Some(r#"{"version":3,"terms":["ZibZap"],"replace":[]}"#),
            Some(r#"{"version":2,"terms":["ZibZap"],"recase":[" "],"replace":[]}"#),
            Some(r#"{"version":1,"terms":["ZibZap"],"replace":[{"heardAs":" ","term":"ZibZap"}]}"#),
            Some(VALID),
        ] {
            if let Some(data) = contents {
                std::fs::write(&path, data).unwrap();
            }
            let vocabulary = Vocabulary::read(&path);
            let mut transcript = TranscriptData {
                text: "zibzap".into(),
                ..Default::default()
            };
            vocabulary.apply(&mut transcript);
            if contents == Some(VALID) {
                assert_eq!(transcript.text, "ZibZap");
                assert_eq!(vocabulary.terms, ["ZibZap", "Zibo"]);
            } else {
                assert_eq!(transcript.text, "zibzap");
                assert!(vocabulary.terms.is_empty());
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

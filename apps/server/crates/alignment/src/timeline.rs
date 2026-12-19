use serde::Deserialize;

use super::recognition::{
    ANCHOR_NGRAM, RecognizedWord, TranscriptWord, normalize_word, transcript_words,
};
use super::transcript::Transcript;
use super::{SyncFragment, WordTiming};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEntry {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub start_time: f64,
    #[serde(default)]
    pub end_time: f64,
    #[serde(default)]
    pub start_offset_utf16: Option<u64>,
    #[serde(default)]
    pub end_offset_utf16: Option<u64>,
    #[serde(default)]
    pub timeline: Option<Vec<TimelineEntry>>,
}

pub fn parse_timeline(json: &str) -> anyhow::Result<Vec<TimelineEntry>> {
    if let Ok(entries) = serde_json::from_str::<Vec<TimelineEntry>>(json) {
        return Ok(entries);
    }
    #[derive(Deserialize)]
    struct Wrapper {
        timeline: Vec<TimelineEntry>,
    }
    Ok(serde_json::from_str::<Wrapper>(json)?.timeline)
}

pub(super) fn collect_sentences<'a>(
    entries: &'a [TimelineEntry],
    out: &mut Vec<&'a TimelineEntry>,
) {
    for entry in entries {
        if entry.kind == "sentence" {
            out.push(entry);
        } else if let Some(children) = &entry.timeline {
            collect_sentences(children, out);
        }
    }
}

pub(super) fn entry_offsets(entry: &TimelineEntry) -> (Option<u64>, Option<u64>) {
    if entry.start_offset_utf16.is_some() || entry.end_offset_utf16.is_some() {
        return (entry.start_offset_utf16, entry.end_offset_utf16);
    }
    let mut start = None;
    let mut end = None;
    if let Some(children) = &entry.timeline {
        for child in children {
            let (child_start, child_end) = entry_offsets(child);
            if start.is_none() {
                start = child_start;
            }
            if child_end.is_some() {
                end = child_end;
            }
        }
    }
    (start, end)
}

pub fn recover_zero_duration_sentences(
    entries: &mut [TimelineEntry],
    transcript: &str,
    recognized: &[RecognizedWord],
) {
    let words = transcript_words(transcript, 0, transcript.encode_utf16().count() as u64);
    fn visit(
        entries: &mut [TimelineEntry],
        words: &[TranscriptWord],
        recognized: &[RecognizedWord],
    ) {
        for entry in entries {
            if entry.kind != "sentence" {
                if let Some(children) = &mut entry.timeline {
                    visit(children, words, recognized);
                }
                continue;
            }
            if entry.end_time != entry.start_time || entry.text.split_whitespace().count() != 1 {
                continue;
            }
            let Some(offset) = entry_offsets(entry).0 else {
                continue;
            };
            let token = normalize_word(&entry.text);
            let Some(index) = words.iter().position(|word| {
                word.start_utf16 <= offset && offset < word.end_utf16 && word.text == token
            }) else {
                continue;
            };
            let mut candidate = None;
            let mut ambiguous = false;
            for start in index.saturating_sub(ANCHOR_NGRAM - 1)..=index {
                let Some(context) = words.get(start..start + ANCHOR_NGRAM) else {
                    continue;
                };
                let matches = recognized
                    .windows(ANCHOR_NGRAM)
                    .enumerate()
                    .filter(|(_, run)| {
                        run.iter()
                            .map(|w| &w.text)
                            .eq(context.iter().map(|w| &w.text))
                    })
                    .map(|(at, _)| at + index - start)
                    .collect::<Vec<_>>();
                if matches.len() != 1
                    || words
                        .windows(ANCHOR_NGRAM)
                        .filter(|run| {
                            run.iter()
                                .map(|w| &w.text)
                                .eq(context.iter().map(|w| &w.text))
                        })
                        .count()
                        != 1
                {
                    continue;
                }
                if candidate.is_some_and(|previous| previous != matches[0]) {
                    ambiguous = true;
                    break;
                }
                candidate = Some(matches[0]);
            }
            let Some(word) = candidate.filter(|_| !ambiguous).map(|at| &recognized[at]) else {
                continue;
            };
            if !word.start_time.is_finite()
                || !word.end_time.is_finite()
                || word.start_time < 0.0
                || word.end_time <= word.start_time
                || word.end_time - word.start_time > 2.0
                || (word.start_time - entry.start_time).abs() > 2.0
            {
                continue;
            }
            entry.start_time = word.start_time;
            entry.end_time = word.end_time;
            if let Some(children) = &mut entry.timeline {
                for child in children
                    .iter_mut()
                    .filter(|child| child.kind == "word" && normalize_word(&child.text) == token)
                {
                    child.start_time = word.start_time;
                    child.end_time = word.end_time;
                }
            }
        }
    }
    visit(entries, &words, recognized);
}

pub fn fragments_from_timeline(
    entries: &[TimelineEntry],
    transcript: &Transcript,
    time_offset_seconds: f64,
) -> Vec<SyncFragment> {
    let mut sentences = Vec::new();
    collect_sentences(entries, &mut sentences);
    if sentences.is_empty() {
        sentences = entries.iter().collect();
    }

    let mut fragments = Vec::new();
    let mut search_cursor = TextCursor::new(&transcript.text);
    for sentence in sentences {
        let text = sentence
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() || sentence.end_time <= sentence.start_time {
            continue;
        }
        let (start_offset, _) = entry_offsets(sentence);
        let href = start_offset
            .and_then(|offset| transcript.href_for_offset(offset))
            .or_else(|| {
                search_cursor
                    .find_utf16_offset(&text)
                    .and_then(|offset| transcript.href_for_offset(offset))
            });
        let Some(href) = href else {
            continue;
        };
        if href.is_empty() {
            continue;
        }
        let words = word_timings(sentence, &text, time_offset_seconds);
        fragments.push(SyncFragment {
            start_seconds: round_tenth_millis(time_offset_seconds + sentence.start_time),
            end_seconds: round_tenth_millis(time_offset_seconds + sentence.end_time),
            href: href.to_string(),
            text,
            words,
        });
    }
    fragments
}

fn collect_words<'a>(entry: &'a TimelineEntry, out: &mut Vec<&'a TimelineEntry>) {
    let Some(children) = &entry.timeline else {
        return;
    };
    for child in children {
        if child.kind == "word" {
            out.push(child);
        } else {
            collect_words(child, out);
        }
    }
}

fn word_timings(sentence: &TimelineEntry, text: &str, time_offset_seconds: f64) -> Vec<WordTiming> {
    let mut words = Vec::new();
    collect_words(sentence, &mut words);
    let mut timings = Vec::with_capacity(words.len());
    let mut byte_cursor = 0usize;
    let mut utf16_cursor = 0u32;
    for word in words {
        let needle = word.text.trim();
        if needle.is_empty() || word.end_time <= word.start_time {
            continue;
        }
        let Some(found) = text[byte_cursor..].find(needle) else {
            continue;
        };
        let start = byte_cursor + found;
        utf16_cursor += text[byte_cursor..start].encode_utf16().count() as u32;
        let length = needle.encode_utf16().count() as u32;
        timings.push(WordTiming(
            round_millis(time_offset_seconds + word.start_time),
            round_millis(time_offset_seconds + word.end_time),
            utf16_cursor,
            length,
        ));
        utf16_cursor += length;
        byte_cursor = start + needle.len();
    }
    timings
}

fn round_millis(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

fn round_tenth_millis(seconds: f64) -> f64 {
    (seconds * 10_000.0).round() / 10_000.0
}

struct TextCursor<'a> {
    text: &'a str,
    byte_position: usize,
    utf16_position: u64,
}

impl<'a> TextCursor<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte_position: 0,
            utf16_position: 0,
        }
    }

    fn find_utf16_offset(&mut self, needle: &str) -> Option<u64> {
        let needle = needle.trim();
        if needle.is_empty() {
            return None;
        }
        let found = self.text[self.byte_position..]
            .find(needle)
            .map(|offset| self.byte_position + offset)
            .or_else(|| self.text.find(needle))?;
        if found < self.byte_position {
            self.byte_position = 0;
            self.utf16_position = 0;
        }
        self.utf16_position += self.text[self.byte_position..found].encode_utf16().count() as u64;
        let found_utf16 = self.utf16_position;
        self.byte_position = found + needle.len();
        self.utf16_position += needle.encode_utf16().count() as u64;
        Some(found_utf16)
    }
}

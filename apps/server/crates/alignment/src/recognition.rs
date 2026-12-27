use std::collections::HashMap;

use super::timeline::{TimelineEntry, entry_offsets};
use super::transcript::Transcript;

#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedWord {
    pub text: String,
    pub start_time: f64,
    pub end_time: f64,
}

pub fn recognized_words(entries: &[TimelineEntry]) -> Vec<RecognizedWord> {
    let mut out = Vec::new();
    collect_recognized_words(entries, &mut out);
    out
}

fn collect_recognized_words(entries: &[TimelineEntry], out: &mut Vec<RecognizedWord>) {
    for entry in entries {
        if entry.kind == "word" {
            let text = normalize_word(&entry.text);
            if !text.is_empty() {
                out.push(RecognizedWord {
                    text,
                    start_time: entry.start_time,
                    end_time: entry.end_time,
                });
            }
        } else if let Some(children) = &entry.timeline {
            collect_recognized_words(children, out);
        }
    }
}

pub(super) fn normalize_word(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

pub(super) struct TranscriptWord {
    pub(super) text: String,
    pub(super) start_utf16: u64,
    pub(super) end_utf16: u64,
    pub(super) sentence_final: bool,
}

pub(super) fn transcript_words(
    text: &str,
    start_utf16: u64,
    max_len_utf16: u64,
) -> Vec<TranscriptWord> {
    let limit = start_utf16.saturating_add(max_len_utf16);
    let mut words = Vec::new();
    let mut offset = 0u64;
    let mut current = String::new();
    let mut current_end = 0u64;
    let flush =
        |current: &mut String, end: u64, followed_by_break: bool, out: &mut Vec<TranscriptWord>| {
            if current.is_empty() {
                return;
            }
            let normalized = normalize_word(current);
            let trimmed = current.trim_end_matches(|ch: char| {
                matches!(ch, '”' | '’' | '"' | '\'' | ')' | ']' | '»' | '」' | '』')
            });
            let sentence_final =
                followed_by_break || trimmed.ends_with(['.', '!', '?', '…', '。', '！', '？']);
            if !normalized.is_empty() {
                out.push(TranscriptWord {
                    text: normalized,
                    start_utf16: end - current.encode_utf16().count() as u64,
                    end_utf16: end,
                    sentence_final,
                });
            }
            current.clear();
        };
    for ch in text.chars() {
        let width = ch.len_utf16() as u64;
        if offset >= limit {
            current.clear();
            break;
        }
        if offset >= start_utf16 {
            if ch.is_whitespace() {
                flush(
                    &mut current,
                    current_end,
                    ch == '\n' || ch == '\r',
                    &mut words,
                );
            } else {
                current.push(ch);
                current_end = offset + width;
            }
        }
        offset += width;
    }
    flush(&mut current, current_end, true, &mut words);
    words
}

pub fn recognition_needs_retry(recognized: &[RecognizedWord], text: &str) -> bool {
    if recognized.len() < 20 {
        return text.split_whitespace().take(20).count() == 20;
    }
    if stuck_on_a_phrase(recognized, text) {
        return true;
    }
    let chain = recognition_anchor_chain(recognized, text);
    if chain.len() * 4 < recognized.len().saturating_sub(ANCHOR_NGRAM) {
        return true;
    }
    chain.windows(2).any(|pair| {
        let audio_words = pair[1].0 - pair[0].0;
        let text_words = pair[1].1 - pair[0].1;
        text_words >= 16 && text_words > audio_words * 2
    })
}

const LOOP_PHRASE: usize = 4;
const LOOP_REPEATS: usize = 4;

/// Whether the recognizer says a phrase over and over that the narrator does
/// not. A phrase the text has as often, and about as close together, is the
/// book's own: a refrain, a litany, or a "said the king" after every line.
fn stuck_on_a_phrase(recognized: &[RecognizedWord], text: &str) -> bool {
    let heard: Vec<&str> = recognized.iter().map(|word| word.text.as_str()).collect();
    let mut repeated = phrase_positions(&heard);
    repeated.retain(|_, at| at.len() >= LOOP_REPEATS);
    if repeated.is_empty() {
        return false;
    }
    // A dash joins two words only on the page, so it must not hide a phrase.
    let words: Vec<String> = text
        .split_whitespace()
        .flat_map(|word| word.split(['—', '–', '―', '…']))
        .flat_map(|word| word.split("--"))
        .map(normalize_word)
        .filter(|word| !word.is_empty())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let written = phrase_positions(&words);
    repeated.iter().any(|(phrase, heard)| {
        let Some(written) = written.get(phrase).filter(|at| at.len() >= heard.len()) else {
            return true;
        };
        (1..LOOP_REPEATS).any(|apart| closest(heard, apart) * 2 < closest(written, apart))
    })
}

fn phrase_positions<'a>(words: &'a [&'a str]) -> HashMap<&'a [&'a str], Vec<usize>> {
    let mut positions: HashMap<_, Vec<usize>> = HashMap::new();
    for (index, phrase) in words.windows(LOOP_PHRASE).enumerate() {
        positions.entry(phrase).or_default().push(index);
    }
    positions
}

/// The fewest words between one place in `at` and the one `apart` places on.
fn closest(at: &[usize], apart: usize) -> usize {
    at.windows(apart + 1)
        .map(|run| run[apart] - run[0])
        .min()
        .unwrap_or(usize::MAX)
}

pub fn recognized_runs_in_text(recognized: &[RecognizedWord], text: &str) -> (usize, usize) {
    let words = transcript_words(text, 0, text.encode_utf16().count() as u64);
    let runs = words
        .windows(3)
        .map(|run| [&run[0].text, &run[1].text, &run[2].text])
        .collect::<std::collections::HashSet<_>>();
    let heard = recognized
        .windows(3)
        .map(|run| [&run[0].text, &run[1].text, &run[2].text]);
    let total = recognized.len().saturating_sub(2);
    (total, heard.filter(|run| runs.contains(run)).count())
}

pub fn recognition_anchor_count(recognized: &[RecognizedWord], text: &str) -> usize {
    recognition_anchor_chain(recognized, text).len()
}

fn recognition_anchor_chain(recognized: &[RecognizedWord], text: &str) -> Vec<(usize, usize)> {
    let words = transcript_words(text, 0, text.encode_utf16().count() as u64);
    let mut phrases = HashMap::new();
    for (index, run) in words.windows(ANCHOR_NGRAM).enumerate() {
        let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
        phrases
            .entry(key)
            .and_modify(|value| *value = None)
            .or_insert(Some(index));
    }
    let matches: Vec<_> = recognized
        .windows(ANCHOR_NGRAM)
        .enumerate()
        .filter_map(|(index, run)| {
            let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
            Some((index, (*phrases.get(&key)?)?))
        })
        .collect();
    longest_increasing_chain(&matches)
}

pub(super) const ANCHOR_NGRAM: usize = 5;

fn unique_spoken_words(
    recognized: &[RecognizedWord],
    text: &str,
    require_clocks: bool,
) -> HashMap<usize, usize> {
    let mut occurrences = HashMap::new();
    for run in recognized.windows(ANCHOR_NGRAM) {
        *occurrences
            .entry(run.iter().map(|w| w.text.as_str()).collect::<Vec<_>>())
            .or_insert(0usize) += 1;
    }
    let mut matches = HashMap::new();
    for (audio, script) in recognition_anchor_chain(recognized, text) {
        let run = &recognized[audio..audio + ANCHOR_NGRAM];
        if occurrences.get(&run.iter().map(|w| w.text.as_str()).collect::<Vec<_>>()) != Some(&1)
            || (require_clocks
                && (run.iter().any(|w| !valid_word_clock(w))
                    || run.windows(2).any(|p| {
                        p[1].start_time < p[0].start_time || p[1].end_time < p[0].end_time
                    })))
        {
            continue;
        }
        for offset in 0..ANCHOR_NGRAM {
            matches
                .entry(script + offset)
                .and_modify(|old| {
                    if *old != Some(audio + offset) {
                        *old = None;
                    }
                })
                .or_insert(Some(audio + offset));
        }
    }
    matches
        .into_iter()
        .filter_map(|(t, a)| a.map(|a| (t, a)))
        .collect()
}

pub(super) fn valid_word_clock(word: &RecognizedWord) -> bool {
    word.start_time.is_finite()
        && word.end_time.is_finite()
        && word.start_time >= 0.0
        && word.end_time > word.start_time
        && word.end_time - word.start_time <= 2.0
}

fn boundary_word_clock(word: &RecognizedWord) -> bool {
    valid_word_clock(word) && word.end_time - word.start_time <= 1.0
}

pub fn interrupted_passages(
    transcript: &Transcript,
    recognized: &[RecognizedWord],
) -> Vec<RecoveryAnchor> {
    find_interruptions(transcript, recognized).0
}

pub fn unheard_interruption_endings(
    transcript: &Transcript,
    recognized: &[RecognizedWord],
) -> Vec<(f64, f64)> {
    find_interruptions(transcript, recognized).1
}

pub fn splice_recognition(
    recognized: &[RecognizedWord],
    start: f64,
    end: f64,
    clip: &[RecognizedWord],
) -> Vec<RecognizedWord> {
    let before = recognized.iter().filter(|w| w.end_time <= start).cloned();
    let heard = clip.iter().cloned().map(|mut w| {
        w.start_time += start;
        w.end_time += start;
        w
    });
    let after = recognized.iter().filter(|w| w.start_time >= end).cloned();
    before.chain(heard).chain(after).collect()
}

fn find_interruptions(
    transcript: &Transcript,
    recognized: &[RecognizedWord],
) -> (Vec<RecoveryAnchor>, Vec<(f64, f64)>) {
    let words = transcript_words(&transcript.text, 0, transcript.len_utf16());
    let matches = unique_spoken_words(recognized, &transcript.text, true);
    let spoken = unique_spoken_words(recognized, &transcript.text, false);
    let mut sentences = Vec::new();
    let mut start = 0;
    for (index, word) in words.iter().enumerate() {
        if word.sentence_final {
            sentences.push(start..index + 1);
            start = index + 1;
        }
    }
    let supported = sentences
        .iter()
        .map(|s| s.clone().any(|i| spoken.contains_key(&i)))
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    let mut unheard = Vec::new();
    let mut index = 1;
    while index + 1 < sentences.len() {
        if supported[index] {
            index += 1;
            continue;
        }
        let first = index;
        while index < sentences.len() && !supported[index] {
            index += 1;
        }
        if index == sentences.len() || !supported[first - 1] {
            continue;
        }
        let left = &sentences[first - 1];
        let right = &sentences[index];
        let missing = right.start - sentences[first].start;
        let Some(li) = left.clone().rev().find(|i| matches.contains_key(i)) else {
            continue;
        };
        let Some(ri) = right.clone().find(|i| matches.contains_key(i)) else {
            continue;
        };
        if missing < 6 || left.end - li > 4 {
            continue;
        }
        let la = matches[&li];
        let ra = matches[&ri];
        let missing_words = &words[sentences[first].start..right.start];
        if ra <= la
            || missing_words.windows(3).any(|phrase| {
                recognized[la + 1..ra].windows(3).any(|heard| {
                    phrase
                        .iter()
                        .zip(heard)
                        .all(|(text, audio)| text.text == audio.text)
                })
            })
        {
            continue;
        }
        let mut end = recognized[la].end_time;
        for next in recognized.iter().skip(la + 1).take(left.end - li - 1) {
            if !valid_word_clock(next) || next.start_time - end > 1.0 {
                break;
            }
            end = next.end_time;
        }
        let text_start = words[sentences[first].start].start_utf16;
        let text_end = words[right.start].start_utf16;
        let href = transcript
            .href_for_offset(text_start)
            .filter(|href| !href.is_empty());
        if href.is_none()
            || href != transcript.href_for_offset(text_end.saturating_sub(1))
            || recognized[ra].start_time - end < 3.0
        {
            continue;
        }
        let mut begin = recognized[ra].start_time;
        if ri - right.start > 3 {
            let opening = &words[right.start..right.start + 3];
            let heard = recognized[la + 1..ra].windows(3).rposition(|heard| {
                heard.iter().all(boundary_word_clock)
                    && opening
                        .iter()
                        .zip(heard)
                        .all(|(text, audio)| text.text == audio.text)
            });
            let Some(at) = heard else {
                unheard.push((end, recognized[ra].start_time));
                continue;
            };
            begin = recognized[la + 1 + at].start_time;
        } else {
            for previous in recognized[..ra].iter().rev().take(ri - right.start) {
                if !boundary_word_clock(previous) || begin - previous.end_time > 1.0 {
                    break;
                }
                begin = previous.start_time;
            }
        }
        if begin - end < 3.0 {
            continue;
        }
        result.push(RecoveryAnchor {
            text_start_utf16: text_start,
            text_end_utf16: text_end,
            start_seconds: end + 0.25,
            end_seconds: (begin - 0.5).max(end + 0.25),
        });
    }
    (result, unheard)
}

pub fn reconcile_sentence_starts(
    entries: &mut [TimelineEntry],
    transcript: &str,
    recognized: &[RecognizedWord],
) {
    let words = transcript_words(transcript, 0, u64::MAX);
    let matches = unique_spoken_words(recognized, transcript, true);
    fn visit(
        entries: &mut [TimelineEntry],
        words: &[TranscriptWord],
        matches: &HashMap<usize, usize>,
        recognized: &[RecognizedWord],
        previous_end: &mut f64,
    ) {
        for entry in entries {
            if entry.kind != "sentence" {
                if let Some(children) = &mut entry.timeline {
                    visit(children, words, matches, recognized, previous_end);
                }
                continue;
            }
            let preceding_end = *previous_end;
            *previous_end = entry.end_time;
            let Some(offset) = entry_offsets(entry).0 else {
                continue;
            };
            let Some(index) = words.iter().position(|w| w.start_utf16 == offset) else {
                continue;
            };
            let Some(&audio) = matches.get(&index) else {
                continue;
            };
            let word = &recognized[audio];
            let delta = entry.start_time - word.start_time;
            if !(0.25..=1.0).contains(&delta) || word.end_time > entry.end_time {
                continue;
            }
            entry.start_time = word.start_time.max(preceding_end);
            if let Some(children) = &mut entry.timeline {
                for (offset, child) in children.iter_mut().filter(|c| c.kind == "word").enumerate()
                {
                    let Some(script) = words.get(index + offset) else {
                        break;
                    };
                    let Some(&audio) = matches.get(&(index + offset)) else {
                        break;
                    };
                    let speech = &recognized[audio];
                    if normalize_word(&child.text) != script.text
                        || !(0.25..=1.0).contains(&(child.start_time - speech.start_time))
                    {
                        break;
                    }
                    let start = speech.start_time.max(entry.start_time);
                    let end = child.end_time.min(speech.end_time);
                    if end <= start {
                        break;
                    }
                    child.start_time = start;
                    child.end_time = end;
                }
            }
        }
    }
    visit(entries, &words, &matches, recognized, &mut 0.0);
}

pub fn reconcile_word_clocks(
    entries: &mut [TimelineEntry],
    transcript: &str,
    recognized: &[RecognizedWord],
) {
    fn collect<'a>(entries: &'a mut [TimelineEntry], out: &mut Vec<&'a mut TimelineEntry>) {
        for entry in entries {
            if entry.kind == "word" {
                out.push(entry);
            } else if let Some(children) = &mut entry.timeline {
                collect(children, out);
            }
        }
    }
    fn refresh(entries: &mut [TimelineEntry]) {
        for entry in entries {
            if entry.kind == "word" {
                continue;
            }
            if let Some(children) = &mut entry.timeline {
                refresh(children);
                if let (Some(first), Some(last)) = (children.first(), children.last()) {
                    entry.start_time = first.start_time;
                    entry.end_time = last.end_time;
                }
            }
        }
    }
    let words = transcript_words(transcript, 0, u64::MAX);
    let matches = unique_spoken_words(recognized, transcript, true);
    let mut aligned = Vec::new();
    collect(entries, &mut aligned);
    let mut proposals = aligned
        .iter()
        .map(|word| {
            let offset = entry_offsets(word).0?;
            let index = words
                .partition_point(|w| w.start_utf16 <= offset)
                .checked_sub(1)?;
            if offset >= words[index].end_utf16 || normalize_word(&word.text) != words[index].text {
                return None;
            }
            let speech = &recognized[*matches.get(&index)?];
            let change = (word.start_time - speech.start_time)
                .abs()
                .max((word.end_time - speech.end_time).abs());
            (change <= 2.0).then_some((speech.start_time, speech.end_time))
        })
        .collect::<Vec<_>>();
    let mut index = 0;
    while index < proposals.len() {
        if proposals[index].is_none() {
            index += 1;
            continue;
        }
        let start = index;
        while index < proposals.len() && proposals[index].is_some() {
            index += 1;
        }
        let drifting = (start..index).any(|i| {
            let (a, b) = proposals[i].unwrap();
            (aligned[i].start_time - a)
                .abs()
                .max((aligned[i].end_time - b).abs())
                >= 0.25
        });
        if !drifting {
            proposals[start..index].fill(None);
        }
    }
    loop {
        let mut rejected = Vec::new();
        for i in 0..aligned.len().saturating_sub(1) {
            let left = proposals[i].unwrap_or((aligned[i].start_time, aligned[i].end_time));
            let right =
                proposals[i + 1].unwrap_or((aligned[i + 1].start_time, aligned[i + 1].end_time));
            if left.0 >= right.0 {
                if proposals[i].is_some() {
                    rejected.push(i);
                }
                if proposals[i + 1].is_some() {
                    rejected.push(i + 1);
                }
            }
        }
        if rejected.is_empty() {
            break;
        }
        for index in rejected {
            proposals[index] = None;
        }
    }
    let starts = aligned
        .iter()
        .zip(&proposals)
        .map(|(word, proposal)| proposal.map_or(word.start_time, |p| p.0))
        .collect::<Vec<_>>();
    let mut changed = false;
    for (index, word) in aligned.into_iter().enumerate() {
        let proposal = proposals[index];
        if let Some((start, end)) = proposal {
            word.start_time = start;
            word.end_time = end;
            changed = true;
        }
        if (proposal.is_some() || proposals.get(index + 1).is_some_and(Option::is_some))
            && let Some(next) = starts.get(index + 1)
            && *next > word.start_time
        {
            word.end_time = word.end_time.min(*next);
        }
    }
    if changed {
        refresh(entries);
    }
}

#[derive(Debug, PartialEq)]
pub struct RecoveryAnchor {
    pub text_start_utf16: u64,
    pub text_end_utf16: u64,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

pub fn find_recovery_anchor(
    recognized: &[RecognizedWord],
    text: &str,
    cursor: u64,
    duration: f64,
) -> Option<RecoveryAnchor> {
    const CONTEXT: usize = ANCHOR_NGRAM * 2;
    let words = transcript_words(text, 0, u64::MAX);
    let mut phrases = HashMap::new();
    for (index, run) in words.windows(CONTEXT).enumerate() {
        let key: Vec<_> = run.iter().map(|word| word.text.as_str()).collect();
        phrases
            .entry(key)
            .and_modify(|at| *at = None)
            .or_insert(Some(index));
    }
    let mut occurrences = HashMap::new();
    for run in recognized.windows(CONTEXT) {
        let key: Vec<_> = run.iter().map(|word| word.text.as_str()).collect();
        *occurrences.entry(key).or_insert(0usize) += 1;
    }
    for (audio_index, run) in recognized.windows(CONTEXT).enumerate() {
        let key: Vec<_> = run.iter().map(|word| word.text.as_str()).collect();
        let Some(Some(index)) = phrases.get(&key).copied() else {
            continue;
        };
        if words[index].start_utf16 < cursor
            || occurrences.get(&key) != Some(&1)
            || (index > 0 && !words[index - 1].sentence_final)
        {
            continue;
        }
        let Some(last) = words[index..]
            .iter()
            .take(80)
            .position(|word| word.sentence_final)
        else {
            continue;
        };
        let count = CONTEXT.max(last + 1);
        let (Some(script), Some(speech)) = (
            words.get(index..index + count),
            recognized.get(audio_index..audio_index + count),
        ) else {
            continue;
        };
        if !script
            .iter()
            .map(|word| &word.text)
            .eq(speech.iter().map(|word| &word.text))
            || speech
                .iter()
                .any(|word| !valid_word_clock(word) || word.end_time > duration)
            || speech.windows(2).any(|pair| {
                pair[1].start_time < pair[0].start_time || pair[1].end_time < pair[0].end_time
            })
        {
            continue;
        }
        let start_seconds = speech[0].start_time;
        let end_seconds = speech[last].end_time;
        if !(0.5..=60.0).contains(&(end_seconds - start_seconds)) {
            continue;
        }
        return Some(RecoveryAnchor {
            text_start_utf16: words[index].start_utf16,
            text_end_utf16: words[index + last].end_utf16,
            start_seconds,
            end_seconds,
        });
    }
    None
}

pub fn recovery_clock_retry_start(recognized: &[RecognizedWord], text: &str) -> Option<f64> {
    let (audio, _) = recognition_anchor_chain(recognized, text)
        .first()
        .copied()?;
    let word = &recognized[audio];
    (word.start_time.is_finite()
        && word.end_time.is_finite()
        && word.start_time >= 0.0
        && word.end_time - word.start_time > 2.0)
        .then_some((word.end_time - 2.0).max(0.0))
}

pub fn recognition_misses_opening(recognized: &[RecognizedWord], text: &str) -> bool {
    recognition_anchor_chain(recognized, text)
        .first()
        .is_some_and(|(_, word)| *word >= 32)
}

pub fn recognition_misses_ending(recognized: &[RecognizedWord], text: &str) -> bool {
    let count = transcript_words(text, 0, u64::MAX).len();
    recognition_anchor_chain(recognized, text)
        .last()
        .is_some_and(|(_, word)| count.saturating_sub(word + ANCHOR_NGRAM) >= 32)
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowAnchor {
    pub lead_in_seconds: f64,
    pub end: Option<WindowEnd>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowEnd {
    pub seconds: f64,
    pub text_end_utf16: u64,
}

pub fn find_window_anchor(
    recognized: &[RecognizedWord],
    transcript_text: &str,
    text_start_utf16: u64,
    text_len_utf16: u64,
    latest_seconds: f64,
) -> WindowAnchor {
    let words = transcript_words(transcript_text, text_start_utf16, text_len_utf16);
    let mut grams: HashMap<Vec<&str>, Option<usize>> = HashMap::new();
    for (index, run) in words.windows(ANCHOR_NGRAM).enumerate() {
        let key = run.iter().map(|word| word.text.as_str()).collect();
        grams
            .entry(key)
            .and_modify(|seen| *seen = None)
            .or_insert(Some(index));
    }
    let matches: Vec<(usize, usize)> = recognized
        .windows(ANCHOR_NGRAM)
        .enumerate()
        .filter_map(|(recognized_index, run)| {
            let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
            let word_index = (*grams.get(&key)?)?;
            Some((recognized_index, word_index))
        })
        .collect();
    let chain = longest_increasing_chain(&matches);

    let lead_in_seconds = chain
        .first()
        .and_then(|(recognized_index, word_index)| {
            if *word_index == 0 {
                return Some(recognized[*recognized_index].start_time.max(0.0));
            }
            if *word_index > ANCHOR_NGRAM || *recognized_index < 2 {
                return None;
            }
            for length in (2..=(*word_index).min(*recognized_index)).rev() {
                for start in (0..=*recognized_index - length).rev() {
                    if recognized[start..start + length]
                        .iter()
                        .map(|word| word.text.as_str())
                        .eq(words[..length].iter().map(|word| word.text.as_str()))
                    {
                        return Some(recognized[start].start_time.max(0.0));
                    }
                }
            }
            None
        })
        .unwrap_or(0.0);

    let end = chain
        .iter()
        .rev()
        .find_map(|(recognized_index, word_index)| {
            (0..ANCHOR_NGRAM).rev().find_map(|k| {
                let word = &words[word_index + k];
                let seconds = recognized[recognized_index + k].end_time;
                (word.sentence_final && seconds <= latest_seconds).then_some(WindowEnd {
                    seconds,
                    text_end_utf16: word.end_utf16,
                })
            })
        });

    WindowAnchor {
        lead_in_seconds,
        end,
    }
}

fn longest_increasing_chain(matches: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut tails: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; matches.len()];
    for (index, (_, word_index)) in matches.iter().enumerate() {
        let position = tails.partition_point(|&tail| matches[tail].1 < *word_index);
        if position == tails.len() {
            tails.push(index);
        } else {
            tails[position] = index;
        }
        previous[index] = (position > 0).then(|| tails[position - 1]);
    }
    let mut chain = Vec::new();
    let mut cursor = tails.last().copied();
    while let Some(index) = cursor {
        chain.push(matches[index]);
        cursor = previous[index];
    }
    chain.reverse();
    chain
}

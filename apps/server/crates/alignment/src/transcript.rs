use std::collections::HashMap;

use super::epub::SpineSection;
use super::labels::find_series_number;
use super::recognition::{
    ANCHOR_NGRAM, RecognizedWord, TranscriptWord, transcript_words, valid_word_clock,
};

#[derive(Debug)]
pub struct TranscriptSection {
    pub href: String,
    pub start_utf16: u64,
    pub end_utf16: u64,
}

#[derive(Debug)]
pub struct Transcript {
    pub text: String,
    pub sections: Vec<TranscriptSection>,
}

pub fn build_transcript(sections: &[SpineSection]) -> Transcript {
    let mut text = String::new();
    let mut ranges = Vec::new();
    let mut offset: u64 = 0;
    for section in sections {
        let body = section.text.trim();
        if body.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
            offset += 2;
        }
        let length = body.encode_utf16().count() as u64;
        ranges.push(TranscriptSection {
            href: section.href.clone(),
            start_utf16: offset,
            end_utf16: offset + length,
        });
        text.push_str(body);
        offset += length;
    }
    Transcript {
        text,
        sections: ranges,
    }
}

impl Transcript {
    pub fn prepend_unmapped(&mut self, heading: &str) {
        let expanded;
        let heading = if let Some((series, number, start, end)) = find_series_number(heading)
            && series == "i"
            && heading[..start].trim().is_empty()
        {
            expanded = format!("Interlude {number}{}", &heading[end..]);
            expanded.as_str()
        } else {
            heading
        };
        let prefix = format!("{}.\n\n", heading.trim().trim_end_matches(['.', '!', '?']));
        let length = prefix.encode_utf16().count() as u64;
        for section in &mut self.sections {
            section.start_utf16 += length;
            section.end_utf16 += length;
        }
        self.sections.insert(
            0,
            TranscriptSection {
                href: String::new(),
                start_utf16: 0,
                end_utf16: length,
            },
        );
        self.text.insert_str(0, &prefix);
    }

    pub fn include_unmapped_leading_narration(&mut self, recognized: &[RecognizedWord]) -> usize {
        let words = transcript_words(&self.text, 0, self.len_utf16());
        let Some(opening) = words.get(..ANCHOR_NGRAM) else {
            return 0;
        };
        let matches_opening = |run: &[TranscriptWord]| {
            run.iter()
                .map(|w| &w.text)
                .eq(opening.iter().map(|w| &w.text))
        };
        if words
            .windows(ANCHOR_NGRAM)
            .filter(|run| matches_opening(run))
            .count()
            != 1
        {
            return 0;
        }
        let matches = recognized
            .windows(ANCHOR_NGRAM)
            .enumerate()
            .filter(|(_, run)| {
                run.iter()
                    .map(|w| &w.text)
                    .eq(opening.iter().map(|w| &w.text))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let [start] = matches.as_slice() else {
            return 0;
        };
        if *start == 0 || *start > 128 {
            return 0;
        }
        let evidence = &recognized[..start + ANCHOR_NGRAM];
        if evidence.iter().any(|word| !valid_word_clock(word))
            || evidence.windows(2).any(|pair| {
                pair[1].start_time < pair[0].start_time || pair[1].end_time < pair[0].end_time
            })
        {
            return 0;
        }
        let heading = recognized[..*start]
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        self.prepend_unmapped(&heading);
        1
    }

    pub fn href_for_offset(&self, offset_utf16: u64) -> Option<&str> {
        let index = self
            .sections
            .partition_point(|section| section.end_utf16 <= offset_utf16);
        let section = self.sections.get(index)?;
        (offset_utf16 >= section.start_utf16).then_some(section.href.as_str())
    }

    pub fn include_unmapped_narration(&mut self, recognized: &[RecognizedWord]) -> usize {
        const CONTEXT: usize = 3;
        let words = transcript_words(&self.text, 0, self.len_utf16());
        let mut audio_phrases = HashMap::new();
        for (index, run) in recognized.windows(CONTEXT).enumerate() {
            let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
            audio_phrases
                .entry(key)
                .and_modify(|value| *value = None)
                .or_insert(Some(index));
        }
        let mut text_counts = HashMap::new();
        for run in words.windows(CONTEXT) {
            let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
            *text_counts.entry(key).or_insert(0usize) += 1;
        }
        let scripted_phrases = words
            .windows(ANCHOR_NGRAM)
            .map(|run| {
                run.iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
            })
            .collect::<std::collections::HashSet<_>>();
        let mut insertions = Vec::new();
        for run in words.windows(CONTEXT * 2) {
            if !run[CONTEXT - 1].sentence_final {
                continue;
            }
            let left: Vec<&str> = run[..CONTEXT]
                .iter()
                .map(|word| word.text.as_str())
                .collect();
            let right: Vec<&str> = run[CONTEXT..]
                .iter()
                .map(|word| word.text.as_str())
                .collect();
            if text_counts.get(&left) != Some(&1) || text_counts.get(&right) != Some(&1) {
                continue;
            }
            let (Some(Some(left)), Some(Some(right))) =
                (audio_phrases.get(&left), audio_phrases.get(&right))
            else {
                continue;
            };
            let start = left + CONTEXT;
            if !(6..=128).contains(&right.saturating_sub(start)) {
                continue;
            }
            let extra = &recognized[start..*right];
            if extra.windows(ANCHOR_NGRAM).any(|run| {
                scripted_phrases.contains(
                    &run.iter()
                        .map(|word| word.text.as_str())
                        .collect::<Vec<_>>(),
                )
            }) {
                continue;
            }
            let duration = extra.last().unwrap().end_time - extra[0].start_time;
            if !duration.is_finite()
                || duration < 3.0
                || extra
                    .windows(2)
                    .any(|pair| pair[0].start_time > pair[1].start_time)
            {
                continue;
            }
            let offset = run[CONTEXT].start_utf16;
            if self
                .href_for_offset(run[CONTEXT - 1].start_utf16)
                .filter(|href| !href.is_empty())
                != self.href_for_offset(offset)
            {
                continue;
            }
            let text = extra
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            insertions.push((offset, format!("{text}.\n\n")));
        }
        let count = insertions.len();
        for (offset, text) in insertions.into_iter().rev() {
            let length = text.encode_utf16().count() as u64;
            self.text
                .insert_str(utf16_to_byte_index(&self.text, offset), &text);
            let mut sections = Vec::new();
            for mut section in self.sections.drain(..) {
                if section.start_utf16 >= offset {
                    section.start_utf16 += length;
                    section.end_utf16 += length;
                } else if section.end_utf16 > offset {
                    sections.push(TranscriptSection {
                        href: section.href.clone(),
                        start_utf16: section.start_utf16,
                        end_utf16: offset,
                    });
                    section.start_utf16 = offset + length;
                    section.end_utf16 += length;
                }
                sections.push(section);
            }
            sections.push(TranscriptSection {
                href: String::new(),
                start_utf16: offset,
                end_utf16: offset + length,
            });
            sections.sort_by_key(|section| section.start_utf16);
            self.sections = sections;
        }
        count
    }

    fn trailing_narration_start(&self, recognized: &[RecognizedWord]) -> Option<usize> {
        let words = transcript_words(&self.text, 0, self.len_utf16());
        if words.len() < ANCHOR_NGRAM {
            return None;
        }
        let tail = &words[words.len() - ANCHOR_NGRAM..];
        if self
            .href_for_offset(tail[0].start_utf16)
            .is_none_or(str::is_empty)
        {
            return None;
        }
        let key = tail
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>();
        let matching = recognized
            .windows(ANCHOR_NGRAM)
            .enumerate()
            .filter(|(_, run)| {
                run.iter()
                    .map(|word| word.text.as_str())
                    .eq(key.iter().copied())
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if matching.len() != 1
            || words
                .windows(ANCHOR_NGRAM)
                .filter(|run| {
                    run.iter()
                        .map(|word| word.text.as_str())
                        .eq(key.iter().copied())
                })
                .count()
                != 1
        {
            return None;
        }
        let extra = &recognized[matching[0] + ANCHOR_NGRAM..];
        if !(6..=512).contains(&extra.len()) {
            return None;
        }
        let duration = extra.last().unwrap().end_time - extra[0].start_time;
        if !duration.is_finite()
            || duration < 3.0
            || extra
                .windows(2)
                .any(|pair| pair[0].start_time > pair[1].start_time)
        {
            return None;
        }
        let phrases = words
            .windows(ANCHOR_NGRAM)
            .map(|run| {
                run.iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
            })
            .collect::<std::collections::HashSet<_>>();
        if extra.windows(ANCHOR_NGRAM).any(|run| {
            phrases.contains(
                &run.iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>(),
            )
        }) {
            return None;
        }
        Some(matching[0] + ANCHOR_NGRAM)
    }

    pub fn narrated_text_end(&self, recognized: &[RecognizedWord]) -> Option<f64> {
        let start = self.trailing_narration_start(recognized)?;
        let end = recognized[start - 1].end_time;
        (end.is_finite() && end > 0.0).then_some(end)
    }

    pub fn include_unmapped_trailing_narration(&mut self, recognized: &[RecognizedWord]) -> usize {
        let Some(start) = self.trailing_narration_start(recognized) else {
            return 0;
        };
        let extra = &recognized[start..];
        let offset = self.len_utf16();
        self.text.push_str("\n\n");
        self.text.push_str(
            &extra
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        self.text.push('.');
        self.sections.push(TranscriptSection {
            href: String::new(),
            start_utf16: offset,
            end_utf16: self.len_utf16(),
        });
        1
    }

    pub fn mask_unspoken_sentences(&mut self, recognized: &[RecognizedWord]) -> usize {
        const CONTEXT: usize = 3;
        let words = transcript_words(&self.text, 0, self.len_utf16());
        let mut text_phrases = HashMap::new();
        for (index, run) in words.windows(CONTEXT).enumerate() {
            let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
            text_phrases
                .entry(key)
                .and_modify(|value| *value = None)
                .or_insert(Some(index));
        }
        let mut audio_phrases = HashMap::new();
        for run in recognized.windows(CONTEXT) {
            let key: Vec<&str> = run.iter().map(|word| word.text.as_str()).collect();
            *audio_phrases.entry(key).or_insert(0usize) += 1;
        }
        let mut ranges = Vec::new();
        for run in recognized.windows(CONTEXT * 2) {
            if run.iter().any(|word| !valid_word_clock(word)) {
                continue;
            }
            let left: Vec<&str> = run[..CONTEXT]
                .iter()
                .map(|word| word.text.as_str())
                .collect();
            let right: Vec<&str> = run[CONTEXT..]
                .iter()
                .map(|word| word.text.as_str())
                .collect();
            if audio_phrases.get(&left) != Some(&1) || audio_phrases.get(&right) != Some(&1) {
                continue;
            }
            let (Some(Some(left)), Some(Some(right))) =
                (text_phrases.get(&left), text_phrases.get(&right))
            else {
                continue;
            };
            let after_left = left + CONTEXT;
            let missing = right.saturating_sub(after_left);
            let silence = run[CONTEXT].start_time - run[CONTEXT - 1].end_time;
            if !(6..=128).contains(&missing)
                || !words[after_left - 1].sentence_final
                || !words[right - 1].sentence_final
                || !silence.is_finite()
                || !(0.0..=1.5).contains(&silence)
                || missing as f64 <= (silence + 0.25) * 8.0
            {
                continue;
            }
            let start = words[after_left].start_utf16;
            let end = words[*right].start_utf16;
            if self.href_for_offset(start).filter(|href| !href.is_empty())
                != self.href_for_offset(end.saturating_sub(1))
            {
                continue;
            }
            ranges.push((start, end));
        }
        ranges.sort_unstable();
        ranges.dedup();
        for &(start, end) in ranges.iter().rev() {
            let start_byte = utf16_to_byte_index(&self.text, start);
            let end_byte = utf16_to_byte_index(&self.text, end);
            self.text
                .replace_range(start_byte..end_byte, &" ".repeat((end - start) as usize));
        }
        ranges.len()
    }

    pub fn len_utf16(&self) -> u64 {
        self.text.encode_utf16().count() as u64
    }

    pub fn window(&self, start_utf16: u64, end_utf16: u64) -> Transcript {
        let end_utf16 = end_utf16.max(start_utf16);
        let start_byte = utf16_to_byte_index(&self.text, start_utf16);
        let end_byte = utf16_to_byte_index(&self.text, end_utf16);
        let sections = self
            .sections
            .iter()
            .filter(|section| section.end_utf16 > start_utf16 && section.start_utf16 < end_utf16)
            .map(|section| TranscriptSection {
                href: section.href.clone(),
                start_utf16: section.start_utf16.max(start_utf16) - start_utf16,
                end_utf16: section.end_utf16.min(end_utf16) - start_utf16,
            })
            .collect();
        Transcript {
            text: self.text[start_byte..end_byte].to_string(),
            sections,
        }
    }
}

pub fn utf16_to_byte_index(text: &str, offset_utf16: u64) -> usize {
    let mut seen = 0u64;
    for (byte_index, ch) in text.char_indices() {
        if seen >= offset_utf16 {
            return byte_index;
        }
        seen += ch.len_utf16() as u64;
    }
    text.len()
}

pub fn skip_whitespace_utf16(text: &str, offset_utf16: u64) -> u64 {
    let start = utf16_to_byte_index(text, offset_utf16);
    let mut offset = offset_utf16;
    for ch in text[start..].chars() {
        if !ch.is_whitespace() {
            break;
        }
        offset += ch.len_utf16() as u64;
    }
    offset
}

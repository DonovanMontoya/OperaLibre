use std::collections::HashMap;
use std::io::Cursor;
use std::ops::Range;

use serde::Deserialize;

use epub_text as epub;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    #[cfg(target_os = "macos")]
    Pdf,
    Image,
    Epub,
    Html,
    Text,
}

impl Format {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            #[cfg(target_os = "macos")]
            "pdf" => Some(Self::Pdf),
            "png" | "jpeg" | "jpg" | "webp" | "gif" | "avif" => Some(Self::Image),
            "epub" => Some(Self::Epub),
            "html" | "htm" => Some(Self::Html),
            "txt" => Some(Self::Text),
            _ => None,
        }
    }
}

pub struct Document {
    pub chapters: Vec<Chapter>,
}

pub struct Chapter {
    pub href: String,
    pub title: String,
    pub paragraphs: Vec<String>,
}

impl Document {
    pub fn decode(format: Format, title: String, bytes: &[u8]) -> anyhow::Result<Self> {
        let chapters = match format {
            Format::Image => vec![Chapter {
                href: String::new(),
                title,
                paragraphs: vec![],
            }],
            #[cfg(target_os = "macos")]
            Format::Pdf => anyhow::bail!("PDF needs page rendering"),
            Format::Epub => {
                let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
                let epub::EpubDocument {
                    sections,
                    toc,
                    image_count,
                    language: _,
                } = epub::parse_epub_archive(&mut archive)?;
                let mut titles: HashMap<_, _> = toc
                    .into_iter()
                    .map(|entry| (entry.spine_index, entry.title))
                    .collect();
                let mut chapters = Vec::new();
                for (index, section) in sections.into_iter().enumerate() {
                    let paragraphs = paragraphs(&section.text);
                    if paragraphs.is_empty()
                        && (image_count == 0
                            || chapters
                                .last()
                                .is_some_and(|c: &Chapter| c.href == clean_href(&section.href)))
                    {
                        continue;
                    }
                    let title = titles
                        .remove(&index)
                        .unwrap_or_else(|| format!("Section {}", chapters.len() + 1));
                    chapters.push(Chapter {
                        href: clean_href(&section.href),
                        title,
                        paragraphs,
                    });
                }
                anyhow::ensure!(
                    !chapters.is_empty() || image_count == 0,
                    "This EPUB contains illustrations but no readable text."
                );
                chapters
            }
            Format::Html | Format::Text => {
                let content = String::from_utf8(bytes.to_vec())?;
                let content = if format == Format::Html {
                    epub::html_to_text(&content)
                } else {
                    content.trim_start_matches('\u{feff}').replace("\r\n", "\n")
                };
                vec![Chapter {
                    href: String::new(),
                    title,
                    paragraphs: paragraphs(&content),
                }]
            }
        };
        anyhow::ensure!(
            !chapters.is_empty() && matches!(format, Format::Epub | Format::Image)
                || chapters
                    .iter()
                    .any(|chapter| !chapter.paragraphs.is_empty()),
            "This file has no readable text."
        );
        Ok(Self { chapters })
    }
}

pub(super) fn paragraphs(content: &str) -> Vec<String> {
    content
        .split("\n\n")
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

fn clean_href(href: &str) -> String {
    let href = href.split(['#', '?']).next().unwrap_or("");
    let href = urlencoding::decode(href).unwrap_or_else(|_| href.into());
    href.trim_start_matches("./")
        .trim_start_matches('/')
        .to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMap {
    precision: Option<String>,
    fragments: Vec<Fragment>,
    #[serde(default, deserialize_with = "optional_gaps")]
    recovery_gaps: Vec<TimeRange>,
}

fn optional_gaps<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<TimeRange>, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, Deserialize)]
struct RawWordTiming(f64, f64, u32, u32);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fragment {
    #[serde(flatten)]
    time: TimeRange,
    href: String,
    text: String,
    #[serde(default)]
    words: Vec<RawWordTiming>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TimeRange {
    start_seconds: f64,
    end_seconds: f64,
}

impl TimeRange {
    fn valid(&self) -> bool {
        self.start_seconds >= 0.0
            && self.end_seconds > self.start_seconds
            && self.end_seconds.is_finite()
    }
}

#[derive(Clone, Debug)]
struct LocatedWord {
    start_seconds: f64,
    end_seconds: f64,
    paragraph: usize,
    start_byte: usize,
    end_byte: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    pub chapter: usize,
    pub first_paragraph: usize,
    pub last_paragraph: usize,
    pub first_byte: usize,
    pub last_byte: usize,
    pub cue_index: usize,
    /// Exact spoken word `(paragraph, start_byte, end_byte)` when known.
    pub active_word: Option<(usize, usize, usize)>,
}

struct LocatedCue {
    chapter: Option<usize>,
    time: TimeRange,
    passage: Option<Passage>,
    words: Vec<LocatedWord>,
    text: String,
}

pub struct Alignment {
    cues: Vec<LocatedCue>,
    gaps: Vec<TimeRange>,
}

impl Alignment {
    pub fn locate(document: &Document, map: SyncMap) -> anyhow::Result<Self> {
        Self::index(document, map, false)
    }

    pub(super) fn index(
        document: &Document,
        mut map: SyncMap,
        streamed: bool,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            map.precision
                .as_deref()
                .is_none_or(|value| value == "sentence"),
            "This book has no sentence-level sync map."
        );
        map.fragments.retain(|entry| entry.time.valid());
        map.fragments
            .sort_by(|a, b| a.time.start_seconds.total_cmp(&b.time.start_seconds));
        let mut source = HashMap::new();
        let mut destinations = vec![None; map.fragments.len()];
        let mut by_chapter = vec![Vec::new(); document.chapters.len()];
        for (index, fragment) in map.fragments.iter().enumerate() {
            let chapter = source.entry(&fragment.href).or_insert_with(|| {
                let href = clean_href(&fragment.href);
                if href.is_empty() {
                    return None;
                }
                let exact = document
                    .chapters
                    .iter()
                    .position(|chapter| chapter.href == href);
                exact.or_else(|| {
                    let mut candidates =
                        document.chapters.iter().enumerate().filter(|(_, chapter)| {
                            chapter
                                .href
                                .strip_suffix(&href)
                                .is_some_and(|prefix| prefix.ends_with('/'))
                                || href
                                    .strip_suffix(&chapter.href)
                                    .is_some_and(|prefix| prefix.ends_with('/'))
                        });
                    let (index, _) = candidates.next()?;
                    candidates.next().is_none().then_some(index)
                })
            });
            if let Some(chapter) = *chapter {
                destinations[index] = Some(chapter);
                by_chapter[chapter].push(index);
            }
        }

        let mut passages: Vec<Option<(Passage, Vec<LocatedWord>)>> =
            vec![None; map.fragments.len()];
        for (chapter, indices) in by_chapter
            .into_iter()
            .enumerate()
            .filter(|(_, indices)| !indices.is_empty())
        {
            if streamed && document.chapters[chapter].paragraphs.is_empty() {
                continue;
            }
            let index = TextIndex::new(&document.chapters[chapter]);
            let mut next = 0;
            for fragment_idx in indices {
                let frag = &map.fragments[fragment_idx];
                passages[fragment_idx] = index.find(
                    &frag.text,
                    &mut next,
                    chapter,
                    fragment_idx,
                    &frag.time,
                    &frag.words,
                );
            }
        }
        anyhow::ensure!(
            passages.iter().any(Option::is_some)
                || (streamed && destinations.iter().any(Option::is_some)),
            "The sync map could not be matched to this ebook."
        );
        Ok(Self {
            cues: map
                .fragments
                .into_iter()
                .zip(passages)
                .zip(destinations)
                .map(|((fragment, matched), chapter)| {
                    let (passage, words) = match matched {
                        Some((p, w)) => (Some(p), w),
                        None => (None, Vec::new()),
                    };
                    LocatedCue {
                        chapter,
                        time: fragment.time,
                        passage,
                        words,
                        text: fragment.text,
                    }
                })
                .collect(),
            gaps: map
                .recovery_gaps
                .into_iter()
                .filter(TimeRange::valid)
                .collect(),
        })
    }

    fn cue_at(&self, seconds: f64) -> Option<&LocatedCue> {
        if self
            .gaps
            .iter()
            .any(|gap| seconds >= gap.start_seconds && seconds < gap.end_seconds)
        {
            return None;
        }
        let next = self
            .cues
            .partition_point(|cue| cue.time.start_seconds <= seconds);
        let cue = self.cues.get(next.checked_sub(1)?)?;
        let end = self.cues.get(next).map_or(cue.time.end_seconds, |next| {
            next.time.start_seconds.min(cue.time.end_seconds + 5.0)
        });
        if seconds >= end {
            return None;
        }
        Some(cue)
    }

    pub(super) fn chapter_at(&self, seconds: f64) -> Option<usize> {
        self.cue_at(seconds)?.chapter
    }

    pub fn at(&self, seconds: f64) -> Option<Passage> {
        let cue = self.cue_at(seconds)?;
        let mut passage = cue.passage.clone()?;
        passage.active_word = cue
            .words
            .iter()
            .find(|w| seconds >= w.start_seconds && seconds < w.end_seconds)
            .or_else(|| {
                let pos = cue
                    .words
                    .partition_point(|w| w.start_seconds <= seconds)
                    .checked_sub(1)?;
                let w = cue.words.get(pos)?;
                (seconds <= cue.time.end_seconds + 0.35).then_some(w)
            })
            .map(|w| (w.paragraph, w.start_byte, w.end_byte));
        Some(passage)
    }

    /// Start timestamp for the first cue touching `(chapter, paragraph)`.
    pub fn paragraph_start_seconds(&self, chapter: usize, paragraph: usize) -> Option<f64> {
        self.cues.iter().find_map(|cue| {
            let p = cue.passage.as_ref()?;
            (p.chapter == chapter && (p.first_paragraph..=p.last_paragraph).contains(&paragraph))
                .then_some(cue.time.start_seconds)
        })
    }

    /// Start timestamp for the first synced cue in `chapter`.
    pub fn chapter_start_seconds(&self, chapter: usize) -> Option<f64> {
        self.cues
            .iter()
            .find_map(|cue| (cue.chapter == Some(chapter)).then_some(cue.time.start_seconds))
    }

    /// End timestamp for the last synced cue in `chapter`.
    pub fn chapter_end_seconds(&self, chapter: usize) -> Option<f64> {
        self.cues
            .iter()
            .rev()
            .find_map(|cue| (cue.chapter == Some(chapter)).then_some(cue.time.end_seconds))
    }

    /// Cue progress fractions `0.0..=1.0` within a chapter for tactile tick marks.
    pub fn chapter_cue_ticks(&self, chapter: usize) -> Vec<f32> {
        let Some(start) = self.chapter_start_seconds(chapter) else {
            return Vec::new();
        };
        let Some(end) = self.chapter_end_seconds(chapter) else {
            return Vec::new();
        };
        let span = (end - start).max(1.0);
        let mut ticks = Vec::new();
        for cue in &self.cues {
            if cue.passage.as_ref().is_some_and(|p| p.chapter == chapter) {
                let frac = ((cue.time.start_seconds - start) / span).clamp(0.0, 1.0) as f32;
                if frac > 0.02 && frac < 0.98 {
                    ticks.push(frac);
                }
            }
        }
        ticks
    }

    pub fn cue_text(&self, cue_index: usize) -> Option<&str> {
        self.cues.get(cue_index).map(|c| c.text.as_str())
    }

    pub fn cue_start_seconds(&self, cue_index: usize) -> Option<f64> {
        self.cues.get(cue_index).map(|c| c.time.start_seconds)
    }

    pub fn has_word_timings(&self) -> bool {
        self.cues.iter().any(|c| !c.words.is_empty())
    }
}

struct Word {
    start: usize,
    paragraph: usize,
    bytes: Range<usize>,
}

struct TextIndex<'a> {
    text: String,
    words: Vec<Word>,
    postings: HashMap<String, Vec<usize>>,
    chapter: &'a Chapter,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '\u{ad}' | '\'' | '’'))
        .filter(|word| word.chars().any(char::is_alphanumeric))
}

fn folded(word: &str) -> String {
    word.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl<'a> TextIndex<'a> {
    fn new(chapter: &'a Chapter) -> Self {
        let mut index = Self {
            text: String::new(),
            words: Vec::new(),
            postings: HashMap::new(),
            chapter,
        };
        for (paragraph, text) in chapter.paragraphs.iter().enumerate() {
            for word in words(text) {
                let offset = word.as_ptr() as usize - text.as_ptr() as usize;
                let normalized = folded(word);
                index
                    .postings
                    .entry(normalized.clone())
                    .or_default()
                    .push(index.words.len());
                index.words.push(Word {
                    paragraph,
                    start: index.text.len(),
                    bytes: offset..offset + word.len(),
                });
                index.text.push_str(&normalized);
                index.text.push(' ');
            }
        }
        index
    }

    fn find(
        &self,
        text: &str,
        next: &mut usize,
        chapter: usize,
        cue_index: usize,
        time: &TimeRange,
        raw_words: &[RawWordTiming],
    ) -> Option<(Passage, Vec<LocatedWord>)> {
        let mut needle = words(text).map(folded).collect::<Vec<_>>().join(" ");
        let candidates = self.postings.get(needle.split_whitespace().next()?)?;
        needle.push(' ');
        let first_index = *candidates[candidates.partition_point(|i| i < next)..]
            .iter()
            .find(|index| self.text[self.words[**index].start..].starts_with(&needle))?;
        let end = self
            .words
            .partition_point(|word| word.start < self.words[first_index].start + needle.len());
        *next = end;
        let first = &self.words[first_index];
        let last = &self.words[end - 1];
        let paragraph = &self.chapter.paragraphs[last.paragraph];
        let suffix = &paragraph[last.bytes.end..];
        let punctuation_end =
            suffix.trim_start_matches(|ch: char| !ch.is_alphanumeric() && !ch.is_whitespace());

        let matched_words = &self.words[first_index..end];
        let located_words = if !raw_words.is_empty() {
            // Map each timed word from UTF-16 slice in `text` onto the located document words in order.
            let mut out = Vec::with_capacity(raw_words.len());
            let mut cursor = 0usize;
            for rw in raw_words {
                if rw.1 <= rw.0 || !rw.0.is_finite() || !rw.1.is_finite() {
                    continue;
                }
                let slice = utf16_slice(text, rw.2 as usize, rw.3 as usize);
                let target_norm = folded(slice);
                if target_norm.is_empty() {
                    continue;
                }
                let found = matched_words[cursor..]
                    .iter()
                    .enumerate()
                    .find(|(_, w)| {
                        let doc_w = &self.chapter.paragraphs[w.paragraph][w.bytes.clone()];
                        folded(doc_w) == target_norm
                    })
                    .map(|(rel, _)| cursor + rel);
                let idx =
                    found.unwrap_or_else(|| cursor.min(matched_words.len().saturating_sub(1)));
                if let Some(w) = matched_words.get(idx) {
                    out.push(LocatedWord {
                        start_seconds: rw.0,
                        end_seconds: rw.1,
                        paragraph: w.paragraph,
                        start_byte: w.bytes.start,
                        end_byte: w.bytes.end,
                    });
                    cursor = (idx + 1).min(matched_words.len());
                }
            }
            out
        } else if !matched_words.is_empty() {
            // Proportional fallback for sentence-only sync maps so word highlight glides smoothly.
            let total_chars: usize = matched_words
                .iter()
                .map(|w| (w.bytes.end - w.bytes.start).max(2))
                .sum();
            let span = (time.end_seconds - time.start_seconds).max(0.05);
            let mut acc = 0usize;
            matched_words
                .iter()
                .map(|w| {
                    let weight = (w.bytes.end - w.bytes.start).max(2);
                    let ws = time.start_seconds + span * (acc as f64 / total_chars.max(1) as f64);
                    acc += weight;
                    let we = time.start_seconds + span * (acc as f64 / total_chars.max(1) as f64);
                    LocatedWord {
                        start_seconds: ws,
                        end_seconds: we,
                        paragraph: w.paragraph,
                        start_byte: w.bytes.start,
                        end_byte: w.bytes.end,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        Some((
            Passage {
                chapter,
                first_paragraph: first.paragraph,
                last_paragraph: last.paragraph,
                first_byte: first.bytes.start,
                last_byte: last.bytes.end + suffix.len() - punctuation_end.len(),
                cue_index,
                active_word: None,
            },
            located_words,
        ))
    }
}

fn utf16_slice(text: &str, utf16_start: usize, utf16_len: usize) -> &str {
    let mut u16_pos = 0usize;
    let mut byte_start = None;
    let mut byte_end = text.len();
    let utf16_end = utf16_start.saturating_add(utf16_len);
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos == utf16_start && byte_start.is_none() {
            byte_start = Some(byte_idx);
        }
        if u16_pos >= utf16_end {
            byte_end = byte_idx;
            break;
        }
        u16_pos += ch.len_utf16();
    }
    let start = byte_start.unwrap_or(text.len());
    let end = byte_end.max(start).min(text.len());
    &text[start..end]
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::{Alignment, Chapter, Document, Format};

    pub(crate) fn epub() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (path, content) in [
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="Book/book.opf"/></rootfiles></container>"#,
            ),
            (
                "Book/book.opf",
                r#"<package><manifest><item id="nav" href="nav.xhtml" properties="nav"/><item id="chapter" href="text/first.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="chapter"/></spine></package>"#,
            ),
            (
                "Book/nav.xhtml",
                r#"<html><body><nav epub:type="toc"><ol><li><a href="text/first.xhtml#start">The landing</a></li></ol></nav></body></html>"#,
            ),
            (
                "Book/text/first.xhtml",
                "<html><body><p>Élan returned. Élan returned.</p><p>The lantern went out.</p></body></html>",
            ),
        ] {
            zip.start_file(path, options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn follow_streams_the_destination_even_when_the_open_section_has_no_cues() {
        let mut doc = Document {
            chapters: vec![
                Chapter {
                    href: "cover.xhtml".into(),
                    title: String::new(),
                    paragraphs: vec![],
                },
                Chapter {
                    href: "story.xhtml".into(),
                    title: String::new(),
                    paragraphs: vec![],
                },
            ],
        };
        let map = || {
            serde_json::from_value(serde_json::json!({
            "fragments":[{"href":"book/story.xhtml#p","text":"A passage.","startSeconds":2.0,"endSeconds":5.0}],
            "recoveryGaps":[{"startSeconds":3.0,"endSeconds":4.0}]
        })).unwrap()
        };
        assert!(Alignment::locate(&doc, map()).is_err());
        let index = Alignment::index(&doc, map(), true).unwrap();
        assert_eq!(index.chapter_at(2.1), Some(1));
        assert_eq!(index.chapter_at(3.1), None);
        assert_eq!(index.chapter_at(5.), None);
        assert!(index.at(2.1).is_none());
        doc.chapters[1].paragraphs.push("A passage.".into());
        let loaded = Alignment::index(&doc, map(), true).unwrap();
        assert_eq!(loaded.at(2.1).unwrap().chapter, 1);
    }

    #[test]
    fn epub_navigation_and_sentence_matching_survive_repetition_unicode_and_gaps() {
        let doc = Document::decode(Format::Epub, "Fixture".into(), &epub()).unwrap();
        assert_eq!(doc.chapters[0].title, "The landing");
        let map = serde_json::from_value(serde_json::json!({
            "version": 2,
            "fragments": [
                {"href":"Book/text/first.xhtml#start","text":"Élan returned.","startSeconds":0.0,"endSeconds":2.0},
                {"href":"text/first.xhtml","text":"Élan returned.","startSeconds":4.0,"endSeconds":6.0},
                {"href":"text/first.xhtml","text":"The lantern went out.","startSeconds":15.0,"endSeconds":17.0}
            ],
            "recoveryGaps":[{"startSeconds":5.0,"endSeconds":6.0}]
        })).unwrap();
        let alignment = Alignment::locate(&doc, map).unwrap();
        let first = alignment.at(3.0).unwrap();
        let second = alignment.at(4.0).unwrap();
        let text = &doc.chapters[0].paragraphs[0];
        assert!(first.first_byte < second.first_byte);
        assert_eq!(&text[first.first_byte..first.last_byte], "Élan returned.");
        assert_eq!(&text[second.first_byte..second.last_byte], "Élan returned.");
        assert!(alignment.at(5.5).is_none());
        assert!(alignment.at(13.0).is_none());
        assert_eq!(alignment.at(15.0).unwrap().first_paragraph, 1);
        assert!(alignment.at(17.0).is_none());
    }
}

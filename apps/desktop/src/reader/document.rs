use std::collections::HashMap;
use std::io::Cursor;
use std::ops::Range;

use serde::Deserialize;

#[path = "../../../shared/epub_text.rs"]
mod epub;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Epub,
    Html,
    Text,
}

impl Format {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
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
    pub fn decode(format: Format, title: String, bytes: Vec<u8>) -> anyhow::Result<Self> {
        let chapters = match format {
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
                    if paragraphs.is_empty() {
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
                let content = String::from_utf8(bytes)?;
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
            chapters
                .iter()
                .any(|chapter| !chapter.paragraphs.is_empty()),
            "This file has no readable text."
        );
        Ok(Self { chapters })
    }
}

fn paragraphs(content: &str) -> Vec<String> {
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fragment {
    #[serde(flatten)]
    time: TimeRange,
    href: String,
    text: String,
}

#[derive(Deserialize)]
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

#[derive(Clone, PartialEq, Eq)]
pub struct Passage {
    pub chapter: usize,
    pub first_paragraph: usize,
    pub last_paragraph: usize,
    pub first_byte: usize,
    pub last_byte: usize,
}

pub struct Alignment {
    cues: Vec<(TimeRange, Option<Passage>)>,
    gaps: Vec<TimeRange>,
}

impl Alignment {
    pub fn locate(document: &Document, mut map: SyncMap) -> anyhow::Result<Self> {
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
                by_chapter[chapter].push(index);
            }
        }

        let mut passages = vec![None; map.fragments.len()];
        for (chapter, indices) in by_chapter
            .into_iter()
            .enumerate()
            .filter(|(_, indices)| !indices.is_empty())
        {
            let index = TextIndex::new(&document.chapters[chapter]);
            let mut next = 0;
            for fragment in indices {
                passages[fragment] = index.find(&map.fragments[fragment].text, &mut next, chapter);
            }
        }
        anyhow::ensure!(
            passages.iter().any(Option::is_some),
            "The sync map could not be matched to this ebook."
        );
        Ok(Self {
            cues: map
                .fragments
                .into_iter()
                .map(|fragment| fragment.time)
                .zip(passages)
                .collect(),
            gaps: map
                .recovery_gaps
                .into_iter()
                .filter(TimeRange::valid)
                .collect(),
        })
    }

    pub fn at(&self, seconds: f64) -> Option<&Passage> {
        if self
            .gaps
            .iter()
            .any(|gap| seconds >= gap.start_seconds && seconds < gap.end_seconds)
        {
            return None;
        }
        let next = self
            .cues
            .partition_point(|(time, _)| time.start_seconds <= seconds);
        let (time, target) = self.cues.get(next.checked_sub(1)?)?;
        let end = self.cues.get(next).map_or(time.end_seconds, |(next, _)| {
            next.start_seconds.min(time.end_seconds + 5.0)
        });
        (seconds < end).then_some(target.as_ref()).flatten()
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

    fn find(&self, text: &str, next: &mut usize, chapter: usize) -> Option<Passage> {
        let mut needle = words(text).map(folded).collect::<Vec<_>>().join(" ");
        let candidates = self.postings.get(needle.split_whitespace().next()?)?;
        needle.push(' ');
        let first_index = *candidates[candidates.partition_point(|i| i < next)..]
            .iter()
            .find(|index| self.text[self.words[**index].start..].starts_with(&needle))?;
        let first = &self.words[first_index];
        let end = self
            .words
            .partition_point(|word| word.start < first.start + needle.len());
        *next = end;
        let last = &self.words[end - 1];
        let paragraph = &self.chapter.paragraphs[last.paragraph];
        let suffix = &paragraph[last.bytes.end..];
        let punctuation_end =
            suffix.trim_start_matches(|ch: char| !ch.is_alphanumeric() && !ch.is_whitespace());
        Some(Passage {
            chapter,
            first_paragraph: first.paragraph,
            last_paragraph: last.paragraph,
            first_byte: first.bytes.start,
            last_byte: last.bytes.end + suffix.len() - punctuation_end.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{Alignment, Document, Format};

    fn epub() -> Vec<u8> {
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
    fn epub_navigation_and_sentence_matching_survive_repetition_unicode_and_gaps() {
        let doc = Document::decode(Format::Epub, "Fixture".into(), epub()).unwrap();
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

pub(crate) mod edition;
mod extras;
mod layout;
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "Core Graphics renders PDF pages into native Rune image buffers"
)]
mod pdf;
pub use extras::*;
pub mod document;

use std::sync::Arc;

use rune::Tx;

use crate::api;
use crate::models::{Book, Clip};
use crate::state::{AppState, OpenPopover, Screen};

use document::{Alignment, Document, Format, Passage};

pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

pub struct Reader {
    pub edition: edition::Edition,
    pub note: rune::TextEdit,
    pub selected: Option<usize>,
    pub ranges: Vec<(usize, std::ops::Range<usize>)>,
    pub pictures: Vec<edition::VisiblePicture>,
    pub picture_chapter: usize,
    pub layout: Option<layout::Page>,
    pub publisher: bool,
    archive: Option<Arc<[u8]>>,
    streamed: bool,
    sync_data: Option<Arc<[u8]>>,
    pub key: String,
    pub book_id: String,
    request: Arc<()>,
    pub document: Load<Arc<Document>>,
    pub alignment: Option<Load<Alignment>>,
    pub can_follow: bool,
    pub following: bool,
    pub chapter: usize,
    pub page: usize,
    pub turn: Option<(std::time::Instant, bool, Vec<String>)>,
    pub active: Option<Passage>,
    pub contents_open: bool,
    pub notes_open: bool,
    pub typography_open: bool,
    pub focus_mode: bool,
    /// True when the reader manually navigated to another chapter while audio is playing,
    /// so we can offer a one-click "Return to narration" pill.
    pub browsed_away: bool,
}

fn sync_bytes(id: &str, session: Option<&api::Session>) -> Result<Vec<u8>, String> {
    if let Some(bytes) = crate::offline::local_reading_bytes(id, true) {
        return Ok(bytes);
    }
    let session =
        session.ok_or_else(|| "No offline timing map is available for this book.".to_owned())?;
    api::get_reader_file(session, id, true)
}

#[test]
fn local_gift_reads_ebook_and_sync_without_a_session() {
    use crate::offline;
    let tmp = tempfile::tempdir().unwrap();
    offline::TEST_ROOT.with(|root| *root.borrow_mut() = Some(tmp.path().to_owned()));
    let dir = offline::book_dir("gift").unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let book = document::tests::epub();
    let timing = br#"{"version":1}"#;
    std::fs::write(dir.join("reading.bin"), &book).unwrap();
    std::fs::write(dir.join("sync.json"), timing).unwrap();
    offline::write_manifest(
        &dir,
        &offline::OfflineManifest {
            book_id: "gift".into(),
            track_files: vec![],
            has_reading_file: true,
            has_sync_file: true,
            total_bytes: (book.len() + timing.len()) as u64,
        },
    )
    .unwrap();
    assert_eq!(sync_bytes("gift", None).unwrap(), timing);
    let file = edition::Edition {
        id: "story".into(),
        format: Format::Epub,
        primary: true,
        local: None,
    };
    let section = edition::load(None, "gift", "Story".into(), &file, 0).unwrap();
    assert!(!section.doc.chapters.is_empty());
    assert!(sync_bytes("other", None).is_err());
    offline::TEST_ROOT.with(|root| *root.borrow_mut() = None);
}

pub fn available(book: &Book, demo: bool) -> Option<(Format, bool)> {
    if demo && !matches!(book.id.as_str(), "piranesi" | "left-hand") {
        return None;
    }
    let format = Format::from_extension(&book.reading_file.as_ref()?.extension)?;
    let sync = format == Format::Epub
        && book
            .sync_file
            .as_ref()
            .is_some_and(|file| file.outdated != Some(true));
    Some((format, sync))
}

impl AppState {
    pub fn open_reader(&mut self, book_id: &str, follow: bool) {
        let Some(book) = self.book_by_id(book_id) else {
            return;
        };
        let Some((format, can_follow)) = available(book, self.demo_mode) else {
            return;
        };
        let edition = edition::Edition {
            id: book.reading_file.as_ref().unwrap().id.clone(),
            format,
            primary: true,
            local: None,
        };
        self.open_edition(book_id, edition, can_follow, follow);
    }

    fn open_edition(
        &mut self,
        book_id: &str,
        edition: edition::Edition,
        can_follow: bool,
        follow: bool,
    ) {
        self.preview = None;
        let id = book_id.to_owned();
        let mut key = self
            .reader_location_key(book_id)
            .unwrap_or_else(|| format!("local:{id}"));
        if !edition.primary {
            key.push_str(&format!("\n{}", edition.id));
        }
        let chapter = self.prefs.reader_chapters.get(&key).copied().unwrap_or(0);
        self.reader = Some(Reader {
            edition,
            key,
            note: rune::TextEdit::new(""),
            selected: None,
            ranges: vec![],
            pictures: Vec::new(),
            layout: None,
            publisher: false,
            archive: None,
            picture_chapter: chapter,
            streamed: false,
            sync_data: None,
            book_id: id.clone(),
            request: Arc::new(()),
            document: Load::Loading,
            alignment: None,
            can_follow,
            following: follow && can_follow,
            chapter,
            page: 0,
            turn: None,
            active: None,
            contents_open: false,
            notes_open: false,
            typography_open: false,
            focus_mode: false,
            browsed_away: false,
        });
        self.screen = Screen::Reader;
        self.popover = OpenPopover::None;

        if self.demo_mode {
            let (doc, map) = demo_document(&id);
            if let Some(reader) = &mut self.reader {
                reader.chapter = reader.chapter.min(doc.chapters.len().saturating_sub(1));
                if reader.following
                    && self.audio.active_book_id.as_deref() == Some(id.as_str())
                    && let Some(passage) = map.at(self.audio.book_position)
                {
                    reader.chapter = passage.chapter;
                    reader.active = Some(passage);
                }
                reader.alignment = Some(Load::Ready(map));
                reader.document = Load::Ready(Arc::new(doc));
            }
            return;
        }
        self.load_section();
    }

    pub fn load_section(&mut self) {
        let (Some(reader), Some(handle)) = (&mut self.reader, self.handle.clone()) else {
            return;
        };
        let id = reader.book_id.clone();
        let edition = reader.edition.clone();
        reader.alignment = None;
        let chapter = reader.chapter;
        let session = self.session.clone();
        let title = self
            .books
            .iter()
            .find(|book| book.id == id)
            .map(|b| b.title.clone())
            .unwrap_or_default();
        let request = Arc::new(());
        reader.request = request.clone();
        reader.document = Load::Loading;
        if rune::task::spawn("operalibre reader", move || {
            let result = edition::load(session.as_ref(), &id, title, &edition, chapter);
            handle.update(move |s, tx| {
                let Some(reader) = s
                    .reader
                    .as_mut()
                    .filter(|reader| Arc::ptr_eq(&reader.request, &request))
                else {
                    return;
                };
                match result {
                    Ok(section) => reader.install(section, s.games.waker.clone()),
                    Err(e) => reader.document = Load::Failed(e.to_string()),
                }
                if reader.can_follow && (!reader.streamed || reader.following) {
                    s.load_reader_alignment();
                }
                s.update_reader_position(tx);
            });
        })
        .is_err()
            && let Some(reader) = &mut self.reader
        {
            reader.document = Load::Failed("Could not start loading the book.".into());
        }
    }

    pub fn toggle_reader_follow(&mut self, tx: &mut Tx) {
        let Some(reader) = &mut self.reader else {
            return;
        };
        if !reader.can_follow {
            return;
        }
        reader.following = !reader.following;
        reader.browsed_away = false;
        reader.active = None;
        if reader.following {
            self.load_reader_alignment();
        }
        self.update_reader_position(tx);
    }

    pub fn return_to_narration(&mut self, tx: &mut Tx) {
        let Some(reader) = &mut self.reader else {
            return;
        };
        if !reader.can_follow {
            return;
        }
        reader.following = true;
        reader.browsed_away = false;
        reader.contents_open = false;
        self.load_reader_alignment();
        self.update_reader_position(tx);
        if let Some(passage) = self.reader.as_ref().and_then(|r| r.active.as_ref()) {
            tx.scroll_into_view(format!("reader-paragraph-{}", passage.first_paragraph));
        }
    }

    /// Click any synced paragraph to seek the audiobook directly to that passage.
    pub fn seek_reader_paragraph(&mut self, chapter: usize, paragraph: usize, tx: &mut Tx) {
        let (book_id, target_seconds) = {
            let Some(reader) = &self.reader else {
                return;
            };
            let Some(Load::Ready(map)) = &reader.alignment else {
                return;
            };
            let Some(secs) = map.paragraph_start_seconds(chapter, paragraph) else {
                return;
            };
            (reader.book_id.clone(), secs)
        };

        let same_book = self.audio.active_book_id.as_deref() == Some(book_id.as_str());
        if same_book {
            self.seek_active(target_seconds);
        } else {
            self.play_book(&book_id, Some(target_seconds));
        }
        if let Some(reader) = &mut self.reader {
            reader.following = true;
            reader.browsed_away = false;
            reader.chapter = chapter;
        }
        self.update_reader_position(tx);
    }

    /// Save a bookmark/clip directly from the active spoken passage in the reader.
    pub fn bookmark_reader_passage(&mut self) {
        let (book_id, position, snippet) = {
            let Some(reader) = &self.reader else {
                return;
            };
            let book_id = reader.book_id.clone();
            let (pos, snippet) = match (&reader.alignment, &reader.active) {
                (Some(Load::Ready(map)), Some(active)) => {
                    let pos = map
                        .cue_start_seconds(active.cue_index)
                        .unwrap_or(self.audio.book_position);
                    let quote = map.cue_text(active.cue_index).unwrap_or("").to_owned();
                    (pos, quote)
                }
                _ => (self.audio.book_position, String::new()),
            };
            (book_id, pos, snippet)
        };
        let title = if snippet.is_empty() {
            format!("Reading note at {}", crate::models::format_clock(position))
        } else {
            let mut chars = snippet.chars();
            let short: String = chars.by_ref().take(52).collect();
            if chars.next().is_some() {
                format!("{short}…")
            } else {
                short
            }
        };
        if self.demo_mode {
            let clip = Clip {
                id: format!("reader-clip-{}", api::now_unix_ms()),
                book_id: book_id.clone(),
                start_seconds: position,
                end_seconds: position + 20.0,
                title: Some(title),
                note: (!snippet.is_empty()).then_some(snippet),
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: chrono::Utc::now().to_rfc3339(),
            };
            self.clips_by_book
                .entry(book_id)
                .or_default()
                .clips
                .insert(0, clip);
            self.show_toast("Passage saved to clips", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let note = (!snippet.is_empty()).then_some(snippet);
        let id = book_id.clone();
        let _ = rune::task::spawn("operalibre reader clip", move || {
            let res = api::create_clip(&session, &id, position, position + 20.0, Some(title), note);
            crate::state::update_for_session(&handle, session, move |s, _| match res {
                Ok(clip) => {
                    s.clips_by_book.entry(id).or_default().clips.insert(0, clip);
                    s.show_toast("Passage saved to clips", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn set_reader_font_size(&mut self, delta: f32) {
        self.prefs.reader_font_size = (self.prefs.reader_font_size + delta).clamp(15.0, 26.0);
        self.persist_prefs();
    }

    pub fn set_reader_serif(&mut self, serif: bool) {
        self.prefs.reader_serif = serif;
        self.persist_prefs();
    }

    pub fn set_reader_measure(&mut self, measure: &str) {
        self.prefs.reader_measure = measure.to_owned();
        self.persist_prefs();
    }

    pub fn set_reader_paper(&mut self, paper: &str) {
        self.prefs.reader_paper = paper.to_owned();
        self.persist_prefs();
    }

    pub fn toggle_reader_word_highlight(&mut self) {
        self.prefs.reader_word_highlight = !self.prefs.reader_word_highlight;
        self.persist_prefs();
    }

    fn load_reader_alignment(&mut self) {
        let session = self.session.clone();
        let (Some(reader), Some(handle)) = (&mut self.reader, self.handle.clone()) else {
            return;
        };
        let Load::Ready(document) = &reader.document else {
            return;
        };
        if matches!(reader.alignment, Some(Load::Loading | Load::Ready(_))) {
            return;
        }
        let document = document.clone();
        let id = reader.book_id.clone();
        let request = reader.request.clone();
        let cached = reader.sync_data.clone();
        let streamed = reader.streamed;
        reader.alignment = Some(Load::Loading);
        if rune::task::spawn("operalibre reader sync", move || {
            let bytes_res = cached
                .map(Ok)
                .unwrap_or_else(|| sync_bytes(&id, session.as_ref()).map(Arc::<[u8]>::from));
            let result = bytes_res.and_then(|bytes| {
                let map = serde_json::from_slice(&bytes)
                    .map_err(|_| "The server returned an unreadable sync map.".to_owned())?;
                Alignment::index(&document, map, streamed)
                    .map(|index| (index, bytes))
                    .map_err(|error| error.to_string())
            });
            handle.update(move |s, tx| {
                let Some(reader) = s
                    .reader
                    .as_mut()
                    .filter(|reader| Arc::ptr_eq(&reader.request, &request))
                else {
                    return;
                };
                reader.alignment = Some(match result {
                    Ok((map, bytes)) => {
                        reader.sync_data = streamed.then_some(bytes);
                        Load::Ready(map)
                    }
                    Err(message) => {
                        reader.following = false;
                        Load::Failed(message)
                    }
                });
                s.update_reader_position(tx);
            });
        })
        .is_err()
        {
            reader.alignment = Some(Load::Failed("Could not start loading the sync map.".into()));
            reader.following = false;
        }
    }

    pub fn turn_page(&mut self, forward: bool) {
        let Some(reader) = &mut self.reader else {
            return;
        };
        let Load::Ready(doc) = &reader.document else {
            return;
        };
        let Some(chapter) = doc.chapters.get(reader.chapter) else {
            return;
        };
        let pages = chapter.paragraphs.len().div_ceil(3);
        if (forward && reader.page + 1 >= pages) || (!forward && reader.page == 0) {
            return;
        }
        reader.turn = (!self.prefs.reading.no_page_motion).then(|| {
            (
                std::time::Instant::now(),
                forward,
                chapter
                    .paragraphs
                    .iter()
                    .skip(reader.page * 3)
                    .take(3)
                    .cloned()
                    .collect(),
            )
        });
        reader.page = if forward {
            reader.page + 1
        } else {
            reader.page - 1
        };
        reader.browsed_away |= reader.following;
        reader.following = false;
        reader.active = None;
    }

    pub fn poll_turn(&mut self, tx: &mut Tx) -> bool {
        let Some(reader) = &mut self.reader else {
            return false;
        };
        let Some((started, _, _)) = &reader.turn else {
            return false;
        };
        if started.elapsed().as_secs_f32() >= 0.32 || self.prefs.reading.no_page_motion {
            reader.turn = None;
        } else {
            tx.wake_after(std::time::Duration::from_millis(16));
        }
        true
    }

    pub fn reader_chapter(&mut self, index: usize, tx: &mut Tx) {
        let Some(reader) = &mut self.reader else {
            return;
        };
        let Load::Ready(document) = &reader.document else {
            return;
        };
        if index >= document.chapters.len() {
            return;
        }
        let was_following = reader.following;
        reader.turn = None;
        reader.chapter = index;
        reader.page = 0;
        reader.following = false;
        reader.browsed_away = was_following
            || (reader.can_follow
                && self.audio.active_book_id.as_deref() == Some(reader.book_id.as_str()));
        reader.active = None;
        reader.contents_open = false;
        let reload = reader.streamed;
        reader.selected = None;
        reader.ranges.clear();
        self.prefs.reader_chapters.insert(reader.key.clone(), index);
        self.persist_prefs();
        if reload {
            self.load_section();
        } else {
            self.update_pictures();
        }
        tx.scroll_key_to("reader-section-start", 16.0);
    }

    fn update_pictures(&mut self) {
        let (Some(reader), Some(handle)) = (&mut self.reader, self.handle.clone()) else {
            return;
        };
        if reader.picture_chapter == reader.chapter {
            return;
        }
        let (Some(bytes), Load::Ready(doc)) = (&reader.archive, &reader.document) else {
            return;
        };
        let Some(chapter) = doc.chapters.get(reader.chapter) else {
            return;
        };
        let href = chapter.href.clone();
        let bytes = bytes.clone();
        let index = reader.chapter;
        reader.picture_chapter = index;
        reader.layout = None;
        reader.pictures.clear();
        let request = reader.request.clone();
        let _ = rune::task::spawn("operalibre illustrations", move || {
            let images = edition::pictures(&bytes, &href, index);
            handle.update(move |s, _| {
                if let Some(reader) = &mut s.reader
                    && reader.chapter == index
                    && Arc::ptr_eq(&reader.request, &request)
                {
                    match images {
                        Ok(images) => reader.display_pictures(images, s.games.waker.clone()),
                        Err(error) => s.show_toast(error.to_string(), true),
                    }
                }
            });
        });
    }

    fn reader_location_key(&self, id: &str) -> Option<String> {
        let session = self.session.as_ref()?;
        let user = self.user.as_ref()?;
        Some(format!("{}\n{}\n{id}", session.normalized_base(), user.id))
    }

    pub fn update_reader_position(&mut self, tx: &mut Tx) -> bool {
        let Some(reader) = &mut self.reader else {
            return false;
        };
        let position = self.audio.book_position
            + match self.prefs.reading.follow_timing {
                1 => 0.15,
                2 => 0.5,
                _ => 0.,
            };
        let target = match &reader.alignment {
            Some(Load::Ready(map))
                if reader.following
                    && self.audio.active_book_id.as_deref() == Some(reader.book_id.as_str()) =>
            {
                if reader.streamed
                    && let Some(destination) = map.chapter_at(position)
                    && reader.chapter != destination
                {
                    reader.chapter = destination;
                    reader.page = 0;
                    reader.active = None;
                    reader.selected = None;
                    reader.ranges.clear();
                    self.load_section();
                    return true;
                }
                map.at(position)
            }
            _ => None,
        };
        if reader.active == target {
            return false;
        }
        let previous = std::mem::replace(&mut reader.active, target);
        if let Some(passage) = &reader.active {
            let changed_chapter = reader.chapter != passage.chapter;
            if changed_chapter {
                reader.selected = None;
                reader.ranges.clear();
            }
            reader.chapter = passage.chapter;
            reader.page = passage.first_paragraph / 3;
            if changed_chapter
                || previous.as_ref().is_none_or(|previous| {
                    previous.chapter != passage.chapter
                        || previous.first_paragraph != passage.first_paragraph
                })
            {
                tx.scroll_into_view(format!("reader-paragraph-{}", passage.first_paragraph));
            }
        }
        self.update_pictures();
        true
    }
}

/// Build word-level UTF-16 timing tuples evenly across a sentence for rich Demo Mode follow-along.
fn demo_word_timings(text: &str, start: f64, end: f64) -> serde_json::Value {
    let mut words = Vec::new();
    let mut u16_offset = 0u32;
    let mut in_word = false;
    let mut w_start_u16 = 0u32;
    let mut w_len_u16 = 0u32;
    for ch in text.chars() {
        let step = ch.len_utf16() as u32;
        if ch.is_alphanumeric() || matches!(ch, '\'' | '’' | '-') {
            if !in_word {
                in_word = true;
                w_start_u16 = u16_offset;
                w_len_u16 = step;
            } else {
                w_len_u16 += step;
            }
        } else if in_word {
            words.push((w_start_u16, w_len_u16));
            in_word = false;
        }
        u16_offset += step;
    }
    if in_word {
        words.push((w_start_u16, w_len_u16));
    }
    let total_weight: u32 = words.iter().map(|(_, len)| (*len).max(2)).sum();
    let span = (end - start).max(0.1);
    let mut acc = 0u32;
    let tuples: Vec<serde_json::Value> = words
        .into_iter()
        .map(|(off, len)| {
            let w = len.max(2);
            let ws = start + span * (acc as f64 / total_weight.max(1) as f64);
            acc += w;
            let we = start + span * (acc as f64 / total_weight.max(1) as f64);
            serde_json::json!([ws, we, off, len])
        })
        .collect();
    serde_json::Value::Array(tuples)
}

fn demo_frag(href: &str, text: &str, start: f64, end: f64) -> serde_json::Value {
    serde_json::json!({
        "href": href,
        "text": text,
        "startSeconds": start,
        "endSeconds": end,
        "words": demo_word_timings(text, start, end),
    })
}

fn demo_document(book_id: &str) -> (Document, Alignment) {
    if book_id == "left-hand" {
        let doc = Document {
            chapters: vec![
                document::Chapter {
                    href: "karhide.xhtml".into(),
                    title: "A Parade in Erhenrang".into(),
                    paragraphs: vec![
                        "From the Archives of Hain. Transcript of Ansible Document 01-01101-934-2-Gethen: To the Stabile on Ollul from Genly Ai, First Mobile on Winter.".into(),
                        "I'll make my report as if I told a story, for I was taught as a child on my homeworld that Truth is a matter of the imagination.".into(),
                        "The snow fell steadily across the Keystone Arch, softening the red masonry into pale stone while the brass horns sounded from the river wall.".into(),
                    ],
                },
                document::Chapter {
                    href: "gobrin.xhtml".into(),
                    title: "Across the Gobrin Ice".into(),
                    paragraphs: vec![
                        "Twelve days out onto the glacier, the horizon vanished into a single silver light where sky and snow met without seam.".into(),
                        "Estraven walked ahead in the traces, checking the compass bearing only when the wind shifted from the north.".into(),
                    ],
                },
            ],
        };
        let map = serde_json::from_value(serde_json::json!({
            "version": 2,
            "precision": "sentence",
            "fragments": [
                demo_frag("karhide.xhtml", "From the Archives of Hain.", 0.0, 5.0),
                demo_frag("karhide.xhtml", "I'll make my report as if I told a story, for I was taught as a child on my homeworld that Truth is a matter of the imagination.", 5.0, 16.0),
                demo_frag("karhide.xhtml", "The snow fell steadily across the Keystone Arch, softening the red masonry into pale stone while the brass horns sounded from the river wall.", 9800.0, 9850.0),
                demo_frag("gobrin.xhtml", "Twelve days out onto the glacier, the horizon vanished into a single silver light where sky and snow met without seam.", 9850.0, 9875.0),
            ]
        }))
        .expect("demo sync map");
        let alignment = Alignment::locate(&doc, map).expect("demo sync matches text");
        return (doc, alignment);
    }

    let doc = Document {
        chapters: vec![
            document::Chapter {
                href: "entry-01.xhtml".into(),
                title: "The Vestibules of the South".into(),
                paragraphs: vec![
                    "A lantern burned on the landing between the Seventh and Eighth Northern Halls. Its amber light reached the first three marble stairs, then gave way to the sound of the rising tide.".into(),
                    "Every Tuesday and Friday I carried my oilcloth ledger to the Vestibule of the Faun. The water had left fresh ribbons of kelp along the plinths, and the gulls nested quietly in the crook of a stone musician's arm.".into(),
                    "Mara opened her notebook and paused beside the balustrade. Someone had drawn a narrow door in the margin overnight, inked with the careful crosshatching of a surveyor's map.".into(),
                    "She listened for a footstep beyond the colonnade. The only sound was water moving through a drowned gallery far below, rising and falling with the slow patience of a lung.".into(),
                    "High in the clerestory windows, cloud drifted through the stone arches. It was the fifth day of the seventh month, and the House was generous in its stillness.".into(),
                ],
            },
            document::Chapter {
                href: "entry-02.xhtml".into(),
                title: "The Sixteenth Person".into(),
                paragraphs: vec![
                    "At dawn, the chalk marks along the eastern corridor were still damp. They pointed past the Hall of the Coral Reef toward a staircase I had recorded as collapsed three winters ago.".into(),
                    "The Other arrived promptly at the second bell, his coat dry despite the spray in the lower courts. He asked whether I had noticed any fragments of paper drifting on the southern current.".into(),
                    "I kept my index closed beneath my sleeve. There were entries I had not yet reconciled, dates that refused to sit cleanly inside the almanac of the tides.".into(),
                ],
            },
            document::Chapter {
                href: "entry-03.xhtml".into(),
                title: "The Drowned Stair".into(),
                paragraphs: vec![
                    "When the two tides met in the First Southern Hall, the pillars sang like bronze bells. Foam curled over the checkered pavement and receded, leaving clear salt pools that mirrored the vaulted ceiling.".into(),
                    "I set the lantern on the dry step and wrote down every statue visible from the alcove, determined that nothing the House offered should go unremembered.".into(),
                ],
            },
        ],
    };
    let map = serde_json::from_value(serde_json::json!({
        "version": 2,
        "precision": "sentence",
        "fragments": [
            demo_frag("entry-01.xhtml", "A lantern burned on the landing between the Seventh and Eighth Northern Halls.", 0.0, 9.0),
            demo_frag("entry-01.xhtml", "Its amber light reached the first three marble stairs, then gave way to the sound of the rising tide.", 9.0, 20.0),
            demo_frag("entry-01.xhtml", "Every Tuesday and Friday I carried my oilcloth ledger to the Vestibule of the Faun.", 15192.0, 15203.0),
            demo_frag("entry-01.xhtml", "The water had left fresh ribbons of kelp along the plinths, and the gulls nested quietly in the crook of a stone musician's arm.", 15203.0, 15219.0),
            demo_frag("entry-01.xhtml", "Mara opened her notebook and paused beside the balustrade.", 15219.0, 15224.0),
            demo_frag("entry-01.xhtml", "Someone had drawn a narrow door in the margin overnight, inked with the careful crosshatching of a surveyor's map.", 15224.0, 15231.0),
            demo_frag("entry-01.xhtml", "She listened for a footstep beyond the colonnade.", 15231.0, 15236.0),
            demo_frag("entry-02.xhtml", "At dawn, the chalk marks along the eastern corridor were still damp.", 15236.0, 15246.0),
            demo_frag("entry-02.xhtml", "They pointed past the Hall of the Coral Reef toward a staircase I had recorded as collapsed three winters ago.", 15246.0, 15260.0),
            demo_frag("entry-03.xhtml", "When the two tides met in the First Southern Hall, the pillars sang like bronze bells.", 15260.0, 15274.0),
        ]
    }))
    .expect("demo sync map");
    let alignment = Alignment::locate(&doc, map).expect("demo sync matches demo text");
    (doc, alignment)
}

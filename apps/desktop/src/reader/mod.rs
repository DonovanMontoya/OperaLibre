pub mod document;

use std::sync::Arc;

use rune::Tx;

use crate::api;
use crate::models::Book;
use crate::state::{AppState, OpenPopover, Screen};

use document::{Alignment, Document, Format, Passage};

pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

pub struct Reader {
    pub book_id: String,
    request: Arc<()>,
    pub document: Load<Arc<Document>>,
    pub alignment: Option<Load<Alignment>>,
    pub can_follow: bool,
    pub following: bool,
    pub chapter: usize,
    pub active: Option<Passage>,
    pub contents_open: bool,
}

pub fn available(book: &Book, demo: bool) -> Option<(Format, bool)> {
    if demo && book.id != "piranesi" {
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
        let title = book.title.clone();
        let id = book_id.to_owned();
        let request = Arc::new(());
        let chapter = self
            .reader_location_key(book_id)
            .and_then(|key| self.prefs.reader_chapters.get(&key).copied())
            .unwrap_or(0);
        self.reader = Some(Reader {
            book_id: id.clone(),
            request: request.clone(),
            document: Load::Loading,
            alignment: None,
            can_follow,
            following: follow && can_follow,
            chapter,
            active: None,
            contents_open: false,
        });
        self.screen = Screen::Reader;
        self.popover = OpenPopover::None;

        if self.demo_mode {
            let (doc, map) = demo_document();
            if let Some(reader) = &mut self.reader {
                reader.chapter = reader.chapter.min(doc.chapters.len() - 1);
                reader.alignment = Some(Load::Ready(map));
                reader.document = Load::Ready(Arc::new(doc));
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        if rune::task::spawn("operalibre reader", move || {
            let result = api::get_reader_file(&session, &id, false).and_then(|bytes| {
                Document::decode(format, title, bytes)
                    .map(Arc::new)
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
                reader.document = match result {
                    Ok(doc) => {
                        reader.chapter = reader.chapter.min(doc.chapters.len() - 1);
                        Load::Ready(doc)
                    }
                    Err(message) => Load::Failed(message),
                };
                if reader.following {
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
        reader.active = None;
        reader.contents_open = false;
        if reader.following {
            self.load_reader_alignment();
        }
        self.update_reader_position(tx);
    }

    fn load_reader_alignment(&mut self) {
        let (Some(reader), Some(session), Some(handle)) =
            (&mut self.reader, self.session.clone(), self.handle.clone())
        else {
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
        reader.alignment = Some(Load::Loading);
        if rune::task::spawn("operalibre reader sync", move || {
            let result = api::get_reader_file(&session, &id, true).and_then(|bytes| {
                let map = serde_json::from_slice(&bytes)
                    .map_err(|_| "The server returned an unreadable sync map.".to_owned())?;
                Alignment::locate(&document, map).map_err(|error| error.to_string())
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
                    Ok(map) => Load::Ready(map),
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
        reader.chapter = index;
        reader.following = false;
        reader.active = None;
        reader.contents_open = false;
        let id = reader.book_id.clone();
        if let Some(key) = self.reader_location_key(&id) {
            self.prefs.reader_chapters.insert(key, index);
            self.persist_prefs();
        }
        tx.scroll_key_to("reader-section-start", 16.0);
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
        let target = match &reader.alignment {
            Some(Load::Ready(map))
                if reader.following
                    && self.audio.active_book_id.as_deref() == Some(reader.book_id.as_str()) =>
            {
                map.at(self.audio.book_position).cloned()
            }
            _ => None,
        };
        if reader.active == target {
            return false;
        }
        let previous = std::mem::replace(&mut reader.active, target);
        if let Some(passage) = &reader.active {
            let changed_chapter = reader.chapter != passage.chapter;
            reader.chapter = passage.chapter;
            if changed_chapter
                || previous.as_ref().is_none_or(|previous| {
                    previous.chapter != passage.chapter
                        || previous.first_paragraph != passage.first_paragraph
                })
            {
                tx.scroll_into_view(format!("reader-paragraph-{}", passage.first_paragraph));
            }
        }
        true
    }
}

fn demo_document() -> (Document, Alignment) {
    let doc = Document { chapters: vec![
        document::Chapter {
            href: "arrival.xhtml".into(),
            title: "The landing".into(),
            paragraphs: vec![
                "A lantern burned on the landing. Its light reached the first three stairs, then stopped.".into(),
                "Mara opened her notebook. Someone had drawn a narrow door in the margin overnight.".into(),
                "She listened for a footstep beyond the wall. The only sound was water moving through a pipe far below.".into(),
            ],
        },
        document::Chapter {
            href: "door.xhtml".into(),
            title: "The red door".into(),
            paragraphs: vec![
                "At dawn, the door was there. The paint was the red of a newly cut apple.".into(),
                "Mara held the lantern higher. In the glass, she could see the reflection of a garden.".into(),
            ],
        },
    ] };
    let map = serde_json::from_value(serde_json::json!({"version":1,"fragments":[
        {"href":"arrival.xhtml","text":"A lantern burned on the landing.","startSeconds":0.0,"endSeconds":10.0},
        {"href":"arrival.xhtml","text":"Its light reached the first three stairs, then stopped.","startSeconds":10.0,"endSeconds":20.0},
        {"href":"arrival.xhtml","text":"Mara opened her notebook.","startSeconds":15190.0,"endSeconds":15220.0},
        {"href":"arrival.xhtml","text":"Someone had drawn a narrow door in the margin overnight.","startSeconds":15220.0,"endSeconds":15228.0},
        {"href":"arrival.xhtml","text":"She listened for a footstep beyond the wall.","startSeconds":15228.0,"endSeconds":15236.0},
        {"href":"door.xhtml","text":"At dawn, the door was there.","startSeconds":15236.0,"endSeconds":15245.0},
        {"href":"door.xhtml","text":"The paint was the red of a newly cut apple.","startSeconds":15245.0,"endSeconds":15254.0}
    ]})).expect("demo sync map");
    let alignment = Alignment::locate(&doc, map).expect("demo sync matches demo text");
    (doc, alignment)
}

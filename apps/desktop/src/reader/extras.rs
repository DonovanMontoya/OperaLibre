use crate::{
    audio::{AudioEngine, AudioTickEvent},
    models::{Book, format_clock},
    state::AppState,
    theme::{Palette, ty},
    views::secondary_button,
};
use rune::{El, Tx, row, text};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub games: Option<Box<crate::games::SavedGames>>,
    pub hide_games: bool,
    pub autoplay: bool,
    pub hide_previews: bool,
    pub remove_finished: bool,
    pub no_page_motion: bool,
    pub follow_timing: u8,
    pub folded: bool,
    pub shelf: Shelf,
    pub saved: Vec<Shelf>,
    pub annotations: std::collections::BTreeMap<String, Vec<Annotation>>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Shelf {
    pub genres: Vec<String>,
    pub tags: Vec<String>,
    pub downloaded: bool,
    pub reading: String,
    pub group: String,
    pub reverse: bool,
    pub compact: bool,
    pub folded: Vec<String>,
    pub saved_filter: Option<crate::state::LibraryFilter>,
    pub saved_sort: Option<crate::state::LibrarySort>,
    pub saved_grid: bool,
    pub query: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Annotation {
    pub chapter: usize,
    pub paragraph: usize,
    pub range: std::ops::Range<usize>,
    pub excerpt: String,
    pub note: String,
}

pub struct Preview {
    audio: AudioEngine,
    done: bool,
}

impl AppState {
    pub fn continue_book(&mut self, id: &str) {
        self.open_book(id.to_owned());
        if self.prefs.reading.autoplay
            && !(self.audio.is_playing() && self.audio.active_book_id.as_deref() == Some(id))
        {
            self.play_book(id, None);
        }
    }
    fn begin_preview(&mut self, id: &str) {
        if self.prefs.reading.hide_previews {
            return;
        }
        let Some(book) = self.book_by_id(id).cloned() else {
            return;
        };
        if self.audio.is_playing() {
            self.audio.pause();
            self.sync_active_progress(false, false);
        }
        let mut audio = AudioEngine::default();
        audio.jellyfin = self.audio.jellyfin.clone();
        audio.device_editions = self.audio.device_editions.clone();
        if let Some(waker) = self.games.waker.clone() {
            audio.set_waker(waker);
        }
        audio.set_master_volume(self.audio.master_volume);
        audio.load_book(&book, 0., true, self.session.as_ref());
        self.preview = Some(Preview { audio, done: false });
    }

    pub fn poll_preview(&mut self, tx: &mut Tx) -> bool {
        let Some(preview) = self.preview.as_mut() else {
            return false;
        };
        if self.audio.is_playing() {
            self.preview = None;
            return true;
        }
        if preview.done {
            return false;
        }
        let audio = &mut preview.audio;
        let Some(book) = self
            .books
            .iter()
            .find(|b| Some(&b.id) == audio.active_book_id.as_ref())
        else {
            self.preview = None;
            return true;
        };
        let (changed, event) = audio.poll(Some(book));
        if audio.book_position >= 300. || audio.last_error.is_some() {
            audio.pause();
            preview.done = true;
            return true;
        }
        if matches!(event, AudioTickEvent::TrackEnded) {
            let next = audio.track_index + 1;
            if next < book.tracks.len() {
                audio.load_track_internal(book, next, 0., true, self.session.as_ref());
            } else {
                audio.pause();
                preview.done = true;
            }
        }
        if audio.is_playing() || audio.buffering {
            tx.wake_after(std::time::Duration::from_millis(100));
        }
        changed
    }
}
pub fn tools(s: &AppState, book: &Book, p: &Palette) -> El {
    let mut bar = row().w_full().gap(8.).center_y().flex_wrap();
    let id = book.id.clone();
    if let Some(preview) = s
        .preview
        .as_ref()
        .filter(|x| x.audio.active_book_id.as_ref() == Some(&book.id))
    {
        let current = preview.audio.book_position.clamp(0., 300.);
        let error = preview.audio.last_error.clone();
        let pos = format!(
            "Preview  {} / {}",
            format_clock(current),
            format_clock(book.total_duration().clamp(0., 300.))
        );
        bar = bar.child(
            text(error.unwrap_or(pos))
                .font(ty::caption())
                .color(p.secondary),
        );
        if !preview.done {
            bar = bar.child(secondary_button(
                "preview-toggle",
                if preview.audio.is_playing() {
                    "Pause sample"
                } else {
                    "Play sample"
                },
                None,
                false,
                p,
                |s| {
                    if let Some(sample) = &mut s.preview {
                        sample.audio.toggle();
                    }
                },
            ));
        }
        let restart = id.clone();
        bar = bar
            .child(secondary_button(
                "preview-restart",
                "Replay",
                None,
                false,
                p,
                move |s| s.begin_preview(&restart),
            ))
            .child(secondary_button(
                "preview-continue",
                "Continue listening",
                None,
                true,
                p,
                move |s| s.play_book(&id, Some(current)),
            ))
            .child(secondary_button(
                "preview-close",
                "Close sample",
                None,
                false,
                p,
                |s| s.preview = None,
            ));
    } else if !s.prefs.reading.hide_previews && !book.tracks.is_empty() {
        bar = bar.child(secondary_button(
            "preview-start",
            "Preview",
            None,
            false,
            p,
            move |s| s.begin_preview(&id),
        ));
    }
    for file in &book.companions {
        if book.reading_file.as_ref().is_some_and(|f| f.id == file.id) {
            continue;
        }
        let Some(format) = super::document::Format::from_extension(&file.extension) else {
            continue;
        };
        let edition = super::edition::Edition {
            id: file.id.clone(),
            format,
            primary: false,
            local: s
                .audio
                .device_editions
                .get(&book.id)
                .filter(|id| file.url.is_empty() && file.id == format!("{id}-reading"))
                .cloned(),
        };
        let bid = book.id.clone();
        bar = bar.child(secondary_button(
            format!("read-{}", file.id),
            file.file_name.clone(),
            None,
            false,
            p,
            move |s| s.open_edition(&bid, edition.clone(), false, false),
        ));
    }
    bar
}

pub fn continue_shelf(s: &AppState, p: &Palette) -> El {
    let count = s
        .books
        .iter()
        .filter(|b| b.is_in_progress() && Some(&b.id) != s.audio.active_book_id.as_ref())
        .count();
    if count == 0 {
        return rune::el();
    }
    let action = if s.prefs.reading.folded {
        "Show"
    } else {
        "Hide"
    };
    row().child(secondary_button(
        "continue-fold",
        format!("{action} {count} in progress"),
        None,
        false,
        p,
        |s| {
            s.prefs.reading.folded = !s.prefs.reading.folded;
            s.persist_prefs()
        },
    ))
}

impl AppState {
    pub fn save_annotation(&mut self) {
        let Some(reader) = &mut self.reader else {
            return;
        };
        let super::Load::Ready(doc) = &reader.document else {
            return;
        };
        let Some(chapter) = doc.chapters.get(reader.chapter) else {
            return;
        };
        let mut ranges = std::mem::take(&mut reader.ranges);
        if ranges.is_empty() {
            let paragraph = reader
                .selected
                .or_else(|| reader.active.as_ref().map(|a| a.first_paragraph))
                .unwrap_or(reader.page * 3);
            let Some(content) = chapter.paragraphs.get(paragraph) else {
                return;
            };
            ranges.push((paragraph, 0..content.len()));
        }
        let annotations = self
            .prefs
            .reading
            .annotations
            .entry(reader.key.clone())
            .or_default();
        for (paragraph, range) in ranges {
            let Some(content) = chapter
                .paragraphs
                .get(paragraph)
                .and_then(|v| v.get(range.clone()))
                .filter(|v| !v.is_empty())
            else {
                continue;
            };
            annotations.retain(|a| {
                a.chapter != reader.chapter || a.paragraph != paragraph || a.range != range
            });
            annotations.push(Annotation {
                chapter: reader.chapter,
                paragraph,
                range,
                excerpt: content.chars().take(100).collect(),
                note: reader.note.text.trim().chars().take(2000).collect(),
            });
        }
        reader.selected = None;
        reader.note = rune::TextEdit::new("");
        self.persist_prefs();
    }
}

pub fn annotation_panel(s: &AppState, reader: &super::Reader, p: &Palette) -> El {
    let mut panel = rune::col()
        .w_full()
        .gap(6.)
        .child(
            text("Drag across words or click a paragraph, then save your highlight.")
                .font(ty::caption())
                .color(p.secondary)
                .wrap(),
        )
        .child(
            rune::text_input(&reader.note, ty::body())
                .key("annotation-note")
                .label("Margin note")
                .placeholder("Optional note", p.muted)
                .color(p.primary)
                .h(36.)
                .w_full()
                .px(8.)
                .radius(6.)
                .fill(p.input_bg)
                .on_edit(|s: &mut AppState| &mut s.reader.as_mut().expect("reader open").note),
        )
        .child(secondary_button(
            "annotation-save",
            if reader.selected.is_some() {
                "Save highlight"
            } else {
                "Highlight passage"
            },
            None,
            false,
            p,
            |s| s.save_annotation(),
        ));
    if let Some(annotations) = s.prefs.reading.annotations.get(&reader.key) {
        for (index, annotation) in annotations.iter().enumerate() {
            let (section, line) = (annotation.chapter, annotation.paragraph);
            let range = annotation.range.clone();
            let remove_range = range.clone();
            let note = annotation.note.clone();
            panel = panel
                .child(
                    text(format!("§ {}  “{}”", section + 1, annotation.excerpt))
                        .font(ty::caption())
                        .color(p.primary)
                        .wrap_anywhere(),
                )
                .child(
                    text(annotation.note.clone())
                        .font(ty::caption())
                        .color(p.secondary)
                        .wrap_anywhere(),
                )
                .child(
                    row()
                        .gap(4.)
                        .child(
                            secondary_button(
                                format!("annotation-go-{index}"),
                                "Go to",
                                None,
                                false,
                                p,
                                |_| {},
                            )
                            .on_press_tx(
                                move |s: &mut AppState, tx| {
                                    s.reader_chapter(section, tx);
                                    if let Some(r) = &mut s.reader {
                                        r.page = line / 3;
                                        r.selected = Some(line);
                                        r.ranges = vec![(line, range.clone())];
                                        r.note = rune::TextEdit::new(note.clone());
                                    }
                                    tx.scroll_into_view(format!("reader-paragraph-{line}"));
                                },
                            ),
                        )
                        .child(secondary_button(
                            format!("annotation-remove-{index}"),
                            "Remove",
                            None,
                            false,
                            p,
                            move |s| {
                                if let Some(reader) = &s.reader
                                    && let Some(notes) =
                                        s.prefs.reading.annotations.get_mut(&reader.key)
                                {
                                    notes.retain(|a| {
                                        a.chapter != section
                                            || a.paragraph != line
                                            || a.range != remove_range
                                    });
                                    s.persist_prefs();
                                }
                            },
                        )),
                );
        }
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_turn_respects_reduced_motion_and_preserves_the_prior_page() {
        let mut s = AppState::default();
        s.enter_demo_mode();
        s.open_reader("piranesi", false);
        s.prefs.reader_paged = true;
        s.prefs.reading.no_page_motion = false;
        s.turn_page(true);
        let r = s.reader.as_ref().unwrap();
        assert_eq!(r.page, 1);
        assert_eq!(r.turn.as_ref().unwrap().2.len(), 3);
        s.prefs.reading.no_page_motion = true;
        s.turn_page(false);
        let r = s.reader.as_ref().unwrap();
        assert!(r.turn.is_none());
        assert_eq!(r.page, 0);
    }

    #[test]
    fn continue_preview_and_removal_preferences_apply_only_when_enabled() {
        let mut s = AppState::default();
        s.enter_demo_mode();
        s.audio.pause();
        s.prefs.reading = serde_json::from_str("{}").unwrap();
        s.continue_book("piranesi");
        assert!(!s.audio.is_playing());
        s.prefs.reading.autoplay = true;
        s.continue_book("piranesi");
        assert!(s.audio.is_playing());
        s.prefs.reading.hide_previews = true;
        s.begin_preview("piranesi");
        assert!(s.preview.is_none());
        s.offline.downloaded_ids.insert("piranesi".into());
        s.toggle_book_finished("piranesi".into(), true);
        assert!(s.offline.is_downloaded("piranesi"));
        s.prefs.reading.remove_finished = true;
        s.toggle_book_finished("piranesi".into(), true);
        assert!(!s.offline.is_downloaded("piranesi"));
    }
    #[test]
    fn preview_keeps_book_position_and_annotations_survive_reopening() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.audio.pause();
        let id = "piranesi";
        let before = state.book_by_id(id).unwrap().position_seconds();
        state.begin_preview(id);
        assert!(state.preview.is_some());
        assert_eq!(state.book_by_id(id).unwrap().position_seconds(), before);
        state.open_reader(id, false);
        assert!(state.preview.is_none());
        state.reader.as_mut().unwrap().selected = Some(1);
        state.reader.as_mut().unwrap().note = rune::TextEdit::new("A second reading");
        state.save_annotation();
        state.reader.as_mut().unwrap().ranges = vec![(1, 0..2), (1, 2..4)];
        state.save_annotation();
        state.prefs.reading =
            serde_json::from_str(&serde_json::to_string(&state.prefs.reading).unwrap()).unwrap();
        state.open_reader(id, false);
        let notes = &state.prefs.reading.annotations[&state.reader.as_ref().unwrap().key];
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[1].range, 0..2);
        assert_eq!(notes[2].range, 2..4);
        assert_eq!(notes[0].paragraph, 1);
        assert_eq!(notes[0].note, "A second reading");
    }
}

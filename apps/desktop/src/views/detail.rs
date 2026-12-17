use rune::{Color, El, GrowthSpec, col, el, icon, row, text, text_input};
use rune_kit::{Slider, Switch};

use crate::covers::cover_art;
use crate::icons;
use crate::models::{Book, ChapterNote, format_clock, format_duration_human};
use crate::state::{AppState, DetailTab, NotesStatus};
use crate::theme::{Palette, ty};
use crate::views::{chapter_progress_rail, primary_button, secondary_button};

pub fn view(s: &AppState, p: &Palette, book_id: &str, width: f32) -> El {
    let gutter = super::page_gutter(width);
    let cover_size = (width * 0.26).clamp(120.0, 264.0);
    let Some(book) = s.book_by_id(book_id) else {
        return col().w_full().padding(32.0).center().child(
            text("Book not found")
                .font(ty::section_title())
                .color(p.primary),
        );
    };

    let is_active = s.audio.active_book_id.as_deref() == Some(book.id.as_str());
    let is_playing = is_active && s.audio.is_playing();
    let current_pos = if is_active {
        s.audio.book_position
    } else {
        book.position_seconds()
    };
    let total = book.total_duration().max(1.0);
    let frac = (current_pos / total).clamp(0.0, 1.0) as f32;

    let id_play = book.id.clone();
    let id_finish = book.id.clone();
    let next_finished = !book.is_finished();

    let mut meta_tags = Vec::new();
    if let Some(series) = book.series_label() {
        meta_tags.push(series);
    }
    for g in book.genres.iter().take(2) {
        meta_tags.push(g.clone());
    }
    if book.sync_file.is_some() {
        meta_tags.push("Synced read-along".to_owned());
    }

    let mut facts = vec![format_duration_human(book.total_duration())];
    if !book.chapters.is_empty() {
        facts.push(format!("{} chapters", book.chapters.len()));
    }
    if let Some(year) = &book.published_date {
        facts.push(year.clone());
    }
    if let Some(publisher) = &book.metadata.publisher {
        facts.push(publisher.clone());
    }

    let play_label = if is_playing {
        "Pause"
    } else if current_pos > 5.0 && !book.is_finished() {
        "Resume"
    } else {
        "Listen"
    };

    let reading_actions = crate::reader::available(book, s.demo_mode).map(|(_, can_follow)| {
        let mut reading_actions = row().gap(8.0).flex_wrap();
        let id = book.id.clone();
        reading_actions = reading_actions.child(secondary_button(
            "folio-read",
            "Read",
            Some(&icons::BOOK_OPEN),
            false,
            p,
            move |s: &mut AppState| s.open_reader(&id, false),
        ));
        if can_follow {
            let id = book.id.clone();
            reading_actions = reading_actions.child(secondary_button(
                "folio-follow",
                "Follow Along",
                Some(&icons::HEADPHONES),
                false,
                p,
                move |s: &mut AppState| s.open_reader(&id, true),
            ));
        }
        reading_actions
    });

    let hero = row()
        .key("folio-hero")
        .w_full()
        .padding(gutter.min(24.0))
        .gap(24.0)
        .center_y()
        .flex_wrap()
        .radius(16.0)
        .continuous_corners()
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .shadow(4.0, 16.0, p.shadow_card)
        .child(
            el().radius(8.0)
                .shadow(8.0, 20.0, p.shadow_float)
                .child(cover_art(book, &s.covers, cover_size, 8.0)),
        )
        .child(
            col()
                .min_w(260.0)
                .grow(1.0)
                .shrink()
                .gap(12.0)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text(book.title.clone())
                                .font(ty::page_title())
                                .color(p.primary)
                                .wrap_anywhere(),
                        )
                        .child(
                            text(match &book.narrator {
                                Some(n) => format!("By {} · Read by {n}", book.display_author()),
                                None => format!("By {}", book.display_author()),
                            })
                            .font(ty::body())
                            .color(p.secondary)
                            .wrap_anywhere(),
                        )
                        .child(
                            text(
                                [facts.join(" · "), meta_tags.join(" · ")]
                                    .into_iter()
                                    .filter(|s| !s.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                            )
                            .font(ty::caption())
                            .color(p.muted)
                            .wrap_anywhere(),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .gap(8.0)
                                .child(
                                    text(if book.is_finished() {
                                        "Completed".to_owned()
                                    } else {
                                        format!(
                                            "{} elapsed · {} left",
                                            format_clock(current_pos),
                                            format_duration_human((total - current_pos).max(0.0))
                                        )
                                    })
                                    .font(ty::mono())
                                    .color(p.muted)
                                    .truncate()
                                    .min_w(0.0)
                                    .shrink(),
                                )
                                .child(
                                    text(format!("{}%", (frac * 100.0).round() as u32))
                                        .font(ty::mono())
                                        .color(p.accent),
                                ),
                        )
                        .child(chapter_progress_rail(book, current_pos, p, 6.0)),
                )
                .child(
                    row()
                        .pt(4.0)
                        .gap(8.0)
                        .flex_wrap()
                        .children((!book.tracks.is_empty()).then(|| {
                            primary_button(
                                "folio-play",
                                play_label,
                                Some(if is_playing {
                                    &icons::PAUSE
                                } else {
                                    &icons::PLAY
                                }),
                                p,
                                move |s: &mut AppState| s.play_book(&id_play, None),
                            )
                        }))
                        .child(secondary_button(
                            "folio-toggle-finish",
                            if book.is_finished() {
                                "Finished"
                            } else {
                                "Mark finished"
                            },
                            Some(&icons::CHECK),
                            book.is_finished(),
                            p,
                            move |s: &mut AppState| {
                                s.toggle_book_finished(id_finish.clone(), next_finished)
                            },
                        ))
                        .children((!book.tracks.is_empty()).then(|| {
                            let id_q = book.id.clone();
                            let in_q = s.prefs.queue_book_ids.contains(&book.id);
                            secondary_button(
                                "folio-queue",
                                if in_q { "In queue" } else { "Up next" },
                                Some(&icons::QUEUE),
                                in_q,
                                p,
                                move |s: &mut AppState| {
                                    if s.prefs.queue_book_ids.contains(&id_q) {
                                        s.queue_remove(&id_q);
                                    } else {
                                        s.queue_add(id_q.clone());
                                    }
                                },
                            )
                        }))
                        .children(crate::sources::remove_import(s, book, p))
                        .children(
                            (!s.sources.local
                                && (s.audio.jellyfin.as_ref().is_none_or(|j| j.can_download)
                                    || s.offline.is_downloaded(&book.id)))
                            .then(|| {
                                let id_off = book.id.clone();
                                let downloaded = s.offline.is_downloaded(&book.id);
                                let dl_prog = s.offline.progress(&book.id);
                                let label = if let Some(frac) = dl_prog {
                                    format!("Downloading {}%", (frac * 100.0).round() as u32)
                                } else if downloaded {
                                    "Offline ready".to_owned()
                                } else {
                                    "Download offline".to_owned()
                                };
                                secondary_button(
                                    "folio-offline",
                                    label,
                                    Some(if downloaded {
                                        &icons::CHECK
                                    } else {
                                        &icons::DOWNLOAD
                                    }),
                                    downloaded,
                                    p,
                                    move |s: &mut AppState| {
                                        if s.offline.is_downloaded(&id_off) {
                                            s.remove_offline_book(&id_off);
                                        } else {
                                            s.download_book_offline(&id_off);
                                        }
                                    },
                                )
                            }),
                        )
                        .children(
                            (s.demo_mode
                                || s.admin
                                    .book_gifts
                                    .as_ref()
                                    .is_some_and(|g| g.enabled && g.can_send))
                            .then(|| {
                                let id_gift = book.id.clone();
                                secondary_button(
                                    "folio-gift",
                                    "Gift book",
                                    None,
                                    false,
                                    p,
                                    move |s: &mut AppState| s.open_gift_modal(&id_gift),
                                )
                            }),
                        )
                        .children(book.sync_file.is_some().then(|| {
                            let id_kobo = book.id.clone();
                            secondary_button(
                                "folio-kobo",
                                "Export for Kobo",
                                Some(&icons::DOWNLOAD),
                                false,
                                p,
                                |_| {},
                            )
                            .on_press_tx(
                                move |s: &mut AppState, tx| s.export_kobo_epub(id_kobo.clone(), tx),
                            )
                        }))
                        .children(
                            s.user
                                .as_ref()
                                .is_some_and(|u| u.is_admin || u.is_owner)
                                .then(|| {
                                    let id_edit = book.id.clone();
                                    secondary_button(
                                        "folio-edit-metadata",
                                        "Edit metadata",
                                        Some(&icons::EDIT),
                                        false,
                                        p,
                                        move |s: &mut AppState| s.open_metadata_editor(&id_edit),
                                    )
                                }),
                        )
                        .children(
                            (book.reading_file.is_none()
                                && s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner))
                            .then(|| {
                                let id_epub = book.id.clone();
                                secondary_button(
                                    "folio-pair-epub",
                                    "Pair EPUB",
                                    Some(&icons::BOOK_OPEN),
                                    false,
                                    p,
                                    |_| {},
                                )
                                .on_press_tx(
                                    move |s: &mut AppState, tx| {
                                        s.pick_and_upload_ebook(id_epub.clone(), tx)
                                    },
                                )
                            }),
                        ),
                )
                .children(reading_actions),
        );

    let clips_count = s.clips_by_book.get(&book.id).map_or(0, |c| c.clips.len());
    let notes_count = s
        .notes_by_book
        .get(&book.id)
        .and_then(|n| n.cached.as_ref())
        .map_or(0, |n| n.chapters.len());

    let tabs = row()
        .key("folio-tabs")
        .gap(4.0)
        .flex_wrap()
        .child(tab_item(
            "tab-chapters",
            format!("Chapters ({})", book.chapters.len()),
            DetailTab::Chapters,
            s.detail_tab,
            p,
        ))
        .child(tab_item(
            "tab-overview",
            "Synopsis & audio".into(),
            DetailTab::Overview,
            s.detail_tab,
            p,
        ))
        .children(s.clips_enabled().then(|| {
            tab_item(
                "tab-clips",
                format!("Clips ({clips_count})"),
                DetailTab::Clips,
                s.detail_tab,
                p,
            )
        }))
        .children((!s.sources.active()).then(|| {
            tab_item(
                "tab-notes",
                if notes_count > 0 {
                    format!("Chapter notes ({notes_count})")
                } else {
                    "Chapter notes".into()
                },
                DetailTab::Notes,
                s.detail_tab,
                p,
            )
        }))
        .child(tab_item(
            "tab-tracks",
            format!("Tracks ({})", book.tracks.len()),
            DetailTab::Tracks,
            s.detail_tab,
            p,
        ));

    let tab_body = match s.detail_tab {
        DetailTab::Chapters => chapters_panel(book, current_pos, is_active, p),
        DetailTab::Overview => overview_panel(book, p),
        DetailTab::Clips => clips_panel(s, book, p),
        DetailTab::Notes => notes_panel(s, book, current_pos, p),
        DetailTab::Tracks => tracks_panel(book, s, p),
    };

    col()
        .key("folio-page")
        .w_full()
        .px(gutter)
        .pt(24.0)
        .gap(20.0)
        .child(hero)
        .child(crate::reader::tools(s, book, p))
        .children(
            (s.session.is_some() || s.demo_mode).then(|| crate::listening::controls(s, book_id, p)),
        )
        .child(tabs)
        .child(tab_body)
}

fn tab_item(
    key: &'static str,
    label: String,
    tab: DetailTab,
    current: DetailTab,
    p: &Palette,
) -> El {
    let active = tab == current;
    el().key(key)
        .role("button")
        .label(label.clone())
        .h(32.0)
        .px(12.0)
        .center()
        .radius(8.0)
        .fill(if active {
            p.active_bg
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                p.hairline_strong
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(if active { p.active_bg } else { p.hover_bg })
        .focusable(true)
        .on_press_tx(move |s: &mut AppState, tx| {
            s.detail_tab = tab;
            if tab == DetailTab::Notes {
                tx.scroll_into_view("notes-header");
            }
        })
        .child(
            text(label)
                .font(if active {
                    ty::body_medium()
                } else {
                    ty::caption()
                })
                .color(if active { p.primary } else { p.secondary }),
        )
}

fn chapters_panel(book: &Book, current_pos: f64, is_active: bool, p: &Palette) -> El {
    if book.chapters.is_empty() {
        return col()
            .w_full()
            .padding(24.0)
            .radius(12.0)
            .fill(p.card_bg)
            .border(1.0, p.hairline)
            .child(
                text("No embedded chapter markers")
                    .font(ty::body())
                    .color(p.muted),
            );
    }

    let active_idx = book.chapter_index_at(current_pos);
    let mut list = col()
        .w_full()
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline);

    let len = book.chapters.len();
    for (i, ch) in book.chapters.iter().enumerate() {
        let is_cur = active_idx == Some(i) && (is_active || current_pos > 1.0);
        let completed = current_pos >= book.chapter_end(i) - 1.0 && current_pos > 1.0;
        let dur = (book.chapter_end(i) - ch.start_seconds).max(0.0);
        let id = book.id.clone();
        let start = ch.start_seconds;

        let mut r = row()
            .key(format!("chapter-row-{i}"))
            .role("button")
            .label(ch.title.clone())
            .w_full()
            .h(44.0)
            .px(16.0)
            .gap(12.0)
            .center_y()
            .fill(if is_cur {
                p.active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(p.hover_bg)
            .focusable(true)
            .on_press(move |s: &mut AppState| s.play_book(&id, Some(start)))
            .child(el().w(24.0).center().child(if is_cur {
                icon(&icons::PLAY, 14.0).color(p.accent)
            } else if completed {
                icon(&icons::CHECK, 14.0).color(p.muted)
            } else {
                text(format!("{}", i + 1)).font(ty::mono()).color(p.muted)
            }))
            .child(
                text(ch.title.clone())
                    .font(if is_cur {
                        ty::body_medium()
                    } else {
                        ty::body()
                    })
                    .color(if is_cur {
                        p.primary
                    } else if completed {
                        p.muted
                    } else {
                        p.secondary
                    })
                    .grow(1.0)
                    .truncate(),
            )
            .child(
                text(format_clock(ch.start_seconds))
                    .font(ty::mono())
                    .color(p.muted)
                    .w(64.0),
            )
            .child(
                text(format_duration_human(dur))
                    .font(ty::mono())
                    .color(p.muted)
                    .w(60.0),
            );

        if i + 1 < len {
            r = r.border_sides([0.0, 0.0, 1.0, 0.0], p.hairline);
        }
        list = list.child(r);
    }

    list
}

fn overview_panel(book: &Book, p: &Palette) -> El {
    let k = p.kit();
    let book_id_vol = book.id.clone();
    let book_id_auto = book.id.clone();
    let gain = book.effective_gain();
    let auto_on = book.auto_volume.unwrap_or(false);

    let synopsis = col()
        .w_full()
        .padding(20.0)
        .gap(8.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(text("Synopsis").font(ty::section_title()).color(p.primary))
        .child(
            text(
                book.display_description()
                    .unwrap_or("No synopsis embedded in this edition")
                    .to_owned(),
            )
            .font(ty::body())
            .color(p.secondary)
            .max_w(880.0)
            .wrap_anywhere(),
        );

    let mut audio_card = col()
        .w_full()
        .padding(20.0)
        .gap(16.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Audio & loudness")
                                .font(ty::section_title())
                                .color(p.primary),
                        )
                        .child(
                            text("Playback level adjustment for this edition")
                                .font(ty::caption())
                                .color(p.muted),
                        ),
                )
                .child(
                    Switch::new(auto_on)
                        .label("Auto volume")
                        .on_toggle(move |s: &mut AppState| {
                            s.toggle_book_auto_volume(book_id_auto.clone())
                        })
                        .build(&k),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(text("Gain").font(ty::caption()).color(p.secondary).w(40.0))
                .child(
                    Slider::new("book-volume-slider", gain)
                        .range(0.5..=2.5)
                        .step(0.05)
                        .label("Per-book volume gain")
                        .hide_label()
                        .fill()
                        .on_change(move |s: &mut AppState, val: f32, done: bool| {
                            if done {
                                s.set_book_volume_gain(book_id_vol.clone(), f64::from(val));
                            } else if s.audio.active_book_id.as_deref()
                                == Some(book_id_vol.as_str())
                            {
                                s.audio.set_book_gain(val);
                            }
                        })
                        .build(&k)
                        .grow(1.0),
                )
                .child(
                    text(format!("{gain:.2}×"))
                        .font(ty::mono())
                        .color(p.primary)
                        .w(48.0),
                ),
        );

    if let Some(a) = &book.audio_analysis {
        audio_card = audio_card.child(
            row()
                .w_full()
                .pt(8.0)
                .gap(24.0)
                .flex_wrap()
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(metric_chip(
                    "Integrated loudness",
                    format!("{:.1} LUFS", a.integrated_lufs),
                    p,
                ))
                .child(metric_chip(
                    "True peak",
                    format!("{:.1} dBTP", a.true_peak_dbtp),
                    p,
                ))
                .child(metric_chip(
                    "Suggested gain",
                    format!("{:.2}×", a.suggested_gain),
                    p,
                )),
        );
    }

    let mut stack = col().w_full().gap(16.0).child(synopsis).child(audio_card);

    if !book.shared_progress.is_empty() {
        let mut readers = row().w_full().gap(8.0).flex_wrap();
        for sp in &book.shared_progress {
            let status_txt = if sp.status == "finished" {
                "Finished".to_owned()
            } else {
                format!("{}%", sp.percent_complete.unwrap_or(0.0).round() as u32)
            };
            readers = readers.child(
                row()
                    .px(12.0)
                    .py(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(8.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .child(
                        text(sp.username.clone())
                            .font(ty::caption())
                            .color(p.primary),
                    )
                    .child(text(status_txt).font(ty::mono()).color(p.muted)),
            );
        }
        stack = stack.child(
            col()
                .w_full()
                .padding(20.0)
                .gap(12.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(
                    text("Other listeners")
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .child(readers),
        );
    }

    stack
}

fn metric_chip(label: &'static str, value: String, p: &Palette) -> El {
    col()
        .gap(4.0)
        .child(text(label).font(ty::meta()).color(p.muted))
        .child(text(value).font(ty::mono()).color(p.primary))
}

fn clips_panel(s: &AppState, book: &Book, p: &Palette) -> El {
    let clips = s
        .clips_by_book
        .get(&book.id)
        .map(|l| l.clips.as_slice())
        .unwrap_or(&[]);

    let is_active = s.audio.active_book_id.as_deref() == Some(book.id.as_str());

    let editing = s
        .listening
        .editing
        .as_ref()
        .is_some_and(|c| c.book_id == book.id);
    let composer = col()
        .children(editing.then(|| crate::listening::edit_range(s, p)))
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text(if editing { "Edit clip" } else { "New clip" })
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .child(
                    text(if is_active {
                        format!("At {}", format_clock(s.audio.book_position))
                    } else {
                        "Play this book to capture its live position".to_owned()
                    })
                    .font(ty::mono())
                    .color(p.muted),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text_input(&s.clip_title_input, ty::body())
                        .key("clip-title-input")
                        .label("Title")
                        .placeholder("Title", p.muted)
                        .color(p.primary)
                        .h(36.0)
                        .px(12.0)
                        .py(8.0)
                        .grow(1.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.clip_title_input),
                )
                .child(
                    text_input(&s.clip_note_input, ty::body())
                        .key("clip-note-input")
                        .label("Note")
                        .placeholder("Note", p.muted)
                        .color(p.primary)
                        .h(36.0)
                        .px(12.0)
                        .py(8.0)
                        .grow(1.5)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.clip_note_input),
                )
                .child(primary_button(
                    "save-clip-btn",
                    if editing { "Save changes" } else { "Save clip" },
                    Some(&icons::PLUS),
                    p,
                    {
                        let book_id = book.id.clone();
                        move |s: &mut AppState| {
                            if editing {
                                s.save_edited_clip();
                                return;
                            }
                            let t = Some(s.clip_title_input.text.clone());
                            let n = Some(s.clip_note_input.text.clone());
                            s.save_clip_for_book(&book_id, t, n);
                        }
                    },
                )),
        );

    let mut stack = col().w_full().gap(12.0).child(composer);

    if clips.is_empty() {
        stack = stack.child(
            col()
                .w_full()
                .padding(24.0)
                .center()
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(text("No saved clips").font(ty::body()).color(p.muted)),
        );
    } else {
        for clip in clips {
            let id_play = book.id.clone();
            let id_del_book = book.id.clone();
            let id_del_clip = clip.id.clone();
            let start = clip.start_seconds;

            let mut card = col()
                .key(format!("clip-{}", clip.id))
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            row()
                                .gap(8.0)
                                .center_y()
                                .child(icon(&icons::BOOKMARK, 16.0).color(p.muted))
                                .child(
                                    text(
                                        clip.title
                                            .clone()
                                            .unwrap_or_else(|| "Untitled clip".into()),
                                    )
                                    .font(ty::body_medium())
                                    .color(p.primary),
                                )
                                .child(
                                    text(format!(
                                        "{} – {}",
                                        format_clock(clip.start_seconds),
                                        format_clock(clip.end_seconds)
                                    ))
                                    .font(ty::mono())
                                    .color(p.muted),
                                ),
                        )
                        .child(
                            row()
                                .gap(8.0)
                                .child(
                                    secondary_button(
                                        format!("play-clip-{}", clip.id),
                                        "Jump",
                                        Some(&icons::PLAY),
                                        false,
                                        p,
                                        move |s: &mut AppState| s.play_book(&id_play, Some(start)),
                                    )
                                    .h(32.0)
                                    .px(12.0),
                                )
                                .child(
                                    el().key(format!("del-clip-{}", clip.id))
                                        .role("button")
                                        .label("Delete clip")
                                        .size(32.0, 32.0)
                                        .radius(8.0)
                                        .center()
                                        .hover(p.negative.alpha(0.12))
                                        .on_press(move |s: &mut AppState| {
                                            s.remove_clip(id_del_book.clone(), id_del_clip.clone())
                                        })
                                        .child(icon(&icons::TRASH, 16.0).color(p.muted)),
                                ),
                        ),
                );
            if let Some(note) = &clip.note {
                card = card.child(
                    text(note.clone())
                        .font(ty::caption())
                        .color(p.secondary)
                        .wrap(),
                );
            }
            let value = clip.clone();
            let mut bar = row().gap(8.).flex_wrap().child(secondary_button(
                format!("edit-{}", clip.id),
                "Edit",
                None,
                false,
                p,
                move |s| s.edit_clip(Some(value.clone())),
            ));
            if s.session.is_some()
                && s.clips_by_book
                    .get(&book.id)
                    .is_some_and(|l| l.can_export_audio)
            {
                bar = bar.child(crate::listening::export(
                    s,
                    p,
                    &book.id,
                    clip.title.as_deref().unwrap_or(&book.title),
                    Some(&clip.id),
                ));
            }
            stack = stack.child(card.child(bar));
        }
    }

    stack
}

fn notes_panel(s: &AppState, book: &Book, current_pos: f64, p: &Palette) -> El {
    let entry = s.notes_by_book.get(&book.id);
    let notes = entry
        .and_then(|entry| entry.cached.as_ref())
        .filter(|notes| !notes.chapters.is_empty());
    let Some(notes) = notes else {
        let (heading, detail) = match entry.map(|entry| &entry.status) {
            Some(NotesStatus::Loading) => ("Loading chapter notes…", None),
            Some(NotesStatus::Failed(error)) => {
                ("Could not load chapter notes", Some(error.as_str()))
            }
            _ => (
                "No chapter notes for this book",
                Some(
                    "Enable Chapter Notes in OperaLibre Administration under Experiments to generate chapter summaries and glossaries.",
                ),
            ),
        };
        let mut message = col()
            .key("notes-header")
            .w_full()
            .padding(24.0)
            .gap(8.0)
            .radius(12.0)
            .fill(p.card_bg)
            .border(1.0, p.hairline)
            .child(text(heading).font(ty::section_title()).color(p.primary));
        if let Some(detail) = detail {
            message = message.child(
                text(detail)
                    .font(ty::body())
                    .color(p.secondary)
                    .wrap_anywhere(),
            );
        }
        if matches!(
            entry.map(|entry| &entry.status),
            Some(NotesStatus::Failed(_))
        ) {
            let id = book.id.clone();
            message = message.child(secondary_button(
                "retry-notes",
                "Try again",
                None,
                false,
                p,
                move |s: &mut AppState| s.fetch_chapter_notes(&id),
            ));
        }
        return message;
    };

    let id = book.id.clone();
    let note_keys = notes.clone();
    let note_rows = notes.clone();
    let palette = *p;
    col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .key("notes-header")
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .child(
                    text("Summaries for unheard chapters are hidden")
                        .font(ty::caption())
                        .color(p.muted)
                        .wrap_anywhere()
                        .min_w(0.0)
                        .shrink(),
                )
                .child(
                    Switch::new(s.show_spoilers)
                        .label("Show spoilers")
                        .on_toggle(|s: &mut AppState| s.show_spoilers = !s.show_spoilers)
                        .build(&p.kit()),
                ),
        )
        .child(
            col()
                .key(format!("notes-{}", book.id))
                .w_full()
                .gap(12.0)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    notes.chapters.len(),
                    150.0,
                    move |_: &AppState, i| format!("note-{}", note_keys.chapters[i].index).into(),
                    move |s: &AppState, i| {
                        s.book_by_id(&id).map_or_else(el, |book| {
                            note_card(s, book, &note_rows.chapters[i], current_pos, &palette)
                        })
                    },
                ),
        )
}

fn note_card(s: &AppState, book: &Book, note: &ChapterNote, current_pos: f64, p: &Palette) -> El {
    let unread = note.start_seconds > current_pos + 30.0 && !book.is_finished();
    let hidden = unread && !s.show_spoilers;
    let id_play = book.id.clone();
    let start = note.start_seconds;

    let mut card = col()
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text(note.title.clone())
                                .font(ty::section_title())
                                .color(p.primary)
                                .wrap_anywhere(),
                        )
                        .child(
                            text(format_clock(note.start_seconds))
                                .font(ty::mono())
                                .color(p.muted),
                        ),
                )
                .child(
                    secondary_button(
                        format!("note-jump-{}", note.index),
                        "Listen",
                        Some(&icons::PLAY),
                        false,
                        p,
                        move |s: &mut AppState| s.play_book(&id_play, Some(start)),
                    )
                    .h(32.0)
                    .px(12.0),
                ),
        );

    if let Some(syn) = &note.synopsis {
        card = card.child(
            text(syn.clone())
                .font(ty::body())
                .color(p.secondary)
                .max_w(880.0)
                .wrap_anywhere(),
        );
    }

    if hidden {
        card = card.child(
            row().px(12.0).py(8.0).radius(8.0).fill(p.raised_bg).child(
                text("Turn on Show spoilers to read this summary")
                    .font(ty::caption())
                    .color(p.muted)
                    .wrap_anywhere(),
            ),
        );
    } else {
        if let Some(sum) = &note.summary {
            card = card.child(
                text(sum.clone())
                    .font(ty::body())
                    .color(p.primary)
                    .max_w(880.0)
                    .wrap_anywhere(),
            );
        }
        if !note.people.is_empty() || !note.terms.is_empty() {
            let mut tags = row().gap(8.0).flex_wrap();
            for person in &note.people {
                tags = tags.child(
                    el().px(8.0)
                        .py(4.0)
                        .radius(6.0)
                        .fill(p.raised_bg)
                        .border(1.0, p.hairline)
                        .child(text(person.clone()).font(ty::meta()).color(p.primary)),
                );
            }
            for term in &note.terms {
                tags = tags.child(
                    el().px(8.0)
                        .py(4.0)
                        .radius(6.0)
                        .fill(p.raised_bg)
                        .child(text(term.clone()).font(ty::meta()).color(p.muted)),
                );
            }
            card = card.child(tags);
        }
    }

    card
}

fn tracks_panel(book: &Book, s: &AppState, p: &Palette) -> El {
    let mut list = col()
        .w_full()
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline);
    let len = book.tracks.len();
    for (i, track) in book.tracks.iter().enumerate() {
        let is_cur =
            s.audio.active_book_id.as_deref() == Some(book.id.as_str()) && s.audio.track_index == i;
        let offset = book.track_start_offset(i);
        let id = book.id.clone();

        let mut r = row()
            .key(format!("track-row-{}", track.id))
            .w_full()
            .h(56.0)
            .px(16.0)
            .gap(12.0)
            .center_y()
            .fill(if is_cur {
                p.active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(p.hover_bg)
            .on_press(move |s: &mut AppState| s.play_book(&id, Some(offset)))
            .child(
                text(format!("{}", i + 1))
                    .font(ty::mono())
                    .color(if is_cur { p.accent } else { p.muted })
                    .w(24.0),
            )
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(2.0)
                    .child(
                        text(track.title.clone())
                            .font(ty::body_medium())
                            .color(p.primary)
                            .truncate(),
                    )
                    .child(
                        text(track.file_name.clone())
                            .font(ty::mono())
                            .color(p.muted)
                            .truncate(),
                    ),
            )
            .child(
                text(format_duration_human(track.duration_seconds.unwrap_or(0.0)))
                    .font(ty::mono())
                    .color(p.muted),
            );
        if i + 1 < len {
            r = r.border_sides([0.0, 0.0, 1.0, 0.0], p.hairline);
        }
        list = list.child(r);
    }
    list
}

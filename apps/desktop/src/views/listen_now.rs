use rune::{El, col, el, icon, row, text};

use crate::covers::cover_art;
use crate::icons;
use crate::models::{Book, format_duration_human, format_finished_at};
use crate::state::{AppState, Screen};
use crate::theme::{Palette, srgb, ty};
use crate::views::{chapter_progress_rail, primary_button, secondary_button};

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let gutter = super::page_gutter(width);
    let shelf = shelf_card_width(width - 2.0 * gutter);
    let mut in_progress: Vec<&Book> = s.books.iter().filter(|b| b.is_in_progress()).collect();
    in_progress.sort_by_key(|b| std::cmp::Reverse(b.progress_updated_ms()));

    let hero_book = s
        .active_book()
        .or_else(|| in_progress.first().copied())
        .or_else(|| s.books.first());

    let mut page = col()
        .key("listen-now-page")
        .w_full()
        .px(gutter)
        .pt(24.0)
        .gap(32.0);

    let header = row()
        .w_full()
        .justify_between()
        .center_y()
        .child(text("Listen Now").font(ty::page_title()).color(p.primary))
        .child(
            secondary_button(
                "ln-browse-all",
                format!("All {} titles", s.books.len()),
                Some(&icons::LIBRARY),
                false,
                p,
                |s: &mut AppState| s.navigate(Screen::Library),
            )
            .h(32.0)
            .px(12.0),
        );

    page = page.child(header);

    if let Some(book) = hero_book {
        page = page.child(hero_stage(s, book, p, width, gutter));
    } else {
        page = page.child(empty_library_card(s, p));
    }

    let others_in_progress: Vec<&Book> = in_progress
        .iter()
        .copied()
        .filter(|b| hero_book.is_none_or(|h| h.id != b.id))
        .collect();

    page = page.child(crate::reader::continue_shelf(s, p));
    if !s.prefs.reading.folded && !others_in_progress.is_empty() {
        page = page.child(book_shelf_section(
            "continue-shelf",
            "Continue listening",
            &others_in_progress,
            shelf,
            s,
            p,
        ));
    }

    let mut recent: Vec<&Book> = s.books.iter().collect();
    recent.sort_by(|a, b| b.added_at.cmp(&a.added_at));
    let recent_slice: Vec<&Book> = recent.into_iter().take(5).collect();
    if !recent_slice.is_empty() {
        page = page.child(book_shelf_section(
            "recent-shelf",
            "Recently added",
            &recent_slice,
            shelf,
            s,
            p,
        ));
    }

    if !s.finish_feed.entries.is_empty() {
        let now_ms = crate::api::now_unix_ms();
        let mut feed_cards = row().w_full().gap(12.0).flex_wrap();
        for ev in s.finish_feed.entries.iter().take(4) {
            let book_id = ev.book_id.clone();
            feed_cards = feed_cards.child(
                row()
                    .key(format!("feed-{}", ev.id))
                    .px(16.0)
                    .py(12.0)
                    .gap(12.0)
                    .center_y()
                    .radius(12.0)
                    .fill(p.card_bg)
                    .border(1.0, p.hairline)
                    .hover(p.raised_bg)
                    .focusable(true)
                    .on_press(move |s: &mut AppState| s.open_book(book_id.clone()))
                    .child(
                        el().size(28.0, 28.0)
                            .radius(6.0)
                            .fill(p.raised_bg)
                            .border(1.0, p.hairline)
                            .center()
                            .child(
                                text(
                                    ev.username
                                        .chars()
                                        .next()
                                        .unwrap_or('R')
                                        .to_ascii_uppercase()
                                        .to_string(),
                                )
                                .font(ty::meta())
                                .color(p.secondary),
                            ),
                    )
                    .child(
                        col()
                            .gap(2.0)
                            .child(
                                text(format!("{} finished {}", ev.username, ev.book_title))
                                    .font(ty::caption())
                                    .color(p.primary),
                            )
                            .child(
                                text(format_finished_at(&ev.finished_at, now_ms))
                                    .font(ty::meta())
                                    .color(p.muted),
                            ),
                    ),
            );
        }
        page = page.child(
            col()
                .w_full()
                .gap(12.0)
                .child(
                    text("Around the library")
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .children((s.finish_feed.unseen_count > 0).then(|| {
                    secondary_button(
                        "mark-seen",
                        format!("Mark {} as seen", s.finish_feed.unseen_count),
                        None,
                        false,
                        p,
                        |s| s.refresh_feed(true),
                    )
                }))
                .child(feed_cards),
        );
    }

    page
}

fn hero_stage(s: &AppState, book: &Book, p: &Palette, width: f32, gutter: f32) -> El {
    let cover_size = (width * 0.23).clamp(120.0, 260.0);
    let is_active = s.audio.active_book_id.as_deref() == Some(book.id.as_str());
    let is_playing = is_active && s.audio.is_playing();
    let pos = if is_active {
        s.audio.book_position
    } else {
        book.position_seconds()
    };
    let total = book.total_duration().max(1.0);
    let frac = (pos / total).clamp(0.0, 1.0) as f32;
    let remaining = (total - pos).max(0.0);
    let chapter_title = book
        .chapter_at(pos)
        .map(|c| c.title.clone())
        .unwrap_or_else(|| "Beginning".to_owned());

    let book_id_play = book.id.clone();
    let book_id_open = book.id.clone();
    let book_id_cover = book.id.clone();

    let mut meta_parts = Vec::new();
    if let Some(series) = book.series_label() {
        meta_parts.push(series);
    }
    if let Some(narrator) = &book.narrator {
        meta_parts.push(format!("Read by {narrator}"));
    }
    if book.sync_file.is_some() {
        meta_parts.push("Read-along sync".to_owned());
    }

    let progress_block = col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(12.0)
                .child(
                    text(chapter_title)
                        .font(ty::caption())
                        .color(p.secondary)
                        .truncate()
                        .min_w(0.0)
                        .shrink()
                        .grow(1.0),
                )
                .child(
                    text(format!(
                        "{} left · {}%",
                        format_duration_human(remaining),
                        (frac * 100.0).round() as u32
                    ))
                    .font(ty::mono())
                    .color(p.muted),
                ),
        )
        .child(chapter_progress_rail(book, pos, p, 6.0));

    let play_label = if is_playing {
        "Pause"
    } else if pos > 5.0 {
        "Resume"
    } else {
        "Listen"
    };

    row()
        .key("hero-stage")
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
            el().key("hero-cover")
                .radius(8.0)
                .shadow(8.0, 20.0, p.shadow_float)
                .focusable(true)
                .on_press(move |s: &mut AppState| s.open_book(book_id_cover.clone()))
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
                                .font(ty::hero_title())
                                .color(p.primary)
                                .wrap_anywhere()
                                .max_lines(2),
                        )
                        .child(
                            text(if meta_parts.is_empty() {
                                book.display_author().to_owned()
                            } else {
                                format!("{} · {}", book.display_author(), meta_parts.join(" · "))
                            })
                            .font(ty::caption())
                            .color(p.muted)
                            .truncate(),
                        ),
                )
                .child(
                    text(
                        book.display_description()
                            .unwrap_or("Ready to stream from your OperaLibre server")
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                    .font(ty::body())
                    .color(p.secondary)
                    .wrap_anywhere()
                    .max_w(880.0)
                    .max_lines(2),
                )
                .child(progress_block)
                .child(
                    row()
                        .pt(4.0)
                        .gap(8.0)
                        .center_y()
                        .child(primary_button(
                            "hero-play",
                            play_label,
                            Some(if is_playing {
                                &icons::PAUSE
                            } else {
                                &icons::PLAY
                            }),
                            p,
                            move |s: &mut AppState| s.play_book(&book_id_play, None),
                        ))
                        .child(secondary_button(
                            "hero-open-folio",
                            "Open book",
                            Some(&icons::BOOK_OPEN),
                            false,
                            p,
                            move |s: &mut AppState| s.open_book(book_id_open.clone()),
                        )),
                ),
        )
}

/// Clean book card: nested radii (16 outer - 8 pad = 8 inner cover), no floating circle covering
/// the book jacket's author typography.
pub fn shelf_card_width(available: f32) -> f32 {
    let columns = ((available + 16.0) / 200.0).round().max(1.0);
    ((available + 16.0) / columns - 16.0).floor()
}

pub fn book_card(book: &Book, s: &AppState, p: &Palette, width: f32) -> El {
    let id_open = book.id.clone();
    let frac = book.progress_fraction();
    let is_active = s.audio.active_book_id.as_deref() == Some(book.id.as_str());

    let cover_size = width - 16.0;
    let mut cover_wrap = el()
        .size(cover_size, cover_size)
        .radius(8.0)
        .shadow(4.0, 12.0, p.shadow_card)
        .child(cover_art(book, &s.covers, cover_size, 8.0));

    if book.is_finished() {
        cover_wrap = cover_wrap.child(
            row()
                .pin(None, Some(8.0), Some(8.0), None)
                .px(6.0)
                .py(2.0)
                .gap(4.0)
                .center_y()
                .radius(6.0)
                .fill(srgb(18, 14, 11, 0.80))
                .child(icon(&icons::CHECK, 12.0).color(srgb(242, 234, 220, 1.0)))
                .child(
                    text("Done")
                        .font(ty::meta())
                        .color(srgb(242, 234, 220, 1.0)),
                ),
        );
    }

    let footer_meta = if book.is_finished() {
        "Finished".to_owned()
    } else if book.is_in_progress() {
        format!(
            "{}% · {} left",
            (frac * 100.0).round() as u32,
            format_duration_human(book.remaining_seconds())
        )
    } else {
        format_duration_human(book.total_duration())
    };

    let mut card = col()
        .key(format!("book-card-{}", book.id))
        .role("button")
        .label(book.title.clone())
        .w(width)
        .padding(8.0)
        .gap(8.0)
        .radius(16.0)
        .continuous_corners()
        .fill(if is_active { p.raised_bg } else { p.card_bg })
        .border(
            1.0,
            if is_active {
                p.hairline_strong
            } else {
                p.hairline
            },
        )
        .hover(p.raised_bg)
        .focusable(true)
        .on_press(move |s: &mut AppState| s.open_book(id_open.clone()))
        .child(cover_wrap)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .px(4.0)
                .pb(4.0)
                .child(
                    text(book.title.clone())
                        .font(ty::body_medium())
                        .color(p.primary)
                        .truncate(),
                )
                .child(
                    text(book.display_author().to_owned())
                        .font(ty::caption())
                        .color(p.secondary)
                        .truncate(),
                )
                .child(text(footer_meta).font(ty::mono()).color(if is_active {
                    p.accent
                } else {
                    p.muted
                })),
        );

    if frac > 0.0 && !book.is_finished() {
        card = card.child(
            el().w_full().px(4.0).pb(4.0).child(
                el().w_full()
                    .h(3.0)
                    .radius(1.5)
                    .fill(p.rail_bg)
                    .clip_rounded(1.5)
                    .child(el().w_frac(frac.max(0.03)).h_full().fill(p.rail_fill)),
            ),
        );
    }

    card
}

fn book_shelf_section(
    key: &'static str,
    title: &'static str,
    books: &[&Book],
    card_width: f32,
    s: &AppState,
    p: &Palette,
) -> El {
    let mut grid = row().w_full().gap(16.0).flex_wrap();
    for book in books {
        let card = book_card(book, s, p, card_width);
        let id = book.id.clone();
        grid = grid.child(if key == "continue-shelf" {
            card.key(format!("continue-{id}"))
                .on_press(move |s: &mut AppState| s.continue_book(&id))
        } else {
            card
        });
    }
    col()
        .key(key)
        .w_full()
        .gap(16.0)
        .child(text(title).font(ty::section_title()).color(p.primary))
        .child(grid)
}

fn empty_library_card(s: &AppState, p: &Palette) -> El {
    col()
        .w_full()
        .padding(32.0)
        .gap(12.0)
        .center()
        .radius(16.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(icon(&icons::LIBRARY, 16.0).color(p.muted))
        .child(
            text(if s.library_loading {
                "Loading audiobooks"
            } else {
                "No audiobooks found"
            })
            .font(ty::section_title())
            .color(p.primary),
        )
        .child(
            text("Point your OperaLibre server at an audiobook folder or rescan the library")
                .font(ty::body())
                .color(p.secondary),
        )
        .child(secondary_button(
            "empty-refresh",
            "Refresh library",
            Some(&icons::REFRESH),
            false,
            p,
            |s: &mut AppState| s.refresh_library(),
        ))
}

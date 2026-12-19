use std::collections::BTreeMap;

use rune::{El, col, el, row, text};

use crate::models::{Book, format_duration_human};
use crate::state::AppState;
use crate::theme::{Palette, ty};
use crate::views::listen_now::{book_card, shelf_card_width};

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let gutter = super::page_gutter(width);
    let card_width = shelf_card_width(width - 2.0 * gutter - 40.0);
    let mut by_series: BTreeMap<String, Vec<&Book>> = BTreeMap::new();
    let mut by_genre: BTreeMap<String, Vec<&Book>> = BTreeMap::new();

    for book in &s.books {
        if let Some(series) = book.series_name() {
            by_series.entry(series.to_owned()).or_default().push(book);
        }
        for genre in &book.genres {
            if !genre.trim().is_empty() {
                by_genre
                    .entry(genre.trim().to_owned())
                    .or_default()
                    .push(book);
            }
        }
    }

    let mut page = col()
        .key("series-page")
        .w_full()
        .px(gutter)
        .pt(24.0)
        .gap(32.0)
        .child(
            text("Series & genres")
                .font(ty::page_title())
                .color(p.primary),
        );

    if by_series.is_empty() && by_genre.is_empty() {
        return page.child(
            col()
                .w_full()
                .padding(32.0)
                .center()
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(
                    text("No series or genre metadata found")
                        .font(ty::section_title())
                        .color(p.primary),
                ),
        );
    }

    if !by_series.is_empty() {
        let mut series_section = col()
            .w_full()
            .gap(16.0)
            .child(text("Series").font(ty::section_title()).color(p.primary));

        for (series_name, mut books) in by_series {
            books.sort_by(|a, b| {
                let pa = a
                    .metadata
                    .series_position
                    .as_deref()
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(999.0);
                let pb = b
                    .metadata
                    .series_position
                    .as_deref()
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(999.0);
                pa.partial_cmp(&pb)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.title.cmp(&b.title))
            });
            let total_dur: f64 = books.iter().map(|b| b.total_duration()).sum();
            let done_count = books.iter().filter(|b| b.is_finished()).count();

            let mut row_cards = row().w_full().gap(16.0).flex_wrap();
            for book in &books {
                row_cards = row_cards.child(book_card(book, s, p, card_width));
            }

            series_section = series_section.child(
                col()
                    .key(format!("series-{series_name}"))
                    .w_full()
                    .padding(20.0)
                    .gap(16.0)
                    .radius(16.0)
                    .fill(p.card_bg)
                    .border(1.0, p.hairline)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .gap(8.0)
                            .flex_wrap()
                            .child(
                                text(series_name.clone())
                                    .font(ty::section_title())
                                    .color(p.primary),
                            )
                            .child(
                                text(format!(
                                    "{} titles · {} · {} finished",
                                    books.len(),
                                    format_duration_human(total_dur),
                                    done_count
                                ))
                                .font(ty::mono())
                                .color(p.muted),
                            ),
                    )
                    .child(row_cards),
            );
        }
        page = page.child(series_section);
    }

    if !by_genre.is_empty() {
        let mut tags = row().w_full().gap(8.0).flex_wrap();
        for (genre, books) in &by_genre {
            let active = s.selected_series.as_deref() == Some(genre.as_str());
            let g_clone = genre.clone();
            tags = tags.child(
                row()
                    .key(format!("genre-pill-{genre}"))
                    .role("button")
                    .label(genre.clone())
                    .h(32.0)
                    .px(12.0)
                    .gap(8.0)
                    .center_y()
                    .radius(8.0)
                    .fill(if active { p.active_bg } else { p.card_bg })
                    .border(
                        1.0,
                        if active {
                            p.hairline_strong
                        } else {
                            p.hairline
                        },
                    )
                    .hover(p.raised_bg)
                    .focusable(true)
                    .on_press(move |s: &mut AppState| {
                        if s.selected_series.as_deref() == Some(g_clone.as_str()) {
                            s.selected_series = None;
                        } else {
                            s.selected_series = Some(g_clone.clone());
                        }
                    })
                    .child(
                        text(genre.clone())
                            .font(if active {
                                ty::body_medium()
                            } else {
                                ty::caption()
                            })
                            .color(if active { p.primary } else { p.secondary }),
                    )
                    .child(
                        text(books.len().to_string())
                            .font(ty::mono())
                            .color(p.muted),
                    ),
            );
        }

        let mut genre_block = col()
            .w_full()
            .gap(16.0)
            .child(text("Genres").font(ty::section_title()).color(p.primary))
            .child(tags);

        if let Some(selected) = &s.selected_series
            && let Some(books) = by_genre.get(selected)
        {
            let mut shelf = row().w_full().gap(16.0).flex_wrap();
            for book in books {
                shelf = shelf.child(book_card(book, s, p, card_width));
            }
            genre_block = genre_block.child(el().h(4.0)).child(shelf);
        }

        page = page.child(genre_block);
    }

    page
}

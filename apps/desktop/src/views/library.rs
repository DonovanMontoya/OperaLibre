use rune::{Color, El, col, el, icon, row, text, text_input};

use crate::covers::cover_art;
use crate::icons;
use crate::models::{Book, format_duration_human};
use crate::state::{AppState, LibraryFilter, LibrarySort};
use crate::theme::{Palette, ty};
use crate::views::listen_now::{book_card, shelf_card_width};

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let gutter = super::page_gutter(width);
    let query = s.search_input.text.trim().to_ascii_lowercase();

    let mut filtered: Vec<&Book> = s
        .books
        .iter()
        .filter(|b| {
            let filter_ok = match s.filter {
                LibraryFilter::All => true,
                LibraryFilter::InProgress => b.is_in_progress(),
                LibraryFilter::Unstarted => !b.is_in_progress() && !b.is_finished(),
                LibraryFilter::Finished => b.is_finished(),
                LibraryFilter::ReadAlong => b.sync_file.is_some() || b.reading_file.is_some(),
                LibraryFilter::Downloaded => s.offline.is_downloaded(&b.id),
            };
            if !filter_ok {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            b.title.to_ascii_lowercase().contains(&query)
                || b.display_author().to_ascii_lowercase().contains(&query)
                || b.narrator
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&query))
                || b.series_name()
                    .is_some_and(|sr| sr.to_ascii_lowercase().contains(&query))
                || b.genres
                    .iter()
                    .any(|g| g.to_ascii_lowercase().contains(&query))
        })
        .collect();

    match s.sort {
        LibrarySort::Recent => filtered.sort_by(|a, b| {
            let ta = a.progress.as_ref().map_or("", |pr| pr.updated_at.as_str());
            let tb = b.progress.as_ref().map_or("", |pr| pr.updated_at.as_str());
            tb.cmp(ta).then_with(|| a.title.cmp(&b.title))
        }),
        LibrarySort::Title => filtered.sort_by_key(|a| a.title.to_lowercase()),
        LibrarySort::Author => filtered.sort_by(|a, b| {
            a.display_author()
                .to_lowercase()
                .cmp(&b.display_author().to_lowercase())
                .then_with(|| a.title.cmp(&b.title))
        }),
        LibrarySort::Added => filtered.sort_by(|a, b| b.added_at.cmp(&a.added_at)),
        LibrarySort::Duration => filtered.sort_by(|a, b| {
            b.total_duration()
                .partial_cmp(&a.total_duration())
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
    }

    let search_bar = row()
        .w((width * 0.34).clamp(180.0, 320.0))
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(p.input_bg)
        .border(1.0, p.hairline_strong)
        .child(icon(&icons::SEARCH, 16.0).color(p.muted))
        .child(
            text_input(&s.search_input, ty::body())
                .key("library-search")
                .label("Search")
                .placeholder("Search", p.muted)
                .color(p.primary)
                .grow(1.0)
                .on_edit(|s: &mut AppState| &mut s.search_input),
        );

    let view_toggle = row()
        .padding(4.0)
        .gap(4.0)
        .radius(8.0)
        .fill(p.raised_bg)
        .border(1.0, p.hairline)
        .child(
            el().key("view-grid")
                .role("button")
                .label("Grid view")
                .size(28.0, 28.0)
                .radius(6.0)
                .center()
                .fill(if s.grid_view {
                    p.card_bg
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut AppState| {
                    s.grid_view = true;
                    s.persist_prefs();
                })
                .child(icon(&icons::GRID, 16.0).color(if s.grid_view {
                    p.primary
                } else {
                    p.muted
                })),
        )
        .child(
            el().key("view-list")
                .role("button")
                .label("List view")
                .size(28.0, 28.0)
                .radius(6.0)
                .center()
                .fill(if !s.grid_view {
                    p.card_bg
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut AppState| {
                    s.grid_view = false;
                    s.persist_prefs();
                })
                .child(icon(&icons::LIST, 16.0).color(if !s.grid_view {
                    p.primary
                } else {
                    p.muted
                })),
        );

    let filter_bar = row()
        .gap(4.0)
        .flex_wrap()
        .child(filter_tab("f-all", "All", LibraryFilter::All, s.filter, p))
        .child(filter_tab(
            "f-progress",
            "In progress",
            LibraryFilter::InProgress,
            s.filter,
            p,
        ))
        .child(filter_tab(
            "f-unstarted",
            "Unstarted",
            LibraryFilter::Unstarted,
            s.filter,
            p,
        ))
        .child(filter_tab(
            "f-finished",
            "Finished",
            LibraryFilter::Finished,
            s.filter,
            p,
        ))
        .child(filter_tab(
            "f-readalong",
            "Read-along",
            LibraryFilter::ReadAlong,
            s.filter,
            p,
        ))
        .child(filter_tab(
            "f-downloaded",
            "Downloaded",
            LibraryFilter::Downloaded,
            s.filter,
            p,
        ));

    let sort_bar = row()
        .gap(4.0)
        .center_y()
        .child(text("Sort").font(ty::caption()).color(p.muted).mr(4.0))
        .child(sort_tab(
            "s-recent",
            "Recent",
            LibrarySort::Recent,
            s.sort,
            p,
        ))
        .child(sort_tab("s-title", "Title", LibrarySort::Title, s.sort, p))
        .child(sort_tab(
            "s-author",
            "Author",
            LibrarySort::Author,
            s.sort,
            p,
        ))
        .child(sort_tab("s-added", "Added", LibrarySort::Added, s.sort, p))
        .child(sort_tab(
            "s-dur",
            "Length",
            LibrarySort::Duration,
            s.sort,
            p,
        ));

    let controls_top = row()
        .w_full()
        .flex_wrap()
        .justify_between()
        .center_y()
        .gap(16.0)
        .child(
            row()
                .gap(12.0)
                .items_end()
                .child(text("Library").font(ty::page_title()).color(p.primary))
                .child(
                    text(format!("{} of {}", filtered.len(), s.books.len()))
                        .font(ty::mono())
                        .color(p.muted)
                        .pb(4.0),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(search_bar)
                .child(view_toggle),
        );

    let controls_sub = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(12.0)
        .flex_wrap()
        .child(filter_bar)
        .child(sort_bar);

    let content = if filtered.is_empty() {
        col()
            .w_full()
            .padding(32.0)
            .center()
            .gap(8.0)
            .radius(12.0)
            .fill(p.card_bg)
            .border(1.0, p.hairline)
            .child(
                text("No matching audiobooks")
                    .font(ty::section_title())
                    .color(p.primary),
            )
            .child(
                text("Clear the search query or switch filters")
                    .font(ty::caption())
                    .color(p.muted),
            )
    } else if s.grid_view {
        let mut grid = row().w_full().gap(16.0).flex_wrap();
        let card_width = shelf_card_width(width - 2.0 * gutter);
        for book in filtered {
            grid = grid.child(book_card(book, s, p, card_width));
        }
        grid
    } else {
        let mut table = col()
            .w_full()
            .radius(12.0)
            .fill(p.card_bg)
            .border(1.0, p.hairline);
        let len = filtered.len();
        for (i, book) in filtered.into_iter().enumerate() {
            table = table.child(book_list_row(book, s, p, i + 1 < len));
        }
        table
    };

    col()
        .key("library-page")
        .w_full()
        .px(gutter)
        .pt(24.0)
        .gap(20.0)
        .child(controls_top)
        .child(controls_sub)
        .child(content)
}

fn filter_tab(
    key: &'static str,
    label: &'static str,
    target: LibraryFilter,
    current: LibraryFilter,
    p: &Palette,
) -> El {
    let active = target == current;
    el().key(key)
        .role("button")
        .label(label)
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
        .on_press(move |s: &mut AppState| s.filter = target)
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

fn sort_tab(
    key: &'static str,
    label: &'static str,
    target: LibrarySort,
    current: LibrarySort,
    p: &Palette,
) -> El {
    let active = target == current;
    el().key(key)
        .role("button")
        .label(format!("Sort by {label}"))
        .h(28.0)
        .px(8.0)
        .center()
        .radius(6.0)
        .fill(if active {
            p.raised_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(p.hover_bg)
        .focusable(true)
        .on_press(move |s: &mut AppState| s.sort = target)
        .child(
            text(label)
                .font(ty::caption())
                .color(if active { p.primary } else { p.muted }),
        )
}

fn book_list_row(book: &Book, s: &AppState, p: &Palette, divider: bool) -> El {
    let id_open = book.id.clone();
    let id_play = book.id.clone();
    let frac = book.progress_fraction();
    let is_active = s.audio.active_book_id.as_deref() == Some(book.id.as_str());
    let is_playing = is_active && s.audio.is_playing();

    let mut r = row()
        .key(format!("list-row-{}", book.id))
        .w_full()
        .h(64.0)
        .px(16.0)
        .gap(16.0)
        .center_y()
        .fill(if is_active {
            p.active_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(p.hover_bg)
        .focusable(true)
        .on_press(move |s: &mut AppState| s.open_book(id_open.clone()))
        .child(cover_art(book, &s.covers, 40.0, 6.0))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(book.title.clone())
                        .font(ty::body_medium())
                        .color(p.primary)
                        .truncate(),
                )
                .child(
                    text(match &book.narrator {
                        Some(n) => format!("{} · {n}", book.display_author()),
                        None => book.display_author().to_owned(),
                    })
                    .font(ty::caption())
                    .color(p.muted)
                    .truncate(),
                ),
        )
        .child(
            col()
                .w(104.0)
                .gap(4.0)
                .child(
                    text(if book.is_finished() {
                        "Finished".to_owned()
                    } else if book.is_in_progress() {
                        format!("{}%", (frac * 100.0).round() as u32)
                    } else {
                        "Unstarted".to_owned()
                    })
                    .font(ty::mono())
                    .color(if book.is_finished() {
                        p.positive
                    } else if is_active {
                        p.accent
                    } else {
                        p.muted
                    }),
                )
                .child(
                    el().w_full()
                        .h(3.0)
                        .radius(1.5)
                        .fill(p.rail_bg)
                        .child(el().w_frac(frac).h_full().fill(p.rail_fill)),
                ),
        )
        .child(
            text(format_duration_human(book.total_duration()))
                .font(ty::mono())
                .color(p.muted)
                .w(64.0),
        )
        .child(
            el().key(format!("list-play-{}", book.id))
                .role("button")
                .label(format!("Play {}", book.title))
                .size(32.0, 32.0)
                .radius(8.0)
                .fill(p.raised_bg)
                .border(1.0, p.hairline)
                .hover(p.hover_bg)
                .center()
                .on_press(move |s: &mut AppState| s.play_book(&id_play, None))
                .child(
                    icon(
                        if is_playing {
                            &icons::PAUSE
                        } else {
                            &icons::PLAY
                        },
                        16.0,
                    )
                    .color(p.primary),
                ),
        );

    if divider {
        r = r.border_sides([0.0, 0.0, 1.0, 0.0], p.hairline);
    }
    r
}

use rune::{Color, El, col, el, icon, row, text, text_input};

use crate::covers::cover_art;
use crate::icons;
use crate::models::{Book, format_duration_human};
use crate::state::{AppState, LibraryFilter, LibrarySort};
use crate::theme::{Palette, ty};
use crate::views::listen_now::{book_card, shelf_card_width};

use crate::{reader::Shelf, views::secondary_button};
fn base_filter(s: &AppState, b: &Book) -> bool {
    match s.filter {
        LibraryFilter::All => true,
        LibraryFilter::InProgress => b.is_in_progress(),
        LibraryFilter::Unstarted => !b.is_in_progress() && !b.is_finished(),
        LibraryFilter::Finished => b.is_finished(),
        LibraryFilter::ReadAlong => b.sync_file.is_some() || b.reading_file.is_some(),
        LibraryFilter::Downloaded => s.offline.is_downloaded(&b.id),
    }
}
pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let gutter = super::page_gutter(width);
    let query = s.search_input.text.trim().to_lowercase();

    let mut filtered: Vec<&Book> = s
        .books
        .iter()
        .filter(|b| {
            base_filter(s, b)
                && matches(
                    b,
                    &query,
                    &s.prefs.reading.shelf,
                    s.offline.is_downloaded(&b.id),
                    None,
                )
        })
        .collect();
    match s.sort {
        LibrarySort::Recent => filtered.sort_by(|a, b| {
            b.progress_updated_ms()
                .cmp(&a.progress_updated_ms())
                .then_with(|| a.title.cmp(&b.title))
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

    let shelf = &s.prefs.reading.shelf;
    if !shelf.group.is_empty() {
        filtered.sort_by_cached_key(|b| {
            let (label, pos) = group_label(b, shelf);
            let number = pos
                .and_then(|p| p.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(f64::MAX);
            let within = if shelf.group == "Progress" {
                -f64::from(b.progress_fraction())
            } else {
                number
            };
            (label.trim().to_lowercase(), (within * 10000.) as i64)
        });
    }
    if shelf.reverse {
        filtered.reverse();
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
                    s.prefs.reading.shelf.compact = false;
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
                .child(view_toggle)
                .child(secondary_button(
                    "shelf-menu",
                    "Filters & views",
                    None,
                    s.shelf_open,
                    p,
                    |s| s.shelf_open = !s.shelf_open,
                )),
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
    } else {
        let mut rows = col().w_full().gap(12.);
        let mut groups = filtered.chunk_by(|a, b| {
            group_label(a, shelf).0.trim().to_lowercase()
                == group_label(b, shelf).0.trim().to_lowercase()
        });
        for group in &mut groups {
            if !shelf.group.is_empty() {
                let title = group_label(group[0], shelf).0;
                let key = format!("{}-{}", shelf.group, title.trim().to_lowercase());
                let closed = shelf.folded.contains(&key);
                rows = rows.child(secondary_button(
                    format!("fold-{key}"),
                    format!(
                        "{}  {title}  ·  {}",
                        if closed { "▸" } else { "▾" },
                        group.len()
                    ),
                    None,
                    false,
                    p,
                    move |s| {
                        toggle(&mut s.prefs.reading.shelf.folded, &key);
                        s.persist_prefs()
                    },
                ));
                if closed {
                    continue;
                }
            }
            let filtered = group.iter().copied();
            let block = if s.grid_view {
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
                for (i, book) in filtered.enumerate() {
                    table = table.child(book_list_row(book, s, p, i + 1 < len));
                }
                table
            };
            rows = rows.child(block);
        }
        rows
    };

    col()
        .key("library-page")
        .w_full()
        .px(gutter)
        .pt(24.0)
        .gap(20.0)
        .child(controls_top)
        .child(controls_sub)
        .children(s.shelf_open.then(|| shelf_menu(s, p, &query)))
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
        .h(if s.prefs.reading.shelf.compact {
            44.
        } else {
            64.
        })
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
        .child(cover_art(
            book,
            &s.covers,
            if s.prefs.reading.shelf.compact {
                28.
            } else {
                40.
            },
            6.0,
        ))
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

fn facets(book: &Book, tags: bool) -> std::collections::BTreeMap<String, &str> {
    let names = book
        .tags
        .iter()
        .map(|t| t.name.as_str())
        .filter(|_| tags)
        .chain(book.genres.iter().map(String::as_str).filter(|_| !tags));
    names
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| (n.to_lowercase(), n))
        .collect()
}

fn matches(book: &Book, query: &str, shelf: &Shelf, downloaded: bool, skip: Option<bool>) -> bool {
    if shelf.downloaded && !downloaded {
        return false;
    }
    if !shelf.reading.is_empty() {
        let Some(file) = &book.reading_file else {
            return false;
        };
        let follow = file.extension.eq_ignore_ascii_case("epub") && book.sync_file.is_some();
        if follow != (shelf.reading == "Follow Along") {
            return false;
        }
    }
    for (tags, selected) in [(true, &shelf.tags), (false, &shelf.genres)] {
        if skip != Some(tags) && !selected.is_empty() {
            let options = facets(book, tags);
            if !selected.iter().any(|key| options.contains_key(key)) {
                return false;
            }
        }
    }
    if query.is_empty() {
        return true;
    }
    let fields = [
        &book.title,
        book.display_author(),
        book.narrator.as_deref().unwrap_or_default(),
        book.series_name().unwrap_or_default(),
    ]
    .into_iter()
    .chain(book.tags.iter().map(|t| t.name.as_str()))
    .chain(book.genres.iter().map(String::as_str))
    .map(str::to_lowercase)
    .collect::<Vec<_>>();
    query
        .split_whitespace()
        .all(|word| fields.iter().any(|f| f.contains(word)))
}

fn toggle(values: &mut Vec<String>, name: &str) {
    if let Some(index) = values.iter().position(|n| n == name) {
        values.remove(index);
    } else {
        values.push(name.to_owned());
    }
}
fn group_label<'a>(book: &'a Book, shelf: &Shelf) -> (&'a str, Option<&'a str>) {
    match shelf.group.as_str() {
        "Author" => (book.display_author(), None),
        "Series" => (
            book.series_name().unwrap_or("No series"),
            book.metadata.series_position.as_deref(),
        ),
        "Genre" => (
            book.genres
                .iter()
                .find(|g| shelf.genres.contains(&g.trim().to_lowercase()))
                .or(book.genres.first())
                .map_or("No genre", String::as_str),
            None,
        ),
        "Tag" => shelf
            .tags
            .iter()
            .find_map(|t| {
                book.tags
                    .iter()
                    .find(|tag| tag.name.trim().to_lowercase() == *t)
            })
            .or(book.tags.first())
            .map_or(("No tag", None), |t| (&t.name, t.position.as_deref())),
        "Progress" => (
            if book.is_finished() {
                "Finished"
            } else if book.is_in_progress() {
                "In progress"
            } else {
                "Unstarted"
            },
            None,
        ),
        _ => ("", None),
    }
}
fn shelf_menu(s: &AppState, p: &Palette, query: &str) -> El {
    let shelf = &s.prefs.reading.shelf;
    let mut menu = col()
        .w_full()
        .gap(10.)
        .padding(12.)
        .radius(12.)
        .fill(p.card_bg);
    let mut groups = row()
        .w_full()
        .gap(6.)
        .center_y()
        .flex_wrap()
        .child(text("Group by").font(ty::caption()).color(p.muted));
    for name in ["", "Author", "Series", "Genre", "Tag", "Progress"] {
        groups = groups.child(secondary_button(
            format!("group-{name}"),
            if name.is_empty() { "None" } else { name },
            None,
            shelf.group == name,
            p,
            move |s| {
                s.prefs.reading.shelf.group = name.into();
                s.persist_prefs()
            },
        ));
    }
    menu = menu.child(groups);
    let mut format = row().w_full().gap(6.).flex_wrap().child(secondary_button(
        "shelf-device",
        "On device",
        None,
        shelf.downloaded,
        p,
        |s| {
            s.prefs.reading.shelf.downloaded = !s.prefs.reading.shelf.downloaded;
            s.persist_prefs()
        },
    ));
    for label in ["Ebook only", "Follow Along"] {
        format = format.child(secondary_button(
            format!("shelf-{label}"),
            label,
            None,
            shelf.reading == label,
            p,
            move |s| {
                let field = &mut s.prefs.reading.shelf.reading;
                *field = if *field == label {
                    String::new()
                } else {
                    label.into()
                };
                s.persist_prefs()
            },
        ));
    }
    menu = menu.child(
        format
            .child(secondary_button(
                "shelf-reverse",
                "Reverse",
                None,
                shelf.reverse,
                p,
                |s| {
                    s.prefs.reading.shelf.reverse = !s.prefs.reading.shelf.reverse;
                    s.persist_prefs()
                },
            ))
            .child(secondary_button(
                "shelf-compact",
                "Compact",
                None,
                shelf.compact && !s.grid_view,
                p,
                |s| {
                    s.grid_view = false;
                    s.prefs.reading.shelf.compact = true;
                    s.persist_prefs()
                },
            ))
            .child(secondary_button(
                "shelf-expand",
                "Expand groups",
                None,
                false,
                p,
                |s| {
                    s.prefs.reading.shelf.folded.clear();
                    s.persist_prefs()
                },
            )),
    );
    for (tags, selected) in [(true, &shelf.tags), (false, &shelf.genres)] {
        let mut names = std::collections::BTreeMap::new();
        let mut counts = std::collections::BTreeMap::new();
        for book in &s.books {
            let allowed = base_filter(s, book)
                && matches(
                    book,
                    query,
                    shelf,
                    s.offline.is_downloaded(&book.id),
                    Some(tags),
                );
            for (key, value) in facets(book, tags) {
                if allowed {
                    *counts.entry(key.clone()).or_insert(0) += 1;
                }
                names.entry(key).or_insert(value);
            }
        }
        if names.is_empty() {
            continue;
        }
        let mut chips = row().gap(6.).w_full().center_y().flex_wrap().child(
            text(if tags { "Tags" } else { "Genres" })
                .font(ty::caption())
                .color(p.muted),
        );
        let mut names = names.into_iter().collect::<Vec<_>>();
        names.sort_by_key(|(key, _)| std::cmp::Reverse(counts.get(key).copied().unwrap_or(0)));
        for (key, name) in names {
            let count = counts.get(&key).copied().unwrap_or(0);
            chips = chips.child(
                secondary_button(
                    format!("facet-{tags}-{key}"),
                    format!("{name} · {count}"),
                    None,
                    selected.contains(&key),
                    p,
                    move |s| {
                        let sh = &mut s.prefs.reading.shelf;
                        toggle(if tags { &mut sh.tags } else { &mut sh.genres }, &key);
                        s.persist_prefs()
                    },
                )
                .h(28.),
            );
        }
        menu = menu.child(chips);
    }
    let mut actions = row()
        .gap(8.)
        .w_full()
        .flex_wrap()
        .child(secondary_button(
            "clear-shelf",
            "Clear filters",
            None,
            false,
            p,
            |s| {
                s.search_input = rune::TextEdit::new("");
                s.filter = LibraryFilter::All;
                s.prefs.reading.shelf = Shelf::default();
                s.persist_prefs()
            },
        ))
        .child(secondary_button(
            "save-shelf",
            "Save view",
            None,
            false,
            p,
            |s| {
                let view = Shelf {
                    query: s.search_input.text.clone(),
                    saved_filter: Some(s.filter),
                    saved_sort: Some(s.sort),
                    saved_grid: s.grid_view,
                    ..s.prefs.reading.shelf.clone()
                };
                if !s.prefs.reading.saved.contains(&view) {
                    s.prefs.reading.saved.push(view);
                    s.persist_prefs();
                }
            },
        ));
    for (i, view) in s.prefs.reading.saved.iter().enumerate() {
        let name = [
            view.query.as_str(),
            view.group.as_str(),
            view.reading.as_str(),
            view.genres.first().map_or("", String::as_str),
            view.tags.first().map_or("", String::as_str),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Shelf");
        actions = actions
            .child(secondary_button(
                format!("view-{i}"),
                format!("{} · {name}", i + 1),
                None,
                false,
                p,
                move |s| {
                    let Some(view) = s.prefs.reading.saved.get(i).cloned() else {
                        return;
                    };
                    s.filter = view.saved_filter.unwrap_or(LibraryFilter::All);
                    s.sort = view.saved_sort.unwrap_or(LibrarySort::Recent);
                    s.grid_view = view.saved_grid;
                    s.search_input = rune::TextEdit::new(view.query.clone());
                    s.prefs.reading.shelf = view;
                    s.persist_prefs()
                },
            ))
            .child(secondary_button(
                format!("remove-view-{i}"),
                "×",
                None,
                false,
                p,
                move |s| {
                    if i < s.prefs.reading.saved.len() {
                        s.prefs.reading.saved.remove(i);
                        s.persist_prefs()
                    }
                },
            ));
    }
    menu.child(actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combined_facets_saved_views_and_group_folding() {
        let mut s = AppState::default();
        s.enter_demo_mode();
        let mut book = s.books[0].clone();
        book.title = "Seven".into();
        book.genres = vec![" Drama ".into()];
        book.tags = vec![crate::models::BookTag {
            name: "Orbit".into(),
            position: Some("2".into()),
        }];
        let mut shelf = Shelf {
            genres: vec!["drama".into()],
            tags: vec!["orbit".into()],
            downloaded: true,
            group: "Tag".into(),
            ..Default::default()
        };
        assert!(matches(&book, "seven orbit", &shelf, true, None));
        assert!(!matches(&book, "", &shelf, false, None));
        assert_eq!(group_label(&book, &shelf), ("Orbit", Some("2")));
        toggle(&mut shelf.folded, "Tag-orbit");
        assert_eq!(shelf.folded.len(), 1);
        s.prefs.reading.saved.push(shelf.clone());
        let roundtrip: crate::reader::Preferences =
            serde_json::from_str(&serde_json::to_string(&s.prefs.reading).unwrap()).unwrap();
        assert_eq!(roundtrip.saved[0], shelf);
    }
}

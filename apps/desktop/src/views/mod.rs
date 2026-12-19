pub mod admin;
pub mod auth;
pub mod detail;
pub mod get_books;
pub mod library;
pub mod listen_now;
pub mod metadata_editor;
pub mod player_dock;
mod reader;
pub mod series;
pub mod settings;
pub mod stats;
mod updates;

use rune::{Color, Cx, El, Icon, ScrollSpec, col, el, icon, row, text};

use crate::icons;
use crate::models::Book;
use crate::state::{AppState, OpenPopover, Screen};
use crate::theme::{Palette, ty};

pub fn page_gutter(width: f32) -> f32 {
    (width * 0.028).clamp(16.0, 48.0).round()
}

pub fn root_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = match s.appearance {
        rune::ColorScheme::Dark => true,
        rune::ColorScheme::Light => false,
        rune::ColorScheme::System => cx.system_dark(),
    };
    let p = Palette::desktop(dark, &s.prefs);
    let inset = cx.titlebar_inset();
    let (width, height) = cx.window_size();

    if let Some(dialog) = crate::gifts::receive::incoming(s, &p) {
        return dialog;
    }
    if !s.is_authenticated() {
        let auth = auth::view(s, &p, height);
        return if s.show_updates {
            auth.child(updates::overlay(s, &p))
        } else {
            auth
        };
    }

    if s.window_modes.desk && s.active_book().is_some() && !s.show_updates {
        return player_dock::player_view(s, &p, width, height, true);
    }

    let mut body = row().key("app-shell").w_full().h_full().fill(p.stage_bg);

    let sidebar_width = if s.sidebar_open {
        (width * 0.19).clamp(176.0, 240.0)
    } else {
        0.0
    };
    let inspector_width = (width * 0.23).clamp(248.0, 320.0);
    let has_inspector = s.screen != Screen::Reader && s.inspector_open && s.audio.has_book();
    let inspector_overlay = has_inspector && width - sidebar_width - inspector_width < 740.0;
    let stage_width = width
        - sidebar_width
        - if has_inspector && !inspector_overlay {
            inspector_width
        } else {
            0.0
        };
    let compact_dock = stage_width < 820.0;

    if s.sidebar_open {
        body = body.child(sidebar(s, &p, inset, sidebar_width));
    }

    let top_bar = main_top_bar(s, &p, inset);
    let main_content = match &s.screen {
        Screen::ListenNow => listen_now::view(s, &p, stage_width),
        Screen::Library => library::view(s, &p, stage_width),
        Screen::Games => crate::games::view(s, &p, stage_width),
        Screen::Series => series::view(s, &p, stage_width),
        Screen::Stats => stats::view(s, &p, stage_width),
        Screen::GetBooks => get_books::view(s, &p, stage_width),
        Screen::BookDetail(id) => detail::view(s, &p, id, stage_width),
        Screen::Admin => admin::view(s, &p, stage_width),
        Screen::Settings => settings::view(s, &p, stage_width),
        Screen::Reader => reader::view(s, &p, stage_width),
    };

    let dock_reserve = if s.audio.has_book() && !compact_dock && s.screen != Screen::Reader {
        112.0
    } else {
        24.0
    };

    let scrollable_stage = col()
        .key(if s.screen == Screen::Reader {
            "reader-scroll"
        } else {
            "stage-scroll"
        })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .w_full()
                .pb(dock_reserve)
                .children(
                    (s.screen == Screen::Library)
                        .then(|| crate::sources::import_bar(s, &p))
                        .flatten(),
                )
                .children(stats::invitation(s, &p))
                .child(main_content),
        );

    let mut center_canvas = col()
        .key("center-canvas")
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .fill(p.stage_bg)
        .child(top_bar);
    if s.screen == Screen::Reader {
        center_canvas = center_canvas.child(reader::toolbar(s, &p, stage_width));
    }
    center_canvas = center_canvas.child(scrollable_stage);

    if s.audio.has_book() {
        center_canvas = center_canvas.child(player_dock::floating_dock(s, &p, compact_dock));
    }

    body = body.child(center_canvas);

    if has_inspector && !inspector_overlay {
        body = body.child(player_dock::chapters_inspector(
            s,
            &p,
            inset,
            inspector_width,
            false,
        ));
    }

    let mut root = el()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.stage_bg)
        .child(body);

    if inspector_overlay {
        root = root
            .child(
                el().key("chapters-scrim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(Color::BLACK.alpha(0.32))
                    .a11y_hidden(),
            )
            .child(player_dock::chapters_inspector(
                s,
                &p,
                inset,
                inspector_width,
                true,
            ));
    }

    if s.popover != OpenPopover::None {
        root = root
            .child(
                el().key("popover-scrim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .on_press(|s: &mut AppState| s.popover = OpenPopover::None)
                    .a11y_hidden(),
            )
            .child(player_dock::active_popover(
                s,
                &p,
                compact_dock,
                if has_inspector && !inspector_overlay {
                    inspector_width
                } else {
                    0.0
                },
            ));
    }

    if let Some(toast) = &s.toast {
        let indicator = if toast.is_error { p.negative } else { p.accent };
        root = root.child(
            row()
                .key("toast-banner")
                .pin(None, None, Some(24.0), Some(dock_reserve))
                .px(16.0)
                .py(12.0)
                .gap(8.0)
                .center_y()
                .radius(12.0)
                .fill(p.raised_bg)
                .border(1.0, p.hairline_strong)
                .shadow(4.0, 16.0, p.shadow_float)
                .child(el().size(6.0, 6.0).radius(3.0).fill(indicator))
                .child(
                    text(toast.message.clone())
                        .font(ty::caption())
                        .color(p.primary),
                ),
        );
    }

    if s.screen == Screen::Reader && s.reader.as_ref().is_some_and(|r| r.typography_open) {
        root = root
            .child(
                el().key("reader-type-scrim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .on_press(|s: &mut AppState| {
                        if let Some(r) = &mut s.reader {
                            r.typography_open = false;
                        }
                    })
                    .a11y_hidden(),
            )
            .child(reader::typography_popover(s, &p));
    }

    if s.admin.metadata_editor_open {
        root = root.child(metadata_editor::overlay(s, &p));
    }

    if s.admin.gift_modal_book_id.is_some() {
        root = root.child(crate::gifts::gift_modal(s, &p));
    }

    if s.show_updates {
        root = root.child(updates::overlay(s, &p));
    }

    root
}

fn sidebar(s: &AppState, p: &Palette, titlebar_inset: f32, width: f32) -> El {
    let top_pad = titlebar_inset.max(44.0);
    let in_progress_count = s.books.iter().filter(|b| b.is_in_progress()).count();
    let total_count = s.books.len();

    // Flat crest mark + wordmark in primary ink; no tinted tile or uppercase kicker.
    let brand_header = row()
        .key("sidebar-brand")
        .w_full()
        .h(top_pad + 12.0)
        .pt(top_pad - 12.0)
        .px(16.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .child(icon(&icons::CREST, 16.0).color(p.primary))
        .child(text("OperaLibre").font(ty::wordmark()).color(p.primary));

    let nav = col()
        .key("sidebar-nav")
        .w_full()
        .px(12.0)
        .pt(8.0)
        .gap(4.0)
        .child(nav_item(
            "nav-listen-now",
            "Listen Now",
            &icons::HEADPHONES,
            matches!(s.screen, Screen::ListenNow),
            (in_progress_count > 0).then(|| in_progress_count.to_string()),
            p,
            |s: &mut AppState| s.navigate(Screen::ListenNow),
        ))
        .child(nav_item(
            "nav-library",
            "Library",
            &icons::LIBRARY,
            matches!(s.screen, Screen::Library | Screen::BookDetail(_)),
            (total_count > 0).then(|| total_count.to_string()),
            p,
            |s: &mut AppState| s.navigate(Screen::Library),
        ))
        .child(nav_item(
            "nav-series",
            "Series & genres",
            &icons::LAYERS,
            matches!(s.screen, Screen::Series),
            None,
            p,
            |s: &mut AppState| s.navigate(Screen::Series),
        ))
        .children((!s.prefs.reading.hide_games).then(|| {
            nav_item(
                "nav-games",
                "Games",
                &icons::STATS,
                matches!(s.screen, Screen::Games),
                None,
                p,
                |s: &mut AppState| s.navigate(Screen::Games),
            )
        }))
        .child(nav_item(
            "nav-stats",
            "Listening log",
            &icons::STATS,
            matches!(s.screen, Screen::Stats),
            None,
            p,
            |s: &mut AppState| s.navigate(Screen::Stats),
        ))
        .children((!s.sources.active()).then(|| {
            nav_item(
                "nav-get-books",
                "Get books",
                &icons::DOWNLOAD,
                matches!(s.screen, Screen::GetBooks),
                None,
                p,
                |s: &mut AppState| s.navigate(Screen::GetBooks),
            )
        }));

    // Section label: 24px above, 8px below, sentence case.
    let mut reading_list = col().w_full().px(12.0).pt(24.0).gap(4.0).child(
        text("On the desk")
            .font(ty::meta())
            .color(p.muted)
            .pl(8.0)
            .pb(4.0),
    );

    let mut active_books: Vec<_> = s.books.iter().filter(|b| b.is_in_progress()).collect();
    active_books.sort_by_key(|b| std::cmp::Reverse(b.progress_updated_ms()));

    if active_books.is_empty() {
        reading_list = reading_list.child(
            text("No books in progress")
                .font(ty::caption())
                .color(p.muted)
                .pl(8.0),
        );
    } else {
        for book in active_books.into_iter().take(4) {
            let id = book.id.clone();
            let is_playing = s.audio.active_book_id.as_deref() == Some(book.id.as_str());
            let pct = (book.progress_fraction() * 100.0).round() as u32;
            reading_list = reading_list.child(
                row()
                    .key(format!("desk-{}", book.id))
                    .w_full()
                    .h(44.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(8.0)
                    .fill(if is_playing {
                        p.active_bg
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(
                        1.0,
                        if is_playing {
                            p.hairline
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .hover(if is_playing { p.active_bg } else { p.hover_bg })
                    .press(p.press_bg)
                    .focusable(true)
                    .on_press(move |s: &mut AppState| s.open_book(id.clone()))
                    .child(crate::covers::cover_art(book, &s.covers, 28.0, 4.0))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(
                                text(book.title.clone())
                                    .font(ty::caption())
                                    .color(if is_playing { p.primary } else { p.secondary })
                                    .truncate(),
                            )
                            .child(
                                text(format!("{pct}%"))
                                    .font(ty::mono())
                                    .color(if is_playing { p.accent } else { p.muted }),
                            ),
                    ),
            );
        }
    }

    let user_name = s
        .user
        .as_ref()
        .map_or("Reader", |u| u.username.as_str())
        .to_owned();
    let host_label = if s.demo_mode {
        "On-device demo".to_owned()
    } else {
        s.session
            .as_ref()
            .map(|sess| {
                sess.server_url
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .to_owned()
            })
            .unwrap_or_default()
    };

    let is_admin = s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner);
    let mut footer = col()
        .key("sidebar-footer")
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(4.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline);
    if is_admin {
        footer = footer.child(nav_item(
            "nav-admin",
            "Administration",
            &icons::SHIELD,
            matches!(s.screen, Screen::Admin),
            None,
            p,
            |s: &mut AppState| s.navigate(Screen::Admin),
        ));
    }
    footer = footer
        .child(nav_item(
            "nav-settings",
            "Settings",
            &icons::SLIDERS,
            matches!(s.screen, Screen::Settings),
            None,
            p,
            |s: &mut AppState| s.navigate(Screen::Settings),
        ))
        .child(
            row()
                .w_full()
                .px(8.0)
                .py(4.0)
                .gap(8.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(if s.demo_mode {
                    p.muted
                } else {
                    p.positive
                }))
                .child(
                    text(format!("{user_name} · {host_label}"))
                        .font(ty::mono())
                        .color(p.muted)
                        .truncate()
                        .grow(1.0),
                ),
        );

    col()
        .key("sidebar")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.sidebar_bg)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.hairline)
        .child(brand_header)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(nav)
                .child(reading_list),
        )
        .child(footer)
}

fn nav_item(
    key: &'static str,
    label: &'static str,
    ic: &'static Icon,
    active: bool,
    count: Option<String>,
    p: &Palette,
    on_press: fn(&mut AppState),
) -> El {
    let mut item = row()
        .key(key)
        .role("button")
        .label(label)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(if active {
            p.active_bg
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                p.hairline
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(if active { p.active_bg } else { p.hover_bg })
        .press(p.press_bg)
        .focusable(true)
        .on_press(on_press)
        .child(
            el().size(16.0, 16.0)
                .center()
                .child(icon(ic, 16.0).color(if active { p.primary } else { p.muted })),
        )
        .child(
            text(label)
                .font(if active {
                    ty::body_medium()
                } else {
                    ty::body()
                })
                .color(if active { p.primary } else { p.secondary })
                .grow(1.0)
                .truncate(),
        );

    if let Some(num) = count {
        item = item.child(text(num).font(ty::mono()).color(p.muted));
    }
    item
}

fn main_top_bar(s: &AppState, p: &Palette, titlebar_inset: f32) -> El {
    let left_pad = if s.sidebar_open {
        24.0
    } else {
        titlebar_inset.max(84.0)
    };

    let heading = match &s.screen {
        Screen::ListenNow => "Listen Now".to_owned(),
        Screen::Library => "Library".to_owned(),
        Screen::Series => "Series & genres".to_owned(),
        Screen::Games => "Games".to_owned(),
        Screen::Stats => "Listening log".to_owned(),
        Screen::GetBooks => "Get books".to_owned(),
        Screen::Admin => "Administration".to_owned(),
        Screen::Settings => "Settings".to_owned(),
        Screen::Reader => s
            .reader
            .as_ref()
            .and_then(|reader| s.book_by_id(&reader.book_id))
            .map_or_else(|| "Reader".into(), |book| book.title.clone()),
        Screen::BookDetail(id) => s
            .book_by_id(id)
            .map_or_else(|| "Book".to_owned(), |b| b.title.clone()),
    };

    let mut leading = row().gap(8.0).center_y().child(
        el().key("toggle-sidebar")
            .role("button")
            .label("Toggle Sidebar")
            .size(32.0, 32.0)
            .radius(8.0)
            .center()
            .hover(p.hover_bg)
            .press(p.press_bg)
            .focusable(true)
            .on_press(|s: &mut AppState| s.sidebar_open = !s.sidebar_open)
            .child(icon(&icons::SIDEBAR, 16.0).color(p.muted)),
    );

    if matches!(s.screen, Screen::BookDetail(_) | Screen::Reader) {
        leading = leading.child(
            row()
                .key("back-button")
                .role("button")
                .label("Back")
                .h(32.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(8.0)
                .hover(p.hover_bg)
                .press(p.press_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| s.go_back())
                .child(icon(&icons::CHEVRON_LEFT, 16.0).color(p.secondary))
                .child(text("Back").font(ty::body()).color(p.secondary)),
        );
    }

    let mut trailing = row().gap(4.0).center_y().child(
        el().key("refresh-library")
            .role("button")
            .label("Refresh Library")
            .size(32.0, 32.0)
            .radius(8.0)
            .center()
            .hover(p.hover_bg)
            .press(p.press_bg)
            .focusable(true)
            .on_press(|s: &mut AppState| s.refresh_library())
            .child(icon(&icons::REFRESH, 16.0).color(p.muted)),
    );

    if s.screen != Screen::Reader && s.audio.has_book() {
        trailing = trailing.child(
            el().key("toggle-inspector")
                .role("button")
                .label("Toggle Chapters Drawer")
                .size(32.0, 32.0)
                .radius(8.0)
                .center()
                .fill(if s.inspector_open {
                    p.active_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if s.inspector_open {
                        p.hairline
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(p.hover_bg)
                .press(p.press_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| s.inspector_open = !s.inspector_open)
                .child(icon(&icons::INSPECTOR, 16.0).color(if s.inspector_open {
                    p.primary
                } else {
                    p.muted
                })),
        );
    }

    row()
        .key("top-bar")
        .w_full()
        .h(56.0)
        .pl(left_pad)
        .pr(24.0)
        .center_y()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.hairline)
        .window_drag()
        .child(
            row()
                .gap(8.0)
                .center_y()
                .grow(1.0)
                .shrink()
                .child(leading)
                .child(
                    text(heading)
                        .font(ty::body_medium())
                        .color(p.primary)
                        .truncate(),
                ),
        )
        .child(trailing)
}

/// Primary action button (8px radius, crisp contrast, quiet hover).
pub fn primary_button(
    key: impl Into<String>,
    label: impl Into<String>,
    ic: Option<&'static Icon>,
    p: &Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label_str = label.into();
    let mut btn = row()
        .key(key.into())
        .role("button")
        .label(label_str.clone())
        .h(36.0)
        .px(16.0)
        .gap(8.0)
        .center()
        .radius(8.0)
        .fill(p.accent)
        .hover(p.accent.alpha(0.9))
        .press(p.accent.alpha(0.82))
        .focusable(true)
        .on_press(on_press);
    if let Some(i) = ic {
        btn = btn.child(icon(i, 16.0).color(p.accent_ink));
    }
    btn.child(text(label_str).font(ty::body_medium()).color(p.accent_ink))
}

/// Secondary action button (raised surface + hairline, 8px radius).
pub fn secondary_button(
    key: impl Into<String>,
    label: impl Into<String>,
    ic: Option<&'static Icon>,
    active: bool,
    p: &Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label_str = label.into();
    let mut btn = row()
        .key(key.into())
        .role("button")
        .label(label_str.clone())
        .h(36.0)
        .px(16.0)
        .gap(8.0)
        .center()
        .radius(8.0)
        .fill(if active { p.active_bg } else { p.raised_bg })
        .border(
            1.0,
            if active {
                p.hairline_strong
            } else {
                p.hairline
            },
        )
        .hover(p.hover_bg)
        .press(p.press_bg)
        .focusable(true)
        .on_press(on_press);
    if let Some(i) = ic {
        btn = btn.child(icon(i, 16.0).color(if active { p.primary } else { p.secondary }));
    }
    btn.child(text(label_str).font(ty::body_medium()).color(if active {
        p.primary
    } else {
        p.secondary
    }))
}

/// Signature detail: horizontal progress rail with physical vertical tick marks at every
/// chapter boundary, giving every audiobook its chapter cadence at a glance.
pub fn chapter_progress_rail(book: &Book, position_seconds: f64, p: &Palette, height: f32) -> El {
    let total = book.total_duration().max(1.0);
    let frac = (position_seconds / total).clamp(0.0, 1.0) as f32;
    let radius = height * 0.5;

    let mut rail = el()
        .w_full()
        .h(height)
        .radius(radius)
        .fill(p.rail_bg)
        .clip_rounded(radius)
        .child(el().w_frac(frac.max(0.008)).h_full().fill(p.rail_fill));

    // Render subtle vertical ticks at interior chapter boundaries.
    if book.chapters.len() > 1 {
        let step = if book.chapters.len() > 40 { 2 } else { 1 };
        for ch in book.chapters.iter().skip(1).step_by(step) {
            let pct = (ch.start_seconds / total) as f32;
            if pct > 0.02 && pct < 0.98 {
                rail = rail.child(
                    el().pin(None, Some(0.0), None, Some(0.0))
                        .w_frac(pct)
                        .h_full()
                        .border_sides([0.0, 1.5, 0.0, 0.0], p.rail_tick)
                        .a11y_hidden(),
                );
            }
        }
    }

    rail
}

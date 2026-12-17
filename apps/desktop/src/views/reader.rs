use rune::{
    Color, El, Family, OpticalSize, ScrollSpec, Span, TextStyle, col, el, icon, rich, row, text,
};
use rune_kit::Switch;

use crate::icons;
use crate::models::format_clock;
use crate::reader::{Load, Reader};
use crate::state::AppState;
use crate::theme::{Palette, srgb, ty};

use super::{page_gutter, primary_button, secondary_button};

#[derive(Clone, Copy)]
pub struct ReaderSurface {
    pub canvas: Color,
    pub sheet: Color,
    pub ink: Color,
    pub resting_ink: Color,
    pub secondary: Color,
    pub muted: Color,
    pub hairline: Color,
    pub hover: Color,
    pub accent: Color,
    pub sentence_wash: Color,
    pub word_wash: Color,
    pub word_ink: Color,
    pub rail_bg: Color,
    pub rail_tick: Color,
}

impl ReaderSurface {
    pub fn resolve(p: &Palette, paper: &str) -> Self {
        match paper {
            "parchment" => {
                let ink = srgb(31, 24, 19, 1.0);
                let accent = srgb(140, 45, 30, 1.0);
                Self {
                    canvas: srgb(242, 234, 219, 1.0),
                    sheet: srgb(252, 248, 240, 1.0),
                    ink,
                    resting_ink: ink.alpha(0.76),
                    secondary: srgb(86, 73, 62, 1.0),
                    muted: srgb(122, 108, 94, 1.0),
                    hairline: ink.alpha(0.09),
                    hover: ink.alpha(0.04),
                    accent,
                    sentence_wash: accent.alpha(0.11),
                    word_wash: accent.alpha(0.24),
                    word_ink: ink,
                    rail_bg: ink.alpha(0.10),
                    rail_tick: srgb(252, 248, 240, 0.90),
                }
            }
            "sepia" => {
                let ink = srgb(44, 33, 22, 1.0);
                let accent = srgb(154, 72, 28, 1.0);
                Self {
                    canvas: srgb(232, 219, 194, 1.0),
                    sheet: srgb(243, 233, 212, 1.0),
                    ink,
                    resting_ink: ink.alpha(0.75),
                    secondary: srgb(98, 79, 58, 1.0),
                    muted: srgb(132, 112, 88, 1.0),
                    hairline: ink.alpha(0.10),
                    hover: ink.alpha(0.045),
                    accent,
                    sentence_wash: accent.alpha(0.13),
                    word_wash: accent.alpha(0.27),
                    word_ink: ink,
                    rail_bg: ink.alpha(0.11),
                    rail_tick: srgb(243, 233, 212, 0.90),
                }
            }
            "walnut" => {
                let ink = srgb(242, 234, 220, 1.0);
                let accent = srgb(214, 162, 82, 1.0);
                Self {
                    canvas: srgb(20, 16, 13, 1.0),
                    sheet: srgb(30, 24, 20, 1.0),
                    ink,
                    resting_ink: ink.alpha(0.70),
                    secondary: srgb(184, 172, 156, 1.0),
                    muted: srgb(138, 126, 112, 1.0),
                    hairline: ink.alpha(0.08),
                    hover: ink.alpha(0.045),
                    accent,
                    sentence_wash: accent.alpha(0.13),
                    word_wash: accent.alpha(0.30),
                    word_ink: srgb(255, 248, 234, 1.0),
                    rail_bg: ink.alpha(0.12),
                    rail_tick: srgb(30, 24, 20, 0.80),
                }
            }
            _ => Self {
                canvas: p.stage_bg,
                sheet: p.card_bg,
                ink: p.primary,
                resting_ink: if p.dark {
                    p.primary.alpha(0.70)
                } else {
                    p.primary.alpha(0.76)
                },
                secondary: p.secondary,
                muted: p.muted,
                hairline: p.hairline,
                hover: p.hover_bg,
                accent: p.accent,
                sentence_wash: p.accent.alpha(if p.dark { 0.13 } else { 0.11 }),
                word_wash: p.accent.alpha(if p.dark { 0.30 } else { 0.24 }),
                word_ink: if p.dark {
                    srgb(255, 248, 234, 1.0)
                } else {
                    p.primary
                },
                rail_bg: p.rail_bg,
                rail_tick: p.rail_tick,
            },
        }
    }
}

fn measure_width(measure: &str) -> f32 {
    match measure {
        "narrow" => 600.0,
        "wide" => 780.0,
        _ => 680.0,
    }
}

pub fn toolbar(s: &AppState, p: &Palette, width: f32) -> El {
    let Some(reader) = &s.reader else {
        return el();
    };
    if !matches!(reader.document, Load::Ready(_)) {
        return el();
    }
    let surface = ReaderSurface::resolve(p, &s.prefs.reader_paper);
    let chapter_label = match &reader.document {
        Load::Ready(doc) => doc
            .chapters
            .get(reader.chapter)
            .map(|c| {
                format!(
                    "{} / {} · {}",
                    reader.chapter + 1,
                    doc.chapters.len(),
                    c.title
                )
            })
            .unwrap_or_default(),
        _ => String::new(),
    };

    let mut left_group = row().gap(8.0).center_y().shrink().child(
        secondary_button(
            "reader-contents-toggle",
            "Contents",
            Some(&icons::LIST),
            reader.contents_open,
            p,
            |_| {},
        )
        .h(30.0)
        .px(10.0)
        .on_press(|s: &mut AppState| {
            if let Some(reader) = &mut s.reader {
                reader.contents_open = !reader.contents_open;
                reader.typography_open = false;
            }
        }),
    );

    if width >= 780.0 && !chapter_label.is_empty() {
        left_group = left_group.child(
            text(chapter_label)
                .font(ty::caption())
                .color(surface.muted)
                .truncate()
                .max_w(260.0),
        );
    }

    let playing_this_book = s.audio.active_book_id.as_deref() == Some(reader.book_id.as_str());
    let mut center_group = row().gap(8.0).center_y();

    if reader.can_follow {
        if reader.browsed_away {
            center_group = center_group.child(
                row()
                    .key("reader-follow")
                    .role("button")
                    .label("Return to narration")
                    .h(30.0)
                    .px(12.0)
                    .gap(6.0)
                    .center_y()
                    .radius(8.0)
                    .fill(p.accent)
                    .hover(p.accent.alpha(0.9))
                    .focusable(true)
                    .on_press_tx(|s: &mut AppState, tx| s.return_to_narration(tx))
                    .child(icon(&icons::HEADPHONES, 14.0).color(p.accent_ink))
                    .child(
                        text("Return to narration")
                            .font(ty::caption())
                            .color(p.accent_ink),
                    ),
            );
        } else {
            let active = reader.following;
            center_group = center_group.child(
                row()
                    .key("reader-follow")
                    .role("button")
                    .label(if active {
                        "Following narration"
                    } else {
                        "Follow audio"
                    })
                    .h(30.0)
                    .px(12.0)
                    .gap(6.0)
                    .center_y()
                    .radius(8.0)
                    .fill(if active { p.active_bg } else { p.raised_bg })
                    .border(
                        1.0,
                        if active {
                            p.accent.alpha(0.45)
                        } else {
                            p.hairline
                        },
                    )
                    .hover(p.hover_bg)
                    .focusable(true)
                    .on_press_tx(|s: &mut AppState, tx| s.toggle_reader_follow(tx))
                    .child(el().size(6.0, 6.0).radius(3.0).fill(if active {
                        p.accent
                    } else {
                        p.muted
                    }))
                    .child(
                        text(if active { "Following" } else { "Follow audio" })
                            .font(ty::caption())
                            .color(if active { p.primary } else { p.secondary }),
                    ),
            );
        }

        if reader.following && (!playing_this_book || !s.audio.is_playing()) {
            let id = reader.book_id.clone();
            center_group = center_group.child(
                primary_button(
                    "reader-play",
                    "Play",
                    Some(&icons::PLAY),
                    p,
                    move |s: &mut AppState| s.play_book(&id, None),
                )
                .h(30.0)
                .px(12.0),
            );
        }
    }

    let right_group = row()
        .gap(6.0)
        .center_y()
        .child(
            row()
                .key("reader-bookmark-passage")
                .role("button")
                .label("Save passage to clips")
                .h(30.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .radius(8.0)
                .fill(Color::TRANSPARENT)
                .border(1.0, p.hairline)
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| s.bookmark_reader_passage())
                .child(icon(&icons::BOOKMARK, 14.0).color(p.secondary))
                .child(text("Clip").font(ty::caption()).color(p.secondary)),
        )
        .child(
            row()
                .key("reader-notes-toggle")
                .role("button")
                .label("Margin notes")
                .h(30.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .radius(8.0)
                .fill(if reader.notes_open {
                    p.active_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if reader.notes_open {
                        p.hairline_strong
                    } else {
                        p.hairline
                    },
                )
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| {
                    if let Some(reader) = &mut s.reader {
                        reader.notes_open = !reader.notes_open;
                        reader.typography_open = false;
                        let id = reader.book_id.clone();
                        if reader.notes_open {
                            s.fetch_book_extras(id);
                        }
                    }
                })
                .child(icon(&icons::NOTES, 14.0).color(if reader.notes_open {
                    p.primary
                } else {
                    p.secondary
                }))
                .child(
                    text("Notes")
                        .font(ty::caption())
                        .color(if reader.notes_open {
                            p.primary
                        } else {
                            p.secondary
                        }),
                ),
        )
        .child(
            row()
                .key("reader-type-toggle")
                .role("button")
                .label("Typography and paper")
                .h(30.0)
                .px(10.0)
                .gap(4.0)
                .center_y()
                .radius(8.0)
                .fill(if reader.typography_open {
                    p.active_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if reader.typography_open {
                        p.hairline_strong
                    } else {
                        p.hairline
                    },
                )
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| {
                    if let Some(reader) = &mut s.reader {
                        reader.typography_open = !reader.typography_open;
                    }
                })
                .child(
                    icon(&icons::TYPE_AA, 15.0).color(if reader.typography_open {
                        p.primary
                    } else {
                        p.secondary
                    }),
                ),
        )
        .child(
            row()
                .key("reader-focus-toggle")
                .role("button")
                .label("Focus mode")
                .size(30.0, 30.0)
                .center()
                .radius(8.0)
                .fill(if reader.focus_mode {
                    p.active_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if reader.focus_mode {
                        p.hairline_strong
                    } else {
                        p.hairline
                    },
                )
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| {
                    if let Some(reader) = &mut s.reader {
                        reader.focus_mode = !reader.focus_mode;
                        s.sidebar_open = !reader.focus_mode;
                    }
                })
                .child(icon(&icons::FOCUS, 14.0).color(if reader.focus_mode {
                    p.accent
                } else {
                    p.secondary
                })),
        );

    row()
        .key("reader-toolbar")
        .w_full()
        .h(48.0)
        .px(page_gutter(width))
        .gap(12.0)
        .justify_between()
        .center_y()
        .fill(surface.canvas)
        .border_sides([0.0, 0.0, 1.0, 0.0], surface.hairline)
        .child(left_group)
        .child(center_group)
        .child(right_group)
}

/// Floating Typography & Paper popover rendered above the reading room when `reader.typography_open`.
pub fn typography_popover(s: &AppState, p: &Palette) -> El {
    let kit = p.kit();
    let paper_choices = [
        ("match", "Match app", p.card_bg),
        ("parchment", "Paper", srgb(252, 248, 240, 1.0)),
        ("sepia", "Sepia", srgb(243, 233, 212, 1.0)),
        ("walnut", "Walnut", srgb(30, 24, 20, 1.0)),
    ];

    let mut paper_row = row().w_full().gap(6.0);
    for (id, label, swatch) in paper_choices {
        let active = s.prefs.reader_paper == id;
        let id_owned = id.to_owned();
        paper_row = paper_row.child(
            col()
                .key(format!("reader-paper-{id}"))
                .role("button")
                .label(label)
                .grow(1.0)
                .py(8.0)
                .gap(4.0)
                .items_center()
                .radius(8.0)
                .fill(if active { p.active_bg } else { p.raised_bg })
                .border(1.0, if active { p.accent } else { p.hairline })
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(move |s: &mut AppState| s.set_reader_paper(&id_owned))
                .child(
                    el().size(20.0, 20.0)
                        .radius(10.0)
                        .fill(swatch)
                        .border(1.0, p.hairline_strong),
                )
                .child(text(label).font(ty::meta()).color(if active {
                    p.primary
                } else {
                    p.secondary
                })),
        );
    }

    let font_row = row()
        .w_full()
        .padding(4.0)
        .gap(4.0)
        .radius(8.0)
        .fill(p.raised_bg)
        .border(1.0, p.hairline)
        .child(
            el().key("reader-font-serif")
                .role("button")
                .label("Serif")
                .grow(1.0)
                .h(28.0)
                .center()
                .radius(6.0)
                .fill(if s.prefs.reader_serif {
                    p.card_bg
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut AppState| s.set_reader_serif(true))
                .child(
                    text("Serif")
                        .font(ty::caption())
                        .color(if s.prefs.reader_serif {
                            p.primary
                        } else {
                            p.secondary
                        }),
                ),
        )
        .child(
            el().key("reader-font-sans")
                .role("button")
                .label("Sans")
                .grow(1.0)
                .h(28.0)
                .center()
                .radius(6.0)
                .fill(if !s.prefs.reader_serif {
                    p.card_bg
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut AppState| s.set_reader_serif(false))
                .child(
                    text("Sans")
                        .font(ty::caption())
                        .color(if !s.prefs.reader_serif {
                            p.primary
                        } else {
                            p.secondary
                        }),
                ),
        );

    let size_row = row()
        .w_full()
        .justify_between()
        .center_y()
        .child(text("Font size").font(ty::caption()).color(p.secondary))
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(
                    el().key("reader-size-down")
                        .role("button")
                        .label("Smaller text")
                        .size(28.0, 28.0)
                        .center()
                        .radius(6.0)
                        .fill(p.raised_bg)
                        .border(1.0, p.hairline)
                        .hover(p.hover_bg)
                        .on_press(|s: &mut AppState| s.set_reader_font_size(-1.0))
                        .child(text("−").font(ty::body_medium()).color(p.primary)),
                )
                .child(
                    text(format!("{} pt", s.prefs.reader_font_size.round() as i32))
                        .font(ty::mono())
                        .color(p.primary)
                        .w(44.0)
                        .center(),
                )
                .child(
                    el().key("reader-size-up")
                        .role("button")
                        .label("Larger text")
                        .size(28.0, 28.0)
                        .center()
                        .radius(6.0)
                        .fill(p.raised_bg)
                        .border(1.0, p.hairline)
                        .hover(p.hover_bg)
                        .on_press(|s: &mut AppState| s.set_reader_font_size(1.0))
                        .child(text("+").font(ty::body_medium()).color(p.primary)),
                ),
        );

    let mut measure_row = row()
        .w_full()
        .padding(4.0)
        .gap(4.0)
        .radius(8.0)
        .fill(p.raised_bg)
        .border(1.0, p.hairline);
    for (id, label) in [
        ("narrow", "Narrow"),
        ("standard", "Standard"),
        ("wide", "Wide"),
    ] {
        let active = s.prefs.reader_measure == id;
        let id_owned = id.to_owned();
        measure_row = measure_row.child(
            el().key(format!("reader-measure-{id}"))
                .role("button")
                .label(label)
                .grow(1.0)
                .h(26.0)
                .center()
                .radius(6.0)
                .fill(if active {
                    p.card_bg
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut AppState| s.set_reader_measure(&id_owned))
                .child(text(label).font(ty::meta()).color(if active {
                    p.primary
                } else {
                    p.secondary
                })),
        );
    }

    col()
        .key("reader-typography-popover")
        .pin(None, Some(108.0), Some(24.0), None)
        .w(288.0)
        .padding(16.0)
        .gap(14.0)
        .radius(14.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline_strong)
        .shadow(6.0, 24.0, p.shadow_float)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("Reading room")
                        .font(ty::body_medium())
                        .color(p.primary),
                )
                .child(
                    el().key("reader-type-close")
                        .role("button")
                        .label("Close typography controls")
                        .size(24.0, 24.0)
                        .center()
                        .radius(6.0)
                        .hover(p.hover_bg)
                        .on_press(|s: &mut AppState| {
                            if let Some(r) = &mut s.reader {
                                r.typography_open = false;
                            }
                        })
                        .child(icon(&icons::CLOSE, 13.0).color(p.muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(text("Paper").font(ty::meta()).color(p.muted))
                .child(paper_row),
        )
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(text("Typeface").font(ty::meta()).color(p.muted))
                .child(font_row),
        )
        .child(size_row)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(text("Column width").font(ty::meta()).color(p.muted))
                .child(measure_row),
        )
        .child(
            Switch::new(s.prefs.reader_word_highlight)
                .label("Highlight spoken word")
                .on_toggle(|s: &mut AppState| s.toggle_reader_word_highlight())
                .build(&kit),
        )
        .child(
            Switch::new(s.prefs.reader_paged)
                .label("Folio page view (3 paragraphs per page)")
                .on_toggle(|s: &mut AppState| s.set_reader_paged(!s.prefs.reader_paged))
                .build(&kit),
        )
}

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let Some(reader) = &s.reader else {
        return el();
    };
    let surface = ReaderSurface::resolve(p, &s.prefs.reader_paper);
    let page = col()
        .key("reader-section-start")
        .w_full()
        .items_center()
        .fill(surface.canvas)
        .px(page_gutter(width))
        .pt(24.0)
        .pb(116.0)
        .gap(20.0);

    let document = match &reader.document {
        Load::Loading => {
            return page.child(
                col()
                    .w_full()
                    .max_w(640.0)
                    .padding(32.0)
                    .gap(8.0)
                    .radius(12.0)
                    .fill(surface.sheet)
                    .border(1.0, surface.hairline)
                    .child(
                        text("Opening edition…")
                            .font(ty::section_title())
                            .color(surface.ink),
                    )
                    .child(
                        text("Preparing chapters and sentence timing")
                            .font(ty::caption())
                            .color(surface.muted),
                    ),
            );
        }
        Load::Failed(message) => {
            return page.child(
                col()
                    .w_full()
                    .max_w(640.0)
                    .padding(24.0)
                    .gap(12.0)
                    .radius(12.0)
                    .fill(surface.sheet)
                    .border(1.0, surface.hairline)
                    .child(
                        text("Could not open the book")
                            .font(ty::section_title())
                            .color(surface.ink),
                    )
                    .child(
                        text(message)
                            .font(ty::body())
                            .color(surface.secondary)
                            .wrap_anywhere(),
                    )
                    .child(secondary_button(
                        "reader-retry",
                        "Try again",
                        None,
                        false,
                        p,
                        |s: &mut AppState| s.load_section(),
                    )),
            );
        }
        Load::Ready(document) => document,
    };

    let section = reader
        .chapter
        .min(document.chapters.len().saturating_sub(1));
    let chapter = &document.chapters[section];
    let alignment = match &reader.alignment {
        Some(Load::Ready(map)) => Some(map),
        _ => None,
    };
    let book = s.book_by_id(&reader.book_id);
    let playing_this_book = s.audio.active_book_id.as_deref() == Some(reader.book_id.as_str());

    // Editorial chapter opener header
    let chapter_start = alignment.and_then(|m| m.chapter_start_seconds(section));
    let mut opener_meta = row().gap(8.0).center_y().flex_wrap().child(
        text(format!(
            "Section {} of {}",
            section + 1,
            document.chapters.len()
        ))
        .font(ty::mono())
        .color(surface.muted),
    );
    if let Some(secs) = chapter_start {
        opener_meta = opener_meta
            .child(text("·").font(ty::mono()).color(surface.muted))
            .child(
                text(format_clock(secs))
                    .font(ty::mono())
                    .color(surface.muted),
            );
    }
    if reader.following && alignment.is_some() {
        opener_meta = opener_meta
            .child(text("·").font(ty::mono()).color(surface.muted))
            .child(
                text(
                    if alignment.is_some_and(|m| m.has_word_timings())
                        && s.prefs.reader_word_highlight
                    {
                        "Word sync"
                    } else {
                        "Sentence sync"
                    },
                )
                .font(ty::meta())
                .color(surface.accent),
            );
    } else if s.demo_mode {
        opener_meta = opener_meta
            .child(text("·").font(ty::mono()).color(surface.muted))
            .child(text("Sample edition").font(ty::meta()).color(surface.muted));
    }

    let chapter_opener = col()
        .w_full()
        .gap(8.0)
        .pb(20.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], surface.hairline)
        .child(opener_meta)
        .child(
            text(&chapter.title)
                .font(ty::page_title())
                .color(surface.ink)
                .wrap_anywhere(),
        )
        .child(
            text(
                book.and_then(|b| b.author.as_deref())
                    .map(|a| format!("{} — {a}", book.map_or("", |b| b.title.as_str())))
                    .unwrap_or_else(|| book.map_or("", |b| b.title.as_str()).to_owned()),
            )
            .font(ty::caption())
            .color(surface.muted),
        );

    // Sync status banner only when loading/failed
    let sync_banner = match &reader.alignment {
        Some(Load::Loading) => Some(("Loading sentence timing…", false)),
        Some(Load::Failed(err)) => Some((err.as_str(), true)),
        _ => None,
    };

    // Build styled prose paragraphs with left margin bar + click-to-seek + layered sentence/word spans
    let font_size = s.prefs.reader_font_size.clamp(15.0, 26.0);
    let line_height = (font_size * 1.62).round();
    let prose_style = TextStyle {
        size: font_size,
        weight: 400.0,
        family: if s.prefs.reader_serif {
            Family::Named("\"New York\", \"Iowan Old Style\", Georgia, serif")
        } else {
            Family::Sans
        },
        line_height,
        tracking: 0.0,
        variations: "",
        features: "",
        optical_size: OpticalSize::Auto,
        italic: false,
    };

    let available = (width - 2. * page_gutter(width) - 96.)
        .min(measure_width(&s.prefs.reader_measure) - 96.)
        .max(80.);
    let publisher = reader
        .layout
        .as_ref()
        .filter(|_| !reader.notes_open && !reader.contents_open && !reader.following)
        .and_then(|page| page.draw(available, &reader.pictures, prose_style));
    let fixed_page = reader.publisher && publisher.is_some();

    let has_active_here = reader.active.as_ref().is_some_and(|a| a.chapter == section);
    let word_hl = s.prefs.reader_word_highlight;

    let mut prose_col = col()
        .key(format!(
            "reader-paragraphs-{section}-{}",
            if s.prefs.reader_paged { reader.page } else { 0 }
        ))
        .selection_group(true)
        .on_selection_change(move |s: &mut AppState, change, _| {
            if change.dragging() {
                return;
            }
            let Some(selection) = change.selection() else {
                return;
            };
            let Some(reader) = s.reader.as_mut().filter(|r| r.chapter == section) else {
                return;
            };
            let ranges = selection
                .texts()
                .iter()
                .filter_map(|part| {
                    let index = part
                        .key()?
                        .strip_prefix("reader-text-")?
                        .parse::<usize>()
                        .ok()?;
                    part.is_selected().then(|| (index, part.range()))
                })
                .collect::<Vec<_>>();
            if let Some((index, _)) = ranges.first() {
                reader.selected = Some(*index);
                reader.ranges = ranges;
                reader.notes_open = true;
                reader.contents_open = false;
                reader.typography_open = false;
                reader.focus_mode = false;
            }
        })
        .w_full()
        .gap(20.0);

    let per_page = 3usize;
    let total_pages = chapter.paragraphs.len().div_ceil(per_page).max(1);
    let cur_page = reader.page.min(total_pages - 1);
    let (p_start, p_end) = if s.prefs.reader_paged {
        let s_idx = cur_page * per_page;
        (s_idx, (s_idx + per_page).min(chapter.paragraphs.len()))
    } else {
        (0, chapter.paragraphs.len())
    };

    let notes = s.prefs.reading.annotations.get(&reader.key);
    for i in p_start..=p_end {
        if i == p_end && i < chapter.paragraphs.len() {
            break;
        }
        for image in reader
            .pictures
            .iter()
            .filter(|pic| pic.paragraph.min(chapter.paragraphs.len()) == i)
        {
            let height = image
                .image
                .intrinsic_size()
                .map(|[w, h]| {
                    (h * measure_width(&s.prefs.reader_measure) / w.max(1.)).clamp(60., 1300.)
                })
                .unwrap_or(300.);
            prose_col = prose_col.child(
                el().label(image.alt.clone())
                    .w_full()
                    .h(height)
                    .pixels_fit(image.image.pixels(), rune::SurfaceFit::Fit),
            );
        }
        let Some(content) = chapter.paragraphs.get(i) else {
            break;
        };
        let para_start = alignment.and_then(|m| m.paragraph_start_seconds(section, i));
        let mut marks = notes
            .into_iter()
            .flatten()
            .filter(|a| {
                a.chapter == section
                    && a.paragraph == i
                    && content
                        .get(a.range.clone())
                        .is_some_and(|v| v.starts_with(&a.excerpt))
            })
            .map(|a| a.range.clone())
            .collect::<Vec<_>>();
        if reader.notes_open {
            marks.extend(
                reader
                    .ranges
                    .iter()
                    .filter(|(idx, _)| *idx == i)
                    .map(|(_, r)| r.clone()),
            );
        }
        let selected = reader.selected == Some(i) && reader.ranges.is_empty();
        let mut paragraph = paragraph_row(
            reader,
            section,
            i,
            content,
            &marks,
            para_start,
            has_active_here,
            word_hl,
            prose_style,
            &surface,
        );
        if selected {
            paragraph = paragraph.fill(surface.sentence_wash)
        }
        if reader.notes_open {
            let note = notes
                .and_then(|list| {
                    list.iter().find(|n| {
                        n.chapter == section && n.paragraph == i && n.range == (0..content.len())
                    })
                })
                .map(|n| n.note.clone())
                .unwrap_or_default();
            paragraph = paragraph
                .hover(surface.hover)
                .on_press(move |s: &mut AppState| {
                    if let Some(r) = &mut s.reader {
                        r.ranges.clear();
                        r.selected = Some(i);
                        r.note = rune::TextEdit::new(note.clone());
                    }
                });
        }
        prose_col = prose_col.child(paragraph);
    }

    // Chapter progress rail with cue ticks + Prev/Next navigation
    let chapter_frac = match (
        chapter_start,
        alignment.and_then(|m| m.chapter_end_seconds(section)),
    ) {
        (Some(start), Some(end)) if playing_this_book && end > start => {
            ((s.audio.book_position - start) / (end - start)).clamp(0.0, 1.0) as f32
        }
        _ => 0.0,
    };
    let cue_ticks = alignment
        .map(|m| m.chapter_cue_ticks(section))
        .unwrap_or_default();

    let mut progress_track = el()
        .w_full()
        .h(3.0)
        .radius(2.0)
        .fill(surface.rail_bg)
        .clip_rounded(2.0)
        .child(
            el().w_frac(chapter_frac.clamp(0.0, 1.0))
                .h_full()
                .radius(2.0)
                .fill(surface.accent),
        );
    for tick in cue_ticks.into_iter().take(28) {
        progress_track = progress_track.child(
            el().pin(None, Some(0.0), None, Some(0.0))
                .w_frac(tick)
                .h_full()
                .border_sides([0.0, 1.0, 0.0, 0.0], surface.rail_tick)
                .a11y_hidden(),
        );
    }

    let mut nav_row = row().w_full().justify_between().center_y().gap(8.0);
    if s.prefs.reader_paged && !fixed_page {
        nav_row = nav_row
            .child(if cur_page > 0 {
                secondary_button(
                    "reader-prev-page",
                    "Previous page",
                    Some(&icons::CHEVRON_LEFT),
                    false,
                    p,
                    |s: &mut AppState| s.turn_page(false),
                )
            } else if let Some(prev) = section.checked_sub(1) {
                secondary_button(
                    format!("reader-section-{prev}"),
                    "Previous section",
                    Some(&icons::CHEVRON_LEFT),
                    false,
                    p,
                    |_| {},
                )
                .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(prev, tx))
            } else {
                el()
            })
            .child(
                text(format!("Page {} of {}", cur_page + 1, total_pages))
                    .font(ty::mono())
                    .color(surface.muted),
            )
            .child(if cur_page + 1 < total_pages {
                secondary_button(
                    "reader-next-page",
                    "Next page",
                    None,
                    false,
                    p,
                    |s: &mut AppState| s.turn_page(true),
                )
            } else if section + 1 < document.chapters.len() {
                let next = section + 1;
                secondary_button(
                    format!("reader-section-{next}"),
                    "Next section",
                    None,
                    false,
                    p,
                    |_| {},
                )
                .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(next, tx))
            } else {
                el()
            });
    } else {
        nav_row = nav_row.child(if let Some(prev) = section.checked_sub(1) {
            secondary_button(
                format!("reader-section-{prev}"),
                "Previous section",
                Some(&icons::CHEVRON_LEFT),
                false,
                p,
                |_| {},
            )
            .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(prev, tx))
        } else {
            el()
        });
        nav_row = nav_row.child(
            text("Click any synced paragraph to seek")
                .font(ty::meta())
                .color(surface.muted),
        );
        nav_row = nav_row.child(if section + 1 < document.chapters.len() {
            let next = section + 1;
            secondary_button(
                format!("reader-section-{next}"),
                "Next section",
                None,
                false,
                p,
                |_| {},
            )
            .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(next, tx))
        } else {
            el()
        });
    }

    let col_measure = measure_width(&s.prefs.reader_measure);
    let side_open = reader.contents_open || reader.notes_open;
    let sheet_pad_x = if width < 700.0 || (reader.contents_open && reader.notes_open) {
        28.0
    } else {
        48.0
    };
    let sheet_pad_y = if width < 700.0 { 24.0 } else { 40.0 };

    let mut book_sheet = col()
        .key("reader-paper")
        .min_w(0.0)
        .max_w(col_measure)
        .px(sheet_pad_x)
        .py(sheet_pad_y)
        .gap(24.0)
        .radius(14.0)
        .fill(surface.sheet)
        .border(1.0, surface.hairline)
        .child(chapter_opener);
    book_sheet = if side_open {
        book_sheet.grow(1.0).shrink()
    } else {
        book_sheet.w_full()
    };

    if let Some((msg, is_err)) = sync_banner {
        book_sheet = book_sheet.child(
            row()
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(8.0)
                .fill(if is_err {
                    p.negative.alpha(0.10)
                } else {
                    surface.hover
                })
                .child(
                    text(msg)
                        .font(ty::caption())
                        .color(if is_err {
                            p.negative
                        } else {
                            surface.secondary
                        })
                        .wrap_anywhere(),
                ),
        );
    }

    if s.prefs.reader_paged
        && let Some((start, forward, old)) = &reader.turn
    {
        let t = (start.elapsed().as_secs_f32() / 0.32).clamp(0., 1.);
        let remaining = 1. - t * t * (3. - 2. * t);
        if remaining > 0.01 {
            let edge = if *forward { Some(0.) } else { None };
            let opposite = if *forward { None } else { Some(0.) };
            let mut leaf = col()
                .pin(edge, Some(0.), opposite, Some(0.))
                .w_frac(remaining)
                .clip_rounded(0.)
                .fill(surface.sheet)
                .a11y_hidden();
            let mut imprint = col().w_frac(1. / remaining).gap(20.);
            for line in old {
                imprint = imprint.child(
                    text(line.clone())
                        .font(prose_style)
                        .color(surface.ink)
                        .wrap(),
                );
            }
            let shade = surface.sheet.mix(surface.ink, 0.18);
            let shine = surface.sheet.mix(Color::WHITE, 0.13);
            let curl = el()
                .pin(opposite, Some(-24.), edge, Some(-24.))
                .w_frac((0.32 / remaining).min(1.))
                .origin(0.5, 0.5)
                .rotate(if *forward { 0.06 } else { -0.06 })
                .linear_gradient(
                    if *forward { 0. } else { std::f32::consts::PI },
                    [
                        (0., surface.sheet.alpha(0.)),
                        (0.24, shade),
                        (0.30, surface.sheet),
                        (0.65, shine),
                        (1., shade),
                    ],
                );
            leaf = leaf.child(imprint).child(curl);
            prose_col = prose_col.child(leaf);
        }
    }
    if let Some(layout) = publisher {
        book_sheet = book_sheet.child(secondary_button(
            "reader-publisher-layout",
            if fixed_page {
                "Reflow text"
            } else {
                "Publisher page"
            },
            None,
            fixed_page,
            p,
            |s| {
                if let Some(reader) = &mut s.reader {
                    reader.publisher = !reader.publisher;
                }
            },
        ));
        if fixed_page {
            prose_col = layout;
        }
    }
    book_sheet = book_sheet.child(prose_col).child(
        col()
            .w_full()
            .pt(16.0)
            .gap(12.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], surface.hairline)
            .child(progress_track)
            .child(nav_row),
    );

    // Side-by-side layout when Contents or Margin Notes drawers are open on wide viewports
    let wide = width >= 920.0;
    if reader.contents_open || reader.notes_open {
        let mut stage_row = row()
            .w_full()
            .max_w(1220.0)
            .gap(16.0)
            .items_start()
            .justify_center();

        if reader.contents_open {
            stage_row = stage_row.child(contents_panel(reader, document, alignment, &surface));
        }
        if wide || !reader.contents_open {
            stage_row = stage_row.child(book_sheet);
        }
        if reader.notes_open {
            stage_row = stage_row.child(margin_notes_panel(s, reader, p, &surface));
        }
        return page.child(stage_row);
    }

    page.child(book_sheet)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Each paragraph uses its own timing, position and typography"
)]
fn paragraph_row(
    reader: &Reader,
    chapter: usize,
    index: usize,
    content: &str,
    marks: &[std::ops::Range<usize>],
    para_start: Option<f64>,
    has_active_here: bool,
    word_hl: bool,
    prose_style: TextStyle,
    surface: &ReaderSurface,
) -> El {
    let active = reader.active.as_ref().filter(|active| {
        active.chapter == chapter
            && (active.first_paragraph..=active.last_paragraph).contains(&index)
    });
    let is_active = active.is_some();

    let mut spans = marks
        .iter()
        .filter(|r| content.get((*r).clone()).is_some())
        .map(|r| Span::new(r.start, r.end).bg(surface.sentence_wash, 3.))
        .collect::<Vec<_>>();
    if let Some(active) = active {
        let start = if index == active.first_paragraph {
            active.first_byte.min(content.len())
        } else {
            0
        };
        let end = if index == active.last_paragraph {
            active.last_byte.min(content.len())
        } else {
            content.len()
        };
        if start < end {
            spans.push(
                Span::new(start, end)
                    .bg(surface.sentence_wash, 3.0)
                    .color(surface.ink),
            );
        }
        if word_hl
            && let Some((w_para, w_start, w_end)) = active.active_word
            && w_para == index
            && w_start < w_end
            && w_end <= content.len()
        {
            spans.push(
                Span::new(w_start, w_end)
                    .bg(surface.word_wash, 3.0)
                    .color(surface.word_ink)
                    .weight(500.0),
            );
        }
    }

    let base_ink = if is_active || !has_active_here {
        surface.ink
    } else {
        surface.resting_ink
    };

    let mut body = col().grow(1.0).shrink().gap(4.0).child(
        rich(content, spans)
            .key(format!("reader-text-{index}"))
            .font(prose_style)
            .color(base_ink)
            .w_full()
            .wrap_anywhere()
            .selectable(true),
    );

    if let Some(ts) = para_start
        && is_active
    {
        body = body.child(
            text(format!("{} · active passage", format_clock(ts)))
                .font(ty::mono())
                .color(surface.accent),
        );
    }

    let mut container = row()
        .key(format!("reader-paragraph-{index}"))
        .w_full()
        .gap(14.0)
        .items_start()
        .py(4.0)
        .px(8.0)
        .radius(8.0)
        .child(
            el().w(2.0)
                .h(if is_active { 28.0 } else { 18.0 })
                .mt(6.0)
                .radius(1.0)
                .fill(if is_active {
                    surface.accent
                } else {
                    Color::TRANSPARENT
                }),
        )
        .child(body);

    if para_start.is_some() && !reader.notes_open {
        container = container
            .hover(surface.hover)
            .on_press_tx(move |s: &mut AppState, tx| s.seek_reader_paragraph(chapter, index, tx));
    }

    container
}

fn contents_panel(
    reader: &Reader,
    document: &crate::reader::document::Document,
    alignment: Option<&crate::reader::document::Alignment>,
    surface: &ReaderSurface,
) -> El {
    let mut list = col()
        .key("reader-contents")
        .w(212.0)
        .padding(14.0)
        .gap(8.0)
        .radius(12.0)
        .fill(surface.sheet)
        .border(1.0, surface.hairline)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pb(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], surface.hairline)
                .child(text("Contents").font(ty::body_medium()).color(surface.ink))
                .child(
                    text(format!("{} sections", document.chapters.len()))
                        .font(ty::mono())
                        .color(surface.muted),
                ),
        );

    for (index, chapter) in document.chapters.iter().enumerate() {
        let is_current = index == reader.chapter;
        let ts = alignment.and_then(|m| m.chapter_start_seconds(index));
        let mut row_meta = row().w_full().justify_between().center_y().gap(6.0).child(
            text(format!("{} paragraphs", chapter.paragraphs.len()))
                .font(ty::meta())
                .color(surface.muted),
        );
        if let Some(secs) = ts {
            row_meta = row_meta.child(text(format_clock(secs)).font(ty::mono()).color(
                if is_current {
                    surface.accent
                } else {
                    surface.muted
                },
            ));
        }
        list = list.child(
            col()
                .key(format!("reader-chapter-{index}"))
                .w_full()
                .role("button")
                .label(chapter.title.clone())
                .px(10.0)
                .py(8.0)
                .gap(4.0)
                .radius(8.0)
                .fill(if is_current {
                    surface.sentence_wash
                } else {
                    Color::TRANSPARENT
                })
                .hover(surface.hover)
                .focusable(true)
                .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(index, tx))
                .child(
                    text(&chapter.title)
                        .font(ty::caption())
                        .color(if is_current {
                            surface.ink
                        } else {
                            surface.secondary
                        })
                        .wrap_anywhere(),
                )
                .child(row_meta),
        );
    }
    list
}

fn margin_notes_panel(s: &AppState, reader: &Reader, p: &Palette, surface: &ReaderSurface) -> El {
    let book_id = &reader.book_id;
    let clips = s
        .clips_by_book
        .get(book_id)
        .map(|c| c.clips.as_slice())
        .unwrap_or(&[]);
    let notes = s.notes_by_book.get(book_id).and_then(|n| n.cached.as_ref());

    let mut panel = col()
        .key("reader-margin-notes")
        .w(244.0)
        .padding(14.0)
        .gap(14.0)
        .radius(12.0)
        .fill(surface.sheet)
        .border(1.0, surface.hairline)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pb(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], surface.hairline)
                .child(
                    text("Margin notes & clips")
                        .font(ty::body_medium())
                        .color(surface.ink),
                )
                .child(
                    el().key("reader-notes-close")
                        .role("button")
                        .label("Close margin notes")
                        .size(24.0, 24.0)
                        .center()
                        .radius(6.0)
                        .hover(surface.hover)
                        .on_press(|s: &mut AppState| {
                            if let Some(r) = &mut s.reader {
                                r.notes_open = false;
                            }
                        })
                        .child(icon(&icons::CLOSE, 13.0).color(surface.muted)),
                ),
        )
        .child(crate::reader::annotation_panel(s, reader, p))
        .child(
            secondary_button(
                "reader-margin-bookmark",
                "Bookmark active passage",
                Some(&icons::BOOKMARK),
                false,
                p,
                |s: &mut AppState| s.bookmark_reader_passage(),
            )
            .w_full(),
        );

    // Chapter notes section (respecting spoiler shield)
    let mut notes_box = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .child(text("Chapter recaps").font(ty::meta()).color(surface.muted))
            .child(
                el().key("reader-spoilers-toggle")
                    .role("button")
                    .label("Toggle spoilers")
                    .px(6.0)
                    .py(2.0)
                    .radius(6.0)
                    .hover(surface.hover)
                    .on_press(|s: &mut AppState| s.show_spoilers = !s.show_spoilers)
                    .child(
                        text(if s.show_spoilers {
                            "Hide spoilers"
                        } else {
                            "Show all"
                        })
                        .font(ty::meta())
                        .color(surface.accent),
                    ),
            ),
    );

    if let Some(book_notes) = notes {
        let visible: Vec<_> = book_notes
            .chapters
            .iter()
            .filter(|ch| s.show_spoilers || ch.start_seconds <= s.audio.book_position + 60.0)
            .take(4)
            .collect();
        if visible.is_empty() {
            notes_box = notes_box.child(
                text("Chapter recaps unlock as you listen")
                    .font(ty::caption())
                    .color(surface.muted)
                    .wrap_anywhere(),
            );
        } else {
            for ch in visible {
                notes_box = notes_box.child(
                    col()
                        .w_full()
                        .padding(10.0)
                        .gap(4.0)
                        .radius(8.0)
                        .fill(surface.hover)
                        .child(
                            text(&ch.title)
                                .font(ty::caption())
                                .color(surface.ink)
                                .wrap_anywhere(),
                        )
                        .child(
                            text(
                                ch.summary
                                    .as_deref()
                                    .or(ch.synopsis.as_deref())
                                    .unwrap_or(""),
                            )
                            .font(ty::meta())
                            .color(surface.secondary)
                            .wrap_anywhere(),
                        ),
                );
            }
        }
    } else {
        notes_box = notes_box.child(
            text("No chapter recaps generated yet")
                .font(ty::caption())
                .color(surface.muted),
        );
    }
    panel = panel.child(notes_box);

    // Saved clips section
    let mut clips_box = col()
        .w_full()
        .gap(8.0)
        .pt(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], surface.hairline)
        .child(
            text(format!("Saved clips ({})", clips.len()))
                .font(ty::meta())
                .color(surface.muted),
        );
    if clips.is_empty() {
        clips_box = clips_box.child(
            text("No clips saved for this book yet")
                .font(ty::caption())
                .color(surface.muted),
        );
    } else {
        for clip in clips.iter().take(5) {
            let secs = clip.start_seconds;
            let bid = book_id.clone();
            let clip_label = clip
                .title
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or("Saved passage")
                .to_owned();
            clips_box = clips_box.child(
                col()
                    .key(format!("reader-clip-{}", clip.id))
                    .role("button")
                    .label(clip_label.clone())
                    .w_full()
                    .padding(10.0)
                    .gap(4.0)
                    .radius(8.0)
                    .fill(surface.hover)
                    .hover(surface.sentence_wash)
                    .on_press_tx(move |s: &mut AppState, tx| {
                        if s.audio.active_book_id.as_deref() == Some(bid.as_str()) {
                            s.seek_active(secs);
                        } else {
                            s.play_book(&bid, Some(secs));
                        }
                        if let Some(r) = &mut s.reader {
                            r.following = true;
                            r.browsed_away = false;
                        }
                        s.update_reader_position(tx);
                    })
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .gap(6.0)
                            .child(
                                text(clip_label)
                                    .font(ty::caption())
                                    .color(surface.ink)
                                    .truncate()
                                    .grow(1.0),
                            )
                            .child(
                                text(format_clock(clip.start_seconds))
                                    .font(ty::mono())
                                    .color(surface.accent),
                            ),
                    ),
            );
        }
    }

    panel.child(
        col()
            .w_full()
            .max_h(520.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(clips_box),
    )
}

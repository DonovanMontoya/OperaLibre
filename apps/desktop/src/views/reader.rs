use rune::{El, GrowthSpec, Span, col, el, rich, row, text};

use crate::icons;
use crate::reader::{Load, Reader};
use crate::state::AppState;
use crate::theme::{Palette, ty};

use super::{page_gutter, primary_button, secondary_button};

pub fn toolbar(s: &AppState, p: &Palette, width: f32) -> El {
    let Some(reader) = &s.reader else {
        return el();
    };
    if !matches!(reader.document, Load::Ready(_)) {
        return el();
    }
    let mut tools = row().w_full().gap(8.0).flex_wrap().center_y().child(
        secondary_button(
            "reader-contents-toggle",
            "Contents",
            None,
            reader.contents_open,
            p,
            |_| {},
        )
        .on_press_tx(|s: &mut AppState, tx| {
            if let Some(reader) = &mut s.reader {
                reader.contents_open = !reader.contents_open;
                if !reader.contents_open
                    && let Some(passage) = &reader.active
                {
                    tx.scroll_into_view(format!("reader-paragraph-{}", passage.first_paragraph));
                } else {
                    tx.scroll_key_to("reader-section-start", 16.0);
                }
            }
        }),
    );
    if reader.can_follow {
        tools = tools.child(
            secondary_button(
                "reader-follow",
                if reader.following {
                    "Pause following"
                } else {
                    "Follow audio"
                },
                Some(&icons::HEADPHONES),
                reader.following,
                p,
                |_| {},
            )
            .on_press_tx(|s: &mut AppState, tx| s.toggle_reader_follow(tx)),
        );
    }
    let playing_this_book = s.audio.active_book_id.as_deref() == Some(reader.book_id.as_str());
    if reader.following && (!playing_this_book || !s.audio.is_playing()) {
        let id = reader.book_id.clone();
        tools = tools.child(primary_button(
            "reader-play",
            "Play audiobook",
            Some(&icons::PLAY),
            p,
            move |s: &mut AppState| s.play_book(&id, None),
        ));
    }
    let status = match &reader.alignment {
        Some(Load::Loading) => Some("Loading sentence timing…"),
        Some(Load::Failed(error)) => Some(error.as_str()),
        Some(Load::Ready(_))
            if reader.following && playing_this_book && reader.active.is_none() =>
        {
            Some("Waiting for a synced passage")
        }
        _ if s.demo_mode => Some("Sample reading text and simulated narration timing"),
        _ => None,
    };
    let mut header = col()
        .key("reader-toolbar")
        .w_full()
        .max_w(740.0)
        .gap(8.0)
        .child(tools);
    if let Some(status) = status {
        header = header.child(
            text(status)
                .font(ty::caption())
                .color(p.secondary)
                .wrap_anywhere(),
        );
    }
    col()
        .w_full()
        .items_center()
        .px(page_gutter(width))
        .py(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.hairline)
        .child(header)
}

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let Some(reader) = &s.reader else {
        return el();
    };
    let page = col()
        .key("reader-section-start")
        .w_full()
        .items_center()
        .px(page_gutter(width))
        .pt(24.0)
        .pb(32.0)
        .gap(16.0);
    let document = match &reader.document {
        Load::Loading => {
            return page.child(text("Opening book…").font(ty::body()).color(p.secondary));
        }
        Load::Failed(message) => {
            let id = reader.book_id.clone();
            let follow = reader.following;
            return page.child(
                col()
                    .w_full()
                    .max_w(720.0)
                    .gap(12.0)
                    .child(
                        text("Could not open the book")
                            .font(ty::section_title())
                            .color(p.primary),
                    )
                    .child(
                        text(message)
                            .font(ty::body())
                            .color(p.secondary)
                            .wrap_anywhere(),
                    )
                    .child(secondary_button(
                        "reader-retry",
                        "Try again",
                        None,
                        false,
                        p,
                        move |s: &mut AppState| s.open_reader(&id, follow),
                    )),
            );
        }
        Load::Ready(document) => document,
    };
    if reader.contents_open {
        let mut contents = col()
            .key("reader-contents")
            .w_full()
            .max_w(740.0)
            .gap(6.0)
            .child(text("Contents").font(ty::page_title()).color(p.primary));
        for (index, chapter) in document.chapters.iter().enumerate() {
            contents = contents.child(
                el().key(format!("reader-chapter-{index}"))
                    .w_full()
                    .role("button")
                    .label(chapter.title.clone())
                    .px(12.0)
                    .py(8.0)
                    .radius(8.0)
                    .fill(if index == reader.chapter {
                        p.active_bg
                    } else {
                        p.card_bg
                    })
                    .hover(p.hover_bg)
                    .focusable(true)
                    .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(index, tx))
                    .child(
                        text(&chapter.title)
                            .font(ty::body())
                            .color(p.primary)
                            .wrap_anywhere(),
                    ),
            );
        }
        return page.child(contents);
    }

    let section = reader.chapter;
    let chapter = &document.chapters[section];
    let count = chapter.paragraphs.len();
    let source = document.clone();
    let palette = *p;
    let paragraph_rows = col()
        .key(format!("reader-paragraphs-{section}"))
        .w_full()
        .gap(18.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            100.0,
            |_: &AppState, i| format!("reader-paragraph-{i}").into(),
            move |s: &AppState, i| {
                paragraph(
                    s.reader.as_ref(),
                    section,
                    i,
                    &source.chapters[section].paragraphs[i],
                    &palette,
                )
            },
        );
    let mut navigation = row().w_full().gap(8.0).flex_wrap();
    for (label, target) in [
        ("Previous section", section.checked_sub(1)),
        (
            "Next section",
            (section + 1 < document.chapters.len()).then_some(section + 1),
        ),
    ] {
        if let Some(target) = target {
            navigation = navigation.child(
                secondary_button(
                    format!("reader-section-{target}"),
                    label,
                    None,
                    false,
                    p,
                    |_| {},
                )
                .on_press_tx(move |s: &mut AppState, tx| s.reader_chapter(target, tx)),
            );
        }
    }
    page.child(
        col()
            .key("reader-paper")
            .w_full()
            .max_w(740.0)
            .padding(if width < 690.0 { 20.0 } else { 36.0 })
            .gap(24.0)
            .radius(14.0)
            .fill(p.card_bg)
            .border(1.0, p.hairline)
            .child(
                text(&chapter.title)
                    .font(ty::page_title())
                    .color(p.primary)
                    .wrap_anywhere(),
            )
            .child(paragraph_rows)
            .child(navigation),
    )
}

fn paragraph(
    reader: Option<&Reader>,
    chapter: usize,
    index: usize,
    content: &str,
    p: &Palette,
) -> El {
    let span = reader
        .and_then(|reader| reader.active.as_ref())
        .filter(|active| {
            active.chapter == chapter
                && (active.first_paragraph..=active.last_paragraph).contains(&index)
        })
        .map(|active| {
            let start = if index == active.first_paragraph {
                active.first_byte
            } else {
                0
            };
            let end = if index == active.last_paragraph {
                active.last_byte
            } else {
                content.len()
            };
            Span::new(start, end).bg(p.accent.alpha(0.17), 2.0)
        });
    let mut style = ty::page_title();
    style.size = 19.0;
    style.line_height = 29.0;
    style.weight = 400.0;
    style.tracking = 0.0;
    rich(content, span.into_iter().collect())
        .font(style)
        .color(p.primary)
        .w_full()
        .wrap_anywhere()
        .selectable(true)
}

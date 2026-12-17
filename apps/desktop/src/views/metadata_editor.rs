use rune::{Color, El, ScrollSpec, TextEdit, col, el, icon, row, text, text_input};

use crate::icons;
use crate::state::AppState;
use crate::theme::{Palette, ty};

use super::{primary_button, secondary_button};

pub fn overlay(s: &AppState, p: &Palette) -> El {
    if !s.admin.metadata_editor_open {
        return el();
    }
    let editor = &s.admin.metadata_editor;
    let book_title = s
        .book_by_id(&editor.book_id)
        .map(|b| b.title.as_str())
        .unwrap_or("Book");

    let field = |key: &'static str,
                 label: &'static str,
                 value: &TextEdit,
                 placeholder: &'static str,
                 on_edit: fn(&mut AppState) -> &mut TextEdit| {
        col()
            .w_full()
            .gap(6.0)
            .child(text(label).font(ty::meta()).color(p.muted))
            .child(
                text_input(value, ty::body())
                    .key(key)
                    .label(label)
                    .placeholder(placeholder, p.muted)
                    .color(p.primary)
                    .w_full()
                    .h(36.0)
                    .px(12.0)
                    .py(8.0)
                    .radius(8.0)
                    .fill(p.input_bg)
                    .border(1.0, p.hairline_strong)
                    .on_edit(on_edit),
            )
    };

    let form_body = col()
        .w_full()
        .gap(14.0)
        .child(field(
            "meta-title",
            "Title",
            &editor.title,
            "Book title",
            |s| &mut s.admin.metadata_editor.title,
        ))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(col().grow(1.0).child(field(
                    "meta-author",
                    "Author",
                    &editor.author,
                    "Author name",
                    |s| &mut s.admin.metadata_editor.author,
                )))
                .child(col().grow(1.0).child(field(
                    "meta-narrator",
                    "Narrator",
                    &editor.narrator,
                    "Narrator name",
                    |s| &mut s.admin.metadata_editor.narrator,
                ))),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(col().grow(2.0).child(field(
                    "meta-series",
                    "Series",
                    &editor.series,
                    "Series name",
                    |s| &mut s.admin.metadata_editor.series,
                )))
                .child(col().grow(1.0).child(field(
                    "meta-series-pos",
                    "Position",
                    &editor.series_position,
                    "1",
                    |s| &mut s.admin.metadata_editor.series_position,
                ))),
        )
        .child(field(
            "meta-genres",
            "Genres (comma-separated)",
            &editor.genres,
            "Speculative fiction, Literary",
            |s| &mut s.admin.metadata_editor.genres,
        ))
        .child(crate::admin_actions::tools::tags(s, p))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(col().grow(2.0).child(field(
                    "meta-publisher",
                    "Publisher",
                    &editor.publisher,
                    "Publisher",
                    |s| &mut s.admin.metadata_editor.publisher,
                )))
                .child(col().grow(1.0).child(field(
                    "meta-pub-date",
                    "Published",
                    &editor.published_date,
                    "2020",
                    |s| &mut s.admin.metadata_editor.published_date,
                )))
                .child(col().grow(1.2).child(field(
                    "meta-asin",
                    "ASIN",
                    &editor.asin,
                    "B08594G24J",
                    |s| &mut s.admin.metadata_editor.asin,
                ))),
        )
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(text("Synopsis").font(ty::meta()).color(p.muted))
                .child(
                    text_input(&editor.description, ty::body())
                        .key("meta-description")
                        .label("Synopsis")
                        .placeholder("Book description", p.muted)
                        .color(p.primary)
                        .w_full()
                        .min_h(88.0)
                        .px(12.0)
                        .py(10.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .wrap()
                        .on_edit(|s: &mut AppState| &mut s.admin.metadata_editor.description),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pt(4.0)
                .child(text("Cover artwork").font(ty::meta()).color(p.muted))
                .child({
                    let id_up = editor.book_id.clone();
                    let id_rst = editor.book_id.clone();
                    row()
                        .gap(8.0)
                        .child(
                            secondary_button(
                                "meta-upload-cover",
                                "Upload cover image",
                                Some(&icons::PLUS),
                                false,
                                p,
                                |_| {},
                            )
                            .h(30.0)
                            .px(10.0)
                            .on_press_tx(
                                move |s: &mut AppState, tx| {
                                    s.pick_and_upload_cover(id_up.clone(), tx)
                                },
                            ),
                        )
                        .child(
                            secondary_button(
                                "meta-reset-cover",
                                "Reset cover",
                                None,
                                false,
                                p,
                                move |s: &mut AppState| s.reset_book_cover(&id_rst),
                            )
                            .h(30.0)
                            .px(10.0),
                        )
                }),
        );

    let dialog = col()
        .key("metadata-editor-dialog")
        .w(580.0)
        .h(620.0)
        .padding(24.0)
        .gap(20.0)
        .radius(16.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline_strong)
        .shadow(8.0, 32.0, p.shadow_float)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text("Edit metadata")
                                .font(ty::section_title())
                                .color(p.primary),
                        )
                        .child(
                            text(format!("Overrides stored on server for {book_title}"))
                                .font(ty::caption())
                                .color(p.muted)
                                .truncate(),
                        ),
                )
                .child(
                    el().key("meta-close-btn")
                        .role("button")
                        .label("Close metadata editor")
                        .size(28.0, 28.0)
                        .center()
                        .radius(8.0)
                        .hover(p.hover_bg)
                        .on_press(|s: &mut AppState| s.admin.metadata_editor_open = false)
                        .child(icon(&icons::CLOSE, 14.0).color(p.muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(form_body),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .pt(12.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(secondary_button(
                    "meta-cancel",
                    "Cancel",
                    None,
                    false,
                    p,
                    |s: &mut AppState| s.admin.metadata_editor_open = false,
                ))
                .child(primary_button(
                    "meta-save",
                    if editor.saving {
                        "Saving…"
                    } else {
                        "Save metadata"
                    },
                    Some(&icons::CHECK),
                    p,
                    |s: &mut AppState| s.save_metadata_editor(),
                )),
        );

    el().key("metadata-editor-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.52))
        .child(dialog)
}

use rune::{Color, El, col, el, icon, row, text, text_input};

use crate::admin_state::GetBooksTab;
use crate::icons;
use crate::models::format_duration_human;
use crate::state::AppState;
use crate::theme::{Palette, ty};

use super::{page_gutter, primary_button, secondary_button};

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let tab = s.admin.get_books_tab;
    let is_admin = s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner);

    let tab_btn = |key: &'static str, label: &'static str, target: GetBooksTab| {
        let active = tab == target;
        el().key(key)
            .role("tab")
            .label(label)
            .h(30.0)
            .px(14.0)
            .center()
            .radius(7.0)
            .fill(if active {
                p.card_bg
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
            .hover(if active { p.card_bg } else { p.hover_bg })
            .focusable(true)
            .on_press(move |s: &mut AppState| s.admin.get_books_tab = target)
            .child(text(label).font(ty::caption()).color(if active {
                p.primary
            } else {
                p.secondary
            }))
    };

    let header = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(16.0)
        .flex_wrap()
        .child(
            col()
                .gap(4.0)
                .child(text("Get books").font(ty::page_title()).color(p.primary))
                .child(
                    text("Browse your purchased Audible and Libro.fm catalogs and add titles to OperaLibre")
                        .font(ty::caption())
                        .color(p.muted),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .children(is_admin.then(|| {
                    primary_button(
                        "get-books-upload",
                        if s.admin.uploading {
                            "Uploading…"
                        } else {
                            "Upload audiobook"
                        },
                        Some(&icons::PLUS),
                        p,
                        |_| {},
                    )
                    .on_press_tx(|s: &mut AppState, tx| s.pick_and_upload_audiobook(tx))
                }))
                .child(secondary_button(
                    "get-books-refresh",
                    if s.admin.get_books_loading {
                        "Refreshing…"
                    } else {
                        "Refresh"
                    },
                    Some(&icons::REFRESH),
                    false,
                    p,
                    |s: &mut AppState| s.load_get_books(),
                )),
        );

    let controls = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(12.0)
        .flex_wrap()
        .child(
            row()
                .padding(4.0)
                .gap(4.0)
                .radius(10.0)
                .fill(p.raised_bg)
                .border(1.0, p.hairline)
                .child(tab_btn(
                    "gb-tab-audible",
                    "Audible (Libation)",
                    GetBooksTab::Audible,
                ))
                .child(tab_btn("gb-tab-libro", "Libro.fm", GetBooksTab::Libro)),
        )
        .child(
            text_input(&s.admin.get_books_filter, ty::caption())
                .key("get-books-filter")
                .label("Filter catalog")
                .placeholder("Search purchased titles…", p.muted)
                .color(p.primary)
                .w(240.0)
                .h(32.0)
                .px(12.0)
                .py(6.0)
                .radius(8.0)
                .fill(p.input_bg)
                .border(1.0, p.hairline_strong)
                .on_edit(|s: &mut AppState| &mut s.admin.get_books_filter),
        );

    let body = match tab {
        GetBooksTab::Audible => audible_catalog(
            s,
            p,
            s.admin.tools.download_access.as_deref() == Some("direct")
                || s.user.as_ref().is_some_and(|u| u.is_owner),
        )
        .key("gb-body-audible"),
        GetBooksTab::Libro => libro_catalog(s, p).key("gb-body-libro"),
    };

    col()
        .key("get-books-screen")
        .w_full()
        .max_w(1120.0)
        .px(page_gutter(width))
        .py(28.0)
        .gap(20.0)
        .child(header)
        .child(controls)
        .child(body)
}

fn audible_catalog(s: &AppState, p: &Palette, can_direct: bool) -> El {
    let q = s.admin.get_books_filter.text.trim().to_lowercase();
    let books: Vec<_> = s
        .admin
        .libation_books
        .iter()
        .filter(|b| {
            q.is_empty()
                || b.title.to_lowercase().contains(&q)
                || b.authors
                    .as_deref()
                    .is_some_and(|a| a.to_lowercase().contains(&q))
        })
        .collect();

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
                .child(
                    text(format!("Audible library ({})", books.len()))
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .child(
                    text(if can_direct {
                        "Direct download to server"
                    } else {
                        "Requests go to server administrator"
                    })
                    .font(ty::meta())
                    .color(p.muted),
                ),
        );

    if books.is_empty() {
        return card.child(
            text("No Audible books available. Connect a Libation account under Administration → Imports.")
                .font(ty::caption())
                .color(p.secondary),
        );
    }

    for b in books {
        let dur = b
            .length_minutes
            .filter(|m| *m > 0)
            .map(|m| format_duration_human((m * 60) as f64))
            .unwrap_or_else(|| "—".into());
        let in_lib = b.local_book_id.clone();
        let pid = b.profile_id.clone();
        let asin = b.asin.clone();
        let title = b.title.clone();

        let action = if let Some(local_id) = in_lib {
            secondary_button(
                format!("gb-open-{}", b.asin),
                "Open in library",
                Some(&icons::BOOK_OPEN),
                false,
                p,
                move |s: &mut AppState| s.open_book(local_id.clone()),
            )
            .h(30.0)
            .px(12.0)
        } else if can_direct {
            primary_button(
                format!("gb-dl-{}", b.asin),
                "Download to server",
                Some(&icons::DOWNLOAD),
                p,
                move |s: &mut AppState| s.get_books_liberate(&pid, &asin, &title),
            )
            .h(30.0)
            .px(12.0)
        } else {
            secondary_button(
                format!("gb-req-{}", b.asin),
                "Request download",
                Some(&icons::DOWNLOAD),
                false,
                p,
                move |s: &mut AppState| s.get_books_request_audible(&pid, &asin, &title),
            )
            .h(30.0)
            .px(12.0)
        };

        card = card.child(
            row()
                .w_full()
                .py(12.0)
                .justify_between()
                .center_y()
                .gap(12.0)
                .flex_wrap()
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(3.0)
                        .grow(1.0)
                        .min_w(260.0)
                        .child(
                            row()
                                .gap(8.0)
                                .center_y()
                                .child(text(&b.title).font(ty::body_medium()).color(p.primary))
                                .children(b.local_book_id.is_some().then(|| {
                                    el().px(7.0)
                                        .py(2.0)
                                        .radius(6.0)
                                        .fill(p.positive.alpha(0.14))
                                        .child(
                                            text("In library").font(ty::meta()).color(p.positive),
                                        )
                                })),
                        )
                        .child(
                            text(format!(
                                "{}{}{} · {dur}",
                                b.authors.as_deref().unwrap_or("Unknown author"),
                                b.narrators
                                    .as_deref()
                                    .map(|n| format!(" · Read by {n}"))
                                    .unwrap_or_default(),
                                b.subtitle
                                    .as_deref()
                                    .map(|sub| format!(" · {sub}"))
                                    .unwrap_or_default()
                            ))
                            .font(ty::meta())
                            .color(p.muted),
                        ),
                )
                .child(action),
        );
    }
    card
}

fn libro_catalog(s: &AppState, p: &Palette) -> El {
    let mut out = col().w_full().gap(20.0);

    let connected = s.admin.libro_account.as_ref().is_some_and(|a| a.connected);
    let email_str = s
        .admin
        .libro_account
        .as_ref()
        .and_then(|a| a.email.as_deref())
        .unwrap_or("Not connected");

    let connect_card = col()
        .w_full()
        .padding(20.0)
        .gap(14.0)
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
                        .gap(2.0)
                        .child(
                            text("Libro.fm account")
                                .font(ty::section_title())
                                .color(p.primary),
                        )
                        .child(
                            text(if connected {
                                format!("Connected as {email_str}")
                            } else {
                                "Sign in with your Libro.fm account to import DRM-free purchases"
                                    .into()
                            })
                            .font(ty::caption())
                            .color(p.secondary),
                        ),
                )
                .children(connected.then(|| {
                    secondary_button(
                        "gb-libro-refresh",
                        "Sync purchases",
                        Some(&icons::REFRESH),
                        false,
                        p,
                        |s: &mut AppState| s.refresh_libro_account(),
                    )
                })),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .flex_wrap()
                .child(
                    text_input(&s.admin.libro_email_input, ty::caption())
                        .key("gb-libro-email")
                        .label("Libro.fm email")
                        .placeholder("Email address", p.muted)
                        .color(p.primary)
                        .w(220.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.admin.libro_email_input),
                )
                .child(
                    text_input(&s.admin.libro_password_input, ty::caption())
                        .key("gb-libro-pw")
                        .label("Libro.fm password")
                        .placeholder("Password", p.muted)
                        .color(p.primary)
                        .w(200.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .secure()
                        .on_edit(|s: &mut AppState| &mut s.admin.libro_password_input),
                )
                .child(primary_button(
                    "gb-libro-connect",
                    if connected {
                        "Add account"
                    } else {
                        "Connect Libro.fm"
                    },
                    Some(&icons::CHECK),
                    p,
                    |s: &mut AppState| s.connect_libro_account(),
                )),
        );
    out = out
        .child(connect_card)
        .child(crate::admin_actions::tools::libro(s, p));

    let q = s.admin.get_books_filter.text.trim().to_lowercase();
    let books: Vec<_> = s
        .admin
        .libro_account
        .as_ref()
        .map(|a| {
            a.books
                .iter()
                .filter(|b| {
                    q.is_empty()
                        || b.title.to_lowercase().contains(&q)
                        || b.authors.iter().any(|au| au.to_lowercase().contains(&q))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut list_card = col()
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text(format!("Libro.fm purchases ({})", books.len()))
                .font(ty::section_title())
                .color(p.primary),
        );

    if books.is_empty() {
        list_card = list_card.child(
            text("No Libro.fm titles loaded yet")
                .font(ty::caption())
                .color(p.muted),
        );
    } else {
        for b in books {
            let authors = if b.authors.is_empty() {
                "Unknown author".to_owned()
            } else {
                b.authors.join(", ")
            };
            let dur = b
                .audiobook_info
                .duration
                .filter(|d| *d > 0.0)
                .map(format_duration_human)
                .unwrap_or_else(|| "—".into());
            let isbn = b.isbn.clone();
            let key = if s
                .admin
                .libro_account
                .as_ref()
                .is_some_and(|v| v.accounts.len() > 1)
            {
                format!("{}-{}", b.account_email, b.isbn)
            } else {
                isbn.clone()
            };
            let email = b.account_email.clone();
            let title = b.title.clone();
            let action = if let Some(local_id) = b.local_book_id.clone() {
                secondary_button(
                    format!("gb-libro-open-{key}"),
                    "Open in library",
                    Some(&icons::BOOK_OPEN),
                    false,
                    p,
                    move |s: &mut AppState| s.open_book(local_id.clone()),
                )
                .h(30.0)
                .px(12.0)
            } else {
                primary_button(
                    format!("gb-libro-imp-{key}"),
                    "Import to server",
                    Some(&icons::DOWNLOAD),
                    p,
                    move |s: &mut AppState| s.import_libro_book(&isbn, &email, &title),
                )
                .h(30.0)
                .px(12.0)
            };

            list_card = list_card.child(
                row()
                    .w_full()
                    .py(12.0)
                    .justify_between()
                    .center_y()
                    .gap(12.0)
                    .flex_wrap()
                    .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                    .child(
                        col()
                            .gap(3.0)
                            .grow(1.0)
                            .min_w(260.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .center_y()
                                    .child(text(&b.title).font(ty::body_medium()).color(p.primary))
                                    .children(b.local_book_id.is_some().then(|| {
                                        el().px(7.0)
                                            .py(2.0)
                                            .radius(6.0)
                                            .fill(p.positive.alpha(0.14))
                                            .child(
                                                text("In library")
                                                    .font(ty::meta())
                                                    .color(p.positive),
                                            )
                                    })),
                            )
                            .child(
                                text(format!(
                                    "{authors} · {dur} · {} · {} · {}",
                                    b.audiobook_info.narrators.join(", "),
                                    b.account_email,
                                    b.isbn
                                ))
                                .wrap()
                                .font(ty::meta())
                                .color(p.muted),
                            ),
                    )
                    .child(action)
                    .child(crate::admin_actions::tools::purchase(s, p, b)),
            );
        }
    }

    out.child(list_card)
}

/// Book Gift Share modal overlay (opened from Book Folio when Book Gifts is enabled).
pub fn gift_modal(s: &AppState, p: &Palette) -> El {
    let Some(book_id) = &s.admin.gift_modal_book_id else {
        return el();
    };
    let Some(book) = s.book_by_id(book_id) else {
        return el();
    };
    let assets = s
        .admin
        .gift_selection
        .as_ref()
        .map_or("Checking available files…", |selection| {
            selection.summary.as_str()
        });

    let mut dialog = col()
        .key("gift-modal-dialog")
        .w(480.0)
        .padding(24.0)
        .gap(16.0)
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
                        .child(text("Gift book").font(ty::section_title()).color(p.primary))
                        .child(
                            text(format!(
                                "Share a temporary direct-transfer link for {}",
                                book.title
                            ))
                            .font(ty::caption())
                            .color(p.muted),
                        ),
                )
                .child(
                    el().key("gift-close-btn")
                        .role("button")
                        .label("Close gift dialog")
                        .size(28.0, 28.0)
                        .center()
                        .radius(8.0)
                        .hover(p.hover_bg)
                        .on_press(|s: &mut AppState| s.close_gift_modal())
                        .child(icon(&icons::CLOSE, 14.0).color(p.muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .padding(14.0)
                .gap(4.0)
                .radius(10.0)
                .fill(p.raised_bg)
                .border(1.0, p.hairline)
                .child(text("Included assets").font(ty::meta()).color(p.muted))
                .child(text(assets).font(ty::caption()).color(p.primary)),
        );

    if let Some(link) = &s.admin.gift_generated_link {
        dialog = dialog.child(
            col()
                .w_full()
                .padding(14.0)
                .gap(6.0)
                .radius(10.0)
                .fill(p.raised_bg)
                .border(1.0, p.accent.alpha(0.45))
                .child(
                    text(if s.demo_mode {
                        "Demo"
                    } else {
                        "Gift link · expires in 15 minutes"
                    })
                    .font(ty::meta())
                    .color(p.accent),
                )
                .child(
                    text(link)
                        .font(ty::mono())
                        .color(p.primary)
                        .selectable(true)
                        .wrap_anywhere(),
                ),
        );
    }

    dialog = dialog.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .pt(8.0)
            .child(secondary_button(
                "gift-cancel",
                "Close",
                None,
                false,
                p,
                |s: &mut AppState| s.close_gift_modal(),
            ))
            .children(
                (s.admin.gift_generated_link.is_none() && s.admin.gift_selection.is_some()).then(
                    || {
                        primary_button(
                            "gift-create-btn",
                            if s.admin.gift_sending {
                                "Creating…"
                            } else if s.demo_mode {
                                "Preview"
                            } else {
                                "Create gift link"
                            },
                            Some(&icons::CHECK),
                            p,
                            |s: &mut AppState| s.create_gift_link(),
                        )
                    },
                ),
            ),
    );

    el().key("gift-modal-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.52))
        .child(dialog)
}

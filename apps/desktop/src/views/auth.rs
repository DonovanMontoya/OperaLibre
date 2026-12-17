use rune::{El, ScrollSpec, col, el, icon, row, text, text_input};

use crate::icons;
use crate::state::{AppState, AuthMode};
use crate::theme::{Palette, ty};
use crate::views::{primary_button, secondary_button};

pub fn view(s: &AppState, p: &Palette, height: f32) -> El {
    let compact = height < 560.0;
    let jelly = s.sources.jellyfin_login;
    let is_setup = !jelly && matches!(s.auth_mode, AuthMode::SetupOwner { .. });
    let token_required = !jelly
        && matches!(
            s.auth_mode,
            AuthMode::SetupOwner {
                token_required: true
            }
        );

    let status_text = match s.server_reachable {
        Some(true) => ("Server reachable", p.positive),
        Some(false) => ("Unreachable", p.negative),
        None => ("Not connected", p.muted),
    };

    let field_box = |key: &'static str,
                     label: &'static str,
                     placeholder: &'static str,
                     value: &rune::TextEdit,
                     masked: bool,
                     on_edit: fn(&mut AppState) -> &mut rune::TextEdit| {
        let mut input = text_input(value, ty::body())
            .key(key)
            .label(label)
            .placeholder(placeholder, p.muted)
            .color(p.primary)
            .w_full()
            .h(40.0)
            .px(12.0)
            .py(10.0)
            .radius(8.0)
            .fill(p.input_bg)
            .border(1.0, p.hairline_strong)
            .on_edit(on_edit)
            .on_submit(|s: &mut AppState, _| s.submit_auth());
        if masked {
            input = input.secure();
        }
        col()
            .w_full()
            .gap(4.0)
            .child(text(label).font(ty::caption()).color(p.secondary))
            .child(input)
    };

    let mut form = col()
        .w_full()
        .gap(if compact { 10.0 } else { 16.0 })
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text("Server address")
                                .font(ty::caption())
                                .color(p.secondary),
                        )
                        .child(
                            el().key("check-server")
                                .role("button")
                                .label("Test connection")
                                .px(8.0)
                                .py(4.0)
                                .radius(6.0)
                                .hover(p.hover_bg)
                                .on_press(|s: &mut AppState| s.probe_server())
                                .child(text("Test connection").font(ty::caption()).color(p.accent)),
                        ),
                )
                .child(
                    text_input(&s.server_input, ty::mono())
                        .key("auth-server")
                        .label("Server address")
                        .placeholder("http://127.0.0.1:4920", p.muted)
                        .color(p.primary)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .py(12.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.server_input)
                        .on_submit(|s: &mut AppState, _| s.probe_server()),
                ),
        )
        .child(field_box(
            "auth-username",
            if is_setup {
                "Owner username"
            } else {
                "Username"
            },
            "Username",
            &s.username_input,
            false,
            |s: &mut AppState| &mut s.username_input,
        ))
        .child(field_box(
            "auth-password",
            "Password",
            "Password",
            &s.password_input,
            true,
            |s: &mut AppState| &mut s.password_input,
        ));

    if token_required {
        form = form.child(field_box(
            "auth-setup-token",
            "Setup token",
            "One-time server console token",
            &s.setup_token_input,
            false,
            |s: &mut AppState| &mut s.setup_token_input,
        ));
    }

    if let Some(err) = &s.auth_error {
        form = form.child(
            row()
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(8.0)
                .fill(p.negative.alpha(0.10))
                .border(1.0, p.negative.alpha(0.28))
                .child(
                    text(err.clone())
                        .font(ty::caption())
                        .color(p.negative)
                        .wrap(),
                ),
        );
    }

    let submit_label = if s.auth_busy {
        "Connecting…"
    } else if is_setup {
        "Create owner account"
    } else {
        "Sign in"
    };

    let card = col()
        .key("auth-card")
        .w(440.0)
        .padding(if compact { 18.0 } else { 24.0 })
        .gap(if compact { 10.0 } else { 20.0 })
        .radius(16.0)
        .continuous_corners()
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .shadow(4.0, 20.0, p.shadow_card)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(icon(&icons::CREST, 16.0).color(p.primary))
                        .child(text("OperaLibre").font(ty::wordmark()).color(p.primary)),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(6.0, 6.0).radius(3.0).fill(status_text.1))
                        .child(text(status_text.0).font(ty::meta()).color(p.muted)),
                ),
        )
        .child(
            row()
                .gap(8.)
                .flex_wrap()
                .child(secondary_button(
                    "source-opera",
                    "OperaLibre",
                    None,
                    !jelly,
                    p,
                    |s| s.choose_login(false),
                ))
                .child(secondary_button(
                    "source-jelly",
                    "Jellyfin",
                    None,
                    jelly,
                    p,
                    |s| s.choose_login(true),
                ))
                .child(crate::sources::local_button(p)),
        )
        .child(crate::sources::profiles(s, p))
        .child(
            text(if jelly {
                "Connect to your Jellyfin audiobook library"
            } else if is_setup {
                "Create the owner account on your OperaLibre server"
            } else {
                "Connect to your self-hosted OperaLibre audiobook server"
            })
            .font(ty::body())
            .color(p.secondary)
            .wrap(),
        )
        .child(form)
        .child(
            primary_button("auth-submit", submit_label, None, p, |s: &mut AppState| {
                s.submit_auth()
            })
            .w_full()
            .h(40.0),
        )
        .child(el().w_full().h(1.0).fill(p.hairline))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("Try offline without a server")
                        .font(ty::caption())
                        .color(p.muted),
                )
                .child(
                    secondary_button(
                        "enter-demo-btn",
                        "Try demo",
                        Some(&icons::BOOK_OPEN),
                        false,
                        p,
                        |s: &mut AppState| s.enter_demo_mode(),
                    )
                    .h(32.0)
                    .px(12.0),
                ),
        );

    let titlebar = 40.0;
    let drag_band = el().w_full().h(titlebar).window_drag();
    let content = col()
        .w_full()
        .min_h((height - titlebar).max(0.0))
        .padding(16.0)
        .center()
        .child(card);
    let content = if compact || height < 760. || s.prefs.connections.has_profiles() {
        content.justify_start()
    } else {
        content
    };

    col()
        .key("auth-screen")
        .w_full()
        .h_full()
        .fill(p.stage_bg)
        .child(drag_band)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(content),
        )
}

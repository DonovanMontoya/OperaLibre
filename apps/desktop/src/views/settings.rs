use rune::{Color, ColorScheme, El, col, el, row, text};

use crate::icons;
use crate::models::{SPEED_PRESETS, format_speed};
use crate::state::AppState;
use crate::theme::{Palette, ty};
use crate::views::secondary_button;

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let server_label = if s.demo_mode {
        "On-device demo".to_owned()
    } else {
        s.session
            .as_ref()
            .map_or_else(|| "Not connected".into(), |sess| sess.server_url.clone())
    };
    let user_label = s
        .user
        .as_ref()
        .map(|u| {
            let role = if u.is_owner {
                "Owner"
            } else if u.is_admin {
                "Admin"
            } else {
                "Reader"
            };
            format!("{} · {role}", u.username)
        })
        .unwrap_or_else(|| "Signed out".into());

    let appearance_card = col()
        .w_full()
        .padding(20.0)
        .gap(16.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text("Appearance")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .flex_wrap()
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Theme").font(ty::body_medium()).color(p.primary))
                        .child(
                            text("Match macOS appearance or choose Light / Dark")
                                .font(ty::caption())
                                .color(p.muted),
                        ),
                )
                .child(
                    row()
                        .padding(4.0)
                        .gap(4.0)
                        .radius(8.0)
                        .fill(p.raised_bg)
                        .border(1.0, p.hairline)
                        .child(appearance_seg(
                            "theme-system",
                            "System",
                            ColorScheme::System,
                            s.appearance,
                            p,
                        ))
                        .child(appearance_seg(
                            "theme-light",
                            "Light",
                            ColorScheme::Light,
                            s.appearance,
                            p,
                        ))
                        .child(appearance_seg(
                            "theme-dark",
                            "Dark",
                            ColorScheme::Dark,
                            s.appearance,
                            p,
                        )),
                ),
        );

    let mut speed_row = row().gap(4.0).flex_wrap();
    for rate in SPEED_PRESETS {
        let active = (s.audio.speed - rate).abs() < 0.01;
        speed_row = speed_row.child(
            el().key(format!("set-speed-{rate}"))
                .role("button")
                .label(format_speed(rate))
                .h(32.0)
                .px(12.0)
                .center()
                .radius(8.0)
                .fill(if active { p.accent } else { p.raised_bg })
                .on_press(move |s: &mut AppState| s.set_speed(rate))
                .child(text(format_speed(rate)).font(ty::mono()).color(if active {
                    p.accent_ink
                } else {
                    p.secondary
                })),
        );
    }

    let playback_card = col()
        .w_full()
        .padding(20.0)
        .gap(16.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(text("Playback").font(ty::section_title()).color(p.primary))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .flex_wrap()
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Default narration speed")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text("Saved locally across sessions")
                                .font(ty::caption())
                                .color(p.muted),
                        ),
                )
                .child(speed_row),
        );

    let is_admin = s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner);
    let mut server_actions = row().gap(8.0).flex_wrap().child(
        secondary_button(
            "settings-refresh-lib",
            "Refresh catalogue",
            Some(&icons::REFRESH),
            false,
            p,
            |s: &mut AppState| s.refresh_library(),
        )
        .h(32.0)
        .px(12.0),
    );
    if is_admin && !s.demo_mode {
        server_actions = server_actions.child(
            secondary_button(
                "settings-rescan-lib",
                if s.rescanning {
                    "Rescanning…"
                } else {
                    "Rescan server folder"
                },
                Some(&icons::SERVER),
                false,
                p,
                |s: &mut AppState| s.rescan_library(),
            )
            .h(32.0)
            .px(12.0),
        );
    }
    server_actions = server_actions.child(
        el().key("settings-sign-out")
            .role("button")
            .label(if s.demo_mode {
                "Connect server"
            } else {
                "Sign out"
            })
            .h(32.0)
            .px(12.0)
            .center()
            .radius(8.0)
            .fill(p.negative.alpha(0.10))
            .border(1.0, p.negative.alpha(0.28))
            .hover(p.negative.alpha(0.18))
            .focusable(true)
            .on_press(|s: &mut AppState| s.sign_out())
            .child(
                text(if s.demo_mode {
                    "Connect server"
                } else {
                    "Sign out"
                })
                .font(ty::body_medium())
                .color(p.negative),
            ),
    );

    let server_card = col()
        .w_full()
        .padding(20.0)
        .gap(16.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text("Server & account")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            row()
                .w_full()
                .gap(32.0)
                .flex_wrap()
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Server").font(ty::meta()).color(p.muted))
                        .child(text(server_label).font(ty::mono()).color(p.primary)),
                )
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Account").font(ty::meta()).color(p.muted))
                        .child(text(user_label).font(ty::body_medium()).color(p.primary)),
                )
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Credentials").font(ty::meta()).color(p.muted))
                        .child(
                            text(if cfg!(target_os = "macos") {
                                "macOS Keychain"
                            } else if cfg!(target_os = "windows") {
                                "Windows Credential Manager"
                            } else {
                                "System Keyring"
                            })
                            .font(ty::caption())
                            .color(p.secondary),
                        ),
                ),
        )
        .child(server_actions);

    let shortcuts_card = col()
        .w_full()
        .padding(20.0)
        .gap(8.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text("Keyboard shortcuts")
                .font(ty::section_title())
                .color(p.primary)
                .pb(4.0),
        )
        .child(shortcut_row(&["Space"], "Play or pause", p))
        .child(shortcut_row(
            &["⌘", "←", "/", "→"],
            "Skip back 15s or forward 30s",
            p,
        ))
        .child(shortcut_row(
            &["⌘", "[", "/", "]"],
            "Previous or next chapter",
            p,
        ))
        .child(shortcut_row(&["⌘", "1–4"], "Switch primary views", p))
        .child(shortcut_row(&["⌘", "\\"], "Toggle sidebar", p))
        .child(shortcut_row(&["⌥", "⌘", "I"], "Toggle chapters drawer", p))
        .child(shortcut_row(&["⌘", "R"], "Refresh library", p))
        .child(shortcut_row(&["⌘", ","], "Open settings", p));

    col()
        .key("settings-page")
        .w_full()
        .max_w(840.0)
        .px(super::page_gutter(width))
        .pt(24.0)
        .gap(16.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .justify_between()
                .child(text("Settings").font(ty::page_title()).color(p.primary))
                .child(secondary_button(
                    "settings-check-update",
                    "Check for updates",
                    None,
                    false,
                    p,
                    AppState::check_for_updates,
                )),
        )
        .child(appearance_card)
        .child(playback_card)
        .child(server_card)
        .child(shortcuts_card)
}

fn appearance_seg(
    key: &'static str,
    label: &'static str,
    target: ColorScheme,
    current: ColorScheme,
    p: &Palette,
) -> El {
    let active = target == current;
    el().key(key)
        .role("button")
        .label(label)
        .h(28.0)
        .px(12.0)
        .center()
        .radius(6.0)
        .fill(if active {
            p.card_bg
        } else {
            Color::TRANSPARENT
        })
        .on_press_tx(move |s: &mut AppState, tx| s.set_appearance(target, tx))
        .child(
            text(label)
                .font(if active {
                    ty::body_medium()
                } else {
                    ty::caption()
                })
                .color(if active { p.primary } else { p.muted }),
        )
}

fn shortcut_row(keys: &[&'static str], desc: &'static str, p: &Palette) -> El {
    let mut caps = row().gap(4.0).center_y();
    for k in keys {
        if *k == "/" {
            caps = caps.child(text("/").font(ty::meta()).color(p.muted).px(2.0));
        } else {
            caps = caps.child(
                el().h(24.0)
                    .px(8.0)
                    .center()
                    .radius(6.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .child(text(*k).font(ty::mono()).color(p.primary)),
            );
        }
    }
    row()
        .w_full()
        .h(32.0)
        .justify_between()
        .center_y()
        .child(text(desc).font(ty::body()).color(p.secondary))
        .child(caps)
}

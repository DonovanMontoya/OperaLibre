use rune::{Color, ColorScheme, El, col, el, row, text, text_input};
use rune_kit::Switch;

use crate::icons;
use crate::models::{SPEED_PRESETS, format_speed};
use crate::state::AppState;
use crate::theme::{Palette, ty};
use crate::views::{primary_button, secondary_button};

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let server_label = if s.demo_mode {
        "On-device demo".to_owned()
    } else if s.sources.active() {
        s.audio
            .jellyfin
            .as_ref()
            .map_or_else(|| "On this Mac".into(), |j| j.base.clone())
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
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .flex_wrap()
                .pt(12.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Color vision palette")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text("Adjust accent and status hues for color-vision accessibility")
                                .font(ty::caption())
                                .color(p.muted),
                        ),
                )
                .child({
                    let mut segs = row()
                        .padding(4.0)
                        .gap(4.0)
                        .radius(8.0)
                        .fill(p.raised_bg)
                        .border(1.0, p.hairline);
                    for (id, label) in [
                        ("standard", "Standard"),
                        ("red-green", "Red-green"),
                        ("blue-yellow", "Blue-yellow"),
                        ("monochrome", "Mono"),
                    ] {
                        let active = s.prefs.color_vision == id;
                        segs = segs.child(
                            el().key(format!("vision-{id}"))
                                .role("button")
                                .label(label)
                                .h(26.0)
                                .px(10.0)
                                .center()
                                .radius(6.0)
                                .fill(if active {
                                    p.card_bg
                                } else {
                                    Color::TRANSPARENT
                                })
                                .on_press(move |s: &mut AppState| s.set_color_vision(id))
                                .child(text(label).font(ty::meta()).color(if active {
                                    p.primary
                                } else {
                                    p.secondary
                                })),
                        );
                    }
                    segs
                }),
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
        .child(
            col()
                .w_full()
                .gap(8.0)
                .pt(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(text("Reader emblem").font(ty::meta()).color(p.muted))
                .child({
                    let cur = s.user.as_ref().and_then(|u| u.avatar.as_deref());
                    let mut row_av = row().gap(6.0).flex_wrap();
                    for (id, label) in [
                        ("owl", "Owl"),
                        ("fox", "Fox"),
                        ("lantern", "Lantern"),
                        ("compass", "Compass"),
                        ("quill", "Quill"),
                        ("whale", "Whale"),
                        ("moth", "Moth"),
                        ("pine", "Pine"),
                    ] {
                        let active = cur == Some(id);
                        row_av = row_av.child(
                            el().key(format!("avatar-{id}"))
                                .role("button")
                                .label(label)
                                .px(10.0)
                                .py(5.0)
                                .radius(6.0)
                                .fill(if active {
                                    p.accent.alpha(0.16)
                                } else {
                                    p.raised_bg
                                })
                                .border(1.0, if active { p.accent } else { p.hairline })
                                .on_press(move |s: &mut AppState| s.set_avatar(Some(id)))
                                .child(text(label).font(ty::meta()).color(if active {
                                    p.primary
                                } else {
                                    p.secondary
                                })),
                        );
                    }
                    row_av
                }),
        )
        .child(server_actions);

    let kit = p.kit();
    let share_prog = s
        .user
        .as_ref()
        .and_then(|u| u.share_progress)
        .unwrap_or(false);
    let announce_fin = s
        .user
        .as_ref()
        .and_then(|u| u.announce_finishes)
        .unwrap_or(false);
    let notify_fin = s
        .user
        .as_ref()
        .and_then(|u| u.notify_finishes)
        .unwrap_or(false);

    let sharing_card = col()
        .w_full()
        .padding(20.0)
        .gap(14.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text("Household & sharing")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            Switch::new(share_prog)
                .label("Share reading progress with household readers")
                .on_toggle(move |s: &mut AppState| {
                    s.update_progress_sharing(!share_prog, announce_fin, notify_fin)
                })
                .build(&kit),
        )
        .child(
            Switch::new(announce_fin)
                .label("Announce when I finish a book")
                .on_toggle(move |s: &mut AppState| {
                    s.update_progress_sharing(share_prog, !announce_fin, notify_fin)
                })
                .build(&kit),
        )
        .child(
            Switch::new(notify_fin)
                .label("Show when others finish books in Listen Now")
                .on_toggle(move |s: &mut AppState| {
                    s.update_progress_sharing(share_prog, announce_fin, !notify_fin)
                })
                .build(&kit),
        );

    let mut scope_chips = row().gap(6.0).flex_wrap();
    for (scope_id, label) in [
        ("library", "Library"),
        ("progress", "Progress"),
        ("history", "History"),
        ("text", "Book text"),
        ("getBooks", "Get books"),
    ] {
        let on = s.admin.new_token_scopes.iter().any(|x| x == scope_id);
        let sid = scope_id.to_owned();
        scope_chips = scope_chips.child(
            el().key(format!("scope-{scope_id}"))
                .role("button")
                .label(label)
                .px(10.0)
                .py(5.0)
                .radius(6.0)
                .fill(if on {
                    p.accent.alpha(0.16)
                } else {
                    p.raised_bg
                })
                .border(1.0, if on { p.accent } else { p.hairline })
                .on_press(move |s: &mut AppState| s.toggle_new_token_scope(&sid))
                .child(text(label).font(ty::meta()).color(if on {
                    p.primary
                } else {
                    p.secondary
                })),
        );
    }

    let mut ai_card = col()
        .w_full()
        .padding(20.0)
        .gap(14.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text("Connected AI assistants")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            text(format!("Connect to {}/api/agent/mcp with the token below. Get books can prepare requests you confirm in Get Books.", s.session.as_ref().map(|v| v.normalized_base()).unwrap_or_else(|| "https://your-server".into()))).wrap().selectable(true)
                .font(ty::caption())
                .color(p.muted),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text_input(&s.admin.new_token_name, ty::caption())
                        .key("settings-token-name")
                        .label("Assistant name")
                        .placeholder("Assistant name (e.g. Claude)", p.muted)
                        .color(p.primary)
                        .w(220.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.admin.new_token_name),
                )
                .child(primary_button(
                    "settings-create-token",
                    "Create token",
                    Some(&icons::KEY),
                    p,
                    |s: &mut AppState| s.create_agent_token(),
                )),
        )
        .child(scope_chips);

    if let Some(secret) = &s.admin.revealed_agent_token {
        ai_card = ai_card.child(
            row()
                .w_full()
                .padding(12.0)
                .justify_between()
                .center_y()
                .gap(12.0)
                .radius(8.0)
                .fill(p.raised_bg)
                .border(1.0, p.accent.alpha(0.45))
                .child(
                    col()
                        .gap(2.0)
                        .grow(1.0)
                        .child(
                            text("Copy this token now — it is shown only once")
                                .font(ty::meta())
                                .color(p.accent),
                        )
                        .child(
                            text(secret)
                                .font(ty::mono())
                                .color(p.primary)
                                .selectable(true),
                        ),
                )
                .child(secondary_button(
                    "settings-dismiss-secret",
                    "Done",
                    None,
                    false,
                    p,
                    |s: &mut AppState| s.admin.revealed_agent_token = None,
                )),
        );
    }

    for tok in &s.admin.agent_tokens {
        let tid = tok.id.clone();
        ai_card = ai_card.child(
            row()
                .w_full()
                .py(10.0)
                .justify_between()
                .center_y()
                .gap(12.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(2.0)
                        .child(text(&tok.name).font(ty::body_medium()).color(p.primary))
                        .child(
                            text(format!(
                                "{} · created {}",
                                tok.scopes.join(", "),
                                tok.created_at
                            ))
                            .font(ty::meta())
                            .color(p.muted),
                        ),
                )
                .child(secondary_button(
                    format!("revoke-tok-{}", tok.id),
                    "Revoke",
                    None,
                    false,
                    p,
                    move |s: &mut AppState| s.delete_agent_token(&tid),
                )),
        );
    }

    let password_card = col()
        .w_full()
        .padding(20.0)
        .gap(14.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(
            text("Change password")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .flex_wrap()
                .center_y()
                .child(
                    text_input(&s.admin.current_pw_input, ty::caption())
                        .key("settings-cur-pw")
                        .label("Current password")
                        .placeholder("Current password", p.muted)
                        .color(p.primary)
                        .w(200.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .secure()
                        .on_edit(|s: &mut AppState| &mut s.admin.current_pw_input),
                )
                .child(
                    text_input(&s.admin.new_own_pw_input, ty::caption())
                        .key("settings-new-pw")
                        .label("New password")
                        .placeholder("At least 12 characters", p.muted)
                        .color(p.primary)
                        .w(200.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .secure()
                        .on_edit(|s: &mut AppState| &mut s.admin.new_own_pw_input),
                )
                .child(secondary_button(
                    "settings-save-pw",
                    "Update password",
                    Some(&icons::CHECK),
                    false,
                    p,
                    |s: &mut AppState| s.change_own_password(),
                )),
        );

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
        .child(shortcut_row(&["⌘", "1–5"], "Switch primary views", p))
        .child(shortcut_row(&["⌘", "\\"], "Toggle sidebar", p))
        .child(shortcut_row(
            &["⌥", "⌘", "I"],
            "Toggle chapters & queue drawer",
            p,
        ))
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
        .child(crate::sources::settings(s, p))
        .child(
            appearance_card
                .child(themes(s, p, false))
                .child(themes(s, p, true))
                .child(
                    Switch::new(s.prefs.reading.autoplay)
                        .label("Play when opening a book in progress")
                        .on_toggle(|s: &mut AppState| {
                            s.prefs.reading.autoplay = !s.prefs.reading.autoplay;

                            s.persist_prefs()
                        })
                        .build(&kit),
                )
                .child(
                    Switch::new(!s.prefs.reading.hide_previews)
                        .label("Audio previews")
                        .on_toggle(|s: &mut AppState| {
                            s.prefs.reading.hide_previews = !s.prefs.reading.hide_previews;
                            s.preview = None;
                            s.persist_prefs()
                        })
                        .build(&kit),
                )
                .child(
                    Switch::new(s.prefs.reading.remove_finished)
                        .label("Remove downloads when finished")
                        .on_toggle(|s: &mut AppState| {
                            s.prefs.reading.remove_finished = !s.prefs.reading.remove_finished;

                            s.persist_prefs()
                        })
                        .build(&kit),
                )
                .child(
                    Switch::new(!s.prefs.reading.no_page_motion)
                        .label("Page turn animation")
                        .on_toggle(|s: &mut AppState| {
                            s.prefs.reading.no_page_motion = !s.prefs.reading.no_page_motion;

                            s.persist_prefs()
                        })
                        .build(&kit),
                )
                .child(
                    row()
                        .gap(8.)
                        .flex_wrap()
                        .center_y()
                        .child(text("Follow timing").font(ty::caption()).color(p.secondary))
                        .children(
                            ["Relaxed", "Balanced", "Aggressive"]
                                .into_iter()
                                .enumerate()
                                .map(|(n, label)| {
                                    secondary_button(
                                        format!("follow-timing-{n}"),
                                        label,
                                        None,
                                        s.prefs.reading.follow_timing == n as u8,
                                        p,
                                        move |s| {
                                            s.prefs.reading.follow_timing = n as u8;
                                            s.persist_prefs()
                                        },
                                    )
                                }),
                        ),
                )
                .child(
                    Switch::new(!s.prefs.reading.hide_games)
                        .label("Show Games in sidebar")
                        .on_toggle(|s: &mut AppState| {
                            s.prefs.reading.hide_games = !s.prefs.reading.hide_games;
                            s.persist_prefs();
                        })
                        .build(&kit),
                )
                .child(
                    Switch::new(s.prefs.stronger_cues)
                        .label("Stronger visual cues")
                        .on_toggle(|s: &mut AppState| {
                            s.prefs.stronger_cues = !s.prefs.stronger_cues;
                            s.persist_prefs()
                        })
                        .build(&kit),
                ),
        )
        .children((!s.sources.active()).then(|| {
            col()
                .w_full()
                .gap(12.)
                .padding(20.)
                .radius(12.)
                .fill(p.card_bg)
                .child(
                    text("Beta features")
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .child(
                    Switch::new(s.clips_enabled())
                        .label("Audio clips")
                        .on_toggle(|s: &mut AppState| {
                            let value = !s.clips_enabled();
                            if s.demo_mode {
                                s.listening.demo_clips = Some(value)
                            } else {
                                s.prefs.clips_enabled = value;
                                s.persist_prefs()
                            }
                            if !value {
                                s.edit_clip(None);
                                s.detail_tab = crate::state::DetailTab::Chapters;
                            }
                        })
                        .build(&kit),
                )
                .child(
                    text("Turning off clips keeps your saved passages.")
                        .font(ty::caption())
                        .color(p.secondary),
                )
        }))
        .child(playback_card)
        .children((!s.sources.active()).then_some(sharing_card))
        .child(crate::gifts::settings(s, p))
        .children((!s.sources.active()).then_some(ai_card))
        .child(server_card)
        .children((!s.sources.active()).then_some(password_card))
        .child(shortcuts_card)
        .child(secondary_button(
            "privacy",
            "Privacy policy ↗",
            None,
            false,
            p,
            |s| {
                if std::process::Command::new("/usr/bin/open")
                    .arg("https://donovanmontoya.github.io/OperaLibre/privacy-policy.html")
                    .spawn()
                    .is_err()
                {
                    s.show_toast("Could not open the privacy policy", true);
                }
            },
        ))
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

fn themes(s: &AppState, p: &Palette, dark: bool) -> El {
    let mut bar = row().w_full().center_y().flex_wrap().gap(6.).child(
        text(if dark { "Dark" } else { "Light" })
            .font(ty::body_medium())
            .color(p.primary),
    );
    let (choices, current) = if dark {
        (crate::theme::DARK_THEMES, &s.prefs.dark_theme)
    } else {
        (crate::theme::LIGHT_THEMES, &s.prefs.light_theme)
    };
    for (id, label) in choices {
        bar = bar.child(secondary_button(
            format!("theme-{id}"),
            label,
            None,
            current == id,
            p,
            move |s| {
                if dark {
                    s.prefs.dark_theme = id.into()
                } else {
                    s.prefs.light_theme = id.into()
                }
                s.persist_prefs();
            },
        ));
    }
    bar
}

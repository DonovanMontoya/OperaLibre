use rune::{Color, El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{ControlSize, Slider};

use crate::covers::cover_art;
use crate::icons;
use crate::models::{SPEED_PRESETS, format_clock, format_duration_human, format_speed};
use crate::state::{AppState, DockScrubPreview, OpenPopover, Screen};
use crate::theme::{Palette, ty};
use crate::views::secondary_button;

fn controls(s: &AppState, book: &crate::models::Book, p: &Palette, desk: bool) -> (String, El, El) {
    let k = p.kit();
    let diameter = if desk { 72.0 } else { 36.0 };
    let is_playing = s.audio.is_playing();
    let preview = s
        .scrub_preview
        .as_ref()
        .filter(|preview| preview.book_id == book.id);
    let position = preview.map_or(s.audio.book_position, |preview| preview.book_seconds);
    let chapter_index = preview.map_or_else(
        || book.chapter_index_at(position),
        |preview| preview.chapter_index,
    );
    let chapter = chapter_index.and_then(|index| book.chapters.get(index));
    let total = book.total_duration();
    let chapter_range = book.playback_range(chapter_index);
    let (start, end) = chapter_range.unwrap_or((0.0, total.max(1.0)));
    let duration = end - start;
    let elapsed = (position - start).clamp(0.0, duration);
    let remaining = duration - elapsed;
    let chapter = chapter.map_or_else(
        || book.display_author().to_owned(),
        |chapter| chapter.title.clone(),
    );

    let transport = row()
        .key("dock-transport")
        .gap(4.0)
        .center_y()
        .child(dock_icon_btn(
            "dock-prev-ch",
            "Previous chapter",
            &icons::PREV_CH,
            p,
            |s: &mut AppState| s.jump_chapter_delta(-1),
        ))
        .child(skip_btn(
            "dock-back-15",
            "Back 15 seconds",
            "-15",
            &icons::SKIP_BACK,
            p,
            |s: &mut AppState| s.skip_active(-15.0),
        ))
        .child(
            el().key("dock-play-pause")
                .role("button")
                .label(if is_playing { "Pause" } else { "Play" })
                .size(diameter, diameter)
                .radius(diameter * 0.5)
                .fill(p.accent)
                .hover(p.accent.alpha(0.9))
                .press(p.accent.alpha(0.82))
                .center()
                .focusable(true)
                .on_press(|s: &mut AppState| s.toggle_playback())
                .child(
                    icon(
                        if is_playing {
                            &icons::PAUSE
                        } else {
                            &icons::PLAY
                        },
                        diameter * 0.45,
                    )
                    .color(p.accent_ink),
                ),
        )
        .child(skip_btn(
            "dock-fwd-30",
            "Forward 30 seconds",
            "+30",
            &icons::SKIP_FWD,
            p,
            |s: &mut AppState| s.skip_active(30.0),
        ))
        .child(dock_icon_btn(
            "dock-next-ch",
            "Next chapter",
            &icons::NEXT_CH,
            p,
            |s: &mut AppState| s.jump_chapter_delta(1),
        ));

    let scrub_book = book.id.clone();
    let slider = Slider::new("dock-scrubber", elapsed as f32)
        .range(0.0..=duration as f32)
        .step(1.0)
        .label(if chapter_range.is_some() {
            "Chapter playback position"
        } else {
            "Book playback position"
        })
        .value_text(format!(
            "{} of {}",
            format_clock(elapsed),
            format_clock(duration)
        ))
        .hide_label()
        .control_size(ControlSize::Small)
        .fill()
        .on_change(move |s: &mut AppState, elapsed, done| {
            if s.audio.active_book_id.as_deref() != Some(scrub_book.as_str()) {
                return;
            }
            let book_seconds = start + f64::from(elapsed).clamp(0.0, duration);
            if done {
                s.scrub_preview = None;
                s.seek_active(book_seconds);
            } else {
                s.scrub_preview = Some(DockScrubPreview {
                    book_id: scrub_book.clone(),
                    chapter_index,
                    book_seconds,
                });
            }
        })
        .on_cancel(|s: &mut AppState| s.scrub_preview = None)
        .build(&k)
        .grow(1.0)
        .shrink();

    let scrubber = row()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text(format_clock(elapsed))
                .font(ty::mono())
                .color(p.secondary)
                .w(52.0),
        )
        .child(slider)
        .child(
            text(format!("-{}", format_clock(remaining)))
                .font(ty::mono())
                .color(p.muted)
                .w(56.0),
        );

    (chapter, transport, scrubber)
}

pub fn player_view(s: &AppState, p: &Palette, width: f32, height: f32, desk: bool) -> El {
    let Some(book) = s.active_book() else {
        return el();
    };
    let (chapter, transport, scrubber) = controls(s, book, p, desk);
    let wide = desk || width >= 550.0;
    let cover_size = if wide {
        (width * 0.34).min(height - 120.0).min(460.0)
    } else {
        (height - 212.0).min(width - 48.0).min(360.0)
    };
    let mut bar = row().w_full().center_y().gap(8.0);
    if desk {
        bar = bar
            .child(el().grow(1.0).h(40.0).window_drag())
            .child(
                el().key("desk-float")
                    .role("button")
                    .label("Floating player")
                    .h(36.0)
                    .px(16.0)
                    .radius(8.0)
                    .fill(p.raised_bg)
                    .hover(p.hover_bg)
                    .focusable(true)
                    .center()
                    .on_press_tx(AppState::open_player)
                    .child(
                        text("Floating player")
                            .font(ty::body_medium())
                            .color(p.primary),
                    ),
            )
            .child(secondary_button(
                "desk-close",
                "Exit desk mode",
                Some(&icons::CLOSE),
                false,
                p,
                AppState::toggle_desk,
            ));
    } else {
        bar = bar
            .child(dock_icon_btn(
                "player-return",
                "Return to OperaLibre",
                &icons::CHEVRON_LEFT,
                p,
                AppState::return_to_app,
            ))
            .child(
                text(book.title.clone())
                    .font(ty::body_medium())
                    .color(p.primary)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(secondary_button(
                "player-speed",
                format_speed(s.audio.speed),
                None,
                false,
                p,
                |s| {
                    let speed = SPEED_PRESETS
                        .into_iter()
                        .find(|rate| *rate > s.audio.speed + 0.001)
                        .unwrap_or(SPEED_PRESETS[0]);
                    s.set_speed(speed);
                },
            ));
    }
    let mut info = col()
        .gap(if desk { 20.0 } else { 8.0 })
        .min_w(0.0)
        .child(
            text(chapter)
                .font(if desk {
                    ty::hero_title()
                } else {
                    ty::body_medium()
                })
                .color(p.primary)
                .truncate(),
        )
        .child(
            text(book.display_author().to_owned())
                .font(if desk {
                    ty::section_title()
                } else {
                    ty::caption()
                })
                .color(p.secondary)
                .truncate(),
        );
    if desk {
        info = info.child(
            text(book.title.clone())
                .font(ty::body_medium())
                .color(p.muted)
                .truncate(),
        );
    }
    info = info
        .child(scrubber.w_full())
        .child(row().w_full().center().child(transport))
        .child(super::chapter_progress_rail(
            book,
            s.audio.book_position,
            p,
            4.0,
        ));
    let mut stage = if wide { row() } else { col() };
    stage = stage
        .w_full()
        .grow(1.0)
        .center()
        .gap(if desk { 40.0 } else { 12.0 });
    if cover_size >= 56.0 {
        stage = stage.child(cover_art(book, &s.covers, cover_size, 12.0));
    }
    stage = stage.child(if wide {
        info.grow(1.0).shrink()
    } else {
        info.w_full()
    });
    col()
        .key(if desk { "desk-mode" } else { "floating-player" })
        .w_full()
        .h_full()
        .fill(p.stage_bg)
        .padding(if desk { 28.0 } else { 12.0 })
        .child(bar)
        .child(stage)
}

pub fn floating_dock(s: &AppState, p: &Palette, compact: bool) -> El {
    let Some(book) = s.active_book() else {
        return el();
    };
    let k = p.kit();
    let (chapter, transport, scrubber) = controls(s, book, p, false);
    let open_id = book.id.clone();

    let mut book_identity = row()
        .key("dock-book-identity")
        .role("button")
        .label(format!("Open {}", book.title))
        .gap(12.0)
        .center_y()
        .radius(8.0)
        .hover(p.hover_bg)
        .padding(4.0)
        .focusable(true)
        .on_press(move |s: &mut AppState| s.open_book(open_id.clone()))
        .child(cover_art(book, &s.covers, 44.0, 6.0))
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
                .child(text(chapter).font(ty::caption()).color(p.muted).truncate()),
        );

    book_identity = if compact {
        book_identity.grow(1.0).shrink().min_w(0.0)
    } else {
        book_identity.w(224.0)
    };

    let speed_active = s.popover == OpenPopover::Speed || (s.audio.speed - 1.0).abs() > 0.01;
    let sleep_active = s.popover == OpenPopover::Sleep || s.audio.sleep_timer.is_active();

    let right_controls = row()
        .key("dock-extra-controls")
        .gap(4.0)
        .child(dock_icon_btn(
            "dock-desk",
            "Desk mode",
            &icons::FOCUS,
            p,
            AppState::toggle_desk,
        ))
        .center_y()
        .child(
            el().key("dock-speed-btn")
                .role("button")
                .label("Playback speed")
                .h(28.0)
                .px(8.0)
                .center()
                .radius(6.0)
                .fill(if speed_active {
                    p.active_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if speed_active {
                        p.hairline_strong
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| {
                    s.popover = if s.popover == OpenPopover::Speed {
                        OpenPopover::None
                    } else {
                        OpenPopover::Speed
                    };
                })
                .child(
                    text(format_speed(s.audio.speed))
                        .font(ty::mono())
                        .color(if speed_active { p.accent } else { p.secondary }),
                ),
        )
        .children(
            crate::reader::available(book, s.demo_mode).map(|(_, can_follow)| {
                let bid = book.id.clone();
                let in_reader = s.screen == crate::state::Screen::Reader;
                row()
                    .key("dock-readalong-btn")
                    .role("button")
                    .label(if can_follow {
                        "Open Read-Along"
                    } else {
                        "Open Ebook"
                    })
                    .h(28.0)
                    .px(8.0)
                    .gap(4.0)
                    .center_y()
                    .radius(6.0)
                    .fill(if in_reader {
                        p.active_bg
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(
                        1.0,
                        if in_reader {
                            p.hairline_strong
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .hover(p.hover_bg)
                    .focusable(true)
                    .on_press(move |s: &mut AppState| {
                        if s.screen == crate::state::Screen::Reader {
                            s.go_back();
                        } else {
                            s.open_reader(&bid, can_follow);
                        }
                    })
                    .child(icon(&icons::BOOK_OPEN, 14.0).color(if in_reader {
                        p.accent
                    } else {
                        p.muted
                    }))
            }),
        )
        .child(
            row()
                .key("dock-sleep-btn")
                .role("button")
                .label("Sleep timer")
                .h(28.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(6.0)
                .fill(if sleep_active {
                    p.active_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if sleep_active {
                        p.hairline_strong
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(p.hover_bg)
                .focusable(true)
                .on_press(|s: &mut AppState| {
                    s.popover = if s.popover == OpenPopover::Sleep {
                        OpenPopover::None
                    } else {
                        OpenPopover::Sleep
                    };
                })
                .child(icon(&icons::MOON, 14.0).color(if sleep_active {
                    p.accent
                } else {
                    p.muted
                }))
                .child(
                    text(s.audio.sleep_timer.label())
                        .font(ty::mono())
                        .color(if sleep_active { p.accent } else { p.secondary }),
                ),
        )
        .children(s.clips_enabled().then(|| {
            dock_icon_btn(
                "dock-quick-clip",
                "Save clip",
                &icons::BOOKMARK,
                p,
                |s: &mut AppState| s.quick_save_clip(None, None),
            )
        }))
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(dock_icon_btn(
                    "dock-mute",
                    if s.audio.muted { "Unmute" } else { "Mute" },
                    if s.audio.muted || s.audio.master_volume < 0.01 {
                        &icons::VOLUME_MUTE
                    } else {
                        &icons::VOLUME
                    },
                    p,
                    |s: &mut AppState| s.audio.toggle_mute(),
                ))
                .child(
                    Slider::new(
                        "dock-volume",
                        if s.audio.muted {
                            0.0
                        } else {
                            s.audio.master_volume
                        },
                    )
                    .range(0.0..=1.0)
                    .step(0.02)
                    .label("Volume")
                    .hide_label()
                    .control_size(ControlSize::Small)
                    .width(64.0)
                    .on_change(|s: &mut AppState, val: f32, _done: bool| s.set_master_volume(val))
                    .build(&k),
                ),
        );

    let contents = if compact {
        col()
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(book_identity)
                    .child(right_controls),
            )
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(transport)
                    .child(scrubber.grow(1.0).shrink()),
            )
    } else {
        row()
            .gap(16.0)
            .center_y()
            .child(book_identity)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .items_center()
                    .gap(4.0)
                    .child(transport)
                    .child(scrubber.w_full()),
            )
            .child(right_controls)
    };
    let shell = el().key("floating-dock-shell");
    let shell = if compact {
        shell.w_full().px(16.0).pt(6.0).pb(12.0)
    } else if s.screen == Screen::Reader {
        shell.w_full().px(24.0).pt(6.0).pb(16.0)
    } else {
        shell.pin(Some(24.0), None, Some(24.0), Some(16.0))
    };
    shell.child(
        contents
            .key("floating-dock")
            .w_full()
            .px(16.0)
            .py(if compact { 8.0 } else { 12.0 })
            .radius(16.0)
            .continuous_corners()
            .fill(p.dock_bg)
            .border(1.0, p.hairline_strong)
            .shadow(8.0, 24.0, p.shadow_float),
    )
}

fn dock_icon_btn(
    key: &'static str,
    label: &'static str,
    ic: &'static rune::Icon,
    p: &Palette,
    on_press: fn(&mut AppState),
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(32.0, 32.0)
        .radius(8.0)
        .center()
        .hover(p.hover_bg)
        .press(p.press_bg)
        .focusable(true)
        .on_press(on_press)
        .child(icon(ic, 16.0).color(p.secondary))
}

fn skip_btn(
    key: &'static str,
    label: &'static str,
    tag: &'static str,
    ic: &'static rune::Icon,
    p: &Palette,
    on_press: fn(&mut AppState),
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(32.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(8.0)
        .hover(p.hover_bg)
        .press(p.press_bg)
        .focusable(true)
        .on_press(on_press)
        .child(icon(ic, 16.0).color(p.secondary))
        .child(text(tag).font(ty::mono()).color(p.muted))
}

pub fn active_popover(s: &AppState, p: &Palette, compact: bool, right_inset: f32) -> El {
    let bottom = if compact { 128.0 } else { 108.0 };
    match s.popover {
        OpenPopover::None => el(),
        OpenPopover::Speed => {
            let mut presets = row().gap(4.0).flex_wrap();
            for rate in SPEED_PRESETS {
                let active = (s.audio.speed - rate).abs() < 0.01;
                presets = presets.child(
                    el().key(format!("speed-{rate}"))
                        .role("button")
                        .label(format_speed(rate))
                        .h(32.0)
                        .px(12.0)
                        .center()
                        .radius(8.0)
                        .fill(if active { p.accent } else { p.raised_bg })
                        .hover(if active { p.accent } else { p.hover_bg })
                        .on_press(move |s: &mut AppState| s.set_speed(rate))
                        .child(text(format_speed(rate)).font(ty::mono()).color(if active {
                            p.accent_ink
                        } else {
                            p.primary
                        })),
                );
            }

            col()
                .key("speed-popover")
                .pin(None, None, Some(right_inset + 144.0), Some(bottom))
                .w(240.0)
                .padding(16.0)
                .gap(12.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline_strong)
                .shadow(8.0, 24.0, p.shadow_float)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text("Playback speed")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text(format_speed(s.audio.speed))
                                .font(ty::mono())
                                .color(p.accent),
                        ),
                )
                .child(presets)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            el().key("speed-slower")
                                .role("button")
                                .label("Slower")
                                .grow(1.0)
                                .h(32.0)
                                .center()
                                .radius(8.0)
                                .fill(p.raised_bg)
                                .border(1.0, p.hairline)
                                .hover(p.hover_bg)
                                .on_press(|s: &mut AppState| s.bump_speed(-1))
                                .child(text("-0.05×").font(ty::mono()).color(p.secondary)),
                        )
                        .child(
                            el().key("speed-faster")
                                .role("button")
                                .label("Faster")
                                .grow(1.0)
                                .h(32.0)
                                .center()
                                .radius(8.0)
                                .fill(p.raised_bg)
                                .border(1.0, p.hairline)
                                .hover(p.hover_bg)
                                .on_press(|s: &mut AppState| s.bump_speed(1))
                                .child(text("+0.05×").font(ty::mono()).color(p.secondary)),
                        ),
                )
        }
        OpenPopover::Sleep => {
            let mut opts = col().w_full().gap(4.0);
            for (mins, label) in [
                (0, "Off"),
                (5, "5 minutes"),
                (15, "15 minutes"),
                (30, "30 minutes"),
                (45, "45 minutes"),
                (60, "60 minutes"),
            ] {
                opts = opts.child(
                    row()
                        .key(format!("sleep-{mins}"))
                        .role("button")
                        .label(label)
                        .w_full()
                        .h(32.0)
                        .px(8.0)
                        .center_y()
                        .justify_between()
                        .radius(8.0)
                        .hover(p.hover_bg)
                        .on_press(move |s: &mut AppState| {
                            s.listening_timer(mins);
                            s.audio.set_sleep_minutes(mins);
                            s.popover = OpenPopover::None;
                        })
                        .child(text(label).font(ty::body()).color(p.primary)),
                );
            }
            opts = opts.child(
                row()
                    .key("sleep-eoc")
                    .role("button")
                    .label("End of current chapter")
                    .w_full()
                    .h(32.0)
                    .px(8.0)
                    .center_y()
                    .radius(8.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .hover(p.hover_bg)
                    .on_press(|s: &mut AppState| {
                        if let Some(book) = s.active_book().cloned() {
                            s.audio.set_sleep_end_of_chapter(&book);
                        }
                        s.popover = OpenPopover::None;
                    })
                    .child(
                        text("End of chapter")
                            .font(ty::body_medium())
                            .color(p.primary),
                    ),
            );

            col()
                .key("sleep-popover")
                .pin(None, None, Some(right_inset + 84.0), Some(bottom))
                .w(216.0)
                .padding(16.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline_strong)
                .shadow(8.0, 24.0, p.shadow_float)
                .child(text("Sleep timer").font(ty::body_medium()).color(p.primary))
                .child(opts)
        }
    }
}

pub fn chapters_inspector(
    s: &AppState,
    p: &Palette,
    titlebar_inset: f32,
    width: f32,
    overlay: bool,
) -> El {
    let Some(book) = s.active_book() else {
        return el();
    };
    let pos = s.audio.book_position;
    let active_idx = book.chapter_index_at(pos);
    let tab = s.inspector_tab;
    let q_count = s.prefs.queue_book_ids.len();

    let tab_btn = |key: &'static str, label: String, target: crate::state::InspectorTab| {
        let active = tab == target;
        el().key(key)
            .role("tab")
            .label(label.clone())
            .grow(1.0)
            .h(26.0)
            .center()
            .radius(6.0)
            .fill(if active {
                p.card_bg
            } else {
                Color::TRANSPARENT
            })
            .on_press(move |s: &mut AppState| s.inspector_tab = target)
            .child(
                text(label)
                    .font(ty::meta())
                    .color(if active { p.primary } else { p.secondary }),
            )
    };

    let mut header = row()
        .w_full()
        .h(titlebar_inset.max(56.0))
        .px(12.0)
        .gap(8.0)
        .center_y()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.hairline)
        .window_drag()
        .child(
            row()
                .grow(1.0)
                .padding(3.0)
                .gap(3.0)
                .radius(8.0)
                .fill(p.raised_bg)
                .border(1.0, p.hairline)
                .child(tab_btn(
                    "insp-tab-chapters",
                    format!("Chapters ({})", book.chapters.len()),
                    crate::state::InspectorTab::Chapters,
                ))
                .child(tab_btn(
                    "insp-tab-queue",
                    format!("Up next ({q_count})"),
                    crate::state::InspectorTab::Queue,
                )),
        );

    if overlay {
        header = header.child(
            secondary_button(
                "close-chapters",
                "Close",
                None,
                false,
                p,
                |s: &mut AppState| s.inspector_open = false,
            )
            .h(28.0)
            .px(8.0),
        );
    }

    let body = match tab {
        crate::state::InspectorTab::Chapters => {
            let mut chapters = col().w_full().padding(12.0).gap(4.0);
            for (i, ch) in book.chapters.iter().enumerate() {
                let cur = active_idx == Some(i);
                let dur = (book.chapter_end(i) - ch.start_seconds).max(0.0);
                let start = ch.start_seconds;
                chapters = chapters.child(
                    row()
                        .key(format!("insp-ch-{i}"))
                        .role("button")
                        .label(ch.title.clone())
                        .w_full()
                        .px(8.0)
                        .py(8.0)
                        .gap(8.0)
                        .center_y()
                        .radius(8.0)
                        .fill(if cur { p.active_bg } else { Color::TRANSPARENT })
                        .border(1.0, if cur { p.hairline } else { Color::TRANSPARENT })
                        .hover(p.hover_bg)
                        .on_press(move |s: &mut AppState| s.seek_active(start))
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .gap(2.0)
                                .child(
                                    text(ch.title.clone())
                                        .font(if cur {
                                            ty::body_medium()
                                        } else {
                                            ty::caption()
                                        })
                                        .color(if cur { p.primary } else { p.secondary })
                                        .truncate(),
                                )
                                .child(
                                    text(format!(
                                        "{} · {}",
                                        format_clock(ch.start_seconds),
                                        format_duration_human(dur)
                                    ))
                                    .font(ty::mono())
                                    .color(if cur {
                                        p.accent
                                    } else {
                                        p.muted
                                    }),
                                ),
                        ),
                );
            }
            chapters
        }
        crate::state::InspectorTab::Queue => {
            let mut list = col().w_full().padding(12.0).gap(8.0);
            if s.prefs.queue_book_ids.is_empty() {
                list = list.child(
                    col()
                        .w_full()
                        .padding(16.0)
                        .gap(6.0)
                        .radius(10.0)
                        .fill(p.card_bg)
                        .border(1.0, p.hairline)
                        .child(
                            text("Your queue is empty")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text("Use Up next on any book folio to line up your next listen")
                                .font(ty::caption())
                                .color(p.muted)
                                .wrap_anywhere(),
                        ),
                );
            } else {
                let total_q = s.prefs.queue_book_ids.len();
                for (idx, qid) in s.prefs.queue_book_ids.iter().enumerate() {
                    let Some(qbook) = s.book_by_id(qid) else {
                        continue;
                    };
                    let id_play = qbook.id.clone();
                    let id_rem = qbook.id.clone();
                    list = list.child(
                        row()
                            .key(format!("queue-item-{}", qbook.id))
                            .w_full()
                            .padding(8.0)
                            .gap(8.0)
                            .center_y()
                            .radius(8.0)
                            .fill(p.card_bg)
                            .border(1.0, p.hairline)
                            .child(cover_art(qbook, &s.covers, 34.0, 5.0))
                            .child(
                                col()
                                    .key(format!("queue-play-{}", qbook.id))
                                    .role("button")
                                    .label(qbook.title.clone())
                                    .grow(1.0)
                                    .shrink()
                                    .gap(2.0)
                                    .focusable(true)
                                    .on_press(move |s: &mut AppState| s.play_book(&id_play, None))
                                    .child(
                                        text(&qbook.title)
                                            .font(ty::caption())
                                            .color(p.primary)
                                            .truncate(),
                                    )
                                    .child(
                                        text(qbook.author.as_deref().unwrap_or("Unknown author"))
                                            .font(ty::meta())
                                            .color(p.muted)
                                            .truncate(),
                                    ),
                            )
                            .child(
                                row()
                                    .gap(2.0)
                                    .child(if idx > 0 {
                                        el().key(format!("q-up-{idx}"))
                                            .role("button")
                                            .label("Move up")
                                            .size(22.0, 22.0)
                                            .center()
                                            .radius(5.0)
                                            .hover(p.hover_bg)
                                            .on_press(move |s: &mut AppState| s.queue_move(idx, -1))
                                            .child(icon(&icons::ARROW_UP, 12.0).color(p.muted))
                                    } else {
                                        el()
                                    })
                                    .child(if idx + 1 < total_q {
                                        el().key(format!("q-dn-{idx}"))
                                            .role("button")
                                            .label("Move down")
                                            .size(22.0, 22.0)
                                            .center()
                                            .radius(5.0)
                                            .hover(p.hover_bg)
                                            .on_press(move |s: &mut AppState| s.queue_move(idx, 1))
                                            .child(icon(&icons::ARROW_DOWN, 12.0).color(p.muted))
                                    } else {
                                        el()
                                    })
                                    .child(
                                        el().key(format!("q-rem-{}", qbook.id))
                                            .role("button")
                                            .label("Remove from queue")
                                            .size(22.0, 22.0)
                                            .center()
                                            .radius(5.0)
                                            .hover(p.hover_bg)
                                            .on_press(move |s: &mut AppState| {
                                                s.queue_remove(&id_rem)
                                            })
                                            .child(icon(&icons::CLOSE, 12.0).color(p.muted)),
                                    ),
                            ),
                    );
                }
            }
            list
        }
    };

    let panel = col()
        .key("chapters-inspector")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.sidebar_bg)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.hairline)
        .child(header)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        );
    if overlay {
        panel
            .pin(None, Some(0.0), Some(0.0), Some(0.0))
            .role("dialog")
            .label("Chapters")
            .modal(true, |s: &mut AppState| s.inspector_open = false)
    } else {
        panel
    }
}

use rune::{El, col, el, row, text};

use crate::api::now_unix_ms;
use crate::history::{achievements, wrapped};
use crate::models::{ProfileStats, format_duration_human, format_finished_at};
use crate::state::{AppState, Screen};
use crate::theme::{Palette, ty};
use crate::views::secondary_button;
use chrono::NaiveDate;

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let mut page = col()
        .key("stats-page")
        .w_full()
        .px(super::page_gutter(width))
        .pt(24.0)
        .gap(24.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("Listening log")
                        .font(ty::page_title())
                        .color(p.primary),
                )
                .child(
                    secondary_button(
                        "stats-refresh",
                        if s.history.loading {
                            "Refreshing…"
                        } else {
                            "Refresh"
                        },
                        Some(&crate::icons::REFRESH),
                        false,
                        p,
                        |s: &mut AppState| s.load_history(),
                    )
                    .h(32.0)
                    .px(12.0),
                ),
        );

    if !s.sources.active()
        && let Some(year) = wrapped::season()
    {
        page = page.child(review(s, year, p));
        if matches!(s.history.review, Some(Ok(_))) || s.history.fetching_year.is_some() {
            return page;
        }
    }
    if let Some(error) = &s.history.error {
        return page.child(
            text(error.clone())
                .font(ty::body())
                .color(p.secondary)
                .wrap(),
        );
    }
    let Some(stats) = &s.stats else {
        return page.child(
            col()
                .w_full()
                .padding(32.0)
                .center()
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(
                    text("Loading listening statistics")
                        .font(ty::body())
                        .color(p.muted),
                ),
        );
    };

    let device = s.history.device_only;
    let mut info = Vec::new();
    if let Some(user) = &s.user {
        info.push(user.username.clone());
    }
    if device {
        info.push("Based on saved positions on this device".into());
    } else if let Some(at) = s.history.cached_at {
        info.push(format!(
            "Offline · last synced {}",
            format_finished_at(&at.to_string(), now_unix_ms())
        ));
    }
    if let Some(since) = &stats.measuring_since {
        info.push(format!("Measured since {since}"));
    }
    if let Some(last) = &stats.last_listened_at {
        info.push(format!(
            "Last listened · {}",
            format_finished_at(last, now_unix_ms())
        ));
    }
    if !info.is_empty() {
        page = page.child(
            text(info.join("   ·   "))
                .font(ty::meta())
                .color(p.secondary)
                .wrap(),
        );
    }

    let cards = [
        kpi_card(
            if device {
                "Saved progress"
            } else {
                "Hours listened"
            },
            format_duration_human(stats.total_hours_read * 3600.),
            if device {
                "Across saved books".into()
            } else {
                format!("{:.0} min per active day", stats.avg_daily_minutes)
            },
            p,
        ),
        kpi_card(
            "Books finished",
            stats.books_finished.to_string(),
            if device {
                "Marked complete".into()
            } else {
                format!("{} tracks completed", stats.total_tracks_completed)
            },
            p,
        ),
        if device {
            kpi_card(
                "In progress",
                s.books
                    .iter()
                    .filter(|b| b.is_in_progress())
                    .count()
                    .to_string(),
                "On this device".into(),
                p,
            )
        } else {
            kpi_card(
                "Current streak",
                format!("{} d", stats.current_streak_days),
                format!("Longest {} d", stats.longest_streak_days),
                p,
            )
        },
        if device {
            kpi_card(
                "Books on shelf",
                s.books.len().to_string(),
                "On this device".into(),
                p,
            )
        } else {
            kpi_card(
                "Days active",
                stats.days_active.to_string(),
                if stats.member_since.is_empty() {
                    "Recorded days".into()
                } else {
                    let at = crate::models::timestamp_millis(&stats.member_since);
                    let since = if at > 0 {
                        chrono::DateTime::from_timestamp_millis(at as i64)
                            .map(|d| d.format("%b %Y").to_string())
                            .unwrap_or_default()
                    } else {
                        stats.member_since.clone()
                    };
                    format!("Member since {since}")
                },
                p,
            )
        },
    ];

    let [hours, finished, streak, days] = cards;
    let kpis = if width < 700.0 {
        col()
            .w_full()
            .gap(12.0)
            .child(row().w_full().gap(12.0).child(hours).child(finished))
            .child(row().w_full().gap(12.0).child(streak).child(days))
    } else {
        row()
            .w_full()
            .gap(12.0)
            .child(hours)
            .child(finished)
            .child(streak)
            .child(days)
    };

    page = page.child(kpis);

    let mut favorites = Vec::new();
    if let Some(name) = &stats.favorite_narrator {
        favorites.push(format!("Top narrator · {name}"));
    }
    if let Some(name) = &stats.favorite_genre {
        favorites.push(format!("Top genre · {name}"));
    }
    if !favorites.is_empty() {
        page = page.child(
            text(favorites.join("     "))
                .font(ty::body_medium())
                .color(p.secondary)
                .wrap(),
        );
    }
    if !stats.streak_calendar.is_empty() {
        let days = &stats.streak_calendar;
        let mut axis = col().gap(4.).child(el().h(20.));
        for day in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
            axis = axis.child(
                el().h(20.)
                    .center_y()
                    .child(text(day).font(ty::mono()).color(p.muted)),
            );
        }
        let mut cols = row().gap(8.).child(axis);
        for week in days.chunks(7) {
            let label = NaiveDate::parse_from_str(&week[0].date, "%Y-%m-%d")
                .map(|d| d.format("%b %-d").to_string())
                .unwrap_or_default();
            let mut week_col = col().gap(4.).center().child(
                el().h(20.)
                    .child(text(label).font(ty::caption()).color(p.muted)),
            );
            for day in week {
                let date = day.date.clone();
                let selected = s.history.selected_day.as_ref() == Some(&date);
                let tier = (day.minutes / 20.).ceil().clamp(0., 4.) as f32;
                let fill = if tier == 0. {
                    p.raised_bg
                } else {
                    p.accent.alpha(0.15 + tier * 0.21)
                };
                week_col = week_col.child(
                    el().key(format!("listening-day-{date}"))
                        .role("button")
                        .label(format!("{date} · {:.0} minutes", day.minutes))
                        .focusable(true)
                        .size(32., 20.)
                        .radius(4.)
                        .fill(fill)
                        .border(1., if selected { p.primary } else { fill })
                        .hover(p.secondary)
                        .on_press(move |s: &mut AppState| {
                            s.history.selected_day = Some(date.clone())
                        }),
                );
            }
            cols = cols.child(week_col);
        }
        let day_detail = days
            .iter()
            .find(|d| Some(&d.date) == s.history.selected_day.as_ref())
            .map_or_else(
                || "Select a day to see listening time.".into(),
                |d| {
                    let date = NaiveDate::parse_from_str(&d.date, "%Y-%m-%d")
                        .map(|date| date.format("%A, %B %-d").to_string())
                        .unwrap_or_else(|_| d.date.clone());
                    format!("{date} · {:.0} minutes listened", d.minutes)
                },
            );

        page = page.child(
            col()
                .w_full()
                .padding(20.0)
                .gap(16.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text("Listening cadence")
                                .font(ty::section_title())
                                .color(p.primary),
                        )
                        .child(
                            row()
                                .gap(4.0)
                                .center_y()
                                .child(text("Less").font(ty::meta()).color(p.muted).mr(4.0))
                                .child(el().size(12.0, 12.0).radius(3.0).fill(p.raised_bg))
                                .child(el().size(12.0, 12.0).radius(3.0).fill(p.accent.alpha(0.35)))
                                .child(el().size(12.0, 12.0).radius(3.0).fill(p.accent.alpha(0.68)))
                                .child(el().size(12.0, 12.0).radius(3.0).fill(p.accent))
                                .child(text("More").font(ty::meta()).color(p.muted).ml(4.0)),
                        ),
                )
                .child(el().key("cadence-scroll").w_full().scroll_x().child(cols))
                .child(
                    text(day_detail)
                        .key("listening-day-detail")
                        .font(ty::body())
                        .color(p.secondary),
                ),
        );
    }

    if !stats.recent_books.is_empty() {
        let mut rows = col()
            .w_full()
            .radius(12.0)
            .fill(p.card_bg)
            .border(1.0, p.hairline);
        let len = stats.recent_books.len();
        for (i, item) in stats.recent_books.iter().enumerate() {
            let id = item.id.clone();
            let mut r = row()
                .key(format!("log-{}", item.id))
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(16.0)
                .center_y()
                .hover(p.hover_bg)
                .on_press(move |s: &mut AppState| {
                    if s.book_by_id(&id).is_some() {
                        s.open_book(id.clone());
                    } else {
                        s.show_toast("Book unavailable in this library", true);
                    }
                })
                .child(
                    text(item.title.clone())
                        .font(ty::body_medium())
                        .color(p.primary)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(format!("{:.1} h", item.hours_read))
                        .font(ty::mono())
                        .color(p.secondary)
                        .w(56.0),
                )
                .child(
                    text(if item.finished {
                        "Finished"
                    } else {
                        "In progress"
                    })
                    .font(ty::caption())
                    .color(if item.finished { p.positive } else { p.muted })
                    .w(104.0)
                    .truncate(),
                )
                .child(
                    text(format_finished_at(&item.updated_at, now_unix_ms()))
                        .font(ty::mono())
                        .color(p.muted)
                        .w(104.0)
                        .truncate(),
                );
            if i + 1 < len {
                r = r.border_sides([0.0, 0.0, 1.0, 0.0], p.hairline);
            }
            rows = rows.child(r);
        }

        page = page.child(
            col()
                .w_full()
                .gap(12.0)
                .child(
                    text("Recently logged")
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .child(rows),
        );
    }

    page.child(achievement_section(s, stats, p))
}

fn kpi_card(label: &'static str, value: String, sub: String, p: &Palette) -> El {
    col()
        .grow(1.0)
        .shrink()
        .padding(20.0)
        .gap(4.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
        .child(text(label).font(ty::caption()).color(p.muted))
        .child(text(value).font(ty::stat_number()).color(p.primary))
        .child(text(sub).font(ty::meta()).color(p.secondary).truncate())
}

fn achievement_section(s: &AppState, stats: &ProfileStats, p: &Palette) -> El {
    let unmeasured = ProfileStats::default();
    let awards = achievements::awards(
        &s.books,
        if s.history.device_only {
            &unmeasured
        } else {
            stats
        },
    );
    let count = awards.iter().filter(|a| a.earned()).count();
    let mut section = col().key("achievements").w_full().gap(12.).child(
        text(format!(
            "Achievements   ·   {count} / {} earned",
            awards.len()
        ))
        .font(ty::section_title())
        .color(p.primary),
    );
    let mut filters = row().gap(8.).flex_wrap();
    for (label, filter) in [
        ("All", None),
        ("Earned", Some(true)),
        ("In progress", Some(false)),
    ] {
        filters = filters.child(secondary_button(
            format!("awards-{label}"),
            label,
            None,
            s.history.earned == filter,
            p,
            move |s| s.history.earned = filter,
        ));
    }
    section = section.child(filters);
    let mut grid = row().w_full().gap(12.).flex_wrap();
    let mut empty = true;
    for a in awards
        .iter()
        .filter(|a| s.history.earned.is_none_or(|f| a.earned() == f))
    {
        empty = false;
        let progress = if a.earned() {
            "Earned".into()
        } else {
            format!("{} / {} {}", a.current.floor(), a.target, a.unit)
        };
        let mut card = col()
            .key(format!("award-{}", a.title))
            .w(238.)
            .grow(1.)
            .padding(16.)
            .gap(7.)
            .radius(12.)
            .fill(p.card_bg)
            .border(
                1.,
                if a.earned() {
                    p.accent.alpha(0.5)
                } else {
                    p.hairline
                },
            )
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(text(a.category).font(ty::caption()).color(p.muted))
                    .child(text(progress).font(ty::caption()).color(if a.earned() {
                        p.positive
                    } else {
                        p.secondary
                    })),
            )
            .child(text(a.title).font(ty::body_medium()).color(p.primary))
            .child(
                text(a.description.clone())
                    .font(ty::meta())
                    .color(p.secondary)
                    .wrap(),
            )
            .child(
                el().w_full().h(3.).radius(2.).fill(p.rail_bg).child(
                    el().w_frac((a.current / a.target as f64).min(1.) as f32)
                        .h_full()
                        .radius(2.)
                        .fill(p.accent),
                ),
            );
        if let Some(book) = a.evidence {
            let id = book.id.clone();
            card = card.child(
                text(format!("{} ↗", book.title))
                    .font(ty::meta())
                    .color(p.accent)
                    .truncate()
                    .role("button")
                    .focusable(true)
                    .on_press(move |s: &mut AppState| s.open_book(id.clone())),
            );
        }
        grid = grid.child(card);
    }
    if empty {
        grid = grid.child(
            text("No achievements in this filter.")
                .font(ty::body())
                .color(p.muted),
        );
    }
    section = section.child(grid).child(
        text("Reading together")
            .font(ty::section_title())
            .color(p.primary),
    );
    let sharing = s
        .user
        .as_ref()
        .is_some_and(|u| u.share_progress != Some(false));
    let connected = !s.history.device_only && s.history.cached_at.is_none();
    let viewer = s.user.as_ref().map_or("", |u| u.id.as_str());
    let rows = achievements::standings(&s.books, viewer, sharing && connected);
    if rows.is_empty() {
        let message = if !connected {
            "Standings are available when connected."
        } else if !sharing {
            "Turn on reading activity sharing in Settings to compare progress."
        } else {
            "Start a book another reader is sharing to compare progress."
        };
        section = section.child(text(message).font(ty::meta()).color(p.secondary).wrap());
    }
    for standing in rows {
        let id = standing.book.id.clone();
        section = section.child(
            row()
                .w_full()
                .padding(12.)
                .radius(8.)
                .fill(p.card_bg)
                .hover(p.hover_bg)
                .role("button")
                .focusable(true)
                .on_press(move |s: &mut AppState| s.open_book(id.clone()))
                .child(
                    text(standing.detail)
                        .font(ty::body())
                        .color(p.primary)
                        .wrap(),
                ),
        );
    }
    section
}

pub fn invitation(s: &AppState, p: &Palette) -> Option<El> {
    let summary = s.history.invitation.as_ref()?;
    if !matches!(
        s.screen,
        Screen::ListenNow | Screen::Library | Screen::Stats
    ) || s.demo_mode
        || s.sources.active()
        || wrapped::season() != Some(summary.year)
    {
        return None;
    }
    Some(
        col()
            .key("review-invite")
            .w_full()
            .padding(22.)
            .gap(10.)
            .linear_gradient(1.25, [(0., p.card_bg.mix(p.accent, 0.14)), (1., p.card_bg)])
            .child(
                text(format!("Your {} year in listening is ready", summary.year))
                    .font(ty::page_title())
                    .color(p.primary)
                    .wrap(),
            )
            .child(
                text("You can replay it from the Listening log through December.")
                    .font(ty::body())
                    .color(p.secondary)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(8.)
                    .child(secondary_button(
                        "review-play",
                        "Play my Wrapped",
                        None,
                        true,
                        p,
                        |s| s.answer_invitation(true),
                    ))
                    .child(secondary_button(
                        "review-later",
                        "Not now",
                        None,
                        false,
                        p,
                        |s| s.answer_invitation(false),
                    )),
            ),
    )
}

fn review(s: &AppState, year: i32, p: &Palette) -> El {
    let mut section = col().w_full().gap(12.);
    if let Some(year) = s.history.fetching_year {
        return section.child(
            text(format!("Loading {year}…"))
                .font(ty::body())
                .color(p.muted),
        );
    }
    let Some(Ok(summary)) = &s.history.review else {
        if s.history.review.is_some() {
            section = section.child(
                text("Year in review unavailable. Check your connection and server version.")
                    .font(ty::meta())
                    .color(p.secondary)
                    .wrap(),
            );
        }
        return section.child(secondary_button(
            "review-open",
            format!("{year} year in review"),
            None,
            true,
            p,
            move |s| s.review_year(year),
        ));
    };
    let mut years = row().w_full().flex_wrap().gap(8.);
    for &y in std::iter::once(&year).chain(summary.available_years.iter().filter(|&&y| y != year)) {
        years = years.child(secondary_button(
            format!("review-{y}"),
            y.to_string(),
            None,
            y == summary.year,
            p,
            move |s| s.review_year(y),
        ));
    }
    section = section.child(years.child(secondary_button(
        "review-close",
        "Close",
        None,
        false,
        p,
        AppState::close_review,
    )));
    let cards = &summary.cards;
    let Some(card) = cards.get(s.history.slide) else {
        return section.child(
            text("No listening recorded for this year yet.")
                .font(ty::body())
                .color(p.secondary),
        );
    };
    let progress = summary.progress(s.history.slide);
    let mut content = col()
        .key("review-card")
        .w_full()
        .padding(28.)
        .gap(14.)
        .radius(16.)
        .fill(p.card_bg)
        .linear_gradient(
            1.1 + progress * 1.8,
            [
                (0., p.card_bg),
                (0.55, p.card_bg.mix(p.accent, 0.04)),
                (1., p.card_bg.mix(p.accent, 0.16)),
            ],
        )
        .border(1., p.accent.alpha(0.45))
        .child(
            text(format!(
                "OperaLibre   /   {}   /   {}",
                summary.year, card.label
            ))
            .font(ty::body_medium())
            .color(p.accent)
            .wrap(),
        )
        .child(
            text(card.headline.clone())
                .key(format!(
                    "review-headline-{}-{}",
                    summary.year, s.history.slide
                ))
                .transition(rune::Transition::offset(0., 10.).combined(rune::Transition::opacity()))
                .transition_motion(
                    rune::Curve::tween(0.35, rune::Easing::EASE_OUT),
                    rune::Anim::INSTANT,
                )
                .font(ty::stat_number())
                .color(p.primary)
                .wrap(),
        );
    for line in &card.lines {
        content = content.child(
            text(line.clone())
                .font(ty::body())
                .color(p.secondary)
                .wrap(),
        );
    }
    let count = cards.len();
    let mut controls = row().w_full().center_y().flex_wrap().gap(8.).child(
        text(format!("{} / {count}", s.history.slide + 1))
            .font(ty::mono())
            .color(p.secondary),
    );
    if s.history.slide > 0 {
        controls = controls.child(secondary_button(
            "review-back",
            "Previous",
            None,
            false,
            p,
            |s| s.history.select_card(s.history.slide.saturating_sub(1)),
        ));
    }
    if count > 1 {
        controls = controls.child(secondary_button(
            "review-next",
            if s.history.slide + 1 == count {
                "Restart"
            } else {
                "Next"
            },
            None,
            false,
            p,
            |s| s.history.next_card(),
        ));
    }
    controls = controls
        .child(secondary_button(
            "review-pause",
            if summary.playing() {
                "Pause"
            } else if progress >= 1. {
                "Replay"
            } else {
                "Play"
            },
            None,
            false,
            p,
            |s| s.history.toggle_story(),
        ))
        .child(secondary_button(
            "review-music",
            if summary.music_on() {
                "Music on"
            } else {
                "Music off"
            },
            None,
            summary.music_on(),
            p,
            AppState::toggle_story_music,
        ))
        .child(
            secondary_button("review-video", "Save video", None, false, p, |_| {})
                .on_press_tx(AppState::export_review),
        );
    controls = controls.child(
        row()
            .key("review-copy")
            .role("button")
            .label("Copy card image")
            .focusable(true)
            .h(36.)
            .px(16.)
            .center()
            .radius(8.)
            .fill(p.active_bg)
            .hover(p.hover_bg)
            .child(
                text("Copy card image")
                    .font(ty::body_medium())
                    .color(p.primary),
            )
            .on_press_tx(|s: &mut AppState, tx| {
                tx.settle();
                let epoch = s.auth_epoch;
                let slide = s.history.slide;
                tx.capture_subtree("review-card", move |s: &mut AppState, result, tx| {
                    if s.auth_epoch != epoch || s.history.slide != slide {
                        return;
                    }
                    let image = result.ok().and_then(|pixels| {
                        pixels.with_rgba(rune::ClipboardImage::from_rgba).flatten()
                    });
                    let Some(image) = image else {
                        s.show_toast("Could not capture card", true);
                        return;
                    };
                    tx.copy_rich_then(
                        rune::ClipboardContent::new("").with_image(image),
                        |s: &mut AppState, result, _| {
                            if result.is_ok() {
                                s.show_toast("Card copied", false);
                            } else {
                                s.show_toast("Could not copy card", true);
                            }
                        },
                    );
                });
            }),
    );
    section
        .child(content)
        .child(
            row()
                .w_full()
                .h(4.)
                .radius(2.)
                .fill(p.rail_bg)
                .child(el().w_frac(progress).h(4.).radius(2.).fill(p.rail_fill)),
        )
        .child(controls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    fn test_review(s: &AppState, _: &mut Cx<AppState>) -> El {
        review(s, 2026, &Palette::for_appearance_with_vision(true, ""))
    }
    #[test]
    fn review_controls_pause_music_and_release_it_on_close() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.review_year(2026);
        let mut rt = Runtime::new(state, test_review, (960., 700.), Env::new(true, 1.));
        rt.frame(0.);
        let click = |rt: &mut Runtime<AppState>, key, t| {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(t);
        };
        click(&mut rt, "review-music", 0.1);
        click(&mut rt, "review-pause", 0.2);
        let story = rt.state.history.review.as_ref().unwrap().as_ref().unwrap();
        assert!(!story.playing() && story.music_on());
        click(&mut rt, "review-next", 0.3);
        assert_eq!(rt.state.history.slide, 1);
        assert!(
            !rt.state
                .history
                .review
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .playing()
        );
        click(&mut rt, "review-pause", 0.4);
        assert!(
            rt.state
                .history
                .review
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .playing()
        );
        click(&mut rt, "review-close", 0.5);
        assert!(rt.state.history.review.is_none());
    }

    #[test]
    fn review_navigates_and_copies_only_the_card_image() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.review_year(2026);
        let mut rt = Runtime::new(state, test_review, (720., 680.), Env::new(true, 1.));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        rt.frame(0.);
        let (x, y) = rt.find("review-next").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.history.slide, 1);
        let (x, y) = rt.find("review-copy").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for i in 2..8 {
            rt.frame(i as f64 / 10.);
        }
        let data = clipboard.content().unwrap();
        let (w, h) = data.image().unwrap().size();
        assert!(w > 100 && h > 50 && h < 680);
    }
}

use rune::{El, col, el, row, text};

use crate::state::AppState;
use crate::theme::{Palette, ty};
use crate::views::secondary_button;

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
                        "Refresh",
                        Some(&crate::icons::REFRESH),
                        false,
                        p,
                        |s: &mut AppState| s.refresh_stats(),
                    )
                    .h(32.0)
                    .px(12.0),
                ),
        );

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

    // Four clean number-first stat tiles (consistent tabular formatting).
    let cards = [
        kpi_card(
            "Hours listened",
            format!("{:.1} h", stats.total_hours_read),
            format!("{:.0} min / day avg", stats.avg_daily_minutes),
            p,
        ),
        kpi_card(
            "Books finished",
            stats.books_finished.to_string(),
            format!("{} tracks completed", stats.total_tracks_completed),
            p,
        ),
        kpi_card(
            "Current streak",
            format!("{} d", stats.current_streak_days),
            format!("Longest {} d", stats.longest_streak_days),
            p,
        ),
        kpi_card(
            "Days active",
            stats.days_active.to_string(),
            stats
                .favorite_narrator
                .as_ref()
                .map(|n| format!("Top voice · {n}"))
                .unwrap_or_else(|| format!("Since {}", stats.member_since)),
            p,
        ),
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

    // Borderless listening cadence heatmap with quiet weekday axis labels.
    if !stats.streak_calendar.is_empty() {
        let days = &stats.streak_calendar;
        let max_mins = days.iter().map(|d| d.minutes).fold(30.0_f64, f64::max);

        let day_axis = col()
            .gap(4.0)
            .pr(8.0)
            .child(
                el().h(20.0)
                    .center_y()
                    .child(text("Mon").font(ty::mono()).color(p.muted)),
            )
            .child(el().h(20.0))
            .child(
                el().h(20.0)
                    .center_y()
                    .child(text("Wed").font(ty::mono()).color(p.muted)),
            )
            .child(el().h(20.0))
            .child(
                el().h(20.0)
                    .center_y()
                    .child(text("Fri").font(ty::mono()).color(p.muted)),
            )
            .child(el().h(20.0))
            .child(
                el().h(20.0)
                    .center_y()
                    .child(text("Sun").font(ty::mono()).color(p.muted)),
            );

        let mut cols = row().gap(4.0).child(day_axis);
        for week in days.chunks(7) {
            let mut week_col = col().gap(4.0);
            for day in week {
                let intensity = (day.minutes / max_mins).clamp(0.0, 1.0) as f32;
                let fill = if day.minutes <= 0.1 {
                    p.raised_bg
                } else {
                    p.accent.alpha(0.20 + intensity * 0.80)
                };
                week_col = week_col.child(el().size(20.0, 20.0).radius(4.0).fill(fill));
            }
            cols = cols.child(week_col);
        }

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
                .child(el().key("cadence-scroll").w_full().scroll_x().child(cols)),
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
                .on_press(move |s: &mut AppState| s.open_book(id.clone()))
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
                    .w(80.0),
                )
                .child(
                    text(item.updated_at.clone())
                        .font(ty::mono())
                        .color(p.muted)
                        .w(80.0),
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

    // Reading milestones / achievements derived from real listening history
    let hours_total = stats.total_hours_read;
    let readalong_count = s
        .books
        .iter()
        .filter(|b| b.sync_file.is_some() || b.reading_file.is_some())
        .count();
    let offline_count = s.offline.downloaded_ids.len();
    let milestones = [
        (
            "First finish",
            "Complete your first audiobook",
            stats.books_finished >= 1,
            (stats.books_finished as f32).min(1.0),
            format!("{} / 1 book", stats.books_finished.min(1)),
        ),
        (
            "Ten-hour listener",
            "Log 10 hours of listening",
            hours_total >= 10.0,
            (hours_total as f32 / 10.0).clamp(0.0, 1.0),
            format!("{hours_total:.1} / 10h"),
        ),
        (
            "Seven-day cadence",
            "Maintain a 7-day listening streak",
            stats.longest_streak_days >= 7,
            (stats.longest_streak_days as f32 / 7.0).clamp(0.0, 1.0),
            format!("{} / 7 days", stats.longest_streak_days.min(7)),
        ),
        (
            "Deep catalog",
            "Finish 5 books in your library",
            stats.books_finished >= 5,
            (stats.books_finished as f32 / 5.0).clamp(0.0, 1.0),
            format!("{} / 5 books", stats.books_finished.min(5)),
        ),
        (
            "Read-along shelf",
            "Keep synced editions ready to follow",
            readalong_count >= 2,
            (readalong_count as f32 / 2.0).clamp(0.0, 1.0),
            format!("{readalong_count} synced"),
        ),
        (
            "Ready offline",
            "Save a book locally for offline listening",
            offline_count >= 1,
            (offline_count as f32).min(1.0),
            format!("{offline_count} downloaded"),
        ),
    ];

    let mut mile_grid = row().w_full().gap(12.0).flex_wrap();
    for (title, desc, earned, frac, readout) in milestones {
        mile_grid = mile_grid.child(
            col()
                .grow(1.0)
                .min_w(220.0)
                .padding(16.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(
                    1.0,
                    if earned {
                        p.accent.alpha(0.35)
                    } else {
                        p.hairline
                    },
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(text(title).font(ty::body_medium()).color(p.primary))
                        .child(text(readout).font(ty::mono()).color(if earned {
                            p.accent
                        } else {
                            p.muted
                        })),
                )
                .child(text(desc).font(ty::meta()).color(p.secondary))
                .child(el().w_full().h(3.0).radius(2.0).fill(p.rail_bg).child(
                    el().w_frac(frac).h_full().radius(2.0).fill(if earned {
                        p.accent
                    } else {
                        p.muted
                    }),
                )),
        );
    }

    page = page.child(
        col()
            .w_full()
            .gap(12.0)
            .child(
                text("Reading milestones")
                    .font(ty::section_title())
                    .color(p.primary),
            )
            .child(mile_grid),
    );

    page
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

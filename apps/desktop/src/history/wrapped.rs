use crate::{
    admin_api::auth_get,
    api,
    models::format_duration_human as duration,
    state::{AppState, update_for_session},
};
use chrono::{Datelike, Local};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Entry {
    book_id: String,
    title: String,
    author: Option<String>,
    seconds: f64,
    sessions: u32,
    days: u32,
    duration_seconds: Option<f64>,
    finished_on: Option<String>,
    rating: Option<String>,
    clips: u32,
    sequel: bool,
}

#[derive(Deserialize)]
struct Name {
    name: String,
    seconds: f64,
    books: u32,
}
#[derive(Deserialize)]
struct Theme {
    theme: String,
    seconds: f64,
}
#[derive(Deserialize)]
struct Day {
    date: String,
    seconds: f64,
    title: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Speed {
    average: f64,
    saved_seconds: f64,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Summary {
    pub year: i32,
    pub available_years: Vec<i32>,
    total_seconds: f64,
    active_days: u32,
    longest_streak_days: u32,
    session_count: u32,
    first_day: Option<String>,
    details_since: Option<String>,
    biggest_day: Option<Day>,
    longest_session: Option<Day>,
    first_listen: Option<Day>,
    distinct_books: u32,
    distinct_authors: u32,
    top_books: Vec<Entry>,
    pull_books: Vec<Entry>,
    top_authors: Vec<Name>,
    top_narrators: Vec<Name>,
    top_genres: Vec<Name>,
    genre_themes: Vec<Theme>,
    fastest_finish: Option<Entry>,
    hour_seconds: Vec<f64>,
    weekday_seconds: Vec<f64>,
    month_seconds: Vec<f64>,
    speed: Option<Speed>,
    finished: Vec<Entry>,
    rereads: u32,
}

pub fn season() -> Option<i32> {
    let today = Local::now();
    (today.month() == 12).then_some(today.year())
}

pub struct Card {
    pub label: &'static str,
    pub headline: String,
    pub lines: Vec<String>,
}
fn peak(values: &[f64]) -> Option<usize> {
    values
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0.)
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .map(|(i, _)| i)
}
fn persona(hours: &[f64]) -> Option<(&'static str, usize)> {
    let hour = peak(hours)?;
    let mut sums = [0.; 4];
    for (i, s) in hours.iter().enumerate().take(24) {
        sums[match i {
            22..=23 | 0..=4 => 0,
            5..=8 => 1,
            9..=16 => 2,
            _ => 3,
        }] += s;
    }
    Some((
        [
            "Night Owl",
            "Early Riser",
            "Daytime Drifter",
            "Evening Unwinder",
        ][peak(&sums)?],
        hour,
    ))
}
fn theme_label(theme: &Theme) -> Option<&'static str> {
    if theme.seconds < 600. {
        return None;
    }
    Some(match theme.theme.as_str() {
        "scifi" => "Science fiction",
        "fantasy" => "Fantasy",
        "horror" => "Horror",
        "romance" => "Romance",
        "mystery" => "Mystery & thrillers",
        "history" => "History",
        "comedy" => "Comedy",
        "adventure" => "Adventure",
        "literary" => "Literary fiction",
        "nonfiction" => "Nonfiction",
        _ => return None,
    })
}

impl Summary {
    pub fn has_year(&self) -> bool {
        self.total_seconds >= 60. || self.session_count > 0 || !self.finished.is_empty()
    }

    pub fn cards(&self) -> Vec<Card> {
        if !self.has_year() {
            return vec![];
        }
        let mut cards = vec![];
        let mut add = |label, headline, lines| {
            cards.push(Card {
                label,
                headline,
                lines,
            })
        };
        let mut summary = vec![
            format!(
                "{} books finished · {} rereads",
                self.finished.len(),
                self.rereads
            ),
            format!(
                "{} active days · {} day best streak",
                self.active_days, self.longest_streak_days
            ),
            format!(
                "{} sessions · {} titles · {} authors",
                self.session_count, self.distinct_books, self.distinct_authors
            ),
        ];
        if let Some(date) = &self.first_day {
            summary.push(format!("Listening measured from {date}"));
        }
        if let Some(date) = &self.details_since
            && Some(date) != self.first_day.as_ref()
        {
            summary.push(format!("Book details from {date}"));
        }
        add(
            "My year in listening",
            duration(self.total_seconds),
            summary,
        );
        if self.total_seconds >= 60. {
            let mut lines = vec![];
            for (name, day) in [
                ("First listen", &self.first_listen),
                ("Longest session", &self.longest_session),
                ("Biggest day", &self.biggest_day),
            ] {
                if let Some(d) = day {
                    lines.push(format!(
                        "{name} · {} · {}{}",
                        d.date,
                        duration(d.seconds),
                        d.title
                            .as_ref()
                            .map(|s| format!(" · {s}"))
                            .unwrap_or_default()
                    ));
                }
            }
            add(
                "Time spent listening",
                format!("{:.0} minutes", self.total_seconds / 60.),
                lines,
            );
        }
        let top = self.pull_books.first().or_else(|| self.top_books.first());
        if let Some(book) = top {
            let mut lines: Vec<_> = book.author.iter().cloned().collect();
            lines.push(format!(
                "{} listened · {} sessions",
                duration(book.seconds),
                book.sessions
            ));
            if let Some(rating) = &book.rating {
                lines.push(format!("My rating · {rating}"));
            }
            if book.clips > 0 {
                lines.push(format!("{} clips saved", book.clips));
            }
            if book.sequel {
                lines.push("Straight on to the sequel".into());
            }
            add(
                if self.pull_books.is_empty() {
                    "Most listened"
                } else {
                    "Book of the year"
                },
                book.title.clone(),
                lines,
            );
        }
        for (label, books) in [
            ("Most compelling", &self.pull_books),
            ("Most time spent", &self.top_books),
        ] {
            if books.len() >= 3 {
                add(
                    label,
                    "Top books".into(),
                    books
                        .iter()
                        .take(5)
                        .enumerate()
                        .map(|(i, b)| format!("{}   {} · {}", i + 1, b.title, duration(b.seconds)))
                        .collect(),
                );
            }
        }
        if let Some(f) = &self.fastest_finish
            && f.days <= 7
            && !top.is_some_and(|b| b.book_id == f.book_id)
        {
            add(
                "Fastest finish",
                f.title.clone(),
                vec![format!(
                    "{} of audio in {} {}",
                    duration(f.duration_seconds.unwrap_or_default()),
                    f.days,
                    if f.days == 1 { "day" } else { "days" }
                )],
            );
        }
        for (label, names) in [
            ("Top author", &self.top_authors),
            ("Top narrator", &self.top_narrators),
        ] {
            if let Some(best) = names.first() {
                if label == "Top narrator"
                    && self
                        .top_authors
                        .first()
                        .is_some_and(|a| a.name == best.name)
                {
                    continue;
                }
                add(
                    label,
                    best.name.clone(),
                    names
                        .iter()
                        .take(5)
                        .map(|n| {
                            format!("{} · {} books · {}", n.name, n.books, duration(n.seconds))
                        })
                        .collect(),
                );
            }
        }
        let genre = self
            .genre_themes
            .iter()
            .find_map(theme_label)
            .or_else(|| self.top_genres.first().map(|g| g.name.as_str()));
        if let Some(name) = genre {
            add(
                "Top genre",
                name.into(),
                self.top_genres
                    .iter()
                    .take(5)
                    .map(|n| format!("{} · {}", n.name, duration(n.seconds)))
                    .collect(),
            );
        }
        if self.session_count >= 3
            && let Some((name, hour)) = persona(&self.hour_seconds)
        {
            add(
                "Listening type",
                name.into(),
                vec![format!("Busiest hour · {hour:02}:00")],
            );
        }
        if self.active_days >= 2 {
            let mut lines = vec![format!("{} consecutive days", self.longest_streak_days)];
            if let Some(day) = peak(&self.weekday_seconds).and_then(|i| {
                [
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                    "Sunday",
                ]
                .get(i)
            }) {
                lines.push(format!("Favorite day · {day}"));
            }
            if let Some(month) =
                peak(&self.month_seconds).and_then(|i| chrono::Month::try_from((i + 1) as u8).ok())
            {
                lines.push(format!("Busiest month · {}", month.name()));
            }
            add(
                "Listening rhythm",
                format!("{} active days", self.active_days),
                lines,
            );
        }
        if let Some(speed) = &self.speed
            && speed.saved_seconds.abs() >= 600.
        {
            add(
                "Playback speed",
                format!("{:.2}× average", speed.average),
                vec![format!(
                    "{} {}",
                    duration(speed.saved_seconds.abs()),
                    if speed.saved_seconds > 0. {
                        "saved"
                    } else {
                        "extra listening"
                    }
                )],
            );
        }
        for chunk in self.finished.chunks(6) {
            add(
                "Finished books",
                format!("{} finishes", self.finished.len()),
                chunk
                    .iter()
                    .map(|b| {
                        format!(
                            "{}   {}",
                            b.finished_on.as_deref().unwrap_or_default(),
                            b.title
                        )
                    })
                    .collect(),
            );
        }
        cards
    }
}

pub(super) fn fetch(session: &api::Session, year: i32) -> Result<Summary, String> {
    auth_get::<Summary>(
        session,
        &format!(
            "/api/profile/wrapped?tzOffsetMinutes={}&year={year}",
            api::local_tz_offset_minutes()
        ),
        15,
    )
    .and_then(|s| {
        if s.year == year {
            Ok(s)
        } else {
            Err("Unavailable year".into())
        }
    })
}

impl AppState {
    pub fn review_year(&mut self, year: i32) {
        if self.history.fetching_year.is_some() {
            return;
        }
        if self
            .history
            .invitation
            .as_ref()
            .is_some_and(|invite| invite.year == year)
        {
            self.answer_invitation(true);
            return;
        }
        self.close_review();
        if self.demo_mode {
            let stats = crate::demo::demo_stats();
            let mut demo = Summary {
                year,
                available_years: vec![year],
                total_seconds: stats.total_hours_read * 3600.,
                active_days: stats.days_active as u32,
                longest_streak_days: stats.longest_streak_days as u32,
                ..Default::default()
            };
            for b in stats.recent_books {
                if b.finished {
                    demo.finished.push(Entry {
                        title: b.title.clone(),
                        ..Default::default()
                    });
                }
                demo.top_books.push(Entry {
                    title: b.title,
                    seconds: b.hours_read * 3600.,
                    ..Default::default()
                });
            }
            demo.top_books
                .sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
            demo.distinct_books = demo.top_books.len() as u32;
            self.history.start_review(Ok(demo));
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        self.history.fetching_year = Some(year);
        let epoch = self.auth_epoch;
        let _ = rune::task::spawn("operalibre year in review", move || {
            let result = fetch(&session, year);
            update_for_session(&handle, session, move |s, _| {
                if epoch == s.auth_epoch && s.history.fetching_year == Some(year) {
                    s.history.start_review(result);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapped_prioritizes_pull_and_omits_unsupported_cards() {
        let mut year: Summary = serde_json::from_value(serde_json::json!({
            "year":2026,"totalSeconds":3600,"topBooks":[{"title":"Longest","bookId":"one"}],
            "pullBooks":[{"title":"Favorite","bookId":"two"}],
            "fastestFinish":{"title":"Favorite","bookId":"two","days":2},
            "topAuthors":[{"name":"Sam","books":1,"seconds":60}],
            "topNarrators":[{"name":"Sam","books":1,"seconds":60}],
            "genreThemes":[{"theme":"fantasy","seconds":10},{"theme":"scifi","seconds":600}]
        }))
        .unwrap();
        let cards = year.cards();
        assert_eq!(cards[2].headline, "Favorite");
        assert_eq!(cards.last().unwrap().headline, "Science fiction");
        assert_eq!(cards.len(), 5);
        year.pull_books.clear();
        assert_eq!(year.cards()[2].label, "Most listened");
        assert!(Summary::default().cards().is_empty());
        assert_eq!(
            persona(&[1., 4., 0., 0., 0., 2., 2.]),
            Some(("Night Owl", 1))
        );
    }
}

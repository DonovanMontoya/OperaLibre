//! A listener's year in review: their own listening, added up for one
//! calendar year.
//!
//! Everything here is scoped to the signed-in reader. The handler copies that
//! reader's rows out of the stores, drops each lock, and hands them to
//! [`build_wrapped`], which is pure so the arithmetic can be tested without a
//! server.
//!
//! Two sources answer different questions:
//!
//! * The daily activity log is what the profile page already totals, so the
//!   year's listening time, active days, streak, months and weekdays come from
//!   it and agree with the profile.
//! * Reading sessions say which book, at what hour and at what speed, so the
//!   top books, authors, narrators, genres, the listening clock and the speed
//!   savings come from them.

use crate::*;
use std::collections::BTreeSet;

/// How many entries each ranked list keeps.
const TOP_LIMIT: usize = 5;

/// Playback rates outside this range are a client bug, not a listener.
const PLAUSIBLE_SPEED: std::ops::RangeInclusive<f64> = 0.25..=4.0;

/// Below this much measured audio a speed figure says nothing.
const MIN_SPEED_SAMPLE_SECONDS: f64 = 60.0;

/// A sitting longer than a day is a clock problem; its hours are not spread.
const MAX_SPREAD_SECONDS: i64 = 24 * 3600;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedQuery {
    pub(crate) year: Option<i32>,
    pub(crate) tz_offset_minutes: Option<i32>,
}

/// What a book looked like to this reader: from the library when they can
/// still open it, otherwise from the snapshot frozen when they finished it.
#[derive(Debug, Clone, Default)]
pub(crate) struct WrappedBookMeta {
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) narrator: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) cover_art_url: Option<String>,
    pub(crate) duration_seconds: Option<f64>,
}

pub(crate) struct WrappedInput<'a> {
    pub(crate) year: i32,
    /// Every year with history, newest first, from [`history_years`].
    pub(crate) available_years: Vec<i32>,
    pub(crate) days: &'a BTreeMap<String, f64>,
    pub(crate) sessions: &'a [ReadingSession],
    pub(crate) completions: &'a [CompletionEvent],
    pub(crate) books: &'a HashMap<String, WrappedBookMeta>,
    pub(crate) work_ids: &'a HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedBook {
    pub(crate) book_id: String,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) narrator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cover_art_url: Option<String>,
    pub(crate) seconds: f64,
    pub(crate) sessions: u32,
    /// Finished at least once during the year.
    pub(crate) finished: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedName {
    pub(crate) name: String,
    pub(crate) seconds: f64,
    pub(crate) books: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedFinish {
    pub(crate) book_id: String,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cover_art_url: Option<String>,
    pub(crate) finished_on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) duration_seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedDay {
    pub(crate) date: String,
    pub(crate) seconds: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedSession {
    pub(crate) book_id: String,
    pub(crate) title: String,
    pub(crate) date: String,
    pub(crate) seconds: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedSpeed {
    /// Audio heard divided by wall-clock time spent, over sessions that
    /// reported a rate.
    pub(crate) average: f64,
    /// Wall-clock seconds saved by listening faster than 1x. Negative when the
    /// listener slowed things down.
    pub(crate) saved_seconds: f64,
    /// How much audio the figure is based on.
    pub(crate) measured_seconds: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedGenreTheme {
    pub(crate) theme: &'static str,
    pub(crate) seconds: f64,
    pub(crate) books: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedSummary {
    pub(crate) year: i32,
    /// Every year this reader has any history in, newest first.
    pub(crate) available_years: Vec<i32>,
    /// The first day of the year with recorded listening. Later than January
    /// when measuring began mid-year, which the client says out loud.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) first_day: Option<String>,
    /// The first day of the year in the session and completion log. That log
    /// began later than the daily totals on older servers, so book-level
    /// figures can cover a shorter stretch than the listening time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) details_since: Option<String>,
    pub(crate) total_seconds: f64,
    pub(crate) active_days: u32,
    pub(crate) longest_streak_days: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) biggest_day: Option<WrappedDay>,
    /// January first.
    pub(crate) month_seconds: Vec<f64>,
    /// Monday first.
    pub(crate) weekday_seconds: Vec<f64>,
    /// Local hour of day, midnight first.
    pub(crate) hour_seconds: Vec<f64>,
    pub(crate) session_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) longest_session: Option<WrappedSession>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) first_listen: Option<WrappedSession>,
    pub(crate) distinct_books: u32,
    pub(crate) distinct_authors: u32,
    pub(crate) top_books: Vec<WrappedBook>,
    pub(crate) top_authors: Vec<WrappedName>,
    pub(crate) top_narrators: Vec<WrappedName>,
    pub(crate) top_genres: Vec<WrappedName>,
    /// The year's listening sorted into broad themes (science fiction,
    /// horror, romance and so on), most listened first. A book tagged with
    /// several themes has its time split between them.
    pub(crate) genre_themes: Vec<WrappedGenreTheme>,
    /// Distinct works finished, oldest first.
    pub(crate) finished: Vec<WrappedFinish>,
    /// Finishes of a work already finished earlier the same year.
    pub(crate) rereads: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) speed: Option<WrappedSpeed>,
}

pub(crate) async fn profile_wrapped(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Query(query): Query<WrappedQuery>,
) -> Result<Json<WrappedSummary>, ApiError> {
    let tz_offset_minutes = sanitized_tz_offset_minutes(query.tz_offset_minutes);
    let current_year = year_of(&today_ymd(tz_offset_minutes)).unwrap_or(1970);
    let requested = query
        .year
        .filter(|year| (1970..=current_year + 1).contains(year));

    // Copy this reader's rows out one store at a time, so no lock is held
    // while another is taken and nothing waits on the arithmetic below.
    let days = state
        .activity
        .read()
        .await
        .by_user
        .get(&auth.id)
        .cloned()
        .unwrap_or_default();
    let (sessions, completions) = {
        let history = state.reading_history.read().await;
        let sessions: Vec<ReadingSession> = history
            .sessions
            .iter()
            .filter(|session| session.user_id == auth.id)
            .cloned()
            .collect();
        let completions: Vec<CompletionEvent> = history
            .completions
            .iter()
            .filter(|completion| completion.user_id == auth.id)
            .cloned()
            .collect();
        (sessions, completions)
    };
    // Re-flushed sittings share an id; only the newest revision counts.
    let sessions = compact_sessions(sessions);
    let work_ids = state.works.read().await.book_to_work();

    let mut wanted: HashSet<&str> = sessions.iter().map(|row| row.book_id.as_str()).collect();
    wanted.extend(completions.iter().map(|row| row.book_id.as_str()));
    let mut books: HashMap<String, WrappedBookMeta> = HashMap::new();
    {
        let library = state.library.read().await;
        for book in library.books.iter() {
            if wanted.contains(book.id.as_str()) && can_access_book(&auth, &book.id) {
                books.insert(
                    book.id.clone(),
                    WrappedBookMeta {
                        title: book.title.clone(),
                        author: book.author.clone(),
                        narrator: book.narrator.clone(),
                        genres: book.genres.clone(),
                        cover_art_url: book.cover_art_url.clone(),
                        duration_seconds: book.duration_seconds,
                    },
                );
            }
        }
    }
    // A book that left the library, or that this reader can no longer open,
    // is still described by what they finished. Newest snapshot wins.
    let mut by_recency: Vec<&CompletionEvent> = completions.iter().collect();
    by_recency.sort_by_key(|row| std::cmp::Reverse(row.finished_at_ms));
    for completion in by_recency {
        books
            .entry(completion.book_id.clone())
            .or_insert_with(|| WrappedBookMeta {
                title: completion.snapshot.title.clone(),
                author: completion.snapshot.author.clone(),
                narrator: completion.snapshot.narrator.clone(),
                genres: completion.snapshot.genres.clone(),
                cover_art_url: None,
                duration_seconds: completion.snapshot.duration_seconds,
            });
    }

    let available_years = history_years(&days, &sessions, &completions);
    let year = pick_year(requested, current_year, &available_years);
    Ok(Json(build_wrapped(WrappedInput {
        year,
        available_years,
        days: &days,
        sessions: &sessions,
        completions: &completions,
        books: &books,
        work_ids: &work_ids,
    })))
}

/// Every year this reader has any history in, newest first.
pub(crate) fn history_years(
    days: &BTreeMap<String, f64>,
    sessions: &[ReadingSession],
    completions: &[CompletionEvent],
) -> Vec<i32> {
    let mut years: BTreeSet<i32> = BTreeSet::new();
    years.extend(
        days.iter()
            .filter(|(_, seconds)| **seconds > 0.0)
            .filter_map(|(day, _)| year_of(day)),
    );
    years.extend(sessions.iter().filter_map(|row| year_of(&row.started_on)));
    years.extend(
        completions
            .iter()
            .filter_map(|row| year_of(&row.finished_on)),
    );
    years.into_iter().rev().collect()
}

/// The year asked for, or else the current one. When nothing was asked for
/// and the current year is still empty (early January, say), the newest year
/// with history is shown instead of an empty story.
fn pick_year(requested: Option<i32>, current: i32, years: &[i32]) -> i32 {
    match requested {
        Some(year) => year,
        None if years.is_empty() || years.contains(&current) => current,
        None => years[0],
    }
}

fn year_of(ymd: &str) -> Option<i32> {
    ymd.get(0..4)?.parse().ok()
}

fn month_of(ymd: &str) -> Option<usize> {
    let month: usize = ymd.get(5..7)?.parse().ok()?;
    (1..=12).contains(&month).then_some(month - 1)
}

fn in_year(ymd: &str, year: i32) -> bool {
    year_of(ymd) == Some(year)
}

#[derive(Default)]
struct Tally {
    seconds: f64,
    books: HashSet<String>,
}

/// The genre themes and the words in a genre tag that point to each one.
/// Tags come from the catalogue ("Space Opera", "Gothic", "Mystery, Thriller
/// & Suspense"), so they are matched by word: a keyword matches the start of
/// a word, or the whole word when it ends in a space. A tag counts once, for
/// the first theme it matches, which is why horror and science fiction sit
/// above the broader themes that share their words.
const GENRE_THEMES: &[(&str, &[&str])] = &[
    (
        "horror",
        &[
            "horror",
            "gothic",
            "ghost",
            "supernatural",
            "paranormal",
            "occult",
            "vampire",
            "zombie",
            "haunt",
            "monster",
        ],
    ),
    (
        "romance",
        &["romance", "romantic", "romantasy", "love stor"],
    ),
    (
        "scifi",
        &[
            "science fiction",
            "sci-fi",
            "space opera",
            "cyberpunk",
            "first contact",
            "time travel",
            "dystopia",
            "post-apocalyptic",
            "apocalyptic",
            "alien",
            "galactic",
            "litrpg",
            "gamelit",
            "steampunk",
            "robot",
            "colonization",
            "space exploration",
            "military science",
        ],
    ),
    (
        "fantasy",
        &[
            "fantasy",
            "epic ",
            "dragon",
            "mythical",
            "sword",
            "fairy tale",
            "magic",
            "myth",
            "legend",
            "arthurian",
        ],
    ),
    (
        "mystery",
        &[
            "mystery",
            "mysteries",
            "thriller",
            "suspense",
            "crime",
            "detective",
            "sleuth",
            "noir",
            "espionage",
            "spy ",
            "spies",
            "psychological",
            "whodunit",
            "police",
            "legal ",
        ],
    ),
    (
        "comedy",
        &[
            "comedy", "humor", "humour", "humorous", "satire", "parody", "funny",
        ],
    ),
    (
        "history",
        &[
            "history",
            "historical",
            "ancient",
            "medieval",
            "world war",
            "civil war",
            "victorian",
            "renaissance",
        ],
    ),
    (
        "adventure",
        &[
            "adventure",
            "action ",
            "military",
            "war ",
            "western",
            "survival",
            "pirate",
            "exploration",
        ],
    ),
    (
        "literary",
        &[
            "literary",
            "classics",
            "poetry",
            "drama",
            "plays ",
            "short stories",
            "anthologies",
        ],
    ),
    (
        "nonfiction",
        &[
            "science",
            "engineering",
            "technology",
            "computer",
            "philosophy",
            "psychology",
            "business",
            "politics",
            "social science",
            "sociology",
            "economics",
            "biograph",
            "memoir",
            "self-help",
            "self help",
            "personal development",
            "health",
            "wellness",
            "religion",
            "spirituality",
            "education",
            "nature",
            "essays",
            "money",
            "finance",
            "journalism",
            "career",
        ],
    ),
];

/// Catalogue top-level categories. They sit on nearly every book in their
/// shelf, so they count for less than a specific tag, and the shared science
/// fiction and fantasy shelf is split between the two.
const PARENT_GENRES: &[(&str, &[(&str, f64)])] = &[
    (
        "science fiction fantasy",
        &[("scifi", 0.25), ("fantasy", 0.25)],
    ),
    ("mystery thriller suspense", &[("mystery", 0.5)]),
    ("comedy humor", &[("comedy", 0.5)]),
];

/// Lowercase words separated by single spaces, with a space at each end so a
/// keyword can be matched at word boundaries.
fn genre_words(tag: &str) -> String {
    let mut words = String::from(" ");
    for word in tag
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty())
    {
        words.push_str(word);
        words.push(' ');
    }
    words
}

fn tag_themes(tag: &str) -> Vec<(&'static str, f64)> {
    let words = genre_words(tag);
    if let Some((_, split)) = PARENT_GENRES
        .iter()
        .find(|(parent, _)| words.trim() == *parent)
    {
        return split.to_vec();
    }
    GENRE_THEMES
        .iter()
        .find(|(_, keywords)| {
            keywords
                .iter()
                .any(|keyword| words.contains(&format!(" {keyword}")))
        })
        .map(|(theme, _)| vec![(*theme, 1.0)])
        .unwrap_or_default()
}

/// How a book's listening divides between themes, as shares that add up to
/// one. Empty when none of its tags points anywhere.
fn genre_theme_shares(genres: &[String]) -> Vec<(&'static str, f64)> {
    let mut scores: Vec<(&'static str, f64)> = Vec::new();
    for tag in genres {
        for (theme, weight) in tag_themes(tag) {
            match scores.iter_mut().find(|(seen, _)| *seen == theme) {
                Some(entry) => entry.1 += weight,
                None => scores.push((theme, weight)),
            }
        }
    }
    let total: f64 = scores.iter().map(|(_, score)| score).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    scores
        .into_iter()
        .map(|(theme, score)| (theme, score / total))
        .collect()
}

fn ranked_themes(tallies: HashMap<&'static str, Tally>) -> Vec<WrappedGenreTheme> {
    let mut themes: Vec<WrappedGenreTheme> = tallies
        .into_iter()
        .filter(|(_, tally)| tally.seconds > 0.0)
        .map(|(theme, tally)| WrappedGenreTheme {
            theme,
            seconds: tally.seconds,
            books: tally.books.len() as u32,
        })
        .collect();
    let order = |theme: &str| GENRE_THEMES.iter().position(|(name, _)| *name == theme);
    themes.sort_by(|a, b| {
        b.seconds
            .total_cmp(&a.seconds)
            .then_with(|| order(a.theme).cmp(&order(b.theme)))
    });
    themes
}

fn ranked(tallies: HashMap<String, Tally>) -> Vec<WrappedName> {
    let mut names: Vec<WrappedName> = tallies
        .into_iter()
        .filter(|(name, tally)| !name.trim().is_empty() && tally.seconds > 0.0)
        .map(|(name, tally)| WrappedName {
            name,
            seconds: tally.seconds,
            books: tally.books.len() as u32,
        })
        .collect();
    names.sort_by(|a, b| {
        b.seconds
            .total_cmp(&a.seconds)
            .then_with(|| a.name.cmp(&b.name))
    });
    names.truncate(TOP_LIMIT);
    names
}

/// Spread a sitting's audio across the local hours its wall-clock span
/// touched, so a session from 11:30 pm to 1:30 am lands in three hours rather
/// than all at 11 pm.
fn spread_over_hours(hours: &mut [f64], session: &ReadingSession) {
    let offset = session.tz_offset_minutes * 60;
    let start = (session.started_at_ms / 1_000) as i64 + offset;
    let end = (session.ended_at_ms / 1_000) as i64 + offset;
    let span = end - start;
    let hour_of = |at: i64| (at.rem_euclid(86_400) / 3_600) as usize;
    if span <= 0 || span > MAX_SPREAD_SECONDS {
        hours[hour_of(start)] += session.listened_seconds;
        return;
    }
    let mut cursor = start;
    while cursor < end {
        let next = ((cursor.div_euclid(3_600)) + 1) * 3_600;
        let slice_end = next.min(end);
        hours[hour_of(cursor)] +=
            session.listened_seconds * (slice_end - cursor) as f64 / span as f64;
        cursor = slice_end;
    }
}

pub(crate) fn build_wrapped(input: WrappedInput<'_>) -> WrappedSummary {
    let WrappedInput {
        year,
        available_years,
        days,
        sessions,
        completions,
        books,
        work_ids,
    } = input;
    let work_key = |book_id: &str| -> String {
        work_ids
            .get(book_id)
            .cloned()
            .unwrap_or_else(|| book_id.to_string())
    };

    // Day totals: the same numbers the profile page adds up.
    let year_days: BTreeMap<String, f64> = days
        .iter()
        .filter(|(day, seconds)| in_year(day, year) && **seconds > 0.0)
        .map(|(day, seconds)| (day.clone(), *seconds))
        .collect();
    // A fold rather than `sum`, which starts an empty total at negative zero.
    let total_seconds = year_days
        .values()
        .fold(0.0, |total, seconds| total + seconds);
    let active_days = year_days
        .values()
        .filter(|seconds| **seconds > ACTIVE_DAY_MIN_SECONDS)
        .count() as u32;
    let (_, longest_streak_days) = compute_streaks(&year_days, 0);
    let biggest_day = year_days
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(date, seconds)| WrappedDay {
            date: date.clone(),
            seconds: *seconds,
        });
    let mut month_seconds = vec![0.0; 12];
    let mut weekday_seconds = vec![0.0; 7];
    for (day, seconds) in year_days.iter() {
        if let Some(month) = month_of(day) {
            month_seconds[month] += seconds;
        }
        if let Some(days_since_epoch) = ymd_to_days(day) {
            weekday_seconds[weekday_from_monday(days_since_epoch) as usize] += seconds;
        }
    }

    // Sessions: which books, at what hour, at what speed.
    let mut year_sessions: Vec<&ReadingSession> = sessions
        .iter()
        .filter(|row| in_year(&row.started_on, year) && row.listened_seconds > 0.0)
        .collect();
    year_sessions.sort_by_key(|row| row.started_at_ms);
    let mut hour_seconds = vec![0.0; 24];
    let mut by_work: HashMap<String, (f64, u32, HashMap<String, f64>)> = HashMap::new();
    let mut authors: HashMap<String, Tally> = HashMap::new();
    let mut narrators: HashMap<String, Tally> = HashMap::new();
    let mut genres: HashMap<String, Tally> = HashMap::new();
    let mut themes: HashMap<&'static str, Tally> = HashMap::new();
    let mut theme_shares: HashMap<&str, Vec<(&'static str, f64)>> = HashMap::new();
    let (mut speed_audio, mut speed_wall) = (0.0f64, 0.0f64);
    let mut longest_session: Option<WrappedSession> = None;
    let mut first_listen: Option<WrappedSession> = None;
    for session in year_sessions.iter() {
        spread_over_hours(&mut hour_seconds, session);
        if let Some(speed) = session
            .speed
            .filter(|speed| PLAUSIBLE_SPEED.contains(speed))
        {
            speed_audio += session.listened_seconds;
            speed_wall += session.listened_seconds / speed;
        }
        let Some(meta) = books.get(&session.book_id) else {
            continue;
        };
        let key = work_key(&session.book_id);
        let entry = by_work.entry(key.clone()).or_default();
        entry.0 += session.listened_seconds;
        entry.1 += 1;
        *entry.2.entry(session.book_id.clone()).or_default() += session.listened_seconds;
        let credit = |tallies: &mut HashMap<String, Tally>, name: &str| {
            let tally = tallies.entry(name.trim().to_string()).or_default();
            tally.seconds += session.listened_seconds;
            tally.books.insert(key.clone());
        };
        if let Some(author) = meta.author.as_deref() {
            credit(&mut authors, author);
        }
        if let Some(narrator) = meta.narrator.as_deref() {
            credit(&mut narrators, narrator);
        }
        for genre in meta.genres.iter() {
            credit(&mut genres, genre);
        }
        let shares = theme_shares
            .entry(session.book_id.as_str())
            .or_insert_with(|| genre_theme_shares(&meta.genres));
        for (theme, share) in shares.iter() {
            let tally = themes.entry(*theme).or_default();
            tally.seconds += session.listened_seconds * share;
            tally.books.insert(key.clone());
        }
        let described = WrappedSession {
            book_id: session.book_id.clone(),
            title: meta.title.clone(),
            date: session.started_on.clone(),
            seconds: session.listened_seconds,
        };
        if first_listen.is_none() {
            first_listen = Some(described.clone());
        }
        if longest_session
            .as_ref()
            .is_none_or(|longest| session.listened_seconds > longest.seconds)
        {
            longest_session = Some(described);
        }
    }

    // Finishes: one per work, in the order they happened.
    let mut year_completions: Vec<&CompletionEvent> = completions
        .iter()
        .filter(|row| in_year(&row.finished_on, year))
        .collect();
    year_completions.sort_by_key(|row| row.finished_at_ms);
    let details_since = year_sessions
        .iter()
        .map(|row| row.started_on.as_str())
        .chain(year_completions.iter().map(|row| row.finished_on.as_str()))
        .min()
        .map(str::to_string);
    let mut finished_works: HashSet<String> = HashSet::new();
    // A second event for the same work on the same day is a duplicate
    // recording, not a re-read.
    let mut finish_days: HashSet<(String, String)> = HashSet::new();
    let mut finished: Vec<WrappedFinish> = Vec::new();
    let mut rereads = 0u32;
    for completion in year_completions {
        let key = work_key(&completion.book_id);
        if !finish_days.insert((key.clone(), completion.finished_on.clone())) {
            continue;
        }
        if !finished_works.insert(key) {
            rereads += 1;
            continue;
        }
        let meta = books.get(&completion.book_id);
        finished.push(WrappedFinish {
            book_id: completion.book_id.clone(),
            title: meta
                .map(|meta| meta.title.clone())
                .unwrap_or_else(|| completion.snapshot.title.clone()),
            author: meta
                .and_then(|meta| meta.author.clone())
                .or_else(|| completion.snapshot.author.clone()),
            cover_art_url: meta.and_then(|meta| meta.cover_art_url.clone()),
            finished_on: completion.finished_on.clone(),
            duration_seconds: meta
                .and_then(|meta| meta.duration_seconds)
                .or(completion.snapshot.duration_seconds),
        });
    }

    let distinct_books = by_work.len() as u32;
    let distinct_authors = authors.len() as u32;
    let mut top_books: Vec<WrappedBook> = by_work
        .into_iter()
        .filter_map(|(key, (seconds, session_count, editions))| {
            // The edition this reader spent the most time in speaks for the work.
            let (book_id, _) = editions
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
            let meta = books.get(&book_id)?;
            Some(WrappedBook {
                title: meta.title.clone(),
                author: meta.author.clone(),
                narrator: meta.narrator.clone(),
                cover_art_url: meta.cover_art_url.clone(),
                seconds,
                sessions: session_count,
                finished: finished_works.contains(&key),
                book_id,
            })
        })
        .collect();
    top_books.sort_by(|a, b| {
        b.seconds
            .total_cmp(&a.seconds)
            .then_with(|| a.title.cmp(&b.title))
    });
    top_books.truncate(TOP_LIMIT);

    let speed =
        (speed_audio >= MIN_SPEED_SAMPLE_SECONDS && speed_wall > 0.0).then(|| WrappedSpeed {
            average: speed_audio / speed_wall,
            saved_seconds: speed_audio - speed_wall,
            measured_seconds: speed_audio,
        });

    WrappedSummary {
        year,
        available_years,
        first_day: year_days.keys().next().cloned(),
        details_since,
        total_seconds,
        active_days,
        longest_streak_days,
        biggest_day,
        month_seconds,
        weekday_seconds,
        hour_seconds,
        session_count: year_sessions.len() as u32,
        longest_session,
        first_listen,
        distinct_books,
        distinct_authors,
        top_books,
        top_authors: ranked(authors),
        top_narrators: ranked(narrators),
        top_genres: ranked(genres),
        genre_themes: ranked_themes(themes),
        finished,
        rereads,
        speed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR_MS: u64 = 3_600_000;
    // 2026-03-02T00:00:00Z, a Monday.
    const MARCH_2_MS: u64 = 1_772_409_600_000;

    fn session(
        id: &str,
        book: &str,
        start_ms: u64,
        minutes: f64,
        speed: Option<f64>,
    ) -> ReadingSession {
        let listened = minutes * 60.0;
        ReadingSession {
            id: id.into(),
            user_id: "reader".into(),
            book_id: book.into(),
            work_id: None,
            started_at_ms: start_ms,
            ended_at_ms: start_ms + (listened * 1_000.0) as u64,
            listened_seconds: listened,
            start_position_seconds: 0.0,
            end_position_seconds: listened,
            speed,
            client: None,
            tz_offset_minutes: 0,
            started_on: days_to_ymd((start_ms / 86_400_000) as i64),
        }
    }

    fn completion(id: &str, book: &str, on: &str, at_ms: u64, title: &str) -> CompletionEvent {
        CompletionEvent {
            id: id.into(),
            user_id: "reader".into(),
            book_id: book.into(),
            work_id: None,
            finished_at_ms: at_ms,
            source: CompletionSource::Reached,
            tz_offset_minutes: 0,
            finished_on: on.into(),
            snapshot: EditionSnapshot {
                title: title.into(),
                author: Some("Snapshot Author".into()),
                ..EditionSnapshot::default()
            },
        }
    }

    fn meta(title: &str, author: &str, narrator: &str, genres: &[&str]) -> WrappedBookMeta {
        WrappedBookMeta {
            title: title.into(),
            author: Some(author.into()),
            narrator: Some(narrator.into()),
            genres: genres.iter().map(|genre| genre.to_string()).collect(),
            cover_art_url: Some(format!("/covers/{title}")),
            duration_seconds: Some(36_000.0),
        }
    }

    fn library() -> HashMap<String, WrappedBookMeta> {
        HashMap::from([
            ("a".to_string(), meta("Alpha", "Ann", "Nora", &["Fantasy"])),
            (
                "a2".to_string(),
                meta("Alpha (unabridged)", "Ann", "Nora", &["Fantasy"]),
            ),
            (
                "b".to_string(),
                meta("Beta", "Bo", "Nora", &["Mystery", "Fantasy"]),
            ),
        ])
    }

    fn build(
        days: &BTreeMap<String, f64>,
        sessions: &[ReadingSession],
        completions: &[CompletionEvent],
        books: &HashMap<String, WrappedBookMeta>,
        work_ids: &HashMap<String, String>,
    ) -> WrappedSummary {
        build_wrapped(WrappedInput {
            year: 2026,
            available_years: history_years(days, sessions, completions),
            days,
            sessions,
            completions,
            books,
            work_ids,
        })
    }

    #[test]
    fn day_totals_drive_the_year_and_ignore_other_years() {
        let days = BTreeMap::from([
            ("2025-12-31".to_string(), 9_000.0),
            ("2026-03-02".to_string(), 3_600.0),
            ("2026-03-03".to_string(), 7_200.0),
            ("2026-03-04".to_string(), 10.0),
            ("2026-03-05".to_string(), 600.0),
        ]);
        let summary = build(&days, &[], &[], &library(), &HashMap::new());
        assert_eq!(summary.total_seconds, 11_410.0);
        // The ten-second day is below the active threshold.
        assert_eq!(summary.active_days, 3);
        assert_eq!(summary.longest_streak_days, 2);
        assert_eq!(summary.first_day.as_deref(), Some("2026-03-02"));
        assert_eq!(summary.biggest_day.unwrap().date, "2026-03-03");
        assert_eq!(summary.month_seconds[2], 11_410.0);
        // 2026-03-02 is a Monday.
        assert_eq!(summary.weekday_seconds[0], 3_600.0);
        assert_eq!(summary.weekday_seconds[1], 7_200.0);
        assert_eq!(summary.available_years, vec![2026, 2025]);
    }

    #[test]
    fn an_empty_current_year_falls_back_to_the_newest_year_with_history() {
        assert_eq!(pick_year(None, 2027, &[2026, 2025]), 2026);
        assert_eq!(pick_year(None, 2026, &[2026, 2025]), 2026);
        assert_eq!(pick_year(None, 2027, &[]), 2027);
        // An explicit request is honoured even when that year is empty.
        assert_eq!(pick_year(Some(2027), 2027, &[2026]), 2027);
    }

    #[test]
    fn editions_of_one_work_are_ranked_together() {
        let sessions = vec![
            session("1", "a", MARCH_2_MS + 8 * HOUR_MS, 30.0, None),
            session("2", "a2", MARCH_2_MS + 20 * HOUR_MS, 50.0, None),
            session("3", "b", MARCH_2_MS + 21 * HOUR_MS, 60.0, None),
        ];
        let work_ids = HashMap::from([
            ("a".to_string(), "work-a".to_string()),
            ("a2".to_string(), "work-a".to_string()),
        ]);
        let summary = build(&BTreeMap::new(), &sessions, &[], &library(), &work_ids);
        assert_eq!(summary.distinct_books, 2);
        assert_eq!(summary.top_books[0].seconds, 80.0 * 60.0);
        // The edition with the most listening represents the work.
        assert_eq!(summary.top_books[0].book_id, "a2");
        assert_eq!(summary.top_books[0].sessions, 2);
        assert_eq!(summary.top_authors[0].name, "Ann");
        assert_eq!(summary.top_authors[0].books, 1);
        assert_eq!(summary.top_narrators[0].name, "Nora");
        assert_eq!(summary.top_narrators[0].books, 2);
        assert_eq!(summary.top_genres[0].name, "Fantasy");
        // Beta is half mystery, half fantasy; both editions of Alpha are fantasy.
        assert_eq!(summary.genre_themes[0].theme, "fantasy");
        assert_eq!(summary.genre_themes[0].seconds, 110.0 * 60.0);
        assert_eq!(summary.genre_themes[0].books, 2);
        assert_eq!(summary.genre_themes[1].theme, "mystery");
        assert_eq!(summary.genre_themes[1].seconds, 30.0 * 60.0);
        assert_eq!(summary.first_listen.unwrap().book_id, "a");
        assert_eq!(summary.longest_session.unwrap().book_id, "b");
    }

    #[test]
    fn a_sitting_across_midnight_is_spread_over_the_hours_it_touched() {
        // 23:30 to 00:30, an hour of audio.
        let mut late = session(
            "1",
            "a",
            MARCH_2_MS + 23 * HOUR_MS + HOUR_MS / 2,
            60.0,
            None,
        );
        late.ended_at_ms = late.started_at_ms + HOUR_MS;
        let summary = build(&BTreeMap::new(), &[late], &[], &library(), &HashMap::new());
        assert!((summary.hour_seconds[23] - 1_800.0).abs() < 0.001);
        assert!((summary.hour_seconds[0] - 1_800.0).abs() < 0.001);
    }

    #[test]
    fn the_listeners_offset_sets_the_hour() {
        let mut evening = session("1", "a", MARCH_2_MS + 2 * HOUR_MS, 10.0, None);
        // 02:00 UTC is 19:00 the evening before at UTC-7.
        evening.tz_offset_minutes = -420;
        let summary = build(
            &BTreeMap::new(),
            &[evening],
            &[],
            &library(),
            &HashMap::new(),
        );
        assert!((summary.hour_seconds[19] - 600.0).abs() < 0.001);
    }

    #[test]
    fn speed_counts_only_sessions_that_report_a_plausible_rate() {
        let sessions = vec![
            session("1", "a", MARCH_2_MS, 60.0, Some(1.5)),
            session("2", "a", MARCH_2_MS + 2 * HOUR_MS, 60.0, None),
            session("3", "a", MARCH_2_MS + 4 * HOUR_MS, 60.0, Some(40.0)),
        ];
        let speed = build(
            &BTreeMap::new(),
            &sessions,
            &[],
            &library(),
            &HashMap::new(),
        )
        .speed
        .unwrap();
        assert!((speed.average - 1.5).abs() < 0.001);
        assert!((speed.saved_seconds - 1_200.0).abs() < 0.001);
        assert_eq!(speed.measured_seconds, 3_600.0);
    }

    #[test]
    fn no_rate_means_no_speed_figure() {
        let sessions = vec![session("1", "a", MARCH_2_MS, 60.0, None)];
        assert!(
            build(
                &BTreeMap::new(),
                &sessions,
                &[],
                &library(),
                &HashMap::new()
            )
            .speed
            .is_none()
        );
    }

    #[test]
    fn a_work_finished_twice_counts_once_and_the_second_is_a_reread() {
        let completions = vec![
            completion(
                "2",
                "a2",
                "2026-08-01",
                MARCH_2_MS + 200 * 24 * HOUR_MS,
                "Alpha",
            ),
            completion(
                "1",
                "a",
                "2026-03-10",
                MARCH_2_MS + 8 * 24 * HOUR_MS,
                "Alpha",
            ),
            completion("0", "b", "2025-11-01", 0, "Beta"),
            // Recorded twice on one day: neither a second finish nor a re-read.
            completion(
                "1b",
                "a",
                "2026-03-10",
                MARCH_2_MS + 8 * 24 * HOUR_MS + 5,
                "Alpha",
            ),
        ];
        let work_ids = HashMap::from([
            ("a".to_string(), "work-a".to_string()),
            ("a2".to_string(), "work-a".to_string()),
        ]);
        let sessions = vec![session("s", "a", MARCH_2_MS, 30.0, None)];
        let summary = build(
            &BTreeMap::new(),
            &sessions,
            &completions,
            &library(),
            &work_ids,
        );
        assert_eq!(summary.finished.len(), 1);
        assert_eq!(summary.finished[0].finished_on, "2026-03-10");
        assert_eq!(summary.rereads, 1);
        assert!(summary.top_books[0].finished);
        assert_eq!(summary.details_since.as_deref(), Some("2026-03-02"));
    }

    #[test]
    fn a_book_known_only_from_its_snapshot_is_still_named() {
        let completions = vec![completion(
            "1",
            "gone",
            "2026-04-01",
            MARCH_2_MS,
            "Gone Book",
        )];
        let summary = build(
            &BTreeMap::new(),
            &[],
            &completions,
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(summary.finished[0].title, "Gone Book");
        assert_eq!(
            summary.finished[0].author.as_deref(),
            Some("Snapshot Author")
        );
        assert!(summary.finished[0].cover_art_url.is_none());
    }

    #[test]
    fn sessions_for_books_without_a_description_count_toward_hours_only() {
        let sessions = vec![session(
            "1",
            "unknown",
            MARCH_2_MS + 9 * HOUR_MS,
            30.0,
            None,
        )];
        let summary = build(
            &BTreeMap::new(),
            &sessions,
            &[],
            &library(),
            &HashMap::new(),
        );
        assert_eq!(summary.session_count, 1);
        assert!(summary.top_books.is_empty());
        assert!(summary.hour_seconds[9] > 0.0);
    }

    fn top_theme(tags: &[&str]) -> Option<&'static str> {
        let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
        genre_theme_shares(&tags)
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(theme, _)| theme)
    }

    #[test]
    fn catalogue_tags_are_sorted_into_themes() {
        let epic = &[
            "Literature & Fiction",
            "Science Fiction & Fantasy",
            "Adventure",
            "Dragons & Mythical Creatures",
            "Epic",
        ];
        assert_eq!(top_theme(epic), Some("fantasy"));
        let space = &[
            "Science Fiction & Fantasy",
            "Space Opera",
            "Hard Science Fiction",
        ];
        assert_eq!(top_theme(space), Some("scifi"));
        let noir = &[
            "Mystery, Thriller & Suspense",
            "Crime Thrillers",
            "Psychological",
        ];
        assert_eq!(top_theme(noir), Some("mystery"));
        assert_eq!(
            top_theme(&["Horror", "Literature & Fiction"]),
            Some("horror")
        );
        assert_eq!(top_theme(&["Romance", "Contemporary"]), Some("romance"));
        assert_eq!(top_theme(&["Comedy & Humor"]), Some("comedy"));
        assert_eq!(top_theme(&["Biographies & Memoirs"]), Some("nonfiction"));
        assert_eq!(
            top_theme(&["Computers & Technology", "Philosophy"]),
            Some("nonfiction")
        );
        assert_eq!(
            top_theme(&["Classics", "Literary Fiction"]),
            Some("literary")
        );
        assert_eq!(top_theme(&["History", "World War II"]), Some("history"));
        // "Psychology" is a science; "Psychological" is a kind of thriller.
        assert_eq!(top_theme(&["Psychology"]), Some("nonfiction"));
        // Whole words only: an award is not a war.
        assert_eq!(top_theme(&["Award Winners"]), None);
        // Broad shelves alone say nothing.
        assert_eq!(
            top_theme(&["Literature & Fiction", "Teen & Young Adult"]),
            None
        );
        let shares = genre_theme_shares(&["Science Fiction & Fantasy".to_string()]);
        assert_eq!(shares, vec![("scifi", 0.5), ("fantasy", 0.5)]);
    }
}

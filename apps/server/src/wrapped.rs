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
//!
//! Hours alone crown the longest book, since a finished book scores about its
//! own length. The book of the year is instead the one with the most pull:
//! how much of each listening day it took and how often the listener came back
//! to it while it was going. See [`pull_books`].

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

/// A book needs this much listening before its pull is worth measuring.
const MIN_PULL_SECONDS: f64 = 3600.0;

/// An unfinished book needs to be at least this far through to be ranked.
const MIN_PULL_PROGRESS: f64 = 0.5;

/// A typical pace needs a few books to be typical of anything.
const MIN_PULL_BOOKS: usize = 3;

/// Typical days added to every read before its pace is taken. A book
/// finished in one evening is one day of evidence, which this outweighs; a
/// week or more of listening mostly keeps its own figure.
const PULL_PRIOR_DAYS: f64 = 3.0;

/// Finishing a book, and coming back to one already finished, each count
/// for this much extra.
const PULL_BONUS: f64 = 1.1;

/// How long the pull list runs.
const PULL_LIMIT: usize = 10;

/// A rating is the listener's own word, so it outranks behavior: every loved
/// book comes before the rest and every merely fine one after. A liked book
/// stays among the unrated ones, with this much extra pull.
const RATING_LIKED: f64 = 1.2;

/// Each clip saved from a book counts for this much, up to [`CLIPS_COUNTED`].
const CLIP_BONUS: f64 = 1.15;
const CLIPS_COUNTED: i32 = 3;

/// Starting or asking for the next book in the series within this long of a
/// finish says the finish left the listener wanting more.
const SEQUEL_WINDOW_MS: u64 = 7 * 24 * 3_600_000;
const SEQUEL_BONUS: f64 = 1.15;

/// An unfinished book that lost at least this many days to other books it
/// was going alongside was set aside, not pulled. Fewer days say nothing.
const SET_ASIDE_MIN_DAYS: u32 = 3;

/// The fastest finish has to be a book of at least this length.
const MIN_FAST_FINISH_SECONDS: f64 = 2.0 * 3600.0;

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
    pub(crate) series: Option<String>,
    pub(crate) series_position: Option<String>,
}

/// One entry of a series in the library, for spotting a listener moving
/// straight on to the next book.
#[derive(Debug, Clone)]
pub(crate) struct SeriesEntry {
    pub(crate) book_id: String,
    pub(crate) series: String,
    pub(crate) position: f64,
    pub(crate) asin: Option<String>,
}

/// What the listener said and did beyond listening: ratings, clips, and books
/// asked for. Empty on a server that has none, which leaves pull unchanged.
#[derive(Debug, Clone, Default)]
pub(crate) struct WrappedSignals {
    /// By edition: the rating and when it was given.
    pub(crate) ratings: HashMap<String, (BookRating, u64)>,
    /// Clips saved, by edition.
    pub(crate) clips: HashMap<String, u32>,
    /// Every series entry in the library this listener can open.
    pub(crate) series: Vec<SeriesEntry>,
    /// Books requested: Audible id and when.
    pub(crate) requests: Vec<(String, u64)>,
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
    pub(crate) signals: &'a WrappedSignals,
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

/// A book ranked by pull, with the figures behind the ranking.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedPullBook {
    #[serde(flatten)]
    pub(crate) book: WrappedBook,
    /// Calendar days from the first sitting of this read to its finish, or to
    /// the latest sitting when it is not finished.
    pub(crate) days: u32,
    /// Days in that stretch with any listening to this book.
    pub(crate) active_days: u32,
    /// Audio heard over the stretch, which can start the year before.
    pub(crate) heard_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) finished_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rating: Option<BookRating>,
    /// Clips saved from this book.
    pub(crate) clips: u32,
    /// Went straight on to the next book in its series.
    pub(crate) sequel: bool,
}

/// The finished book that went by quickest for its length.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WrappedFastFinish {
    pub(crate) book_id: String,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cover_art_url: Option<String>,
    pub(crate) duration_seconds: f64,
    pub(crate) days: u32,
    pub(crate) finished_on: String,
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
    /// Most hours first. Long books lead here by their length alone.
    pub(crate) top_books: Vec<WrappedBook>,
    /// Most pull first: the books the listener could not leave alone. Empty
    /// when fewer than three books qualify.
    pub(crate) pull_books: Vec<WrappedPullBook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fastest_finish: Option<WrappedFastFinish>,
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
                        series: book.metadata.series.clone(),
                        series_position: book.metadata.series_position.clone(),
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
                series: completion.snapshot.series.clone(),
                series_position: completion.snapshot.series_position.clone(),
            });
    }

    let available_years = history_years(&days, &sessions, &completions);
    let year = pick_year(requested, current_year, &available_years);
    let signals = if could_rank_books(&books, &work_ids, &sessions, year) {
        let check_sequels = could_score_sequel(&books, &completions, year);
        wrapped_signals(&state, &auth, check_sequels).await?
    } else {
        WrappedSignals::default()
    };
    Ok(Json(build_wrapped(WrappedInput {
        year,
        available_years,
        days: &days,
        sessions: &sessions,
        completions: &completions,
        books: &books,
        work_ids: &work_ids,
        signals: &signals,
    })))
}

/// Match the works in `build_wrapped`. Only editions with metadata and a
/// positive sitting this year can contribute, and linked editions count once.
fn could_rank_books(
    books: &HashMap<String, WrappedBookMeta>,
    work_ids: &HashMap<String, String>,
    sessions: &[ReadingSession],
    year: i32,
) -> bool {
    if books.len() < MIN_PULL_BOOKS {
        return false;
    }
    let sittings = sessions
        .iter()
        .filter(|row| in_year(&row.started_on, year) && row.listened_seconds > 0.0);

    // On long histories, finding a third distinct work can cost more than
    // reading the signals. Keep the cheaper count of sittings in that case.
    const MAX_DISTINCT_SCAN: usize = 128;
    if sessions.len() > MAX_DISTINCT_SCAN {
        return sittings.take(MIN_PULL_BOOKS).count() == MIN_PULL_BOOKS;
    }

    // Many sittings can refer to the same edition. Resolve the first three
    // distinct IDs together and only scan further if they collapse.
    let mut book_ids = sittings.map(|row| row.book_id.as_str());
    let Some(first) = distinct_pull_ids(&mut book_ids) else {
        return false;
    };
    let works = first
        .into_iter()
        .chain(book_ids)
        .filter(|id| books.contains_key(*id))
        .map(|id| work_ids.get(id).map_or(id, String::as_str));
    distinct_pull_ids(works).is_some()
}

fn distinct_pull_ids<'a>(keys: impl Iterator<Item = &'a str>) -> Option<[&'a str; MIN_PULL_BOOKS]> {
    let mut ids = [""; MIN_PULL_BOOKS];
    let mut distinct = 0;
    for id in keys {
        if ids[..distinct].contains(&id) {
            continue;
        }
        ids[distinct] = id;
        distinct += 1;
        if distinct == MIN_PULL_BOOKS {
            return Some(ids);
        }
    }
    None
}

/// Only the finish must fall in the selected year. A sequel request or
/// sitting can follow in January. Check every edition, including snapshots,
/// since the edition representing a work can differ from the one finished.
fn could_score_sequel(
    books: &HashMap<String, WrappedBookMeta>,
    completions: &[CompletionEvent],
    year: i32,
) -> bool {
    completions
        .iter()
        .rev()
        .any(|row| in_year(&row.finished_on, year))
        && books
            .values()
            .any(|book| book.series.is_some() && book.series_position.is_some())
}

/// Ratings and clip counts for scoring pull, plus requests and series
/// when a sequel could count.
async fn wrapped_signals(
    state: &AppState,
    auth: &AuthUser,
    check_sequels: bool,
) -> Result<WrappedSignals, ApiError> {
    let user_id = auth.id.clone();
    let (ratings, requests, clips) = state
        .database
        .read(move |connection| {
            let ratings = read_ratings(connection, Some(&user_id))?;
            let requests = if check_sequels {
                read_events(connection, Some((&user_id, "bookRequested")))?
            } else {
                Vec::new()
            };
            let mut statement = connection.prepare(
                "SELECT book_id, COUNT(*) FROM clips WHERE user_id = ?1 GROUP BY book_id",
            )?;
            let rows = statement.query_map(rusqlite::params![user_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            let clips = rows
                .map(|row| row.map(|(book, count)| (book, count.max(0) as u32)))
                .collect::<rusqlite::Result<HashMap<_, _>>>()?;
            Ok((ratings, requests, clips))
        })
        .await?;
    let series = if check_sequels {
        let library = state.library.read().await;
        library
            .books
            .iter()
            .filter(|book| can_access_book(auth, &book.id))
            .filter_map(|book| {
                Some(SeriesEntry {
                    book_id: book.id.clone(),
                    series: series_key(book.metadata.series.as_deref()?)?,
                    position: series_number(book.metadata.series_position.as_deref()?)?,
                    asin: book.asin.clone(),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(WrappedSignals {
        ratings: ratings
            .into_iter()
            .map(|row| (row.book_id, (row.rating, row.rated_at_ms)))
            .collect(),
        clips,
        series,
        requests: requests
            .into_iter()
            .filter_map(|event| match event.detail {
                ListeningEventDetail::BookRequested { asin, .. } => Some((asin, event.at_ms)),
                _ => None,
            })
            .collect(),
    })
}

/// A series name as a key: case and spacing do not make a different series.
fn series_key(name: &str) -> Option<String> {
    let key = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!key.is_empty()).then_some(key)
}

/// The number in a series position such as "4", "3.5" or "Book 2".
fn series_number(position: &str) -> Option<f64> {
    let start = position.find(|c: char| c.is_ascii_digit())?;
    let digits: String = position[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits
        .trim_end_matches('.')
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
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

struct PullInput<'a, F: Fn(&str) -> String> {
    year: i32,
    /// Every work listened to this year, keyed by work.
    work_books: &'a HashMap<String, WrappedBook>,
    sessions: &'a [ReadingSession],
    completions: &'a [CompletionEvent],
    books: &'a HashMap<String, WrappedBookMeta>,
    work_key: &'a F,
    signals: &'a WrappedSignals,
}

/// One read of one work: the sittings since it was last finished, up to the
/// finish this year or, when there is none, the latest sitting.
struct Read<'a> {
    key: &'a str,
    days: u32,
    active_days: u32,
    heard_seconds: f64,
    /// The finish that closes this read, when it is a real one.
    finish: Option<&'a CompletionEvent>,
    /// Finished before, or finished again later in the year.
    revisited: bool,
    /// How far through the book the read got, 0..1, when the length is known.
    progress: Option<f64>,
    /// The book's length, or else what was heard.
    length_seconds: f64,
    /// Seconds heard on each day of the read, by days since the epoch.
    day_seconds: BTreeMap<i64, f64>,
    first_day: i64,
    last_day: i64,
}

/// Rank the year's books by pull, and find the quickest finish.
///
/// Pull is the pace of a read: hours heard per calendar day from its first
/// sitting to its finish, so a book binged over a week beats one played an
/// hour every third day, whatever their lengths. Short books are not
/// favored either: each read gets [`PULL_PRIOR_DAYS`] days at the
/// listener's typical pace added before dividing, so one big evening with a
/// short book does not outrank a long book that held them for a week.
/// Finishing, coming back to a finished book, saved clips and going straight
/// on to the sequel add a little. Ratings sort first: loved, then the rest,
/// then fine.
fn pull_books<F: Fn(&str) -> String>(
    input: PullInput<'_, F>,
) -> (Vec<WrappedPullBook>, Option<WrappedFastFinish>) {
    let PullInput {
        year,
        work_books,
        sessions,
        completions,
        books,
        work_key,
        signals,
    } = input;
    let mut sittings: HashMap<String, Vec<&ReadingSession>> = HashMap::new();
    for session in sessions.iter().filter(|row| {
        row.listened_seconds > 0.0 && year_of(&row.started_on).is_some_and(|y| y <= year)
    }) {
        let key = work_key(&session.book_id);
        if work_books.contains_key(&key) {
            sittings.entry(key).or_default().push(session);
        }
    }
    let mut finishes: HashMap<String, Vec<&CompletionEvent>> = HashMap::new();
    for completion in completions.iter() {
        let key = work_key(&completion.book_id);
        if work_books.contains_key(&key) {
            finishes.entry(key).or_default().push(completion);
        }
    }
    for rows in finishes.values_mut() {
        rows.sort_by_key(|row| row.finished_at_ms);
    }

    let mut reads: Vec<Read<'_>> = Vec::new();
    for (key, rows) in sittings.iter_mut() {
        rows.sort_by_key(|row| row.started_at_ms);
        let finished = finishes.get(key).map(Vec::as_slice).unwrap_or_default();
        let closing = finished.iter().find(|row| in_year(&row.finished_on, year));
        let end_ms = match closing {
            Some(row) => row.finished_at_ms,
            None => rows.last().map_or(0, |row| row.started_at_ms),
        };
        let since_ms = finished
            .iter()
            .filter(|row| row.finished_at_ms < end_ms)
            .map(|row| row.finished_at_ms)
            .max();
        let revisited = since_ms.is_some()
            || closing.is_some_and(|first| {
                finished.iter().any(|row| {
                    in_year(&row.finished_on, year) && row.finished_on != first.finished_on
                })
            });
        let run: Vec<&ReadingSession> = rows
            .iter()
            .copied()
            .filter(|row| {
                row.started_at_ms <= end_ms
                    && since_ms.is_none_or(|since| row.started_at_ms > since)
            })
            .collect();
        // A read with no sitting this year belongs to another year's story.
        if !run.iter().any(|row| in_year(&row.started_on, year)) {
            continue;
        }
        let heard_seconds = run
            .iter()
            .fold(0.0, |total, row| total + row.listened_seconds);
        // Seconds heard on each local day, a sitting past midnight counting
        // toward both days.
        let mut day_seconds: BTreeMap<i64, f64> = BTreeMap::new();
        for row in run.iter() {
            spread_over_days(&mut day_seconds, row);
        }
        let (Some((&first_index, _)), Some((&last_sitting_index, _))) =
            (day_seconds.first_key_value(), day_seconds.last_key_value())
        else {
            continue;
        };
        let last_index = closing
            .and_then(|row| ymd_to_days(&row.finished_on))
            .unwrap_or(last_sitting_index)
            .max(last_sitting_index);
        let span = last_index - first_index + 1;
        // The furthest point reached in any edition, against that edition's
        // length. Positions, not seconds heard, so a rewind adds nothing.
        let mut furthest: HashMap<&str, f64> = HashMap::new();
        for row in run.iter() {
            let reached = furthest.entry(row.book_id.as_str()).or_default();
            *reached = reached.max(row.end_position_seconds);
        }
        let progress = furthest
            .iter()
            .filter_map(|(book_id, reached)| {
                let length = books.get(*book_id)?.duration_seconds.filter(|d| *d > 0.0)?;
                Some((reached / length).min(1.0))
            })
            .max_by(f64::total_cmp);
        let length_seconds = work_books
            .get(key)
            .and_then(|book| books.get(&book.book_id))
            .and_then(|meta| meta.duration_seconds)
            .filter(|d| *d > 0.0)
            .unwrap_or(heard_seconds);
        // A finish marked by hand after a few chapters is not a finish.
        let finish = closing.copied().filter(|row| {
            matches!(row.source, CompletionSource::Reached) || progress.is_some_and(|p| p >= 0.9)
        });
        reads.push(Read {
            key: key.as_str(),
            days: span as u32,
            active_days: day_seconds.len() as u32,
            heard_seconds,
            finish,
            revisited,
            progress,
            length_seconds,
            day_seconds,
            first_day: first_index,
            last_day: last_index,
        });
    }

    let fastest_finish = reads
        .iter()
        .filter(|read| read.finish.is_some() && read.length_seconds >= MIN_FAST_FINISH_SECONDS)
        .max_by(|a, b| {
            let rate = |read: &Read<'_>| read.length_seconds / read.days as f64;
            rate(a)
                .total_cmp(&rate(b))
                .then_with(|| b.days.cmp(&a.days))
                .then_with(|| b.key.cmp(a.key))
        })
        .and_then(|read| {
            let book = work_books.get(read.key)?;
            let finish = read.finish?;
            Some(WrappedFastFinish {
                book_id: book.book_id.clone(),
                title: book.title.clone(),
                author: book.author.clone(),
                cover_art_url: book.cover_art_url.clone(),
                duration_seconds: read.length_seconds,
                days: read.days,
                finished_on: finish.finished_on.clone(),
            })
        });

    // Set aside: an unfinished book that lost most of the days it was going
    // alongside another book. Two finished books read side by side both stay.
    let set_aside: HashSet<&str> = reads
        .iter()
        .filter(|read| read.finish.is_none())
        .filter(|read| {
            // The strongest other book on each shared day, so a day counts
            // once however many books were going alongside.
            let mut theirs_by_day: BTreeMap<i64, f64> = BTreeMap::new();
            for other in reads.iter().filter(|other| other.key != read.key) {
                let (from, to) = (
                    read.first_day.max(other.first_day),
                    read.last_day.min(other.last_day),
                );
                if from > to {
                    continue;
                }
                for (day, seconds) in other.day_seconds.range(from..=to) {
                    let best = theirs_by_day.entry(*day).or_default();
                    *best = best.max(*seconds);
                }
                for (day, _) in read.day_seconds.range(from..=to) {
                    theirs_by_day.entry(*day).or_default();
                }
            }
            let (mut won, mut lost) = (0u32, 0u32);
            for (day, theirs) in theirs_by_day {
                let mine = read.day_seconds.get(&day).copied().unwrap_or(0.0);
                if mine > theirs {
                    won += 1;
                } else if theirs > mine {
                    lost += 1;
                }
            }
            won + lost >= SET_ASIDE_MIN_DAYS && lost > won
        })
        .map(|read| read.key)
        .collect();
    reads.retain(|read| {
        read.heard_seconds >= MIN_PULL_SECONDS
            && !set_aside.contains(read.key)
            && (read.finish.is_some() || read.progress.is_some_and(|p| p >= MIN_PULL_PROGRESS))
    });
    if reads.len() < MIN_PULL_BOOKS {
        return (Vec::new(), fastest_finish);
    }

    // Ratings and clips belong to the work, whichever edition they were
    // given in; the newest rating wins.
    let mut ratings: HashMap<String, (BookRating, u64)> = HashMap::new();
    for (book_id, (rating, at)) in signals.ratings.iter() {
        let entry = ratings.entry(work_key(book_id)).or_insert((*rating, *at));
        if *at > entry.1 {
            *entry = (*rating, *at);
        }
    }
    let mut clips: HashMap<String, u32> = HashMap::new();
    for (book_id, count) in signals.clips.iter() {
        *clips.entry(work_key(book_id)).or_default() += count;
    }
    let went_on = |read: &Read<'_>| -> bool {
        let Some(finish) = read.finish else {
            return false;
        };
        let Some((series, position)) = work_books
            .get(read.key)
            .and_then(|book| books.get(&book.book_id))
            .and_then(|meta| {
                Some((
                    series_key(meta.series.as_deref()?)?,
                    series_number(meta.series_position.as_deref()?)?,
                ))
            })
        else {
            return false;
        };
        let window = finish.finished_at_ms..=finish.finished_at_ms + SEQUEL_WINDOW_MS;
        let next: Vec<&SeriesEntry> = signals
            .series
            .iter()
            .filter(|entry| {
                entry.series == series
                    && entry.position > position
                    && entry.position <= position + 1.0
            })
            .collect();
        if next.is_empty() {
            return false;
        }
        let started = sessions.iter().any(|row| {
            window.contains(&row.started_at_ms)
                && next.iter().any(|entry| entry.book_id == row.book_id)
        });
        let requested = signals.requests.iter().any(|(asin, at)| {
            window.contains(at)
                && next.iter().any(|entry| {
                    entry
                        .asin
                        .as_deref()
                        .is_some_and(|known| known.eq_ignore_ascii_case(asin))
                })
        });
        started || requested
    };

    // The listener's typical pace across these reads, the prior every read
    // is pulled toward.
    let (all_heard, all_days) = reads.iter().fold((0.0, 0.0), |(heard, days), read| {
        (heard + read.heard_seconds, days + read.days as f64)
    });
    let typical_pace = all_heard / all_days.max(1.0);
    struct Scored<'r, 'a> {
        score: f64,
        read: &'r Read<'a>,
        rating: Option<BookRating>,
        clips: u32,
        sequel: bool,
    }
    let mut scored: Vec<Scored<'_, '_>> = reads
        .iter()
        .map(|read| {
            let pace = (read.heard_seconds + PULL_PRIOR_DAYS * typical_pace)
                / (read.days as f64 + PULL_PRIOR_DAYS);
            let rating = ratings.get(read.key).map(|(rating, _)| *rating);
            let clip_count = clips.get(read.key).copied().unwrap_or(0);
            let sequel = went_on(read);
            let mut score = pace;
            if read.finish.is_some() {
                score *= PULL_BONUS;
            }
            if read.revisited {
                score *= PULL_BONUS;
            }
            if rating == Some(BookRating::Liked) {
                score *= RATING_LIKED;
            }
            score *= CLIP_BONUS.powi((clip_count as i32).min(CLIPS_COUNTED));
            if sequel {
                score *= SEQUEL_BONUS;
            }
            Scored {
                score,
                read,
                rating,
                clips: clip_count,
                sequel,
            }
        })
        .collect();
    let tier = |rating: Option<BookRating>| match rating {
        Some(BookRating::Loved) => 2,
        Some(BookRating::Disliked) => 0,
        _ => 1,
    };
    scored.sort_by(|a, b| {
        tier(b.rating)
            .cmp(&tier(a.rating))
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.read.key.cmp(b.read.key))
    });
    let ranked = scored
        .into_iter()
        .take(PULL_LIMIT)
        .filter_map(|entry| {
            let read = entry.read;
            Some(WrappedPullBook {
                book: work_books.get(read.key)?.clone(),
                days: read.days,
                active_days: read.active_days,
                heard_seconds: read.heard_seconds,
                finished_on: read.finish.map(|row| row.finished_on.clone()),
                rating: entry.rating,
                clips: entry.clips,
                sequel: entry.sequel,
            })
        })
        .collect();
    (ranked, fastest_finish)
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

/// Spread a sitting's audio across the local days its wall-clock span
/// touched, by days since the epoch, anchored on the day it was recorded as
/// starting.
fn spread_over_days(days: &mut BTreeMap<i64, f64>, session: &ReadingSession) {
    let Some(first) = ymd_to_days(&session.started_on) else {
        return;
    };
    let offset = session.tz_offset_minutes * 60;
    let start = (session.started_at_ms / 1_000) as i64 + offset;
    let end = (session.ended_at_ms / 1_000) as i64 + offset;
    let span = end - start;
    let start_day = start.div_euclid(86_400);
    if span <= 0 || span > MAX_SPREAD_SECONDS || end.div_euclid(86_400) == start_day {
        *days.entry(first).or_default() += session.listened_seconds;
        return;
    }
    let mut cursor = start;
    while cursor < end {
        let day = cursor.div_euclid(86_400);
        let slice_end = ((day + 1) * 86_400).min(end);
        *days.entry(first + day - start_day).or_default() +=
            session.listened_seconds * (slice_end - cursor) as f64 / span as f64;
        cursor = slice_end;
    }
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
        signals,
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
    let work_books: HashMap<String, WrappedBook> = by_work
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
            .map(|book| (key, book))
        })
        .collect();
    let (pull_books, fastest_finish) = pull_books(PullInput {
        year,
        work_books: &work_books,
        sessions,
        completions,
        books,
        work_key: &work_key,
        signals,
    });
    let mut top_books: Vec<WrappedBook> = work_books.into_values().collect();
    top_books.sort_by(|a, b| {
        b.seconds
            .total_cmp(&a.seconds)
            .then_with(|| a.title.cmp(&b.title))
    });
    top_books.truncate(TOP_LIMIT);

    let speed =
        (speed_audio >= MIN_SPEED_SAMPLE_SECONDS && speed_wall > 0.0).then_some(WrappedSpeed {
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
        pull_books,
        fastest_finish,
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
            series: None,
            series_position: None,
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
        build_with(
            days,
            sessions,
            completions,
            books,
            work_ids,
            &WrappedSignals::default(),
        )
    }

    fn build_with(
        days: &BTreeMap<String, f64>,
        sessions: &[ReadingSession],
        completions: &[CompletionEvent],
        books: &HashMap<String, WrappedBookMeta>,
        work_ids: &HashMap<String, String>,
        signals: &WrappedSignals,
    ) -> WrappedSummary {
        build_wrapped(WrappedInput {
            year: 2026,
            available_years: history_years(days, sessions, completions),
            days,
            sessions,
            completions,
            books,
            work_ids,
            signals,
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

    const DAY_MS: u64 = 86_400_000;

    /// A sitting that reaches `to_minutes` into the book.
    fn sitting(book: &str, day: u64, minutes: f64, to_minutes: f64) -> ReadingSession {
        let mut row = session(
            &format!("{book}-{day}-{to_minutes}"),
            book,
            MARCH_2_MS + day * DAY_MS + 20 * HOUR_MS,
            minutes,
            None,
        );
        row.start_position_seconds = (to_minutes - minutes) * 60.0;
        row.end_position_seconds = to_minutes * 60.0;
        row
    }

    /// `days_apart` days between sittings of `minutes`, from `first_day`,
    /// straight through a book of `hours`, finished on the last sitting's day.
    fn read_through(
        book: &str,
        first_day: u64,
        hours: f64,
        minutes: f64,
        days_apart: u64,
    ) -> (Vec<ReadingSession>, CompletionEvent) {
        let count = ((hours * 60.0) / minutes).ceil() as u64;
        let rows: Vec<ReadingSession> = (0..count)
            .map(|index| {
                let to = ((index + 1) as f64 * minutes).min(hours * 60.0);
                sitting(book, first_day + index * days_apart, minutes, to)
            })
            .collect();
        let last_day = first_day + (count - 1) * days_apart;
        let at_ms = MARCH_2_MS + last_day * DAY_MS + 23 * HOUR_MS;
        let done = completion(
            &format!("done-{book}"),
            book,
            &days_to_ymd((at_ms / DAY_MS) as i64),
            at_ms,
            book,
        );
        (rows, done)
    }

    fn pull_library(lengths: &[(&str, f64)]) -> HashMap<String, WrappedBookMeta> {
        lengths
            .iter()
            .map(|(id, hours)| {
                let mut row = meta(id, "Ann", "Nora", &["Fantasy"]);
                row.duration_seconds = Some(hours * 3600.0);
                (id.to_string(), row)
            })
            .collect()
    }

    fn pull_order(
        reads: Vec<(Vec<ReadingSession>, CompletionEvent)>,
        books: &HashMap<String, WrappedBookMeta>,
    ) -> WrappedSummary {
        let mut sessions = Vec::new();
        let mut completions = Vec::new();
        for (rows, done) in reads {
            sessions.extend(rows);
            completions.push(done);
        }
        build(
            &BTreeMap::new(),
            &sessions,
            &completions,
            books,
            &HashMap::new(),
        )
    }

    fn pull_order_with(
        reads: Vec<(Vec<ReadingSession>, CompletionEvent)>,
        books: &HashMap<String, WrappedBookMeta>,
        signals: &WrappedSignals,
    ) -> WrappedSummary {
        let mut sessions = Vec::new();
        let mut completions = Vec::new();
        for (rows, done) in reads {
            sessions.extend(rows);
            completions.push(done);
        }
        build_with(
            &BTreeMap::new(),
            &sessions,
            &completions,
            books,
            &HashMap::new(),
            signals,
        )
    }

    /// The sittings of one read and the finish that closes it.
    type Reading = (Vec<ReadingSession>, CompletionEvent);

    /// Three finished books with clearly different pace: "fast" binged,
    /// "mid" steady, "slow" an hour every third day.
    fn three_paces() -> (Vec<Reading>, HashMap<String, WrappedBookMeta>) {
        let books = pull_library(&[("fast", 8.0), ("mid", 8.0), ("slow", 8.0)]);
        let reads = vec![
            read_through("fast", 0, 8.0, 240.0, 1),
            read_through("mid", 10, 8.0, 120.0, 1),
            read_through("slow", 20, 8.0, 60.0, 3),
        ];
        (reads, books)
    }

    fn pull_ids(summary: &WrappedSummary) -> Vec<&str> {
        summary
            .pull_books
            .iter()
            .map(|row| row.book.book_id.as_str())
            .collect()
    }

    #[test]
    fn a_long_book_does_not_win_on_length_alone() {
        let books = pull_library(&[("long", 40.0), ("short", 8.0), ("mid", 12.0)]);
        // The long book takes the most hours but is played an hour every
        // third day; the short one is binged in two evenings.
        let summary = pull_order(
            vec![
                read_through("long", 0, 40.0, 60.0, 3),
                read_through("short", 10, 8.0, 240.0, 1),
                read_through("mid", 20, 12.0, 90.0, 2),
            ],
            &books,
        );
        assert_eq!(summary.top_books[0].book_id, "long");
        assert_eq!(pull_ids(&summary), vec!["short", "mid", "long"]);
        let short = &summary.pull_books[0];
        assert_eq!(short.days, 2);
        assert_eq!(short.active_days, 2);
        assert_eq!(short.heard_seconds, 8.0 * 3600.0);
        assert!(short.finished_on.is_some());
    }

    #[test]
    fn a_short_book_does_not_win_on_length_alone() {
        let books = pull_library(&[("long", 40.0), ("short", 3.0), ("mid", 12.0)]);
        // The long book is binged four hours a night; the short one is a
        // half hour now and then.
        let summary = pull_order(
            vec![
                read_through("long", 0, 40.0, 240.0, 1),
                read_through("short", 20, 3.0, 30.0, 4),
                read_through("mid", 50, 12.0, 90.0, 2),
            ],
            &books,
        );
        assert_eq!(pull_ids(&summary), vec!["long", "mid", "short"]);
        let fastest = summary.fastest_finish.expect("a finish");
        assert_eq!(fastest.book_id, "long");
        assert_eq!(fastest.days, 10);
        assert_eq!(fastest.duration_seconds, 40.0 * 3600.0);
    }

    #[test]
    fn pull_needs_enough_books_and_positive_sittings_in_the_selected_year() {
        let books = pull_library(&[("a", 2.0), ("b", 2.0), ("c", 2.0)]);
        let work_ids = HashMap::new();
        let mut sessions = vec![
            session("1", "a", MARCH_2_MS, 60.0, None),
            session("2", "b", MARCH_2_MS, 60.0, None),
            session("3", "c", MARCH_2_MS, 0.0, None),
            session("4", "c", MARCH_2_MS - 365 * 24 * HOUR_MS, 60.0, None),
        ];
        assert!(!could_rank_books(&books, &work_ids, &sessions, 2026));
        sessions.push(session("5", "a", MARCH_2_MS, 60.0, None));
        assert!(!could_rank_books(&books, &work_ids, &sessions, 2026));
        sessions.push(session("6", "c", MARCH_2_MS, 60.0, None));
        let two = pull_library(&[("a", 2.0), ("b", 2.0)]);
        assert!(!could_rank_books(&two, &work_ids, &sessions, 2026));
        assert!(could_rank_books(&books, &work_ids, &sessions, 2026));
    }

    #[test]
    fn pull_counts_only_distinct_works_with_metadata() {
        let mut books = library();
        let work_ids = HashMap::from([("a2".into(), "a".into())]);
        let mut sessions = ["a", "a2", "b", "c"].map(|id| session(id, id, MARCH_2_MS, 60.0, None));
        for row in &mut sessions {
            row.work_id = Some("old-link".into());
        }
        // Only a and b. The raw ID a doubles as the work key of a2.
        assert!(!could_rank_books(&books, &work_ids, &sessions, 2026));
        books.insert("c".into(), WrappedBookMeta::default());
        assert!(could_rank_books(&books, &work_ids, &sessions, 2026));
    }

    #[test]
    fn a_long_history_still_needs_three_sittings_in_the_selected_year() {
        let books = library();
        let work_ids = HashMap::new();
        let earlier = MARCH_2_MS - 365 * 24 * HOUR_MS;
        let mut sessions: Vec<_> = (0..200)
            .map(|i| session(&i.to_string(), "a", earlier, 10.0, None))
            .collect();
        sessions.push(session("b", "b", MARCH_2_MS, 10.0, None));
        sessions.push(session("c", "c", MARCH_2_MS, 10.0, None));
        assert!(!could_rank_books(&books, &work_ids, &sessions, 2026));
        sessions.push(session("d", "a", MARCH_2_MS, 10.0, None));
        assert!(could_rank_books(&books, &work_ids, &sessions, 2026));
    }

    #[test]
    fn a_sequel_needs_a_local_finish_and_an_edition_with_both_series_fields() {
        // Midnight UTC on January 1 was still December 31 for this listener.
        let mut finish = completion("1", "a", "2025-12-31", 1_767_225_600_000, "Alpha");
        finish.tz_offset_minutes = -60;
        finish.source = CompletionSource::Marked;
        let completions = [finish];
        let mut books = library();
        books.get_mut("a").unwrap().series = Some("Saga".into());
        books.get_mut("a2").unwrap().series_position = Some("1".into());
        assert!(!could_score_sequel(&books, &completions, 2025));

        // The other edition can represent the work in the ranking.
        books.get_mut("a2").unwrap().series = Some("Saga".into());
        assert!(!could_score_sequel(&books, &[], 2025));
        assert!(!could_score_sequel(&books, &completions, 2026));
        assert!(could_score_sequel(&books, &completions, 2025));
    }

    #[test]
    fn fewer_than_three_qualifying_books_rank_nothing() {
        let books = pull_library(&[("a", 8.0), ("b", 8.0), ("c", 8.0)]);
        let (mut started, _) = read_through("c", 30, 8.0, 60.0, 1);
        // Two chapters of the third book: neither finished nor halfway.
        started.truncate(2);
        let mut sessions = started;
        let mut completions = Vec::new();
        for (rows, done) in [
            read_through("a", 0, 8.0, 120.0, 1),
            read_through("b", 10, 8.0, 120.0, 1),
        ] {
            sessions.extend(rows);
            completions.push(done);
        }
        let summary = build(
            &BTreeMap::new(),
            &sessions,
            &completions,
            &books,
            &HashMap::new(),
        );
        assert!(summary.pull_books.is_empty());
        assert_eq!(summary.top_books.len(), 3);
    }

    #[test]
    fn a_read_started_last_year_counts_its_december_days() {
        let books = pull_library(&[("a", 8.0), ("b", 8.0), ("c", 8.0)]);
        // 2025-12-01 to 2026-01-02: an hour on six days over a month.
        let december_ms = MARCH_2_MS - 91 * DAY_MS;
        let mut early: Vec<ReadingSession> = (0..6u64)
            .map(|index| {
                let mut row = sitting("a", 0, 60.0, (index + 1) as f64 * 60.0);
                let start = december_ms + index * 6 * DAY_MS + 20 * HOUR_MS;
                row.started_at_ms = start;
                row.ended_at_ms = start + HOUR_MS;
                row.started_on = days_to_ymd((start / DAY_MS) as i64);
                row
            })
            .collect();
        let mut last = sitting("a", 0, 120.0, 480.0);
        let start = december_ms + 32 * DAY_MS + 20 * HOUR_MS;
        last.started_at_ms = start;
        last.ended_at_ms = start + 2 * HOUR_MS;
        last.started_on = days_to_ymd((start / DAY_MS) as i64);
        early.push(last);
        let done = completion("done-a", "a", "2026-01-02", start + 3 * HOUR_MS, "a");
        assert_eq!(early[0].started_on, "2025-12-01");
        let summary = pull_order(
            vec![
                (early, done),
                read_through("b", 10, 8.0, 120.0, 1),
                read_through("c", 20, 8.0, 240.0, 1),
            ],
            &books,
        );
        let a = summary
            .pull_books
            .iter()
            .find(|row| row.book.book_id == "a")
            .expect("ranked");
        assert_eq!(a.days, 33);
        assert_eq!(a.active_days, 7);
        assert_eq!(a.heard_seconds, 8.0 * 3600.0);
        assert_eq!(pull_ids(&summary).last(), Some(&"a"));
    }

    #[test]
    fn a_finish_marked_after_a_few_chapters_is_not_a_finish() {
        let books = pull_library(&[("a", 10.0), ("b", 8.0), ("c", 8.0)]);
        let (mut rows, mut done) = read_through("a", 0, 10.0, 60.0, 1);
        rows.truncate(2);
        done.source = CompletionSource::Marked;
        done.finished_on = "2026-03-03".into();
        done.finished_at_ms = MARCH_2_MS + DAY_MS + 23 * HOUR_MS;
        let summary = pull_order(
            vec![
                (rows, done),
                read_through("b", 10, 8.0, 120.0, 1),
                read_through("c", 20, 8.0, 240.0, 1),
            ],
            &books,
        );
        // Two hours of a ten-hour book, marked finished: not ranked.
        assert!(summary.pull_books.is_empty());
        assert_ne!(
            summary.fastest_finish.map(|row| row.book_id),
            Some("a".into())
        );
    }

    #[test]
    fn a_book_without_a_length_needs_a_finish_to_rank() {
        let mut books = pull_library(&[("a", 8.0), ("b", 8.0), ("c", 8.0)]);
        books.get_mut("c").unwrap().duration_seconds = None;
        let (rows, _) = read_through("c", 30, 8.0, 120.0, 1);
        let mut sessions = rows;
        let mut completions = Vec::new();
        for (rows, done) in [
            read_through("a", 0, 8.0, 120.0, 1),
            read_through("b", 10, 8.0, 120.0, 1),
        ] {
            sessions.extend(rows);
            completions.push(done);
        }
        let summary = build(
            &BTreeMap::new(),
            &sessions,
            &completions,
            &books,
            &HashMap::new(),
        );
        assert!(summary.pull_books.is_empty());
    }

    #[test]
    fn one_big_evening_with_a_short_book_does_not_beat_a_week_long_binge() {
        let books = pull_library(&[("evening", 4.0), ("week", 18.0), ("c", 12.0), ("d", 10.0)]);
        let summary = pull_order(
            vec![
                read_through("evening", 0, 4.0, 240.0, 1),
                read_through("week", 10, 18.0, 135.0, 1),
                read_through("c", 30, 12.0, 60.0, 2),
                read_through("d", 60, 10.0, 90.0, 1),
            ],
            &books,
        );
        assert_eq!(pull_ids(&summary), vec!["week", "evening", "d", "c"]);
        // The evening still has its own moment: the quickest finish.
        let fastest = summary.fastest_finish.expect("a finish");
        assert_eq!(fastest.book_id, "evening");
        assert_eq!(fastest.days, 1);
    }

    #[test]
    fn with_no_ratings_clips_or_requests_the_order_is_pace_alone() {
        let (reads, books) = three_paces();
        let summary = pull_order_with(reads, &books, &WrappedSignals::default());
        assert_eq!(pull_ids(&summary), vec!["fast", "mid", "slow"]);
        assert!(
            summary
                .pull_books
                .iter()
                .all(|row| row.rating.is_none() && row.clips == 0 && !row.sequel)
        );
    }

    #[test]
    fn a_loved_book_rises_and_a_fine_one_sinks() {
        let (reads, books) = three_paces();
        let signals = WrappedSignals {
            ratings: HashMap::from([
                ("slow".to_string(), (BookRating::Loved, 1)),
                ("fast".to_string(), (BookRating::Disliked, 1)),
            ]),
            ..WrappedSignals::default()
        };
        let summary = pull_order_with(reads, &books, &signals);
        assert_eq!(pull_ids(&summary), vec!["slow", "mid", "fast"]);
        assert_eq!(summary.pull_books[0].rating, Some(BookRating::Loved));
    }

    #[test]
    fn saved_clips_lift_a_book() {
        let (reads, books) = three_paces();
        let signals = WrappedSignals {
            clips: HashMap::from([("mid".to_string(), 3)]),
            ..WrappedSignals::default()
        };
        let summary = pull_order_with(reads, &books, &signals);
        assert_eq!(pull_ids(&summary), vec!["mid", "fast", "slow"]);
        assert_eq!(summary.pull_books[0].clips, 3);
    }

    #[test]
    fn going_straight_on_to_the_next_book_in_the_series_lifts_the_first() {
        let mut books = pull_library(&[("one", 8.0), ("two", 8.0), ("c", 8.0), ("d", 8.0)]);
        for (id, position) in [("one", "1"), ("two", "Book 2")] {
            let row = books.get_mut(id).unwrap();
            row.series = Some("The  Saga".into());
            row.series_position = Some(position.into());
        }
        // "one" and "c" have the same pace; "one" is followed by "two" the
        // next day, which is itself still going.
        let (mut two, _) = read_through("two", 2, 8.0, 60.0, 1);
        two.truncate(5);
        let mut reads = vec![
            read_through("one", 0, 8.0, 240.0, 1),
            read_through("c", 30, 8.0, 240.0, 1),
            read_through("d", 60, 8.0, 120.0, 1),
        ];
        reads[0].0.extend(two.into_iter().map(|mut row| {
            row.book_id = "two".into();
            row
        }));
        let series = vec![
            SeriesEntry {
                book_id: "one".into(),
                series: "the saga".into(),
                position: 1.0,
                asin: None,
            },
            SeriesEntry {
                book_id: "two".into(),
                series: "the saga".into(),
                position: 2.0,
                asin: Some("B2".into()),
            },
        ];
        let signals = WrappedSignals {
            series: series.clone(),
            ..WrappedSignals::default()
        };
        let summary = pull_order_with(reads.clone(), &books, &signals);
        let one = summary
            .pull_books
            .iter()
            .find(|row| row.book.book_id == "one")
            .unwrap();
        assert!(one.sequel);
        assert_eq!(pull_ids(&summary)[0], "one");

        // Asking for the next book counts the same as starting it.
        reads[0].0.retain(|row| row.book_id == "one");
        let finished_ms = reads[0].1.finished_at_ms;
        let signals = WrappedSignals {
            series,
            requests: vec![("b2".into(), finished_ms + 3_600_000)],
            ..WrappedSignals::default()
        };
        let summary = pull_order_with(reads, &books, &signals);
        assert!(
            summary
                .pull_books
                .iter()
                .any(|row| row.book.book_id == "one" && row.sequel)
        );
    }

    #[test]
    fn an_unfinished_book_pushed_aside_by_others_is_left_out_but_side_by_side_finishes_stay() {
        let books = pull_library(&[("a", 8.0), ("b", 8.0), ("c", 8.0), ("aside", 8.0)]);
        // "a" and "b" finished together, alternating days; "aside" got ten
        // minutes on the days "c" got hours, until it was dropped halfway.
        let mut a = read_through("a", 0, 8.0, 120.0, 2);
        let b = read_through("b", 1, 8.0, 120.0, 2);
        a.0.extend(b.0.clone());
        let c = read_through("c", 20, 8.0, 120.0, 1);
        let aside: Vec<ReadingSession> = (0..4u64)
            .map(|index| sitting("aside", 20 + index, 60.0, 60.0 * (index + 1) as f64))
            .collect();
        let mut sessions = a.0;
        sessions.extend(c.0);
        sessions.extend(aside);
        let completions = vec![a.1, b.1, c.1];
        let summary = build(
            &BTreeMap::new(),
            &sessions,
            &completions,
            &books,
            &HashMap::new(),
        );
        let ids = pull_ids(&summary);
        assert!(ids.contains(&"a") && ids.contains(&"b") && ids.contains(&"c"));
        assert!(!ids.contains(&"aside"));
    }

    #[test]
    fn one_day_lost_to_several_books_counts_once() {
        let books = pull_library(&[("a", 2.0), ("b", 2.0), ("c", 2.0), ("x", 2.0)]);
        // "x" had its own day, then lost one evening to three books at once.
        let mut sessions = vec![sitting("x", 5, 60.0, 60.0), sitting("x", 10, 10.0, 70.0)];
        let mut completions = Vec::new();
        for book in ["a", "b", "c"] {
            let (rows, done) = read_through(book, 10, 2.0, 120.0, 1);
            sessions.extend(rows);
            completions.push(done);
        }
        let summary = build(
            &BTreeMap::new(),
            &sessions,
            &completions,
            &books,
            &HashMap::new(),
        );
        assert!(pull_ids(&summary).contains(&"x"));
    }

    #[test]
    fn a_sitting_past_midnight_counts_toward_both_days() {
        // 11 pm to 1 am local, five hours behind UTC.
        let mut row = session("late", "a", MARCH_2_MS + 4 * HOUR_MS, 120.0, None);
        row.tz_offset_minutes = -300;
        row.started_on = "2026-03-01".into();
        let mut days = BTreeMap::new();
        spread_over_days(&mut days, &row);
        let first = ymd_to_days("2026-03-01").unwrap();
        assert_eq!(
            days,
            BTreeMap::from([(first, 3_600.0), (first + 1, 3_600.0)])
        );
    }

    #[test]
    fn series_positions_read_as_numbers() {
        assert_eq!(series_number("4"), Some(4.0));
        assert_eq!(series_number("3.5"), Some(3.5));
        assert_eq!(series_number("Book 2"), Some(2.0));
        assert_eq!(series_number("2."), Some(2.0));
        assert_eq!(series_number("Prequel"), None);
        assert_eq!(series_key("  The   Saga "), Some("the saga".into()));
        assert_eq!(series_key("  "), None);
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

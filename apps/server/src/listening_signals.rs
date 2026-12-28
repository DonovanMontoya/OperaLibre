//! What a listener thought of a book, and the moments around their listening
//! that the reading log cannot see.
//!
//! * A rating is the listener saying how a finished book was: a heart, a
//!   thumbs up or a thumbs down. It is the only signal here that is an opinion
//!   rather than behavior, so the year in review trusts it above the rest.
//!   Listeners who share their reading see each other's ratings too.
//! * Listening events are small facts the player reports as they happen: a
//!   sleep timer set again to keep going, a jump forward past part of the
//!   book, why playback stopped. The server adds its own: a book sent as a
//!   gift, a book requested. They are recorded now so later features can be
//!   tuned on real history; the year in review does not score them yet.
//!
//! Both live in their own tables rather than the reading-history document, so
//! an older build that rewrites that document cannot drop them.

use crate::*;
use rusqlite::{OptionalExtension, params};

/// Events kept per listener. Past this the oldest are dropped, so a client
/// stuck in a loop cannot grow the database without bound.
const EVENTS_PER_USER_MAX: i64 = 100_000;

/// How many of the oldest events go when the cap is reached.
const EVENTS_PRUNE_BATCH: i64 = 1_000;

/// The longest sleep timer worth believing: a day.
const SLEEP_TIMER_MAX_MINUTES: f64 = 24.0 * 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BookRating {
    Loved,
    Liked,
    /// Thumbs down. Stored and sent as "fine", the word 0.5.8 used for its
    /// lowest answer, so older apps and servers keep reading and writing it.
    #[serde(rename = "fine")]
    Disliked,
}

impl BookRating {
    fn as_str(self) -> &'static str {
        match self {
            Self::Loved => "loved",
            Self::Liked => "liked",
            Self::Disliked => "fine",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "loved" => Some(Self::Loved),
            "liked" => Some(Self::Liked),
            "fine" => Some(Self::Disliked),
            _ => None,
        }
    }
}

/// A listener's rating of one edition, with the work it belonged to when
/// rated, so another edition of the same work carries the opinion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StoredRating {
    pub(crate) user_id: String,
    pub(crate) book_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) work_id: Option<String>,
    pub(crate) rating: BookRating,
    pub(crate) rated_at_ms: u64,
}

/// Where a jump forward came from. The skip button and a drag on the
/// scrubber say different things from tapping a chapter in the contents or a
/// sentence in the read-along text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SkipSource {
    Button,
    Scrub,
    Chapter,
    ReadAlong,
    Other,
}

/// Why a stretch of playback ended, as far as the player can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SessionEndReason {
    /// The listener pressed pause in the app.
    Paused,
    /// The sleep timer ran out, or its end-of-chapter stop came.
    SleepTimer,
    /// The last track played to its end.
    BookEnd,
    /// The page or app closed while the book was playing.
    Closed,
    /// Playback stopped from somewhere the app cannot attribute, such as a
    /// headphone button or the lock screen.
    Unknown,
}

/// One listening event, as stored. The tag is the `kind` column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ListeningEventDetail {
    /// A sleep timer armed again while one was running or had just stopped
    /// playback: "one more chapter".
    #[serde(rename_all = "camelCase")]
    SleepTimerExtended { minutes: f64 },
    /// A jump forward in the book, in whole-book seconds.
    #[serde(rename_all = "camelCase")]
    SkipForward {
        from_seconds: f64,
        to_seconds: f64,
        source: SkipSource,
    },
    #[serde(rename_all = "camelCase")]
    SessionEnded { reason: SessionEndReason },
    /// The listener sent this book to someone.
    GiftSent,
    /// The listener asked for a book to be added. It is not in the library
    /// yet, so it is named by its Audible id and title.
    #[serde(rename_all = "camelCase")]
    BookRequested { asin: String, title: String },
}

impl ListeningEventDetail {
    fn kind(&self) -> &'static str {
        match self {
            Self::SleepTimerExtended { .. } => "sleepTimerExtended",
            Self::SkipForward { .. } => "skipForward",
            Self::SessionEnded { .. } => "sessionEnded",
            Self::GiftSent => "giftSent",
            Self::BookRequested { .. } => "bookRequested",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StoredListeningEvent {
    pub(crate) user_id: String,
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) book_id: Option<String>,
    pub(crate) at_ms: u64,
    pub(crate) tz_offset_minutes: i64,
    pub(crate) detail: ListeningEventDetail,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RatingBody {
    pub(crate) rating: Option<BookRating>,
}

/// The events a client may report. Gifts and requests are recorded by the
/// server where they happen, never on a client's word.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ClientListeningEvent {
    #[serde(rename_all = "camelCase")]
    SleepTimerExtended { minutes: f64 },
    #[serde(rename_all = "camelCase")]
    SkipForward {
        from_seconds: f64,
        to_seconds: f64,
        source: SkipSource,
    },
    #[serde(rename_all = "camelCase")]
    SessionEnded { reason: SessionEndReason },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListeningEventBody {
    pub(crate) book_id: String,
    pub(crate) tz_offset_minutes: Option<i32>,
    #[serde(flatten)]
    pub(crate) event: ClientListeningEvent,
}

/// Checks a client's event against the book it names and turns it into what
/// is stored. `None` means the numbers cannot be right.
fn validated_client_event(
    event: ClientListeningEvent,
    book_duration_seconds: Option<f64>,
) -> Option<ListeningEventDetail> {
    match event {
        ClientListeningEvent::SleepTimerExtended { minutes } => {
            (minutes.is_finite() && minutes > 0.0 && minutes <= SLEEP_TIMER_MAX_MINUTES)
                .then_some(ListeningEventDetail::SleepTimerExtended { minutes })
        }
        ClientListeningEvent::SkipForward {
            from_seconds,
            to_seconds,
            source,
        } => {
            let ceiling = book_duration_seconds.map_or(f64::INFINITY, |duration| duration + 60.0);
            let plausible = from_seconds.is_finite()
                && to_seconds.is_finite()
                && from_seconds >= 0.0
                && to_seconds > from_seconds
                && to_seconds <= ceiling;
            plausible.then_some(ListeningEventDetail::SkipForward {
                from_seconds,
                to_seconds,
                source,
            })
        }
        ClientListeningEvent::SessionEnded { reason } => {
            Some(ListeningEventDetail::SessionEnded { reason })
        }
    }
}

pub(crate) async fn get_book_rating(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Json<RatingBody>, ApiError> {
    require_book_access(&auth, &book_id)?;
    state.library.read().await.book(&book_id)?;
    let user_id = auth.id.clone();
    let rating = state
        .database
        .read(move |connection| {
            connection
                .query_row(
                    "SELECT rating FROM book_ratings WHERE user_id = ?1 AND book_id = ?2",
                    params![user_id, book_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
        })
        .await?
        .and_then(|value| BookRating::parse(&value));
    Ok(Json(RatingBody { rating }))
}

pub(crate) async fn put_book_rating(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    Json(body): Json<RatingBody>,
) -> Result<Json<RatingBody>, ApiError> {
    require_book_access(&auth, &book_id)?;
    state.library.read().await.book(&book_id)?;
    let work_id = state
        .works
        .read()
        .await
        .work_for_book(&book_id)
        .map(|work| work.id.clone());
    let user_id = auth.id.clone();
    let rating = body.rating;
    let now_ms = unix_now_millis();
    state
        .database
        .call_for_listener(&auth.id, move |connection| {
            match rating {
                Some(rating) => connection.execute(
                    "INSERT INTO book_ratings (user_id, book_id, work_id, rating, rated_at)
                     SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM users WHERE id = ?1)
                     ON CONFLICT (user_id, book_id) DO UPDATE SET
                        work_id = excluded.work_id,
                        rating = excluded.rating,
                        rated_at = excluded.rated_at",
                    params![user_id, book_id, work_id, rating.as_str(), now_ms as i64],
                )?,
                None => connection.execute(
                    "DELETE FROM book_ratings WHERE user_id = ?1 AND book_id = ?2",
                    params![user_id, book_id],
                )?,
            };
            Ok(())
        })
        .await?;
    Ok(Json(RatingBody { rating }))
}

pub(crate) async fn post_listening_event(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(body): Json<ListeningEventBody>,
) -> Result<StatusCode, ApiError> {
    require_book_access(&auth, &body.book_id)?;
    let duration = state
        .library
        .read()
        .await
        .book(&body.book_id)?
        .duration_seconds;
    let detail = validated_client_event(body.event, duration)
        .ok_or_else(|| ApiError::bad_request("This listening event does not add up."))?;
    record_listening_event(
        &state,
        &auth.id,
        Some(body.book_id),
        sanitized_tz_offset_minutes(body.tz_offset_minutes),
        detail,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Appends one event for a listener, pruning their oldest past the cap.
pub(crate) async fn record_listening_event(
    state: &AppState,
    user_id: &str,
    book_id: Option<String>,
    tz_offset_minutes: i64,
    detail: ListeningEventDetail,
) -> Result<(), ApiError> {
    let user_id = user_id.to_string();
    let id = generate_session_token();
    let kind = detail.kind();
    let payload = serde_json::to_string(&detail)
        .map_err(|error| ApiError::internal(format!("Listening event encode failed: {error}")))?;
    let now_ms = unix_now_millis() as i64;
    state
        .database
        .call(move |connection| {
            let transaction = connection.transaction()?;
            let written = transaction.execute(
                "INSERT INTO listening_events
                    (user_id, id, kind, book_id, at_ms, tz_offset_minutes, detail)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE EXISTS (SELECT 1 FROM users WHERE id = ?1)",
                params![
                    user_id,
                    id,
                    kind,
                    book_id,
                    now_ms,
                    tz_offset_minutes,
                    payload
                ],
            )?;
            if written > 0 {
                // Stops at the first event past the cap instead of counting them all.
                let over_cap = transaction
                    .query_row(
                        "SELECT 1 FROM listening_events WHERE user_id = ?1
                         ORDER BY at_ms LIMIT 1 OFFSET ?2",
                        params![user_id, EVENTS_PER_USER_MAX],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                if over_cap {
                    transaction.execute(
                        "DELETE FROM listening_events WHERE rowid IN (
                            SELECT rowid FROM listening_events WHERE user_id = ?1
                            ORDER BY at_ms LIMIT ?2)",
                        params![user_id, EVENTS_PRUNE_BATCH],
                    )?;
                }
            }
            transaction.commit()
        })
        .await
}

/// Records an event the server observed itself. A failure is logged rather
/// than returned: the gift or request it describes already happened.
pub(crate) async fn note_listening_event(
    state: &AppState,
    user_id: &str,
    book_id: Option<String>,
    detail: ListeningEventDetail,
) {
    if let Err(error) = record_listening_event(state, user_id, book_id, 0, detail).await {
        tracing::warn!("failed to record a listening event: {}", error.message);
    }
}

pub(crate) fn read_ratings(
    connection: &rusqlite::Connection,
    user_id: Option<&str>,
) -> rusqlite::Result<Vec<StoredRating>> {
    // Separate statements, so one user's read can use the primary key.
    let mut statement = connection.prepare_cached(match user_id {
        Some(_) => {
            "SELECT user_id, book_id, work_id, rating, rated_at FROM book_ratings
             WHERE user_id = ?1 ORDER BY book_id"
        }
        None => {
            "SELECT user_id, book_id, work_id, rating, rated_at FROM book_ratings
             ORDER BY user_id, book_id"
        }
    })?;
    let rows = statement.query_map(rusqlite::params_from_iter(user_id), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    let mut ratings = Vec::new();
    for row in rows {
        let (user_id, book_id, work_id, rating, rated_at) = row?;
        // A rating word this build does not know is skipped, not an error.
        if let Some(rating) = BookRating::parse(&rating) {
            ratings.push(StoredRating {
                user_id,
                book_id,
                work_id,
                rating,
                rated_at_ms: rated_at.max(0) as u64,
            });
        }
    }
    Ok(ratings)
}

/// Other listeners' ratings, for the "Also read by" list on a book. Only the
/// listeners the viewer already shares reading with are loaded, so turning
/// sharing off hides ratings along with progress.
#[derive(Debug, Default)]
pub(crate) struct SharedRatings {
    by_book: HashMap<(String, String), BookRating>,
    /// The newest fallback rating for each (listener, work).
    by_work: HashMap<(String, String), (BookRating, u64)>,
    work_by_book: HashMap<String, String>,
}

impl SharedRatings {
    /// `work_by_book` maps books to their works, so a rating given to another
    /// edition carries over, as it does in the year in review.
    pub(crate) fn new(rows: Vec<StoredRating>, work_by_book: HashMap<String, String>) -> Self {
        let mut ratings = Self {
            work_by_book,
            ..Self::default()
        };
        for row in rows {
            // The book's work now, else the one it belonged to when rated.
            if let Some(work_id) = ratings
                .work_by_book
                .get(&row.book_id)
                .or(row.work_id.as_ref())
            {
                Self::record_work_rating(&mut ratings.by_work, &row, work_id);
            }
            ratings
                .by_book
                .insert((row.user_id, row.book_id), row.rating);
        }
        ratings
    }

    /// Build only the indexes `for_reader` can use for this edition.
    pub(crate) fn for_book(
        rows: Vec<StoredRating>,
        work_by_book: HashMap<String, String>,
        book_id: &str,
    ) -> Self {
        let mut ratings = Self {
            work_by_book,
            ..Self::default()
        };
        if rows.is_empty() {
            return ratings;
        }
        let work_id = ratings.work_by_book.get(book_id);
        for row in rows {
            // A rating on this edition always wins. Other editions can
            // only contribute a fallback on the requested work.
            if row.book_id == book_id {
                ratings
                    .by_book
                    .insert((row.user_id, row.book_id), row.rating);
            } else if let Some(work_id) = work_id
                && ratings
                    .work_by_book
                    .get(&row.book_id)
                    .or(row.work_id.as_ref())
                    == Some(work_id)
            {
                Self::record_work_rating(&mut ratings.by_work, &row, work_id);
            }
        }
        ratings
    }

    fn record_work_rating(
        by_work: &mut HashMap<(String, String), (BookRating, u64)>,
        row: &StoredRating,
        work_id: &str,
    ) {
        let entry = by_work
            .entry((row.user_id.clone(), work_id.to_owned()))
            .or_insert((row.rating, row.rated_at_ms));
        if row.rated_at_ms > entry.1 {
            *entry = (row.rating, row.rated_at_ms);
        }
    }

    pub(crate) fn for_reader(&self, user_id: &str, book_id: &str) -> Option<BookRating> {
        if let Some(rating) = self
            .by_book
            .get(&(user_id.to_string(), book_id.to_string()))
        {
            return Some(*rating);
        }
        let work_id = self.work_by_book.get(book_id)?;
        self.by_work
            .get(&(user_id.to_string(), work_id.clone()))
            .map(|(rating, _)| *rating)
    }
}

/// The ratings these listeners have given, for [`SharedRatings`].
pub(crate) async fn load_shared_rating_rows(
    state: &AppState,
    user_ids: HashSet<String>,
) -> Result<Vec<StoredRating>, ApiError> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    state
        .database
        .read(move |connection| {
            let mut rows = Vec::new();
            for user_id in user_ids {
                rows.extend(read_ratings(connection, Some(&user_id))?);
            }
            Ok(rows)
        })
        .await
}

const SELECT_EVENTS: &str =
    "SELECT user_id, id, book_id, at_ms, tz_offset_minutes, detail FROM listening_events";

/// Wrapped only needs requests that could follow a finish. The user, kind
/// and inclusive time bounds use the listening_events_user_kind index.
pub(crate) fn read_book_requests(
    connection: &rusqlite::Connection,
    user_id: &str,
    window: Option<(i64, i64)>,
) -> rusqlite::Result<Vec<StoredListeningEvent>> {
    let kind = "bookRequested";
    let Some((start, end)) = window else {
        return read_events(connection, Some((user_id, kind)));
    };
    let mut statement = connection.prepare(&format!(
        "{SELECT_EVENTS} WHERE user_id = ?1 AND kind = ?2
         AND at_ms BETWEEN ?3 AND ?4 ORDER BY at_ms, id"
    ))?;
    decode_events(statement.query(params![user_id, kind, start, end])?)
}

/// Every event for backup, or one user's events of one kind.
pub(crate) fn read_events(
    connection: &rusqlite::Connection,
    user_and_kind: Option<(&str, &str)>,
) -> rusqlite::Result<Vec<StoredListeningEvent>> {
    let (mut statement, filter) = match user_and_kind {
        Some((user_id, kind)) => (
            connection.prepare(&format!(
                "{SELECT_EVENTS} WHERE user_id = ?1 AND kind = ?2 ORDER BY at_ms, id"
            ))?,
            vec![user_id, kind],
        ),
        None => (
            connection.prepare(&format!("{SELECT_EVENTS} ORDER BY user_id, at_ms, id"))?,
            Vec::new(),
        ),
    };
    decode_events(statement.query(rusqlite::params_from_iter(filter))?)
}

fn decode_events(rows: rusqlite::Rows<'_>) -> rusqlite::Result<Vec<StoredListeningEvent>> {
    let rows = rows.mapped(|row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
        ))
    });
    let mut events = Vec::new();
    for row in rows {
        let (user_id, id, book_id, at_ms, tz_offset_minutes, detail) = row?;
        // An event kind from a newer build is skipped, not an error.
        if let Ok(detail) = serde_json::from_str(&detail) {
            events.push(StoredListeningEvent {
                user_id,
                id,
                book_id,
                at_ms: at_ms.max(0) as u64,
                tz_offset_minutes,
                detail,
            });
        }
    }
    Ok(events)
}

pub(crate) fn write_rating_row(
    connection: &rusqlite::Connection,
    row: &StoredRating,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO book_ratings (user_id, book_id, work_id, rating, rated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            row.user_id,
            row.book_id,
            row.work_id,
            row.rating.as_str(),
            row.rated_at_ms as i64
        ],
    )?;
    Ok(())
}

pub(crate) fn write_event_row(
    connection: &rusqlite::Connection,
    row: &StoredListeningEvent,
) -> rusqlite::Result<()> {
    let payload = serde_json::to_string(&row.detail)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    connection.execute(
        "INSERT INTO listening_events
            (user_id, id, kind, book_id, at_ms, tz_offset_minutes, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            row.user_id,
            row.id,
            row.detail.kind(),
            row.book_id,
            row.at_ms as i64,
            row.tz_offset_minutes,
            payload
        ],
    )?;
    Ok(())
}

pub(crate) async fn remove_user_signals(
    database: &Database,
    user_id: &str,
) -> Result<(), ApiError> {
    let listener = user_id.to_string();
    let user_id = user_id.to_string();
    database
        .call_for_listener(&listener, move |connection| {
            connection.execute(
                "DELETE FROM book_ratings WHERE user_id = ?1",
                params![user_id],
            )?;
            connection.execute(
                "DELETE FROM listening_events WHERE user_id = ?1",
                params![user_id],
            )?;
            Ok(())
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bodies the web app sends, as `listeningEventsModel.ts` builds them.
    #[test]
    fn the_web_apps_event_bodies_are_understood() {
        let parse = |json: &str| serde_json::from_str::<ListeningEventBody>(json).unwrap();
        let body = parse(
            r#"{"bookId":"b","tzOffsetMinutes":-300,"kind":"sleepTimerExtended","minutes":15}"#,
        );
        assert_eq!(body.book_id, "b");
        assert_eq!(body.tz_offset_minutes, Some(-300));
        assert!(matches!(
            body.event,
            ClientListeningEvent::SleepTimerExtended { minutes } if minutes == 15.0
        ));
        let body = parse(
            r#"{"bookId":"b","tzOffsetMinutes":0,"kind":"skipForward","fromSeconds":10.5,"toSeconds":95,"source":"readAlong"}"#,
        );
        assert!(matches!(
            body.event,
            ClientListeningEvent::SkipForward {
                source: SkipSource::ReadAlong,
                ..
            }
        ));
        let body = parse(r#"{"bookId":"b","kind":"sessionEnded","reason":"sleepTimer"}"#);
        assert!(matches!(
            body.event,
            ClientListeningEvent::SessionEnded {
                reason: SessionEndReason::SleepTimer
            }
        ));
        // Gifts and requests are the server's to record.
        assert!(
            serde_json::from_str::<ListeningEventBody>(r#"{"bookId":"b","kind":"giftSent"}"#)
                .is_err()
        );
    }

    #[test]
    fn shared_ratings_prefer_the_edition_then_the_newest_on_the_work() {
        let rating = |user: &str, book: &str, work: Option<&str>, rating, at| StoredRating {
            user_id: user.to_string(),
            book_id: book.to_string(),
            work_id: work.map(str::to_string),
            rating,
            rated_at_ms: at,
        };
        let ratings = SharedRatings::new(
            vec![
                rating("ana", "old", Some("work"), BookRating::Liked, 1),
                rating("ana", "older", None, BookRating::Disliked, 3),
                rating("ana", "new", Some("work"), BookRating::Loved, 2),
                rating("sam", "older", None, BookRating::Liked, 1),
            ],
            HashMap::from([
                ("old".to_string(), "work".to_string()),
                ("older".to_string(), "work".to_string()),
                ("new".to_string(), "work".to_string()),
                ("unrated".to_string(), "work".to_string()),
            ]),
        );
        assert_eq!(ratings.for_reader("ana", "new"), Some(BookRating::Loved));
        // An edition linked after it was rated still counts, and the newest wins.
        assert_eq!(
            ratings.for_reader("ana", "unrated"),
            Some(BookRating::Disliked)
        );
        assert_eq!(ratings.for_reader("sam", "new"), Some(BookRating::Liked));
        assert_eq!(ratings.for_reader("lee", "new"), None);
        assert_eq!(ratings.for_reader("ana", "elsewhere"), None);
    }

    #[test]
    fn single_book_ratings_keep_only_the_requested_edition_and_its_fallbacks() {
        let works = HashMap::from([
            ("new".into(), "work".into()),
            ("linked".into(), "work".into()),
            ("moved".into(), "other".into()),
        ]);
        let rating = |book: &str, work: Option<&str>, rating, rated_at_ms| StoredRating {
            user_id: "sam".into(),
            book_id: book.into(),
            work_id: work.map(str::to_owned),
            rating,
            rated_at_ms,
        };
        let mut rows = vec![
            rating("gone", Some("work"), BookRating::Liked, 2),
            rating("linked", None, BookRating::Loved, 2),
            rating("moved", Some("work"), BookRating::Disliked, 3),
        ];
        let fallback = SharedRatings::for_book(rows.clone(), works.clone(), "new");
        assert!(fallback.by_book.is_empty());
        assert_eq!(fallback.by_work.len(), 1);
        assert_eq!(fallback.for_reader("sam", "new"), Some(BookRating::Liked));

        rows.push(rating("new", None, BookRating::Loved, 1));
        let direct = SharedRatings::for_book(rows, works, "new");
        assert_eq!(direct.by_book.len(), 1);
        assert_eq!(direct.for_reader("sam", "new"), Some(BookRating::Loved));
    }

    #[test]
    fn client_events_that_cannot_be_right_are_refused() {
        let skip = |from: f64, to: f64| ClientListeningEvent::SkipForward {
            from_seconds: from,
            to_seconds: to,
            source: SkipSource::Button,
        };
        assert!(validated_client_event(skip(10.0, 40.0), Some(3_600.0)).is_some());
        assert!(validated_client_event(skip(40.0, 10.0), Some(3_600.0)).is_none());
        assert!(validated_client_event(skip(-1.0, 10.0), Some(3_600.0)).is_none());
        assert!(validated_client_event(skip(10.0, 9_000.0), Some(3_600.0)).is_none());
        assert!(validated_client_event(skip(10.0, f64::NAN), None).is_none());
        let timer = |minutes: f64| ClientListeningEvent::SleepTimerExtended { minutes };
        assert!(validated_client_event(timer(15.0), None).is_some());
        assert!(validated_client_event(timer(0.0), None).is_none());
        assert!(validated_client_event(timer(5_000.0), None).is_none());
    }

    #[test]
    fn request_windows_are_inclusive_ordered_and_scoped_before_decoding() {
        let root = tempfile::tempdir().unwrap();
        let db = crate::db::open(&root.path().join("state.db")).unwrap();
        let request = r#"{"kind":"bookRequested","asin":"B0","title":"Next"}"#;
        for (id, at) in [
            ("late", 21),
            ("b", 10),
            ("end", 20),
            ("a", 10),
            ("early", 9),
        ] {
            db.execute(
                "INSERT INTO listening_events VALUES ('u', ?1, 'bookRequested', NULL, ?2, 0, ?3)",
                params![id, at, request],
            )
            .unwrap();
        }
        db.execute_batch(
            "INSERT INTO listening_events VALUES
                ('u', 'json', 'bookRequested', NULL, 15, 0, '{'),
                ('u', 'other', 'giftSent', NULL, 15, 0, X'FF'),
                ('v', 'other', 'bookRequested', NULL, 15, 0, X'FF'),
                ('u', 'bad', 'bookRequested', NULL, 22, 0, X'FF')",
        )
        .unwrap();
        let rows = read_book_requests(&db, "u", Some((10, 20))).unwrap();
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "end"]);
        assert!(read_book_requests(&db, "u", Some((20, 22))).is_err());
        assert!(read_book_requests(&db, "u", None).is_err());
        assert!(read_events(&db, None).is_err());
    }

    #[test]
    fn stored_events_round_trip_and_unknown_kinds_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        let connection = crate::db::open(&root.path().join("state.db")).unwrap();
        let event = StoredListeningEvent {
            user_id: "u".into(),
            id: "1".into(),
            book_id: None,
            at_ms: 5,
            tz_offset_minutes: -300,
            detail: ListeningEventDetail::BookRequested {
                asin: "B0".into(),
                title: "Next".into(),
            },
        };
        write_event_row(&connection, &event).unwrap();
        connection
            .execute(
                "INSERT INTO listening_events VALUES ('u', '2', 'future', NULL, 6, 0, '{\"kind\":\"future\"}')",
                [],
            )
            .unwrap();
        assert_eq!(read_events(&connection, None).unwrap(), vec![event.clone()]);
        assert_eq!(
            read_events(&connection, Some(("u", event.detail.kind()))).unwrap(),
            vec![event]
        );
        assert!(
            read_events(&connection, Some(("other", "giftSent")))
                .unwrap()
                .is_empty()
        );
    }
}

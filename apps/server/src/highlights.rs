//! Highlights: passages of an ebook a reader marked, each with an optional
//! note.
//!
//! A highlight is a place in the text, private to the reader who saved it.
//! Nothing here reads or writes a playback or reading position.
//!
//! Devices send changes late and sometimes twice, so each carries when it was
//! made and the last one made wins, whichever order they arrive in.

use crate::*;
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{OptionalExtension, params};

const HIGHLIGHT_TEXT_MAX_CHARS: usize = 10_000;
const HIGHLIGHT_NOTE_MAX_CHARS: usize = 5_000;
const HIGHLIGHT_CFI_MAX_CHARS: usize = 2_000;
const HIGHLIGHT_CHAPTER_MAX_CHARS: usize = 300;
const HIGHLIGHT_COMPANION_MAX_CHARS: usize = 200;
const HIGHLIGHTS_PER_BOOK_MAX: i64 = 2_000;
/// How many removals are remembered for each reader, the latest first.
const REMOVED_HIGHLIGHTS_MAX: i64 = 5_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Highlight {
    pub(crate) id: String,
    pub(crate) book_id: String,
    /// The extra file the passage is in; none for the book's own ebook, so
    /// replacing or renaming that file does not orphan its highlights.
    pub(crate) companion_id: Option<String>,
    /// Where the passage is, as an EPUB CFI range.
    pub(crate) cfi: String,
    /// The passage itself, which also finds it again in a changed file.
    pub(crate) text: String,
    pub(crate) chapter: Option<String>,
    pub(crate) note: Option<String>,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct HighlightList {
    highlights: Vec<Highlight>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HighlightWrite {
    #[serde(default)]
    companion_id: Option<String>,
    cfi: String,
    text: String,
    #[serde(default)]
    chapter: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    edited_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HighlightRemoval {
    edited_at: Option<String>,
}

/// When a change was made, to the millisecond. A device whose clock runs ahead
/// must not win over every later change, so that is never after now.
fn edited_time(edited_at: Option<&str>) -> Result<DateTime<Utc>, ApiError> {
    let now = i64::try_from(unix_now_millis()).unwrap_or(i64::MAX);
    let edited = match edited_at {
        None => now,
        Some(value) => DateTime::parse_from_rfc3339(value)
            .map_err(|_| ApiError::bad_request("The time of the change is not valid."))?
            .timestamp_millis()
            .min(now),
    };
    DateTime::from_timestamp_millis(edited)
        .ok_or_else(|| ApiError::bad_request("The time of the change is not valid."))
}

fn time_text(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn valid_highlight_id(id: &str) -> Result<(), ApiError> {
    if valid_clip_id(id) {
        Ok(())
    } else {
        Err(ApiError::bad_request("The highlight id is not valid."))
    }
}

fn required_text(value: String, max_chars: usize, name: &str) -> Result<String, ApiError> {
    optional_text(Some(value), max_chars, &format!("highlight {name}"))?
        .ok_or_else(|| ApiError::bad_request(format!("A highlight needs its {name}.")))
}

const HIGHLIGHT_COLUMNS: &str =
    "id, book_id, companion_id, cfi, text, chapter, note, created_at, updated_at";

fn highlight_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Highlight> {
    Ok(Highlight {
        id: row.get("id")?,
        book_id: row.get("book_id")?,
        companion_id: row.get("companion_id")?,
        cfi: row.get("cfi")?,
        text: row.get("text")?,
        chapter: row.get("chapter")?,
        note: row.get("note")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Every reader's highlights with their account ids, for a server backup.
pub(crate) fn read_all_highlights(
    connection: &rusqlite::Connection,
) -> rusqlite::Result<Vec<(String, Highlight)>> {
    let mut statement = connection.prepare(&format!(
        "SELECT user_id, {HIGHLIGHT_COLUMNS} FROM highlights WHERE deleted = 0
         ORDER BY user_id, book_id, id"
    ))?;
    let rows = statement.query_map([], |row| {
        Ok((row.get("user_id")?, highlight_from_row(row)?))
    })?;
    rows.collect()
}

/// Store a highlight, replacing the one with its id or the trace it left.
pub(crate) fn write_highlight(
    connection: &rusqlite::Connection,
    user_id: &str,
    highlight: &Highlight,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO highlights (
            user_id, id, book_id, companion_id, cfi, text, chapter, note, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (user_id, id) DO UPDATE SET
            companion_id = excluded.companion_id, cfi = excluded.cfi, text = excluded.text,
            chapter = excluded.chapter, note = excluded.note,
            created_at = excluded.created_at, updated_at = excluded.updated_at, deleted = 0",
        params![
            user_id,
            highlight.id,
            highlight.book_id,
            highlight.companion_id,
            highlight.cfi,
            highlight.text,
            highlight.chapter,
            highlight.note,
            highlight.created_at,
            highlight.updated_at,
        ],
    )?;
    Ok(())
}

/// What is stored under an id: a highlight, or the trace of a removed one.
struct StoredHighlight {
    highlight: Highlight,
    deleted: bool,
}

impl StoredHighlight {
    /// None, which comes before every time, when it cannot be read.
    fn updated(&self) -> Option<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(&self.highlight.updated_at)
            .ok()
            .map(|time| time.to_utc())
    }
}

fn find_highlight(
    connection: &rusqlite::Connection,
    user_id: &str,
    highlight_id: &str,
) -> rusqlite::Result<Option<StoredHighlight>> {
    connection
        .query_row(
            &format!(
                "SELECT {HIGHLIGHT_COLUMNS}, deleted FROM highlights WHERE user_id = ?1 AND id = ?2"
            ),
            params![user_id, highlight_id],
            |row| {
                Ok(StoredHighlight {
                    highlight: highlight_from_row(row)?,
                    deleted: row.get("deleted")?,
                })
            },
        )
        .optional()
}

/// Put the trace of a removal in the highlight's place, and forget the
/// reader's oldest ones beyond the limit.
fn write_removal(
    connection: &rusqlite::Connection,
    user_id: &str,
    highlight_id: &str,
    book_id: &str,
    removed_at: &str,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO highlights (
            user_id, id, book_id, cfi, text, created_at, updated_at, deleted
         ) VALUES (?1, ?2, ?3, '', '', ?4, ?4, 1)",
        params![user_id, highlight_id, book_id, removed_at],
    )?;
    connection.execute(
        "DELETE FROM highlights WHERE rowid IN (
            SELECT rowid FROM highlights WHERE user_id = ?1 AND deleted = 1
            ORDER BY updated_at DESC LIMIT -1 OFFSET ?2
         )",
        params![user_id, REMOVED_HIGHLIGHTS_MAX],
    )?;
    Ok(())
}

pub(crate) async fn remove_user_highlights(
    database: &Database,
    user_id: &str,
) -> Result<(), ApiError> {
    let user_id = user_id.to_string();
    database
        .call(move |connection| {
            connection.execute(
                "DELETE FROM highlights WHERE user_id = ?1",
                params![user_id],
            )?;
            Ok(())
        })
        .await
}

pub(crate) async fn list_highlights(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Json<HighlightList>, ApiError> {
    require_book_access(&auth, &book_id)?;
    state.library.read().await.book(&book_id)?;
    let user_id = auth.id.clone();
    let highlights = state
        .database
        .read(move |connection| {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {HIGHLIGHT_COLUMNS} FROM highlights
                 WHERE user_id = ?1 AND book_id = ?2 AND deleted = 0
                 ORDER BY created_at, id"
            ))?;
            let rows = statement.query_map(params![user_id, book_id], highlight_from_row)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await?;
    Ok(Json(HighlightList { highlights }))
}

/// Create or replace the highlight with this id, unless what is stored was
/// changed later: then the answer is that one. The client chooses the id, so a
/// save repeated after a dropped connection lands once.
pub(crate) async fn put_highlight(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, highlight_id)): Path<(String, String)>,
    Json(payload): Json<HighlightWrite>,
) -> Result<Json<Highlight>, ApiError> {
    require_book_access(&auth, &book_id)?;
    state.library.read().await.book(&book_id)?;
    valid_highlight_id(&highlight_id)?;
    let edited = edited_time(payload.edited_at.as_deref())?;
    let cfi = required_text(payload.cfi, HIGHLIGHT_CFI_MAX_CHARS, "place")?;
    if !cfi.starts_with("epubcfi(") || !cfi.ends_with(')') {
        return Err(ApiError::bad_request("The highlight place is not valid."));
    }
    let mut highlight = Highlight {
        id: highlight_id,
        book_id,
        companion_id: optional_text(
            payload.companion_id,
            HIGHLIGHT_COMPANION_MAX_CHARS,
            "highlight file",
        )?,
        cfi,
        text: required_text(payload.text, HIGHLIGHT_TEXT_MAX_CHARS, "text")?,
        chapter: optional_text(
            payload.chapter,
            HIGHLIGHT_CHAPTER_MAX_CHARS,
            "highlight chapter",
        )?,
        note: optional_text(payload.note, HIGHLIGHT_NOTE_MAX_CHARS, "highlight note")?,
        created_at: time_text(edited),
        updated_at: time_text(edited),
    };

    let user_id = auth.id.clone();
    state
        .database
        .transaction(move |transaction| {
            let stored = find_highlight(transaction, &user_id, &highlight.id)?;
            if let Some(stored) = &stored {
                if stored.highlight.book_id != highlight.book_id {
                    return Ok(Err(ApiError::conflict(
                        "That highlight id is already in use.",
                    )));
                }
                if stored.deleted && stored.updated() >= Some(edited) {
                    return Ok(Err(ApiError::gone("That highlight was removed.")));
                }
                if stored.updated() > Some(edited) {
                    return Ok(Ok(stored.highlight.clone()));
                }
            }
            if let Some(stored) = stored.filter(|stored| !stored.deleted) {
                highlight.created_at = stored.highlight.created_at;
            } else {
                let saved: i64 = transaction.query_row(
                    "SELECT COUNT(*) FROM highlights
                     WHERE user_id = ?1 AND book_id = ?2 AND deleted = 0",
                    params![user_id, highlight.book_id],
                    |row| row.get(0),
                )?;
                if saved >= HIGHLIGHTS_PER_BOOK_MAX {
                    return Ok(Err(ApiError::conflict(format!(
                        "This book already has {HIGHLIGHTS_PER_BOOK_MAX} highlights. Remove one to save another."
                    ))));
                }
            }
            write_highlight(transaction, &user_id, &highlight)?;
            Ok(Ok(highlight))
        })
        .await?
        .map(Json)
}

/// Remove a highlight, unless it was changed after the removal was made. One
/// that is not stored is remembered as removed too: its save may still be on
/// the way from the same device.
pub(crate) async fn delete_highlight(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path((book_id, highlight_id)): Path<(String, String)>,
    Query(removal): Query<HighlightRemoval>,
) -> Result<StatusCode, ApiError> {
    require_book_access(&auth, &book_id)?;
    valid_highlight_id(&highlight_id)?;
    let edited = edited_time(removal.edited_at.as_deref())?;
    let user_id = auth.id.clone();
    state
        .database
        .transaction(move |transaction| {
            let keep =
                find_highlight(transaction, &user_id, &highlight_id)?.is_some_and(|stored| {
                    stored.highlight.book_id != book_id || stored.updated() > Some(edited)
                });
            if !keep {
                write_removal(
                    transaction,
                    &user_id,
                    &highlight_id,
                    &book_id,
                    &time_text(edited),
                )?;
            }
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

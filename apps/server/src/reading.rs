//! Reading-history handlers and the bridge from playback checkpoints.

use crate::*;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkLinkRequest {
    pub(crate) book_id: String,
    pub(crate) work_id: String,
}

pub(crate) struct ListeningCheckpoint {
    /// Seconds of validated listening this checkpoint contributed, already
    /// computed by the caller's plausibility gate so the gate and the recorded
    /// value can never disagree.
    pub(crate) listened_seconds: f64,
    pub(crate) tz_offset_minutes: i64,
    pub(crate) speed: Option<f64>,
    pub(crate) client: Option<String>,
}

pub(crate) async fn record_listening(
    state: &AppState,
    user_id: &str,
    book: &Book,
    saved: &Progress,
    checkpoint: ListeningCheckpoint,
) {
    if checkpoint.listened_seconds <= 0.0 {
        return;
    }
    let work_id = current_work_id(state, &book.id).await;
    let outcome = state.open_sessions.lock().await.record(
        Checkpoint {
            user_id: user_id.to_string(),
            book_id: book.id.clone(),
            work_id,
            at_ms: progress_timestamp_millis(&saved.updated_at),
            listened_seconds: checkpoint.listened_seconds,
            position_seconds: saved.book_position_seconds,
            speed: checkpoint.speed,
            client: checkpoint.client,
            tz_offset_minutes: checkpoint.tz_offset_minutes,
            today: today_ymd(checkpoint.tz_offset_minutes),
        },
        generate_session_token,
    );
    let SessionOutcome::Append(sessions) = outcome else {
        return;
    };
    persist_sessions(state, sessions).await;
}

async fn current_work_id(state: &AppState, book_id: &str) -> Option<String> {
    state
        .works
        .read()
        .await
        .work_for_book(book_id)
        .map(|work| work.id.clone())
}

/// Replace a flushed revision instead of retaining every cumulative snapshot
/// of the same sitting. This keeps the SQLite cache immediately useful to
/// readers and downstream aggregates; no later compaction pass is required.
pub(crate) async fn persist_sessions(state: &AppState, sessions: Vec<ReadingSession>) {
    if sessions.is_empty() {
        return;
    }
    if let Err(error) = state
        .reading_history
        .mutate(|history| {
            let ids = sessions
                .iter()
                .map(|session| &session.id)
                .collect::<HashSet<_>>();
            history
                .sessions
                .retain(|session| !ids.contains(&session.id));
            history.sessions.extend(sessions);
            Ok(())
        })
        .await
    {
        tracing::warn!("failed to persist reading session: {}", error.message);
    }
}

/// Close quiet sessions in production. The lock is released before SQLite I/O
/// so a progress checkpoint never waits on a history write while coalescing.
pub(crate) fn schedule_reading_session_sweeper(state: AppState) {
    let server = crate::library_migration::LiveServer::new(state);
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(60));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            let state = server.snapshot();
            let sessions = state
                .open_sessions
                .lock()
                .await
                .close_idle(unix_now_millis());
            persist_sessions(&state, sessions).await;
        }
    });
}

/// Persist the final tail after the server has stopped accepting requests.
pub(crate) async fn drain_reading_sessions(state: &AppState) {
    let sessions = state.open_sessions.lock().await.drain();
    persist_sessions(state, sessions).await;
}

pub(crate) async fn record_completion(
    state: &AppState,
    user_id: &str,
    book: &Book,
    source: CompletionSource,
    tz_offset_minutes: i64,
) {
    let work_id = current_work_id(state, &book.id).await;
    let snapshot = EditionSnapshot {
        title: book.title.clone(),
        author: book.author.clone(),
        narrator: book.narrator.clone(),
        duration_seconds: book.duration_seconds,
        asin: book.asin.clone(),
        isbn: None,
        publisher: book.metadata.publisher.clone(),
        published_date: book.published_date.clone(),
        series: book.metadata.series.clone(),
        series_position: book.metadata.series_position.clone(),
        genres: book.genres.clone(),
        track_count: book.track_count,
    };
    let event = CompletionEvent {
        id: generate_session_token(),
        user_id: user_id.to_string(),
        book_id: book.id.clone(),
        work_id,
        finished_at_ms: unix_now_millis(),
        source,
        tz_offset_minutes,
        finished_on: today_ymd(tz_offset_minutes),
        snapshot,
    };
    if let Err(error) = state
        .reading_history
        .mutate(|history| {
            history.completions.push(event);
            Ok(())
        })
        .await
    {
        tracing::warn!("failed to persist completion: {}", error.message);
    }
}

pub(crate) async fn reading_log_sessions(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Query(query): Query<ReadingLogQuery>,
) -> Json<Vec<ReadingSession>> {
    let work_ids = state.works.read().await.book_to_work();
    let mut sessions = reading_session_page(&state, &auth, &query).await;
    for session in &mut sessions {
        overlay_work_id(&work_ids, &session.book_id, &mut session.work_id);
    }
    Json(sessions)
}

pub(crate) async fn reading_log_completions(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Query(query): Query<ReadingLogQuery>,
) -> Json<Vec<CompletionEvent>> {
    let work_ids = state.works.read().await.book_to_work();
    let mut completions = reading_completion_page(&state, &auth, &query).await;
    for completion in &mut completions {
        overlay_work_id(&work_ids, &completion.book_id, &mut completion.work_id);
    }
    Json(completions)
}

// Agent tools report books by edition. Only the profile routes above need
// to resolve the current work ids for the rows on each page.
pub(crate) async fn reading_session_page(
    state: &AppState,
    auth: &AuthUser,
    query: &ReadingLogQuery,
) -> Vec<ReadingSession> {
    // Session ids are minted per sitting, so every revision of one belongs to
    // the same reader and filtering before compaction keeps the same rows.
    let own = compact_sessions(
        state
            .reading_history
            .read()
            .await
            .sessions
            .iter()
            .filter(|session| session.user_id == auth.id)
            .cloned()
            .collect(),
    );
    history_rows(
        &own,
        &auth.id,
        query,
        |row| row.user_id.as_str(),
        |row| row.started_on.as_str(),
        |row| row.ended_at_ms,
    )
}

pub(crate) async fn reading_completion_page(
    state: &AppState,
    auth: &AuthUser,
    query: &ReadingLogQuery,
) -> Vec<CompletionEvent> {
    history_rows(
        &state.reading_history.read().await.completions,
        &auth.id,
        query,
        |row| row.user_id.as_str(),
        |row| row.finished_on.as_str(),
        |row| row.finished_at_ms,
    )
}

/// Profile routes use current work ids so linking two editions merges their
/// earlier history. Keep the recorded id when a book has no current link.
fn overlay_work_id(
    work_ids: &HashMap<String, String>,
    book_id: &str,
    work_id: &mut Option<String>,
) {
    if let Some(current) = work_ids.get(book_id) {
        *work_id = Some(current.clone());
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReadingLogQuery {
    pub(crate) limit: Option<usize>,
    pub(crate) since: Option<String>,
}

const DEFAULT_READING_LOG_PAGE: usize = 200;
const MAX_READING_LOG_PAGE: usize = 1_000;

fn history_rows<T: Clone>(
    rows: &[T],
    user_id: &str,
    query: &ReadingLogQuery,
    user: impl Fn(&T) -> &str,
    day: impl Fn(&T) -> &str,
    at: impl Fn(&T) -> u64,
) -> Vec<T> {
    let limit = query
        .limit
        .unwrap_or(DEFAULT_READING_LOG_PAGE)
        .min(MAX_READING_LOG_PAGE);
    if limit == 0 || rows.is_empty() {
        return Vec::new();
    }
    let since = query.since.as_deref();
    // Sort references so only the returned page copies frozen book metadata.
    let mut matching = rows
        .iter()
        .filter(|row| user(row) == user_id && since.is_none_or(|date| day(row) >= date))
        .collect::<Vec<_>>();
    matching.sort_by_key(|row| std::cmp::Reverse(at(row)));
    matching.into_iter().take(limit).cloned().collect()
}

pub(crate) async fn list_works(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<WorkStore>, ApiError> {
    require_admin(&auth)?;
    Ok(Json(state.works.read().await.clone()))
}

pub(crate) async fn link_work_edition(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(request): Json<WorkLinkRequest>,
) -> Result<Json<WorkStore>, ApiError> {
    decide_work_link(&state, &auth, |works| {
        works.link_manually(&request.book_id, &request.work_id)
    })
    .await
}

pub(crate) async fn reject_work_suggestion(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(request): Json<WorkLinkRequest>,
) -> Result<Json<WorkStore>, ApiError> {
    decide_work_link(&state, &auth, |works| {
        works.reject_suggestion(&request.book_id, &request.work_id)
    })
    .await
}

/// Both work-link decisions: apply an administrator's verdict to the store and
/// return the updated store, or 404 when the verdict named nothing.
async fn decide_work_link(
    state: &AppState,
    auth: &AuthUser,
    decision: impl FnOnce(&mut WorkStore) -> bool,
) -> Result<Json<WorkStore>, ApiError> {
    require_admin(auth)?;
    state
        .works
        .mutate(|works| {
            if decision(works) {
                Ok(())
            } else {
                Err(ApiError::not_found("Work not found"))
            }
        })
        .await?;
    Ok(Json(state.works.read().await.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_rows_keep_the_first_tie_without_copying_the_next_page() {
        let rows = [
            ("me", "2026-01-01", 7, "first".to_owned()),
            ("other", "2026-01-01", 100, "other".to_owned()),
            ("me", "2025-12-31", 99, "old".to_owned()),
            ("me", "2026-01-01", 7, "x".repeat(64 * 1024)),
            ("me", "2026-01-02", 8, "latest".to_owned()),
        ];
        let query = ReadingLogQuery {
            limit: Some(2),
            since: Some("2026-01-01".to_owned()),
        };
        let (page, allocated) = crate::test_alloc::allocated_bytes(|| {
            history_rows(&rows, "me", &query, |row| row.0, |row| row.1, |row| row.2)
        });
        assert_eq!(page, [rows[4].clone(), rows[0].clone()]);
        assert!(allocated < rows[3].3.len());
    }
}

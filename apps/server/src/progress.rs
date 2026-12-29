use crate::*;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookProgress {
    pub(crate) status: BookProgressStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) finished_override: Option<bool>,
    pub(crate) book_position_seconds: f64,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) remaining_seconds: Option<f64>,
    pub(crate) percent_complete: Option<f64>,
    pub(crate) updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SharedProgress {
    pub(crate) user_id: String,
    pub(crate) username: String,
    pub(crate) status: BookProgressStatus,
    pub(crate) percent_complete: Option<f64>,
    pub(crate) updated_at: String,
    /// How they rated the book: a heart, thumbs up or thumbs down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rating: Option<BookRating>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BookProgressStatus {
    NotStarted,
    InProgress,
    Finished,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Progress {
    pub(crate) book_id: String,
    pub(crate) track_id: String,
    pub(crate) position_seconds: f64,
    #[serde(default)]
    pub(crate) book_position_seconds: f64,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finished_override: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recording: Option<Box<ProgressRecording>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProgressRecording {
    pub(crate) id: String,
    pub(crate) sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) edit_id: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) parent_edit_id: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) branch_id: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub(crate) prior_branches: HashMap<String, u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) deliberate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fork_base: Option<Box<ForkBase>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ForkBase {
    revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seek: Option<SeekReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeekReceipt {
    branch_id: Box<str>,
    sequence: u64,
    edit_id: Option<Box<str>>,
}

impl ProgressRecording {
    fn observed(&self, branch: &str, sequence: u64, edit: Option<&str>) -> bool {
        self.sequence > sequence
            && (self.branch_id.as_deref() == Some(branch)
                || (edit.is_some() && self.parent_edit_id.as_deref() == edit)
                || self
                    .prior_branches
                    .get(branch)
                    .is_some_and(|through| *through >= sequence))
    }

    fn fork_base_at(&self, revision: &str, deliberate: bool) -> ForkBase {
        ForkBase {
            revision: revision.to_owned(),
            seek: self
                .branch_id
                .as_ref()
                .filter(|_| deliberate)
                .map(|branch| SeekReceipt {
                    branch_id: branch.clone(),
                    sequence: self.sequence,
                    edit_id: self.edit_id.clone(),
                }),
        }
    }

    fn is_valid(&self) -> bool {
        let valid_id = |id: &str| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        valid_id(&self.id)
            && self.edit_id.as_deref().is_none_or(valid_id)
            && self.parent_edit_id.as_deref().is_none_or(valid_id)
            && self.branch_id.as_deref().is_none_or(valid_id)
            && self
                .prior_branches
                .iter()
                .all(|(id, through)| valid_id(id) && *through < self.sequence)
            && (1..=9_007_199_254_740_991).contains(&self.sequence)
    }
}

impl ForkBase {
    fn observed_by(&self, incoming: &ProgressRecording, base: Option<&str>, current: &str) -> bool {
        if self.seek.as_ref().is_some_and(|seek| {
            incoming.observed(&seek.branch_id, seek.sequence, seek.edit_id.as_deref())
        }) {
            return true;
        }
        fn revision(value: &str) -> Option<u64> {
            if value.is_empty() {
                Some(0)
            } else {
                value.parse().ok()
            }
        }
        matches!(
            (revision(&self.revision), base.and_then(revision), revision(current)),
            (Some(floor), Some(observed), Some(current)) if (floor..=current).contains(&observed)
        )
    }
}

pub(crate) const BOOK_VOLUME_GAIN_MIN: f64 = 0.5;

pub(crate) const BOOK_VOLUME_GAIN_MAX: f64 = 16.0;

pub(crate) const BOOK_VOLUME_GAIN_DEFAULT: f64 = 1.0;

pub(crate) fn clamp_book_volume_gain(value: f64) -> f64 {
    if !value.is_finite() {
        return BOOK_VOLUME_GAIN_DEFAULT;
    }
    value.clamp(BOOK_VOLUME_GAIN_MIN, BOOK_VOLUME_GAIN_MAX)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookSettings {
    #[serde(default = "default_book_volume_gain")]
    pub(crate) volume_gain: f64,
}

pub(crate) fn default_book_volume_gain() -> f64 {
    BOOK_VOLUME_GAIN_DEFAULT
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BookVolumeSetting {
    pub(crate) manual_gain: Option<f64>,
    pub(crate) auto_volume: bool,
}

impl Default for BookVolumeSetting {
    fn default() -> Self {
        Self {
            manual_gain: None,
            auto_volume: true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AutoVolumeUpdate {
    pub(crate) enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookVolumeUpdate {
    pub(crate) volume_gain: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProgressUpdate {
    pub(crate) track_id: String,
    pub(crate) position_seconds: f64,
    pub(crate) book_position_seconds: Option<f64>,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) updated_at_ms: Option<u64>,
    #[serde(default)]
    pub(crate) intentional_regression: bool,
    #[serde(default)]
    pub(crate) intentional_seek: bool,
    pub(crate) tz_offset_minutes: Option<i32>,
    pub(crate) speed: Option<f64>,
    pub(crate) client: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProgressCheckpoint {
    #[serde(flatten)]
    pub(crate) update: ProgressUpdate,
    pub(crate) sent_at_ms: Option<u64>,
    pub(crate) base_updated_at: Option<String>,
    #[serde(default)]
    pub(crate) recording: Option<Box<ProgressRecording>>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProgressCheckpointResponse {
    #[serde(flatten)]
    pub(crate) progress: Progress,
    pub(crate) accepted: bool,
}

pub(crate) fn server_domain_timestamp_ms(
    updated_at_ms: Option<u64>,
    sent_at_ms: Option<u64>,
    now_millis: u64,
) -> Option<u64> {
    let updated_at_ms = updated_at_ms?;
    let Some(sent_at_ms) = sent_at_ms else {
        return Some(updated_at_ms);
    };
    let offset = now_millis as i128 - sent_at_ms as i128;
    let corrected = (updated_at_ms as i128 + offset).clamp(0, u64::MAX as i128);
    Some(corrected as u64)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompletionUpdate {
    pub(crate) finished: bool,
    pub(crate) track_id: Option<String>,
    pub(crate) position_seconds: Option<f64>,
    pub(crate) book_position_seconds: Option<f64>,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) tz_offset_minutes: Option<i32>,
}

pub(crate) async fn update_book_volume(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    Json(payload): Json<BookVolumeUpdate>,
) -> Result<Json<Book>, ApiError> {
    require_book_access(&auth, &book_id)?;
    let book = state.library.read().await.book(&book_id)?.clone();

    let gain = clamp_book_volume_gain(payload.volume_gain);
    state
        .book_settings
        .set_gain(&auth.id, &book_id, gain)
        .await?;

    Ok(Json(book_with_progress(&state, &auth, book).await?))
}

pub(crate) async fn update_book_auto_volume(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    Json(payload): Json<AutoVolumeUpdate>,
) -> Result<Json<Book>, ApiError> {
    require_book_access(&auth, &book_id)?;
    let book = state.library.read().await.book(&book_id)?.clone();
    state
        .book_settings
        .set_auto_volume(&auth.id, &book_id, payload.enabled)
        .await?;
    Ok(Json(book_with_progress(&state, &auth, book).await?))
}

#[derive(Debug, Clone)]
pub(crate) enum ProgressDecision {
    Keep,
    Store {
        saved: Progress,
        backup_previous: bool,
    },
}

pub(crate) fn decide_progress_checkpoint(
    book: &Book,
    track: &Track,
    previous: Option<&Progress>,
    checkpoint: &ProgressCheckpoint,
    now_millis: u64,
) -> ProgressDecision {
    let prior_recording = previous
        .and_then(|value| value.recording.as_ref())
        .zip(checkpoint.recording.as_ref())
        .filter(|(stored, incoming)| stored.id == incoming.id);
    let newer =
        prior_recording.is_some_and(|(stored, incoming)| incoming.sequence > stored.sequence);
    // Legacy clients order their own recording by sequence alone.
    let descendant = newer
        && prior_recording.is_some_and(|(stored, incoming)| {
            stored.branch_id.as_deref().is_none_or(|branch| {
                incoming.observed(branch, stored.sequence, stored.edit_id.as_deref())
            })
        });
    let intentional =
        checkpoint.update.intentional_seek || checkpoint.update.intentional_regression;
    let forward_fork = !intentional
        && !descendant
        && prior_recording.is_some_and(|(stored, incoming)| {
            if stored.deliberate
                || stored.edit_id.is_none()
                || incoming.edit_id.is_none()
                || incoming.edit_id == stored.edit_id
            {
                return false;
            }
            let siblings = incoming.sequence == stored.sequence
                && stored.parent_edit_id.is_some()
                && incoming.parent_edit_id == stored.parent_edit_id;
            // Different branches count local edits independently. A coalesced
            // checkpoint can have a larger or smaller sequence at a later position.
            let competing = stored.branch_id.is_some()
                && incoming.branch_id.is_some()
                && stored.branch_id != incoming.branch_id
                && previous.is_some_and(|row| {
                    stored.fork_base.as_ref().is_some_and(|boundary| {
                        boundary.observed_by(
                            incoming,
                            checkpoint.base_updated_at.as_deref(),
                            &row.updated_at,
                        )
                    })
                });
            siblings || competing
        });
    let continues_recording = descendant || forward_fork;
    if prior_recording.is_some() && !newer && !forward_fork {
        return ProgressDecision::Keep;
    }
    if let (Some(previous), Some(base)) = (previous, &checkpoint.base_updated_at)
        && base != &previous.updated_at
        && !continues_recording
    {
        return ProgressDecision::Keep;
    }
    if newer && !continues_recording && checkpoint.base_updated_at.is_none() {
        return ProgressDecision::Keep;
    }
    let mut update = checkpoint.update.clone();
    update.updated_at_ms = if checkpoint.base_updated_at.is_some() || continues_recording {
        None
    } else {
        server_domain_timestamp_ms(update.updated_at_ms, checkpoint.sent_at_ms, now_millis)
    };
    match decide_progress_write(book, track, previous, &update, now_millis) {
        ProgressDecision::Store {
            mut saved,
            backup_previous,
        } => {
            if forward_fork
                && previous.is_some_and(|row| {
                    saved.book_position_seconds <= enrich_progress(book, row).book_position_seconds
                })
            {
                return ProgressDecision::Keep;
            }
            saved.recording = checkpoint.recording.clone().map(|mut recording| {
                // Branch history proves this request; the committed receipt only needs its own branch.
                recording.prior_branches.clear();
                recording.deliberate = recording.edit_id.is_some() && intentional;
                // Never trust a floor supplied by the client. Keep the last seek's revision
                // even after a later automatic checkpoint replaces it.
                recording.fork_base = recording.branch_id.as_ref().map(|_| {
                    if intentional {
                        return Box::new(recording.fork_base_at(&saved.updated_at, true));
                    }
                    if let Some((stored, _)) = prior_recording
                        && let Some(boundary) = &stored.fork_base
                    {
                        return boundary.clone();
                    }
                    let revision = previous.map_or("", |row| row.updated_at.as_str());
                    // Rows written before fork boundaries existed may still hold the seek itself.
                    Box::new(match prior_recording {
                        Some((stored, _)) => stored.fork_base_at(revision, stored.deliberate),
                        None => ForkBase {
                            revision: revision.to_owned(),
                            seek: None,
                        },
                    })
                });
                recording
            });
            ProgressDecision::Store {
                saved,
                backup_previous,
            }
        }
        ProgressDecision::Keep => ProgressDecision::Keep,
    }
}

pub(crate) fn decide_progress_write(
    book: &Book,
    track: &Track,
    previous: Option<&Progress>,
    update: &ProgressUpdate,
    now_millis: u64,
) -> ProgressDecision {
    let now_seconds = now_millis as f64 / 1000.0;
    let incoming_seconds = update
        .updated_at_ms
        .map(|ms| (ms as f64 / 1000.0).min(now_seconds));
    if let (Some(previous), Some(incoming)) = (previous, incoming_seconds)
        && progress_write_is_stale(&previous.updated_at, incoming)
    {
        return ProgressDecision::Keep;
    }
    let previous = previous.map(|previous| enrich_progress(book, previous));
    let previous = previous.as_ref();

    let incoming_track_position =
        clamped_track_position(update.position_seconds, track.duration_seconds);
    let incoming_book_position = validated_book_position_seconds(
        book,
        track,
        incoming_track_position,
        update.book_position_seconds,
    );
    let mut saved = Progress {
        recording: None,
        book_id: book.id.clone(),
        track_id: track.id.clone(),
        position_seconds: incoming_track_position,
        book_position_seconds: incoming_book_position,
        duration_seconds: update.duration_seconds.or(track.duration_seconds),
        updated_at: next_progress_timestamp(previous, now_millis),
        finished_override: carried_finished_override(
            previous,
            incoming_book_position,
            update.intentional_seek,
        ),
    };

    let mut backup_previous = false;
    if let Some(previous) = previous {
        if progress_write_is_suspect_reset(
            previous.book_position_seconds,
            saved.book_position_seconds,
            update.intentional_regression,
        ) {
            return ProgressDecision::Keep;
        }
        // A noisy clock may be acknowledged, but must never become the baseline
        // for another automatic rewind.
        if !update.intentional_seek
            && !update.intentional_regression
            && (incoming_book_position < previous.book_position_seconds
                || (track.id == previous.track_id
                    && incoming_track_position < previous.position_seconds))
        {
            if track.id != previous.track_id
                || !within_backward_clock_drift(
                    previous,
                    incoming_track_position,
                    incoming_book_position,
                )
            {
                return ProgressDecision::Keep;
            }
            saved.position_seconds = previous.position_seconds;
            saved.book_position_seconds = previous.book_position_seconds;
        }
        backup_previous = previous.book_position_seconds - saved.book_position_seconds
            > PROGRESS_BACKUP_REGRESSION_SECONDS;
    }

    ProgressDecision::Store {
        saved,
        backup_previous,
    }
}

pub(crate) async fn get_progress(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Response, ApiError> {
    require_book_access(&auth, &book_id)?;
    let mut saved = state.progress.get(&auth.id, &book_id).await?;
    // Only a checkpoint without a whole-book position needs the track offsets.
    if let Some(progress) = &mut saved
        && progress.book_position_seconds <= 0.0
        && let Ok(book) = state.library.read().await.book(&book_id)
    {
        *progress = enrich_progress(book, progress);
    }
    Ok(Json(serde_json::to_value(saved)?).into_response())
}

pub(crate) async fn update_progress(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    Json(checkpoint): Json<ProgressCheckpoint>,
) -> Result<Json<ProgressCheckpointResponse>, ApiError> {
    require_book_access(&auth, &book_id)?;
    let now_millis = unix_now_millis();
    if checkpoint
        .recording
        .as_ref()
        .is_some_and(|value| !value.is_valid())
    {
        return Err(ApiError::bad_request(
            "Invalid progress recording identifier or sequence.",
        ));
    }
    let update = &checkpoint.update;
    let book = state.library.read().await.playback_book(&book_id)?;
    let track = book
        .tracks
        .iter()
        .find(|candidate| candidate.id == update.track_id)
        .ok_or(ApiError::not_found("Track not found"))?;

    let decision_checkpoint = checkpoint.clone();
    let decision_track = track.clone();
    let decided_book_id = book.id.clone();
    let decision_book = Arc::clone(&book);
    let (saved, previous) = state
        .progress
        .update_book(&auth.id, &decided_book_id, move |previous| {
            decide_progress_checkpoint(
                &decision_book,
                &decision_track,
                previous,
                &decision_checkpoint,
                now_millis,
            )
        })
        .await?;

    record_progress_bookkeeping(
        &state,
        &auth,
        &book,
        &saved,
        previous.as_ref(),
        ProgressBookkeeping {
            intentional_seek: update.intentional_seek,
            tz_offset_minutes: update.tz_offset_minutes,
            speed: update.speed,
            client: update.client.as_deref(),
            completion_source: Some(CompletionSource::Reached),
        },
    )
    .await;

    let attempted_position =
        clamped_track_position(update.position_seconds, track.duration_seconds);
    let attempted_book_position = validated_book_position_seconds(
        &book,
        track,
        attempted_position,
        update.book_position_seconds,
    );
    let same_position = saved.position_seconds == attempted_position
        && saved.book_position_seconds == attempted_book_position;
    let normalized_drift = !update.intentional_seek
        && !update.intentional_regression
        && within_backward_clock_drift(&saved, attempted_position, attempted_book_position);
    let accepted = previous
        .as_ref()
        .is_none_or(|previous| previous.updated_at != saved.updated_at)
        || (checkpoint
            .recording
            .as_ref()
            .zip(saved.recording.as_ref())
            .is_some_and(|(incoming, stored)| {
                incoming.id == stored.id
                    && incoming.sequence == stored.sequence
                    && incoming.edit_id == stored.edit_id
            })
            && saved.track_id == track.id
            && (same_position || normalized_drift));
    Ok(Json(ProgressCheckpointResponse {
        progress: saved,
        accepted,
    }))
}

/// A place an app sends again by itself because the server never answered it.
/// It may be long outdated, so it must name the revision it followed, and it
/// cannot be a seek, which could undo a finished mark made since. This is a
/// route of its own because servers up to 0.4.0 ignore the revision: they
/// answer 404 here instead of storing the place.
pub(crate) async fn resend_progress(
    state: State<AppState>,
    auth: Extension<AuthUser>,
    book_id: Path<String>,
    Json(checkpoint): Json<ProgressCheckpoint>,
) -> Result<Json<ProgressCheckpointResponse>, ApiError> {
    let update = &checkpoint.update;
    if checkpoint.base_updated_at.is_none()
        || update.intentional_seek
        || update.intentional_regression
    {
        return Err(ApiError::bad_request(
            "Only a place with a base revision and no seek can be sent again.",
        ));
    }
    update_progress(state, auth, book_id, Json(checkpoint)).await
}

pub(crate) struct ProgressBookkeeping<'a> {
    pub(crate) intentional_seek: bool,
    pub(crate) tz_offset_minutes: Option<i32>,
    pub(crate) speed: Option<f64>,
    pub(crate) client: Option<&'a str>,
    pub(crate) completion_source: Option<CompletionSource>,
}

pub(crate) async fn record_progress_bookkeeping(
    state: &AppState,
    auth: &AuthUser,
    book: &Book,
    saved: &Progress,
    previous: Option<&Progress>,
    bookkeeping: ProgressBookkeeping<'_>,
) {
    let tz_offset_minutes = sanitized_tz_offset_minutes(bookkeeping.tz_offset_minutes);
    let previous = previous.map(|previous| enrich_progress(book, previous));
    let previous = previous.as_ref();
    let listened_delta = plausible_listened_delta(previous, saved, bookkeeping.intentional_seek);
    if listened_delta > 0.0 {
        record_activity(state, &auth.id, listened_delta, tz_offset_minutes).await;
        record_listening(
            state,
            &auth.id,
            book,
            saved,
            ListeningCheckpoint {
                listened_seconds: listened_delta,
                tz_offset_minutes,
                speed: sanitized_playback_speed(bookkeeping.speed),
                client: sanitized_client_name(bookkeeping.client),
            },
        )
        .await;
    }

    let was_finished =
        previous.is_some_and(|progress| playback_position_is_finished(book, progress));
    if let Some(source) = bookkeeping.completion_source
        && !was_finished
        && playback_position_is_finished(book, saved)
    {
        record_completion(state, &auth.id, book, source, tz_offset_minutes).await;
    }
}

pub(crate) async fn update_book_completion(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    Json(update): Json<CompletionUpdate>,
) -> Result<Json<BookProgress>, ApiError> {
    require_book_access(&auth, &book_id)?;
    let book = Arc::new(state.library.read().await.book(&book_id)?.clone());
    let first_track = book
        .tracks
        .first()
        .ok_or(ApiError::bad_request("This book has no playable tracks."))?
        .clone();
    let final_position = match (&update.track_id, update.position_seconds) {
        (None, None) => None,
        (Some(track_id), Some(position_seconds)) => {
            let track = book
                .tracks
                .iter()
                .find(|candidate| candidate.id == *track_id)
                .ok_or(ApiError::not_found("Track not found"))?
                .clone();
            let clamped = clamped_track_position(position_seconds, track.duration_seconds);
            Some((track, clamped))
        }
        _ => {
            return Err(ApiError::bad_request(
                "Completion position requires both trackId and positionSeconds.",
            ));
        }
    };
    let records_completion = final_position.is_some();

    let now_millis = unix_now_millis();
    let decision_book = Arc::clone(&book);
    let decision_update = update.clone();
    let completion_book_id = book.id.clone();
    let (saved, previous) = state
        .progress
        .update_book(&auth.id, &completion_book_id, move |previous| {
            decide_completion_write(
                &decision_book,
                &first_track,
                previous,
                &decision_update,
                final_position
                    .as_ref()
                    .map(|(track, position_seconds)| (track, *position_seconds)),
                now_millis,
            )
        })
        .await?;

    let summary = summarize_book_progress(&book, &saved);
    let was_finished = previous
        .as_ref()
        .is_some_and(|progress| playback_position_is_finished(&book, progress));
    if records_completion && update.finished && !was_finished {
        record_completion(
            &state,
            &auth.id,
            &book,
            CompletionSource::Reached,
            sanitized_tz_offset_minutes(update.tz_offset_minutes),
        )
        .await;
    }
    Ok(Json(summary))
}

pub(crate) fn decide_completion_write(
    book: &Book,
    first_track: &Track,
    previous: Option<&Progress>,
    update: &CompletionUpdate,
    final_position: Option<(&Track, f64)>,
    now_millis: u64,
) -> ProgressDecision {
    let mut saved = previous
        .cloned()
        .unwrap_or_else(|| fresh_progress(book, first_track, previous, now_millis));
    if let Some((track, position_seconds)) = final_position {
        saved.track_id = track.id.clone();
        saved.position_seconds = position_seconds;
        saved.book_position_seconds = validated_book_position_seconds(
            book,
            track,
            position_seconds,
            update.book_position_seconds,
        );
        saved.duration_seconds = update.duration_seconds.or(track.duration_seconds);
        saved.updated_at = next_progress_timestamp(previous, now_millis);
    }
    saved.finished_override = Some(update.finished);
    saved.recording = None;
    let backup_previous = previous.is_some_and(|previous| {
        enrich_progress(book, previous).book_position_seconds
            - enrich_progress(book, &saved).book_position_seconds
            > PROGRESS_BACKUP_REGRESSION_SECONDS
    });
    ProgressDecision::Store {
        saved,
        backup_previous,
    }
}

pub(crate) fn sanitized_playback_speed(speed: Option<f64>) -> Option<f64> {
    speed.filter(|rate| rate.is_finite() && (0.25..=4.0).contains(rate))
}

pub(crate) fn sanitized_client_name(client: Option<&str>) -> Option<String> {
    let client = client?;
    (!client.is_empty() && client.len() <= 64 && client.chars().all(|c| c.is_ascii_graphic()))
        .then(|| client.to_string())
}

pub(crate) fn enrich_progress(book: &Book, progress: &Progress) -> Progress {
    let Some(track) = book
        .tracks
        .iter()
        .find(|candidate| candidate.id == progress.track_id)
    else {
        return progress.clone();
    };

    let mut enriched = progress.clone();
    if enriched.book_position_seconds <= 0.0 {
        enriched.book_position_seconds =
            book_position_seconds(book, track, progress.position_seconds);
    }
    enriched
}

pub(crate) async fn visible_books(state: &AppState, auth: &AuthUser) -> Vec<Book> {
    visible_books_where(state, auth, |_| true).await
}

pub(crate) async fn visible_books_where(
    state: &AppState,
    auth: &AuthUser,
    keep: impl Fn(&Book) -> bool,
) -> Vec<Book> {
    state
        .library
        .read()
        .await
        .books
        .iter()
        .filter(|book| can_access_book(auth, &book.id) && keep(book))
        .cloned()
        .collect()
}

pub(crate) async fn books_with_progress(
    state: &AppState,
    auth: &AuthUser,
) -> Result<Vec<Book>, ApiError> {
    let books = visible_books(state, auth).await;
    enrich_books_with_progress(state, auth, books).await
}

pub(crate) async fn enrich_books_with_progress(
    state: &AppState,
    auth: &AuthUser,
    books: Vec<Book>,
) -> Result<Vec<Book>, ApiError> {
    let refs: Vec<&Book> = books.iter().collect();
    let enrichment = ProgressEnrichment::load(state, auth, &refs).await?;
    Ok(books
        .into_iter()
        .map(|book| enrichment.apply(book))
        .collect())
}

/// Audiobookshelf items need only the current reader's progress. Include
/// linked editions so a finish outside the page can still carry over.
/// The native catalogue also includes progress from other sharing readers.
#[derive(Default)]
pub(crate) struct ReaderProgress {
    user_id: String,
    saved_progress: HashMap<String, Progress>,
    finished_works: FinishedWorks,
}

impl ReaderProgress {
    pub(crate) async fn load(
        state: &AppState,
        auth: &AuthUser,
        books: &[&Book],
    ) -> Result<Self, ApiError> {
        Self::load_for(state, auth, &[], books.iter().map(|book| book.id.as_str()))
            .await
            .map(|(reader, _)| reader)
    }

    async fn load_for<'a>(
        state: &AppState,
        auth: &AuthUser,
        sharers: &[(String, String)],
        book_ids: impl ExactSizeIterator<Item = &'a str> + Clone,
    ) -> Result<(Self, Vec<ProgressLookup>), ApiError> {
        if book_ids.len() == 0 {
            return Ok(Default::default());
        }
        let user_ids: HashSet<String> = sharers
            .iter()
            .map(|(id, _)| id.clone())
            .chain(std::iter::once(auth.id.clone()))
            .collect();

        let mut narrow = None;
        if book_ids.len() == 1
            && let Some(id) = book_ids.clone().next()
        {
            let works = state.works.read().await;
            narrow = Self::summary_books(&works, &user_ids, id)
                .map(|books| (books, state.works.stamp()));
        }
        // Never hold the works lock across SQL. A link or restore during the
        // narrow read can introduce a sibling, so retry once without a filter.
        let ((saved_progress, lookups), works) = loop {
            let (books, stamp) = narrow.take().unzip();
            let saved = state.progress.summaries_for_users(&user_ids, books).await?;
            let works = state.works.read().await;
            if stamp.is_none_or(|stamp| state.works.stamp() == stamp) {
                break (saved, works);
            }
        };
        let history = state.reading_history.read().await;
        let finished_works = if saved_progress.is_empty() && history.completions.is_empty() {
            FinishedWorks::default()
        } else {
            FinishedWorks::for_book_ids(
                &works,
                book_ids.collect(),
                &saved_progress,
                &history.completions,
                &user_ids,
            )
        };
        let reader = Self {
            user_id: auth.id.clone(),
            saved_progress,
            finished_works,
        };
        Ok((reader, lookups))
    }

    // FinishedWorks only visits works containing the requested book. If
    // just one of them has other editions, a singleton elsewhere adds no
    // lookup keys. Check all matches, including duplicate links on restore.
    fn summary_books(
        works: &WorkStore,
        user_ids: &HashSet<String>,
        id: &str,
    ) -> Option<SummaryBooks> {
        let mut matches = works
            .works
            .iter()
            .filter(|work| work.book_ids.len() > 1 && work.book_ids.iter().any(|book| book == id));
        let Some(work) = matches.next() else {
            return Some(SummaryBooks::One(id.to_owned()));
        };
        let [a, b] = work.book_ids.as_slice() else {
            return None;
        };
        // Restored reader IDs containing ':' can alias off-page progress keys.
        if a == b || user_ids.iter().any(|user| user.contains(':')) || matches.next().is_some() {
            return None;
        }
        Some(SummaryBooks::Pair(Box::new([a.clone(), b.clone()])))
    }

    // Ratings only appear alongside shared progress. A finish can come from
    // another edition, and so can the rating, even if that edition is gone.
    fn rating_sharer_ids(
        &self,
        sharers: &[(String, String)],
        books: &[(&str, &str)],
        lookups: Vec<ProgressLookup>,
    ) -> HashSet<String> {
        if sharers.is_empty()
            || (self.saved_progress.is_empty() && self.finished_works.finished_at.is_empty())
        {
            return HashSet::new();
        }
        let ids = sharers.iter().map(|(id, _)| id);
        let [(book_id, _)] = books else {
            // Scanning a large finish map can cost more than an empty rating
            // query. Restored IDs with ':' can also share a progress_key.
            const MAX_FINISH_SCAN: usize = 16;
            let finishes = &self.finished_works.finished_at;
            let include_idle = finishes.len() > MAX_FINISH_SCAN
                || lookups.iter().any(|lookup| lookup.user_id.contains(':'));
            // Both lookups and finishes are scoped to the distinct sharers
            // plus the requester. A completion alone can supply a finish.
            let sharer_count = lookups.len().saturating_sub(1);
            let mut selected = HashSet::with_capacity(sharer_count);
            for lookup in lookups {
                if (include_idle || lookup.has_rows) && *lookup.user_id != self.user_id {
                    selected.insert(lookup.user_id.into_string());
                }
            }
            if selected.len() == sharer_count {
                return selected;
            }
            for (owner, _) in finishes.keys() {
                if owner == &self.user_id || selected.contains(owner) {
                    continue;
                }
                selected.insert(owner.clone());
                if selected.len() == sharer_count {
                    break;
                }
            }
            return selected;
        };
        ids.filter(|id| {
            self.saved_progress.contains_key(&progress_key(id, book_id))
                || self.finished_works.finished_at(id, book_id).is_some()
        })
        .cloned()
        .collect()
    }

    pub(crate) fn for_book(&self, book: &Book) -> Option<BookProgress> {
        progress_for_reader(
            book,
            &self.user_id,
            &self.saved_progress,
            &self.finished_works,
        )
    }

    pub(crate) fn for_catalogue_book(&self, book: &Book) -> Result<Option<BookProgress>, ApiError> {
        check_catalogue_book(book)?;
        Ok(self.for_book(book))
    }
}

#[derive(Default)]
pub(crate) struct ProgressEnrichment {
    reader: ReaderProgress,
    own_gains: HashMap<String, BookVolumeSetting>,
    analyses: HashMap<String, AudioAnalysis>,
    sharers: Vec<(String, String)>,
    shared_ratings: SharedRatings,
}
impl ProgressEnrichment {
    pub(crate) async fn load(
        state: &AppState,
        auth: &AuthUser,
        books: &[&Book],
    ) -> Result<Self, ApiError> {
        let keys: Vec<(&str, &str)> = books
            .iter()
            .map(|book| (book.id.as_str(), book.audio_fingerprint.as_str()))
            .collect();
        Self::load_for(state, auth, &keys).await
    }

    /// `load` from each book's id and audio fingerprint, which is all it
    /// reads, so a caller can let go of the catalogue while this waits on
    /// the database.
    pub(crate) async fn load_for(
        state: &AppState,
        auth: &AuthUser,
        books: &[(&str, &str)],
    ) -> Result<Self, ApiError> {
        if books.is_empty() {
            return Ok(Self::default());
        }
        let own_gains = if let [(book_id, _)] = books {
            HashMap::from([(
                (*book_id).to_owned(),
                state.book_settings.get(&auth.id, book_id).await?,
            )])
        } else {
            state.book_settings.list_for_user(&auth.id).await?
        };
        let analyses = state
            .audio_analysis
            .current_for(books.iter().copied())
            .await;
        let sharers = progress_sharers(state, auth).await;
        let (reader, lookups) = ReaderProgress::load_for(
            state,
            auth,
            &sharers,
            books.iter().map(|(book_id, _)| *book_id),
        )
        .await?;
        let sharer_ids = reader.rating_sharer_ids(&sharers, books, lookups);
        let shared_ratings = if sharer_ids.is_empty() {
            SharedRatings::default()
        } else {
            let work_by_book = state.works.read().await.book_to_work();
            let rows = load_shared_rating_rows(state, sharer_ids).await?;
            match books {
                [(id, _)] => SharedRatings::for_book(rows, work_by_book, id),
                _ => SharedRatings::new(rows, work_by_book),
            }
        };
        Ok(Self {
            reader,
            own_gains,
            analyses,
            sharers,
            shared_ratings,
        })
    }
    pub(crate) fn apply(&self, mut book: Book) -> Book {
        book.progress = self.reader.for_book(&book);
        book.shared_progress = collect_shared_progress(
            &book,
            &self.reader.saved_progress,
            &self.sharers,
            &self.reader.finished_works,
            &self.shared_ratings,
        );
        let setting = self.own_gains.get(&book.id).copied().unwrap_or_default();
        book.audio_analysis = self.analyses.get(&book.id).cloned();
        (book.volume_gain, book.volume_gain_source) = resolve_volume_gain(
            setting.manual_gain,
            setting.auto_volume,
            book.audio_analysis
                .as_ref()
                .map(|analysis| analysis.suggested_gain),
        );
        book.auto_volume = setting.auto_volume;
        book
    }

    /// Borrowing catalogue projection for `GET /api/books`: avoids cloning the
    /// book or double-serializing via `check_catalogue_book` (the spool bounds
    /// each serialized item directly), and drops per-track/raw metadata that
    /// is duplicated or unused in library listings.
    pub(crate) fn catalogue_view<'a>(&'a self, book: &'a Book) -> CatalogueBook<'a> {
        let progress = self.reader.for_book(book);
        let shared_progress = collect_shared_progress(
            book,
            &self.reader.saved_progress,
            &self.sharers,
            &self.reader.finished_works,
            &self.shared_ratings,
        );
        let setting = self.own_gains.get(&book.id).copied().unwrap_or_default();
        let audio_analysis = self.analyses.get(&book.id);
        let (volume_gain, volume_gain_source) = resolve_volume_gain(
            setting.manual_gain,
            setting.auto_volume,
            audio_analysis.map(|analysis| analysis.suggested_gain),
        );
        CatalogueBook {
            id: &book.id,
            title: &book.title,
            author: book.author.as_deref(),
            narrator: book.narrator.as_deref(),
            duration_seconds: book.duration_seconds,
            track_count: book.track_count,
            cover_art_url: book.cover_art_url.as_deref(),
            has_cover_override: book.has_cover_override,
            cover_art_content_type: book.cover_art_content_type.as_deref(),
            description: book.description.as_deref(),
            genres: &book.genres,
            tags: &book.tags,
            published_date: book.published_date.as_deref(),
            asin: book.asin.as_deref(),
            added_at: &book.added_at,
            reading_file: book.reading_file.as_ref(),
            companions: &book.companions,
            sync_file: book.sync_file.as_ref(),
            chapters: &book.chapters,
            metadata: CatalogueMetadataSummary::from(&book.metadata),
            tracks: CatalogueTracks(&book.tracks),
            progress,
            shared_progress,
            volume_gain,
            volume_gain_source,
            auto_volume: setting.auto_volume,
            audio_analysis,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogueBook<'a> {
    id: &'a str,
    title: &'a str,
    author: Option<&'a str>,
    narrator: Option<&'a str>,
    duration_seconds: Option<f64>,
    track_count: usize,
    cover_art_url: Option<&'a str>,
    has_cover_override: bool,
    cover_art_content_type: Option<&'a str>,
    description: Option<&'a str>,
    genres: &'a [String],
    tags: &'a [BookTag],
    published_date: Option<&'a str>,
    asin: Option<&'a str>,
    added_at: &'a str,
    reading_file: Option<&'a ReadingFile>,
    companions: &'a [CompanionFile],
    sync_file: Option<&'a SyncFile>,
    chapters: &'a [Chapter],
    metadata: CatalogueMetadataSummary<'a>,
    tracks: CatalogueTracks<'a>,
    progress: Option<BookProgress>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    shared_progress: Vec<SharedProgress>,
    volume_gain: f64,
    volume_gain_source: VolumeGainSource,
    auto_volume: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_analysis: Option<&'a AudioAnalysis>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogueMetadataSummary<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    album: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtitle: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    publisher: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    series: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    series_position: Option<&'a str>,
}

impl<'a> From<&'a MetadataSummary> for CatalogueMetadataSummary<'a> {
    fn from(summary: &'a MetadataSummary) -> Self {
        Self {
            album: summary.album.as_deref(),
            subtitle: summary.subtitle.as_deref(),
            publisher: summary.publisher.as_deref(),
            language: summary.language.as_deref(),
            series: summary.series.as_deref(),
            series_position: summary.series_position.as_deref(),
        }
    }
}

struct CatalogueTracks<'a>(&'a [Track]);

impl Serialize for CatalogueTracks<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(CatalogueTrack::from))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogueTrack<'a> {
    id: &'a str,
    title: &'a str,
    file_name: &'a str,
    index: usize,
    duration_seconds: Option<f64>,
    stream_url: &'a str,
    // The real per-track metadata and chapters stay on the single-book detail.
    // Older app builds bundle web code that reads `track.metadata.album` and
    // `track.chapters` without a guard, so the listing keeps empty stand-ins
    // rather than dropping the keys and crashing those clients.
    metadata: EmptyObject,
    chapters: [(); 0],
}

#[derive(Serialize)]
struct EmptyObject {}

impl<'a> From<&'a Track> for CatalogueTrack<'a> {
    fn from(track: &'a Track) -> Self {
        Self {
            id: &track.id,
            title: &track.title,
            file_name: &track.file_name,
            index: track.index,
            duration_seconds: track.duration_seconds,
            stream_url: &track.stream_url,
            metadata: EmptyObject {},
            chapters: [],
        }
    }
}

pub(crate) async fn book_with_progress(
    state: &AppState,
    auth: &AuthUser,
    book: Book,
) -> Result<Book, ApiError> {
    Ok(enrich_books_with_progress(state, auth, vec![book])
        .await?
        .pop()
        .expect("one book was provided"))
}

pub(crate) async fn progress_sharers(state: &AppState, auth: &AuthUser) -> Vec<(String, String)> {
    let users = state.users.read().await;
    visible_sharers(&users.users, auth)
}

pub(crate) fn visible_sharers(users: &[User], auth: &AuthUser) -> Vec<(String, String)> {
    if !auth.share_progress {
        return Vec::new();
    }
    users
        .iter()
        .filter(|user| user.share_progress && user.id != auth.id)
        .map(|user| (user.id.clone(), user.username.clone()))
        .collect()
}

#[derive(Default)]
pub(crate) struct FinishedWorks {
    work_by_book: HashMap<String, String>,
    finished_at: HashMap<(String, String), String>,
}

impl FinishedWorks {
    #[cfg(test)]
    pub(crate) fn new(
        works: &WorkStore,
        books: &[Book],
        saved_progress: &HashMap<String, Progress>,
        completions: &[CompletionEvent],
        user_ids: &HashSet<String>,
    ) -> Self {
        Self::for_book_ids(
            works,
            books.iter().map(|book| book.id.as_str()).collect(),
            saved_progress,
            completions,
            user_ids,
        )
    }

    fn for_book_ids(
        works: &WorkStore,
        requested: HashSet<&str>,
        saved_progress: &HashMap<String, Progress>,
        completions: &[CompletionEvent],
        user_ids: &HashSet<String>,
    ) -> Self {
        let mut index = Self::default();
        for work in works.works.iter().filter(|work| {
            work.book_ids
                .iter()
                .any(|id| requested.contains(id.as_str()))
        }) {
            for book_id in &work.book_ids {
                index.work_by_book.insert(book_id.clone(), work.id.clone());
            }
            for user_id in user_ids {
                for book_id in &work.book_ids {
                    let Some(saved) = saved_progress.get(&progress_key(user_id, book_id)) else {
                        continue;
                    };
                    let finished = match saved.finished_override {
                        Some(choice) => choice,
                        None => {
                            let position = saved.book_position_seconds.max(0.0);
                            let remaining = work
                                .duration_seconds
                                .map(|duration| (duration - position).max(0.0));
                            book_progress_status(work.duration_seconds, remaining, position, None)
                                == BookProgressStatus::Finished
                        }
                    };
                    if finished {
                        index.record(user_id, &work.id, &saved.updated_at);
                    }
                }
            }
        }
        for completion in completions {
            if !user_ids.contains(&completion.user_id) {
                continue;
            }
            // A single-book query can return no positions even with a long history.
            if !saved_progress.is_empty()
                && saved_progress
                    .get(&progress_key(&completion.user_id, &completion.book_id))
                    .is_some_and(|saved| saved.finished_override == Some(false))
            {
                continue;
            }
            if let Some(work_id) = index.work_by_book.get(&completion.book_id).cloned() {
                index.record(
                    &completion.user_id,
                    &work_id,
                    &completion.finished_at_ms.to_string(),
                );
            }
        }
        index
    }

    fn record(&mut self, user_id: &str, work_id: &str, updated_at: &str) {
        let key = (user_id.to_string(), work_id.to_string());
        let latest = self.finished_at.entry(key).or_default();
        if progress_timestamp_millis(updated_at) >= progress_timestamp_millis(latest) {
            *latest = updated_at.to_string();
        }
    }

    fn finished_at(&self, user_id: &str, book_id: &str) -> Option<&str> {
        if self.finished_at.is_empty() {
            return None;
        }
        let work_id = self.work_by_book.get(book_id)?;
        self.finished_at
            .get(&(user_id.to_string(), work_id.clone()))
            .map(String::as_str)
    }
}

pub(crate) fn progress_for_reader(
    book: &Book,
    user_id: &str,
    saved_progress: &HashMap<String, Progress>,
    finished_works: &FinishedWorks,
) -> Option<BookProgress> {
    if saved_progress.is_empty() && finished_works.finished_at.is_empty() {
        return None;
    }
    let saved = saved_progress.get(&progress_key(user_id, &book.id));
    let current = saved.map(|progress| summarize_book_progress(book, progress));
    if saved.is_some_and(|progress| progress.finished_override.is_some())
        || current
            .as_ref()
            .is_some_and(|progress| progress.status != BookProgressStatus::NotStarted)
    {
        return current;
    }
    let Some(updated_at) = finished_works.finished_at(user_id, &book.id) else {
        return current;
    };
    let duration = book
        .duration_seconds
        .filter(|duration| *duration > 0.0)
        .or_else(|| known_duration_from_tracks(book));
    Some(BookProgress {
        status: BookProgressStatus::Finished,
        finished_override: None,
        book_position_seconds: 0.0,
        duration_seconds: duration,
        remaining_seconds: duration,
        percent_complete: duration.map(|_| 0.0),
        updated_at: updated_at.to_string(),
    })
}

pub(crate) fn collect_shared_progress(
    book: &Book,
    saved_progress: &HashMap<String, Progress>,
    sharers: &[(String, String)],
    finished_works: &FinishedWorks,
    ratings: &SharedRatings,
) -> Vec<SharedProgress> {
    let mut entries: Vec<SharedProgress> = sharers
        .iter()
        .filter_map(|(user_id, username)| {
            let summary = progress_for_reader(book, user_id, saved_progress, finished_works)?;
            if summary.status == BookProgressStatus::NotStarted {
                return None;
            }
            Some(SharedProgress {
                user_id: user_id.clone(),
                username: username.clone(),
                status: summary.status,
                percent_complete: summary.percent_complete,
                updated_at: summary.updated_at,
                rating: ratings.for_reader(user_id, &book.id),
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        let rank = |entry: &SharedProgress| match entry.status {
            BookProgressStatus::Finished => 0,
            BookProgressStatus::InProgress => 1,
            BookProgressStatus::NotStarted => 2,
        };
        rank(a).cmp(&rank(b)).then_with(|| {
            b.percent_complete
                .unwrap_or(0.0)
                .partial_cmp(&a.percent_complete.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    entries
}

pub(crate) fn summarize_book_progress(book: &Book, progress: &Progress) -> BookProgress {
    let enriched = enrich_progress(book, progress);
    let duration = book
        .duration_seconds
        .filter(|duration| *duration > 0.0)
        .or_else(|| known_duration_from_tracks(book));
    let position = duration
        .map(|duration| enriched.book_position_seconds.clamp(0.0, duration))
        .unwrap_or_else(|| enriched.book_position_seconds.max(0.0));
    let remaining = duration.map(|duration| (duration - position).max(0.0));
    let percent_complete = duration
        .filter(|duration| *duration > 0.0)
        .map(|duration| ((position / duration) * 100.0).clamp(0.0, 100.0));
    let status = book_progress_status(duration, remaining, position, enriched.finished_override);

    BookProgress {
        status,
        finished_override: enriched.finished_override,
        book_position_seconds: position,
        duration_seconds: duration,
        remaining_seconds: remaining,
        percent_complete,
        updated_at: enriched.updated_at,
    }
}

pub(crate) fn playback_position_is_finished(book: &Book, progress: &Progress) -> bool {
    let mut position_only = progress.clone();
    position_only.finished_override = None;
    summarize_book_progress(book, &position_only).status == BookProgressStatus::Finished
}

pub(crate) fn reached_position_seconds(book: &Book, progress: &Progress) -> f64 {
    summarize_book_progress(book, progress)
        .book_position_seconds
        .max(0.0)
}

pub(crate) fn book_progress_status(
    duration: Option<f64>,
    remaining: Option<f64>,
    position: f64,
    finished_override: Option<bool>,
) -> BookProgressStatus {
    match finished_override {
        Some(true) => BookProgressStatus::Finished,
        Some(false) if position > 0.0 => BookProgressStatus::InProgress,
        Some(false) => BookProgressStatus::NotStarted,
        None => match (duration, remaining, position) {
            (Some(duration), Some(remaining), _) if duration > 0.0 && remaining <= 30.0 => {
                BookProgressStatus::Finished
            }
            (Some(duration), _, position) if duration > 0.0 && position / duration >= 0.995 => {
                BookProgressStatus::Finished
            }
            (_, _, position) if position > 0.0 => BookProgressStatus::InProgress,
            _ => BookProgressStatus::NotStarted,
        },
    }
}

pub(crate) fn known_duration_from_tracks(book: &Book) -> Option<f64> {
    if book.tracks.is_empty() {
        return None;
    }
    book.tracks.iter().try_fold(0.0, |total, track| {
        track
            .duration_seconds
            .filter(|duration| *duration > 0.0)
            .map(|duration| total + duration)
    })
}

pub(crate) fn book_position_seconds(book: &Book, track: &Track, position_seconds: f64) -> f64 {
    let track_offset = book
        .tracks
        .iter()
        .take_while(|candidate| candidate.id != track.id)
        .map(|candidate| candidate.duration_seconds.unwrap_or(0.0))
        .sum::<f64>();
    track_offset + position_seconds.max(0.0)
}

pub(crate) fn clamped_track_position(position_seconds: f64, duration_seconds: Option<f64>) -> f64 {
    let position = position_seconds.max(0.0);
    duration_seconds
        .filter(|duration| *duration > 0.0)
        .map(|duration| position.min(duration))
        .unwrap_or(position)
}

pub(crate) fn validated_book_position_seconds(
    book: &Book,
    track: &Track,
    position_seconds: f64,
    reported: Option<f64>,
) -> f64 {
    let prefix_is_known = book
        .tracks
        .iter()
        .take_while(|candidate| candidate.id != track.id)
        .all(|candidate| {
            candidate
                .duration_seconds
                .is_some_and(|duration| duration > 0.0)
        });
    if prefix_is_known {
        book_position_seconds(book, track, position_seconds)
    } else {
        reported
            .unwrap_or_else(|| book_position_seconds(book, track, position_seconds))
            .max(0.0)
    }
}

pub(crate) const PROGRESS_STALE_WRITE_SLACK_SECONDS: f64 = 300.0;

pub(crate) const PROGRESS_BACKUP_REGRESSION_SECONDS: f64 = 300.0;

pub(crate) const PROGRESS_AUTOMATIC_REGRESSION_SLACK_SECONDS: f64 = 2.0;

pub(crate) const PROGRESS_BACKUPS_PER_BOOK: usize = 20;

pub(crate) const PROGRESS_NEAR_ZERO_SECONDS: f64 = 60.0;

pub(crate) fn carried_finished_override(
    previous: Option<&Progress>,
    incoming_book_position: f64,
    intentional_seek: bool,
) -> Option<bool> {
    let previous = previous?;
    let restarting = intentional_seek
        && previous.finished_override == Some(true)
        && incoming_book_position < PROGRESS_NEAR_ZERO_SECONDS;
    if restarting {
        None
    } else {
        previous.finished_override
    }
}

pub(crate) fn plausible_listened_delta(
    previous: Option<&Progress>,
    saved: &Progress,
    intentional_seek: bool,
) -> f64 {
    let Some(previous) = previous else {
        return 0.0;
    };
    if intentional_seek {
        return 0.0;
    }
    let position_delta = (saved.book_position_seconds - previous.book_position_seconds).max(0.0);
    if position_delta <= 0.0 {
        return 0.0;
    }
    let previous_timestamp = progress_timestamp_seconds(&previous.updated_at);
    let saved_timestamp = progress_timestamp_seconds(&saved.updated_at);
    let elapsed = (saved_timestamp - previous_timestamp).max(0.0);
    position_delta.min(elapsed * 2.1 + 5.0)
}

pub(crate) fn progress_timestamp_seconds(value: &str) -> f64 {
    let numeric = value.parse::<f64>().unwrap_or(0.0);
    if numeric >= 1_000_000_000_000.0 {
        numeric / 1000.0
    } else {
        numeric
    }
}

pub(crate) fn progress_timestamp_millis(value: &str) -> u64 {
    if let Ok(integer) = value.parse::<u64>() {
        return if integer < 1_000_000_000_000 {
            integer * 1000
        } else {
            integer
        };
    }
    let numeric = value.parse::<f64>().unwrap_or(0.0).max(0.0);
    if numeric >= 1_000_000_000_000.0 {
        numeric.floor() as u64
    } else {
        (numeric * 1000.0).floor() as u64
    }
}

pub(crate) fn fresh_progress(
    book: &Book,
    first_track: &Track,
    previous: Option<&Progress>,
    now_millis: u64,
) -> Progress {
    Progress {
        recording: None,
        book_id: book.id.clone(),
        track_id: first_track.id.clone(),
        position_seconds: 0.0,
        book_position_seconds: 0.0,
        duration_seconds: first_track.duration_seconds,
        updated_at: next_progress_timestamp(previous, now_millis),
        finished_override: None,
    }
}

pub(crate) fn next_progress_timestamp(previous: Option<&Progress>, now_millis: u64) -> String {
    let previous_millis = previous.map_or(0, |row| {
        let millis = progress_timestamp_millis(&row.updated_at);
        // Legacy decimal or exponent notation can round down by more than one
        // millisecond above binary64's exact integer range.
        if millis >= (1 << 53) && row.updated_at.parse::<u64>().is_err() {
            return (millis as f64).next_up() as u64;
        }
        millis
    });
    now_millis
        .max(previous_millis.saturating_add(1))
        .to_string()
}

pub(crate) fn progress_write_is_stale(stored_updated_at: &str, incoming_seconds: f64) -> bool {
    let stored = progress_timestamp_seconds(stored_updated_at);
    incoming_seconds + PROGRESS_STALE_WRITE_SLACK_SECONDS < stored
}

pub(crate) fn progress_write_is_suspect_reset(
    previous_book_position: f64,
    incoming_book_position: f64,
    intentional: bool,
) -> bool {
    !intentional
        && incoming_book_position < PROGRESS_NEAR_ZERO_SECONDS
        && previous_book_position - incoming_book_position > PROGRESS_BACKUP_REGRESSION_SECONDS
}

// A missing duration on a preceding track makes the reported book clock
// independent of the track clock. Check both before acknowledging drift.
fn within_backward_clock_drift(saved: &Progress, track_position: f64, book_position: f64) -> bool {
    let within_drift = |previous, incoming| {
        incoming <= previous
            && !progress_write_is_unintentional_regression(previous, incoming, false)
    };
    within_drift(saved.position_seconds, track_position)
        && within_drift(saved.book_position_seconds, book_position)
}

pub(crate) fn progress_write_is_unintentional_regression(
    previous_book_position: f64,
    incoming_book_position: f64,
    intentional_seek: bool,
) -> bool {
    !intentional_seek
        && incoming_book_position + PROGRESS_AUTOMATIC_REGRESSION_SLACK_SECONDS
            < previous_book_position
}

#[cfg(test)]
mod catalogue_preparation_tests {
    use super::*;

    #[test]
    fn an_edition_pair_must_cover_all_linked_progress_keys() {
        let mut works: WorkStore = serde_json::from_value(serde_json::json!({"works": [
            {"id": "pair", "title": "Book", "createdAtMs": 1, "bookIds": ["old", "new"]},
            {"id": "copy", "title": "Book", "createdAtMs": 2, "bookIds": ["new"]}
        ]}))
        .unwrap();
        let readers = HashSet::from(["a".to_owned()]);
        assert!(matches!(
            ReaderProgress::summary_books(&works, &readers, "new"),
            Some(SummaryBooks::Pair(ids)) if ids[0] == "old" && ids[1] == "new"
        ));
        let restored = HashSet::from(["a".to_owned(), "a:book:b".to_owned()]);
        assert!(ReaderProgress::summary_books(&works, &restored, "new").is_none());

        works.works[1].book_ids.push("third".into());
        assert!(ReaderProgress::summary_books(&works, &readers, "new").is_none());
        works.works.swap(0, 1);
        assert!(ReaderProgress::summary_books(&works, &readers, "new").is_none());
    }

    #[test]
    fn shared_ratings_need_progress_but_a_finish_alone_counts() {
        let mut reader = ReaderProgress {
            user_id: "me".into(),
            ..Default::default()
        };
        let lookups = |me: &str, other: &str, saved: bool| {
            [me, "a", other]
                .map(|id| ProgressLookup {
                    user_id: id.into(),
                    has_rows: saved && id == "a",
                })
                .into()
        };
        let sharers = [("a".into(), "Ana".into()), ("b".into(), "Ben".into())];
        let books = [("book", ""), ("other", "")];
        let ids = || lookups("me", "b", false);
        assert!(reader.rating_sharer_ids(&sharers, &books, ids()).is_empty());

        reader
            .finished_works
            .work_by_book
            .insert("book".into(), "work".into());
        reader.finished_works.record("me", "work", "1");
        assert!(reader.rating_sharer_ids(&sharers, &books, ids()).is_empty());

        reader.finished_works.record("a", "work", "1");
        assert_eq!(
            reader.rating_sharer_ids(&sharers, &books[..1], ids()),
            HashSet::from(["a".to_owned()])
        );
        assert!(
            reader
                .rating_sharer_ids(&sharers, &books[1..], ids())
                .is_empty()
        );
        assert_eq!(
            reader.rating_sharer_ids(&sharers, &books, ids()),
            HashSet::from(["a".to_owned()])
        );

        reader.finished_works.finished_at.clear();
        reader.saved_progress.insert(
            progress_key("a", "book"),
            Progress {
                book_id: "book".into(),
                track_id: "track".into(),
                position_seconds: 1.0,
                book_position_seconds: 1.0,
                duration_seconds: Some(20.0),
                updated_at: "1".into(),
                finished_override: Some(false),
                recording: None,
            },
        );
        assert_eq!(
            reader.rating_sharer_ids(&sharers, &books, lookups("me", "b", true)),
            HashSet::from(["a".to_owned()])
        );
        reader.finished_works.record("b", "work", "2");
        assert_eq!(
            reader.rating_sharer_ids(&sharers, &books, lookups("me", "b", true)),
            HashSet::from(["a".to_owned(), "b".to_owned()])
        );
        reader.finished_works = FinishedWorks::default();
        let unusual = lookups("me", "b:c", true);
        let restored = [("a".into(), "Ana".into()), ("b:c".into(), "Ben".into())];
        assert_eq!(
            reader.rating_sharer_ids(&restored, &books, unusual).len(),
            2
        );
        reader.user_id = "m:e".into();
        let unusual = lookups("m:e", "b", true);
        assert_eq!(reader.rating_sharer_ids(&sharers, &books, unusual).len(), 2);
    }

    #[test]
    fn oversized_catalogue_preparation_rejects_before_cloning_nested_metadata() {
        let reader = ReaderProgress::default();
        let track = Track {
            id: "track".into(),
            title: "Track".into(),
            file_name: "track.mp3".into(),
            index: 0,
            duration_seconds: None,
            stream_url: "/stream".into(),
            chapters: Vec::new(),
            metadata: MetadataSummary {
                description: Some("x".repeat(8 * 1024 * 1024)),
                ..Default::default()
            },
        };
        let book = Book {
            id: "book".into(),
            title: "Oversized nested metadata".into(),
            author: None,
            narrator: None,
            duration_seconds: None,
            track_count: 1,
            cover_art_url: None,
            has_cover_override: false,
            cover_art_content_type: None,
            description: None,
            genres: Vec::new(),
            tags: Vec::new(),
            published_date: None,
            asin: None,
            added_at: "0".into(),
            reading_file: None,
            companions: Vec::new(),
            sync_file: None,
            chapters: Vec::new(),
            metadata: MetadataSummary::default(),
            tracks: vec![track],
            progress: None,
            shared_progress: Vec::new(),
            volume_gain: BOOK_VOLUME_GAIN_DEFAULT,
            volume_gain_source: VolumeGainSource::Default,
            auto_volume: true,
            audio_analysis: None,
            audio_fingerprint: String::new(),
        };
        let (result, allocated) =
            crate::test_alloc::allocated_bytes(|| reader.for_catalogue_book(&book));
        assert!(
            allocated < 64 * 1024,
            "preparation allocated {allocated} bytes before rejecting an oversized book"
        );
        assert_eq!(result.unwrap_err().status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn unfinished_works_need_no_lookup_key() {
        let mut works = FinishedWorks::default();
        works.work_by_book.insert("book".into(), "work".into());
        let (finish, bytes) =
            crate::test_alloc::allocated_bytes(|| works.finished_at("reader", "book"));
        assert_eq!(finish, None);
        assert_eq!(bytes, 0);

        works.record("reader", "work", "123");
        assert_eq!(works.finished_at("reader", "book"), Some("123"));
    }
}

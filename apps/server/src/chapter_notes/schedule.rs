use super::*;
use crate::sync_schedule::{MAX_LATENESS_MS, advance_occurrence, next_occurrence};

static SCHEDULE_LOCK: Mutex<()> = Mutex::const_new(());

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScheduleRule {
    enabled: bool,
    local_time: String,
    time_zone: String,
    books_per_run: usize,
}

impl Default for ScheduleRule {
    fn default() -> Self {
        Self {
            enabled: false,
            local_time: "02:00".into(),
            time_zone: String::new(),
            books_per_run: 2,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Schedule {
    #[serde(flatten)]
    rule: ScheduleRule,
    next_run_at: Option<u64>,
    last_queued: Option<usize>,
    last_error: Option<String>,
    // Rotate through the library so a book that keeps failing cannot stall the backlog.
    cursor: Option<String>,
}

fn path(state: &AppState) -> PathBuf {
    state
        .database_path
        .with_file_name("chapter-notes-schedule.json")
}

async fn load(state: &AppState) -> Result<Schedule, ApiError> {
    match fs::read(path(state)).await {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Schedule::default()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn get(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<Schedule>, ApiError> {
    require_owner(&auth)?;
    Ok(Json(load(&state).await?))
}

pub(crate) async fn set(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(rule): Json<ScheduleRule>,
) -> Result<Json<Schedule>, ApiError> {
    require_owner(&auth)?;
    let _lock = SCHEDULE_LOCK.lock().await;
    if !(1..=100).contains(&rule.books_per_run) {
        return Err(ApiError::bad_request(
            "Choose between 1 and 100 books per run.",
        ));
    }
    let settings = load_settings(&state).await;
    if !settings.enabled {
        return Err(ApiError::not_found(EXPERIMENT_OFF));
    }
    if rule.enabled && settings.provider.is_none() {
        return Err(ApiError::bad_request(
            "Save a model before scheduling chapter notes.",
        ));
    }
    let next = next_occurrence(&rule.local_time, &rule.time_zone, unix_now_millis())?;
    let mut schedule = load(&state).await?;
    // Saving the same rule during its due window must not skip that run.
    if !rule.enabled {
        schedule.next_run_at = None;
    } else if schedule.next_run_at.is_none()
        || !schedule.rule.enabled
        || rule.local_time != schedule.rule.local_time
        || rule.time_zone != schedule.rule.time_zone
    {
        schedule.next_run_at = Some(next);
        schedule.last_error = None;
    }
    schedule.rule = rule;
    write_json_atomic(&path(&state), &schedule).await?;
    Ok(Json(schedule))
}

async fn written_chapter_indices(
    state: &AppState,
) -> Result<HashMap<String, HashSet<usize>>, ApiError> {
    state
        .database
        .read(|db| {
            let mut query = db.prepare(
                "SELECT documents.name, json_extract(chapter.value, '$.index')
                 FROM documents, json_each(documents.payload, '$.chapters') AS chapter
                 WHERE documents.name GLOB ?1
                   AND json_type(chapter.value, '$.summary') = 'text'
                   AND json_type(chapter.value, '$.index') = 'integer'
                   AND json_extract(chapter.value, '$.index') >= 0",
            )?;
            let mut books = HashMap::<String, HashSet<usize>>::new();
            let mut rows = query.query([format!("{NOTES_DOCUMENT_PREFIX}*")])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                books
                    .entry(name.trim_start_matches(NOTES_DOCUMENT_PREFIX).to_string())
                    .or_default()
                    .insert(row.get(1)?);
            }
            Ok(books)
        })
        .await
}

pub(crate) async fn tick(state: &AppState, now: u64) -> Result<(), ApiError> {
    let _lock = SCHEDULE_LOCK.lock().await;
    let mut schedule = load(state).await?;
    let Some(due) = schedule
        .next_run_at
        .filter(|&due| schedule.rule.enabled && now >= due)
    else {
        return Ok(());
    };
    if !state.library.read().await.catalogue_ready {
        return Ok(());
    }

    schedule.next_run_at = Some(advance_occurrence(
        &schedule.rule.local_time,
        &schedule.rule.time_zone,
        due,
        now,
    )?);
    let settings = load_settings(state).await;
    schedule.last_error = if !settings.enabled || settings.provider.is_none() {
        Some("Turn on Chapter Notes and save a model to run the schedule.".into())
    } else if now - due > MAX_LATENESS_MS {
        Some("The server missed the scheduled run by more than 15 minutes.".into())
    } else {
        None
    };
    if schedule.last_error.is_some() {
        schedule.last_queued = None;
        return write_json_atomic(&path(state), &schedule).await;
    }

    let can_transcribe = transcription_tools(state).await.is_some();
    let mut candidates: Vec<(String, usize)> = {
        let library = state.library.read().await;
        library
            .books
            .iter()
            .filter(|book| {
                library.sync_paths.contains_key(&book.id)
                    || (can_transcribe
                        && !book.tracks.is_empty()
                        && book.tracks.iter().all(|track| {
                            track.duration_seconds.is_some()
                                && library.track_paths.contains_key(&track.id)
                        }))
            })
            .map(|book| (book.id.clone(), book.chapters.len().max(1)))
            .collect()
    };
    candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    if let Some(cursor) = &schedule.cursor {
        let start = candidates.partition_point(|(id, _)| id <= cursor);
        candidates.rotate_left(start);
    }

    let mut generations = GENERATIONS.lock().await;
    let written = written_chapter_indices(state).await?;
    let selected: Vec<_> = candidates
        .into_iter()
        .filter(|(id, total)| {
            !generation_active(&generations, id)
                && !written
                    .get(id)
                    .is_some_and(|indices| (0..*total).all(|index| indices.contains(&index)))
        })
        .take(schedule.rule.books_per_run)
        .collect();
    if let Some((last, _)) = selected.last() {
        schedule.cursor = Some(last.clone());
    }

    // Claim the day's slot before starting any jobs. A restart can resume
    // missing books on the next run without repeating a batch that already started.
    schedule.last_queued = None;
    write_json_atomic(&path(state), &schedule).await?;
    schedule.last_queued = Some(selected.len());
    for (id, total) in selected {
        queue_generation(
            state,
            &mut generations,
            id,
            total,
            GenerationMode::Scheduled,
        );
    }
    drop(generations);
    write_json_atomic(&path(state), &schedule).await
}

pub(crate) fn start(state: AppState) {
    let mut shutdown = state.shutdown.subscribe();
    let server = crate::library_migration::LiveServer::new(state);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            tokio::select! {
                _ = crate::wait_for_shutdown(&mut shutdown) => break,
                _ = interval.tick() => {
                    if let Err(error) = tick(&server.snapshot(), unix_now_millis()).await {
                        tracing::error!(?error, "could not process the chapter notes schedule");
                    }
                }
            }
        }
    });
}

use crate::*;

use super::*;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct SyncMapQuery {
    pub(crate) href: Option<String>,
    pub(crate) words: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncChapterIndex {
    href: String,
    start_seconds: f64,
    end_seconds: f64,
    fragment_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncMapIndex {
    version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    precision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    generated_at: Option<String>,
    total_fragments: usize,
    chapters: Vec<SyncChapterIndex>,
}

const MAX_SLICED_SYNC_MAP_BYTES: u64 = 32 * 1024 * 1024;

fn normalize_sync_href(value: &str) -> &str {
    value
        .split('#')
        .next()
        .unwrap_or(value)
        .trim()
        .trim_start_matches("./")
        .trim_start_matches('/')
}

fn strip_words_requested(words: Option<&str>) -> bool {
    words.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no"
        )
    })
}

async fn resolve_sync_file_path(
    state: &AppState,
    auth: &AuthUser,
    book_id: &str,
) -> Result<PathBuf, ApiError> {
    require_book_access(auth, book_id)?;
    let library = state.library.read().await;
    let book = library.book(book_id)?;
    let book_id = sync_file_book_id(&book.id)?;
    library
        .sync_paths
        .get(&book_id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("Sync map not found"))
}

type MapKey = (PathBuf, FileVersion);
pub(crate) type ParsedMaps = Vec<(MapKey, Arc<alignment::SyncMap>)>;

async fn load_parsed_sync_map(
    state: &AppState,
    file_path: &FsPath,
) -> Result<Arc<alignment::SyncMap>, ApiError> {
    let cache = Arc::clone(&state.parsed_sync_maps);
    let path = file_path.to_path_buf();
    let roots = vec![state.library_root.clone(), state.sync_dir.clone()];
    tokio::task::spawn_blocking(move || {
        let (mut file, metadata) = open_contained_file(&path, &roots)
            .map_err(|_| ApiError::not_found("Sync map not found"))?;
        if metadata.len() > MAX_SLICED_SYNC_MAP_BYTES {
            return Err(ApiError::payload_too_large(
                "Sync map is too large to slice.",
            ));
        }
        // Always repeat containment and access checks before consulting the cache.
        let key = FileVersion::from_file(&file, &metadata).map(|version| (path, version));
        if let Some(key) = &key {
            let mut recent = cache.lock().unwrap();
            if let Some(index) = recent.iter().position(|(cached, _)| cached == key) {
                let entry = recent.remove(index);
                let map = Arc::clone(&entry.1);
                recent.push(entry);
                return Ok(map);
            }
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        std::io::Read::read_to_end(&mut file, &mut bytes)
            .map_err(|_| ApiError::not_found("Sync map not found"))?;
        let map = Arc::new(
            serde_json::from_slice(&bytes)
                .map_err(|_| ApiError::internal("Sync map could not be parsed."))?,
        );
        if let Some(key) = key {
            let mut recent = cache.lock().unwrap();
            recent.retain(|(old, _)| old.0 != key.0);
            if recent.len() == 2 {
                recent.remove(0);
            }
            recent.push((key, Arc::clone(&map)));
        }
        Ok(map)
    })
    .await
    .map_err(|_| ApiError::internal("Sync map load was interrupted."))?
}

pub(crate) async fn get_sync_map(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    Query(query): Query<SyncMapQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file_path = resolve_sync_file_path(&state, &auth, &book_id).await?;
    let href_filter = query
        .href
        .as_deref()
        .map(normalize_sync_href)
        .filter(|value| !value.is_empty());
    let strip_words = strip_words_requested(query.words.as_deref());

    if href_filter.is_none() && !strip_words {
        return serve_file_response(
            &file_path,
            &[&state.library_root, &state.sync_dir],
            headers,
            None,
            FileCaching::Revalidated,
        )
        .await;
    }

    let source = load_parsed_sync_map(&state, &file_path).await?;
    let mut map = alignment::SyncMap {
        fragments: source
            .fragments
            .iter()
            .filter(|fragment| {
                href_filter.is_none_or(|href| normalize_sync_href(&fragment.href) == href)
            })
            .cloned()
            .collect(),
        version: source.version,
        mapping_revision: source.mapping_revision,
        generator: source.generator.clone(),
        generated_at: source.generated_at.clone(),
        precision: source.precision.clone(),
        recovery_gaps: source.recovery_gaps.clone(),
    };
    if href_filter.is_some() {
        if let (Some(first), Some(last)) = (map.fragments.first(), map.fragments.last()) {
            let min_start = first.start_seconds;
            let max_end = last.end_seconds;
            map.recovery_gaps
                .retain(|gap| gap.end_seconds >= min_start && gap.start_seconds <= max_end);
        } else {
            map.recovery_gaps.clear();
        }
    }
    if strip_words {
        for fragment in &mut map.fragments {
            fragment.words.clear();
        }
    }
    json_with_etag(&headers, &map)
}

pub(crate) async fn get_sync_index(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file_path = resolve_sync_file_path(&state, &auth, &book_id).await?;
    let map = load_parsed_sync_map(&state, &file_path).await?;
    let mut chapters: Vec<SyncChapterIndex> = Vec::new();
    let mut by_href: HashMap<String, usize> = HashMap::new();
    for fragment in &map.fragments {
        if let Some(&idx) = by_href.get(&fragment.href) {
            let entry = &mut chapters[idx];
            entry.start_seconds = entry.start_seconds.min(fragment.start_seconds);
            entry.end_seconds = entry.end_seconds.max(fragment.end_seconds);
            entry.fragment_count += 1;
        } else {
            by_href.insert(fragment.href.clone(), chapters.len());
            chapters.push(SyncChapterIndex {
                href: fragment.href.clone(),
                start_seconds: fragment.start_seconds,
                end_seconds: fragment.end_seconds,
                fragment_count: 1,
            });
        }
    }
    let index = SyncMapIndex {
        version: map.version,
        precision: map.precision.clone(),
        generated_at: map.generated_at.clone(),
        total_fragments: map.fragments.len(),
        chapters,
    };
    json_with_etag(&headers, &index)
}

pub(crate) fn sync_file_book_id(id: &str) -> Result<String, ApiError> {
    if !is_plain_file_token(id) {
        return Err(ApiError::internal("The book id cannot name a sync file."));
    }
    Ok(id.to_string())
}

pub(crate) async fn alignment_status(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let runtime = state
        .update_manager
        .sync_addon_runtime(&state.alignment_config)
        .await;
    Ok(Json(serde_json::json!({
        "enabled": runtime.is_some(),
        "cliPath": runtime.as_ref().filter(|_| auth.is_admin).map(|runtime| runtime.cli_path.to_string_lossy().to_string()),
    })))
}

#[derive(Deserialize)]
pub(crate) struct GenerateSyncRequest {
    pub(super) chapters: Option<Vec<usize>>,
}

pub(crate) async fn generate_sync_map(
    State(state): State<AppState>,
    _: AdminUser,
    Path(book_id): Path<String>,
    body: Option<Json<GenerateSyncRequest>>,
) -> Result<Json<JobCreated>, ApiError> {
    let chapters = body.and_then(|Json(body)| body.chapters);
    if chapters.as_ref().is_some_and(Vec::is_empty) {
        return Err(ApiError::bad_request(
            "Choose at least one chapter to re-run.",
        ));
    }
    enqueue_sync_map_inner(state, book_id, chapters, None, false).await
}

pub(crate) async fn enqueue_sync_map(
    state: AppState,
    book_id: String,
) -> Result<Json<JobCreated>, ApiError> {
    enqueue_sync_map_inner(state, book_id, None, None, false).await
}

pub(super) async fn rerun_map_path(state: &AppState, book_id: &str) -> Result<PathBuf, ApiError> {
    let library = state.library.read().await;
    match &library.book(book_id)?.sync_file {
        Some(file) if file.source == "generated" && !file.outdated => {}
        Some(file) if file.source == "generated" => {
            return Err(ApiError::conflict(
                "This book’s map is outdated. Re-sync the whole book.",
            ));
        }
        _ => {
            return Err(ApiError::conflict(
                "Only maps OperaLibre generated can re-run single chapters. Re-sync the whole book.",
            ));
        }
    }
    library
        .sync_paths
        .get(book_id)
        .cloned()
        .ok_or_else(|| ApiError::conflict(sync_report::BOOK_CHANGED))
}

pub(super) async fn rerun_request_chapters(
    state: &AppState,
    book_id: &str,
    epub_path: &FsPath,
    tracks: &[SyncTrackInput],
    chapter_slicing: bool,
    chapters: &[usize],
) -> Result<Vec<JobChapter>, ApiError> {
    let map_path = rerun_map_path(state, book_id).await?;
    let prepared = inputs::prepare(
        &state.library_root,
        &state.download_temp_dir,
        state.min_download_free_bytes,
        epub_path,
        &[],
    )
    .await
    .map_err(|_| ApiError::conflict(sync_report::BOOK_CHANGED))?;
    let (sync_dir, book_id, tracks, chapters) = (
        state.sync_dir.clone(),
        book_id.to_string(),
        tracks.to_vec(),
        chapters.to_vec(),
    );
    let allowed_roots = vec![state.library_root.clone(), state.sync_dir.clone()];
    tokio::task::spawn_blocking(move || {
        let epub = prepared.epub;
        let plan =
            plan_scopes(&epub, &tracks, chapter_slicing).map_err(|_| sync_report::BOOK_CHANGED)?;
        let spans = sync_report::chapter_spans(&epub, &tracks, &plan.scopes);
        sync_report::rerun_base(
            &sync_dir,
            &book_id,
            &map_path,
            &spans,
            &chapters,
            &allowed_roots,
        )
        .map(|base| base.chapters)
    })
    .await
    .map_err(|error| ApiError::internal(error.to_string()))?
    .map_err(ApiError::conflict)
}

pub(crate) async fn enqueue_sync_batch(
    state: AppState,
    book_ids: Vec<String>,
) -> Result<(usize, usize), ApiError> {
    if book_ids.is_empty() {
        return Ok((0, 0));
    }
    // Validate the entire sweep before creating or persisting any jobs.
    for id in &book_ids {
        validate_sync_target(id)?;
    }
    if *state.update_manager.sync_update_pause.borrow() != 0 {
        return Err(ApiError::conflict(
            "Sync generation is paused for a server update.",
        ));
    }
    let lifecycle = state
        .update_manager
        .sync_lifecycle
        .clone()
        .try_read_owned()
        .map_err(|_| {
            ApiError::conflict("The sync add-on is being changed. Try again when it finishes.")
        })?;
    if state
        .update_manager
        .sync_addon_runtime(&state.alignment_config)
        .await
        .is_none()
    {
        return Err(ApiError::bad_request(
            "Follow-along sync generation is not enabled.",
        ));
    }
    let mut jobs = state.jobs.write().await;
    let requested = book_ids.len();
    let mut created = Vec::with_capacity(book_ids.len());
    let mut active_books: HashSet<String> = jobs
        .values()
        .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND && is_unfinished_job(job))
        .filter_map(|job| job.target_id.clone())
        .collect();
    let mut timestamp = next_job_timestamp(&jobs);
    for book_id in book_ids {
        if !active_books.insert(book_id.clone()) {
            continue;
        }
        let job_id = loop {
            let id = random_hex_id();
            if !jobs.contains_key(&id) {
                break id;
            }
        };
        jobs.insert(
            job_id.clone(),
            JobStatus {
                resume_pending: true,
                queue_position: None,
                pause_requested: false,
                id: job_id.clone(),
                kind: SYNC_GENERATE_JOB_KIND.into(),
                target_id: Some(book_id.clone()),
                status: "queued".into(),
                started_at: timestamp.to_string(),
                running_at: None,
                finished_at: None,
                exit_code: None,
                output: String::new(),
                error: None,
                progress: Some(JobProgress::new("Waiting for the sync queue")),
                chapters: Vec::new(),
                failed_chapters: Vec::new(),
                cause: None,
                heard_language: None,
            },
        );
        timestamp = timestamp.saturating_add(1);
        created.push((book_id, job_id));
    }
    prune_finished_jobs(&mut jobs);
    if let Err(error) = save_queue(&state, &jobs).await {
        for (_, id) in &created {
            jobs.remove(id);
        }
        return Err(error);
    }
    for (_, id) in &created {
        if let Some(job) = jobs.get_mut(id) {
            job.resume_pending = false;
        }
    }
    drop(jobs);

    let count = created.len();
    tokio::spawn(async move {
        let _lifecycle = lifecycle;
        for (book_id, job_id) in created {
            if let Err(error) =
                enqueue_sync_map_inner(state.clone(), book_id, None, Some(job_id.clone()), true)
                    .await
            {
                if error.status == StatusCode::CONFLICT {
                    if let Some(job) = state.jobs.write().await.get_mut(&job_id) {
                        job.resume_pending = job.status == "queued";
                    }
                    continue;
                }
                update_job_finished(&state, &job_id, "failed", None, Some(error.message)).await;
            }
        }
    });
    Ok((count, requested - count))
}

fn validate_sync_target(id: &str) -> Result<(), ApiError> {
    if !is_plain_file_token(id) {
        return Err(ApiError::bad_request(
            "Invalid book ID for sync generation.",
        ));
    }
    Ok(())
}

pub(super) async fn enqueue_sync_map_inner(
    state: AppState,
    book_id: String,
    mut chapters: Option<Vec<usize>>,
    resume_id: Option<String>,
    already_persisted: bool,
) -> Result<Json<JobCreated>, ApiError> {
    validate_sync_target(&book_id)?;
    if *state.update_manager.sync_update_pause.borrow() != 0 {
        return Err(ApiError::conflict(
            "Sync generation is paused for a server update.",
        ));
    }
    let lifecycle = state
        .update_manager
        .sync_lifecycle
        .clone()
        .try_read_owned()
        .map_err(|_| {
            ApiError::conflict("The sync add-on is being changed. Try again when it finishes.")
        })?;
    let Some(mut runtime) = state
        .update_manager
        .sync_addon_runtime(&state.alignment_config)
        .await
    else {
        let message = "Follow-along sync generation is not enabled. An owner can install and enable it under Administration → Experimental features.";
        return Err(if resume_id.is_some() {
            ApiError::conflict(message)
        } else {
            ApiError::bad_request(message)
        });
    };
    runtime.ffmpeg_path = runtime.ffmpeg_path.or_else(|| {
        state
            .faststart_tools
            .as_ref()
            .map(|tools| tools.ffmpeg.clone())
    });

    let (epub_path, tracks, book_title) = {
        let library = state.library.read().await;
        let (epub_path, tracks) = sync_inputs(&library, &book_id)?;
        if tracks.is_empty() {
            return Err(ApiError::bad_request("This book has no audio tracks."));
        }
        (epub_path, tracks, library.book(&book_id)?.title.clone())
    };

    let resuming = resume_id.is_some();
    if let Some(chapters) = &mut chapters {
        chapters.sort_unstable();
        chapters.dedup();
    }
    let mut update_pause = state.update_manager.sync_update_pause.subscribe();
    let rerun_chapters = match &chapters {
        Some(chapters) if !resuming => {
            tokio::select! {
                biased;
                _ = wait_for_update(&mut update_pause) => {
                    return Err(ApiError::conflict("Sync generation is paused for a server update."));
                }
                result = rerun_request_chapters(
                    &state,
                    &book_id,
                    &epub_path,
                    &tracks,
                    runtime.ffmpeg_path.is_some(),
                    chapters,
                ) => result?,
            }
        }
        _ => Vec::new(),
    };
    let (job_id, created) = if let Some(id) = resume_id {
        (id, true)
    } else {
        create_queued_job(&state, SYNC_GENERATE_JOB_KIND, Some(book_id.clone())).await
    };
    {
        let mut jobs = state.jobs.write().await;
        let covered = |job: &JobStatus| {
            job.chapters.is_empty()
                || chapters.as_ref().is_some_and(|wanted| {
                    wanted
                        .iter()
                        .all(|index| job.chapters.iter().any(|chapter| chapter.index == *index))
                })
        };
        if !created && jobs.get(&job_id).is_some_and(|job| !covered(job)) {
            return Err(ApiError::conflict(
                "This book already has chapters waiting to re-run. Let them finish, or remove them from the queue, first.",
            ));
        }
        let position = jobs
            .values()
            .map(sync_queue_order)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        if created && let Some(job) = jobs.get_mut(&job_id) {
            if !resuming {
                job.queue_position = Some(position);
                job.chapters = rerun_chapters;
            }
            job.resume_pending = job.status == "queued";
            job.progress = Some(JobProgress::new("Waiting for the sync queue"));
        }
        if !already_persisted && let Err(error) = save_queue(&state, &jobs).await {
            if created && !resuming {
                jobs.remove(&job_id);
            }
            return Err(error);
        }
        if !created {
            return Ok(Json(JobCreated { job_id }));
        }
        if let Some(job) = jobs.get_mut(&job_id) {
            job.resume_pending = false;
        }
    }
    let state_for_job = state.clone();
    let job_id_for_task = job_id.clone();
    tokio::spawn(async move {
        let guard = JobGuard::new(&state_for_job, &job_id_for_task);
        let _lifecycle = lifecycle;
        let slot = tokio::select! {
            biased;
            _ = wait_for_update(&mut update_pause) => { guard.disarm(); return; }
            slot = claim_sync_slot(&state_for_job, &job_id_for_task) => slot,
        };
        let Some(slot) = slot else {
            guard.disarm();
            return;
        };
        let _wake = SyncQueueWake(state_for_job.update_manager.sync_queue_changed.clone());
        let _slot = slot;
        update_job_progress(
            &state_for_job,
            &job_id_for_task,
            JobProgress::new("Reading the ebook").fraction(0.0),
        )
        .await;
        update_job_output(
            &state_for_job,
            &job_id_for_task,
            &format!("Starting readalong sync generation for {book_title}.\n"),
        )
        .await;

        let _lease = state_for_job.relocation.writers.read().await;
        let state_for_job = state_for_job.current_library();
        let run = async {
            let (epub_path, tracks) = {
                let library = state_for_job.library.read().await;
                sync_inputs(&library, &book_id).map_err(|e| anyhow::anyhow!(e.message))?
            };
            if chapters.is_some() {
                rerun_map_path(&state_for_job, &book_id)
                    .await
                    .map_err(|error| anyhow::anyhow!(error.message))?;
            }
            run_sync_generation(
                &state_for_job,
                &job_id_for_task,
                &book_id,
                &runtime,
                &epub_path,
                &tracks,
                chapters.as_deref(),
            )
            .await
        };
        let result = tokio::select! {
            biased;
            _ = wait_for_update(&mut update_pause) => { guard.disarm(); return; }
            result = run => result,
        };

        match result {
            Ok(generated) => {
                let mut summary = format!(
                    "Wrote sync map with {} sentences and word timings.\n",
                    generated.fragment_count
                );
                if !generated.failed.is_empty() {
                    summary.push_str(&format!(
                        "Could not align {}; see the chapter grades.\n",
                        chapter_labels(&generated.failed)
                    ));
                }
                update_job_output(&state_for_job, &job_id_for_task, &summary).await;
                if let Some(job) = state_for_job.jobs.write().await.get_mut(&job_id_for_task) {
                    job.failed_chapters = generated.failed;
                }
                update_job_progress(
                    &state_for_job,
                    &job_id_for_task,
                    JobProgress::new("Refreshing the library").fraction(0.98),
                )
                .await;
                let rescanned = tokio::select! {
                    biased;
                    _ = wait_for_update(&mut update_pause) => {
                        update_job_finished(&state_for_job, &job_id_for_task, "completed", Some(0), None).await;
                        guard.disarm();
                        return;
                    }
                    result = rescan_library(&state_for_job) => result,
                };
                if let Err(error) = rescanned {
                    update_job_finished(
                        &state_for_job,
                        &job_id_for_task,
                        "failed",
                        None,
                        Some(format!(
                            "Sync map generated, but local rescan failed: {error}"
                        )),
                    )
                    .await;
                    return;
                }
                update_job_finished(&state_for_job, &job_id_for_task, "completed", Some(0), None)
                    .await;
            }
            Err(error) if error.downcast_ref::<SyncPaused>().is_some() => {
                guard.disarm();
                return;
            }
            Err(error) => {
                let _ =
                    fs::remove_file(sync_checkpoint_path(&state_for_job, &job_id_for_task)).await;
                if let Some(failure) = error.downcast_ref::<sync_report::DiagnosedFailure>()
                    && let Some(job) = state_for_job.jobs.write().await.get_mut(&job_id_for_task)
                {
                    job.cause = Some(failure.cause);
                    job.heard_language = failure.heard_language.clone();
                }
                update_job_finished(
                    &state_for_job,
                    &job_id_for_task,
                    "failed",
                    None,
                    Some(error.to_string()),
                )
                .await;
            }
        }
        guard.finish().await;
    });

    state.update_manager.sync_queue_changed.notify_waiters();
    Ok(Json(JobCreated { job_id }))
}

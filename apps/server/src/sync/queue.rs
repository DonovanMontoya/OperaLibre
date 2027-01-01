use crate::updates::SyncAddonRuntime;
use crate::*;

use super::*;

pub(super) fn sync_queue_order(job: &JobStatus) -> u64 {
    job.queue_position
        .unwrap_or_else(|| job_started_timestamp(job))
}

pub(super) struct SyncQueueWake(pub(super) Arc<tokio::sync::Notify>);
impl Drop for SyncQueueWake {
    fn drop(&mut self) {
        self.0.notify_waiters();
    }
}

pub(crate) async fn claim_sync_slot<'a>(
    state: &'a AppState,
    id: &str,
) -> Option<tokio::sync::SemaphorePermit<'a>> {
    loop {
        let changed = state.update_manager.sync_queue_changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        {
            let jobs = state.jobs.read().await;
            if jobs.get(id).is_none_or(|job| job.status != "queued") {
                return None;
            }
            let first = jobs
                .values()
                .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND && job.status == "queued")
                .min_by_key(|job| (sync_queue_order(job), &job.id));
            if first.is_none_or(|job| job.id != id) {
                drop(jobs);
                changed.await;
                continue;
            }
        }
        let slot = state.update_manager.sync_slots.acquire().await.ok()?;
        let mut jobs = state.jobs.write().await;
        let first = jobs
            .values()
            .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND && job.status == "queued")
            .min_by_key(|job| (sync_queue_order(job), &job.id));
        if first.is_some_and(|job| job.id == id) {
            let job = jobs.get_mut(id)?;
            job.status = "running".into();
            job.running_at = Some(unix_now_millis().to_string());
            return Some(slot);
        }
        drop(jobs);
        drop(slot);
    }
}

pub(crate) async fn remove_sync_job(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let _schedule_guard = state.sync_schedule_lock.lock().await;
    let mut jobs = state.jobs.write().await;
    let job = jobs
        .get(&id)
        .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND)
        .ok_or_else(|| ApiError::not_found("Sync job not found"))?;
    if !matches!(job.status.as_str(), "queued" | "paused") && !finished_sync_result(job) {
        return Err(ApiError::conflict(
            "Only queued, paused, or finished syncs can be removed.",
        ));
    }
    crate::sync_schedule::save_finished_results(&state, &jobs).await?;
    let previous = jobs.remove(&id).unwrap();
    if let Err(error) = save_queue(&state, &jobs).await {
        jobs.insert(id, previous);
        return Err(error);
    }
    state.update_manager.sync_queue_changed.notify_waiters();
    let _ = fs::remove_file(sync_checkpoint_path(&state, &previous.id)).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct SyncJobControl {
    pub(super) action: String,
}

pub(crate) async fn control_sync_job(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<String>,
    Json(control): Json<SyncJobControl>,
) -> Result<Json<JobStatus>, ApiError> {
    let mut jobs = state.jobs.write().await;
    let previous = jobs.clone();
    let job = jobs
        .get(&id)
        .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND)
        .ok_or_else(|| ApiError::not_found("Sync job not found"))?;
    match control.action.as_str() {
        "up" | "down" if job.status == "queued" => {
            let mut ordered: Vec<_> = jobs
                .values()
                .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND && job.status == "queued")
                .map(|job| (sync_queue_order(job), job.id.clone()))
                .collect();
            ordered.sort();
            let index = ordered.iter().position(|(_, key)| key == &id).unwrap();
            let other = if control.action == "up" {
                index.checked_sub(1)
            } else {
                (index + 1 < ordered.len()).then_some(index + 1)
            };
            if let Some(other) = other {
                ordered.swap(index, other);
            }
            for (rank, (_, key)) in ordered.iter().enumerate() {
                jobs.get_mut(key).unwrap().queue_position = Some(rank as u64);
            }
        }
        "pause" if matches!(job.status.as_str(), "queued" | "running") => {
            let job = jobs.get_mut(&id).unwrap();
            job.pause_requested = true;
            if job.status == "queued" {
                job.status = "paused".into();
                job.resume_pending = false;
            }
        }
        "resume" if job.status == "paused" => {
            let rank = jobs
                .values()
                .map(sync_queue_order)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            let job = jobs.get_mut(&id).unwrap();
            job.pause_requested = false;
            job.status = "queued".into();
            job.queue_position = Some(rank);
            job.resume_pending = true;
            job.progress = Some(JobProgress::new("Waiting to resume from saved progress"));
        }
        "up" | "down" | "pause" | "resume" => {
            return Err(ApiError::conflict(
                "The sync has changed state. Refresh and try again.",
            ));
        }
        _ => return Err(ApiError::bad_request("Unknown sync queue action.")),
    }
    if let Err(error) = save_queue(&state, &jobs).await {
        *jobs = previous;
        return Err(error);
    }
    let updated = jobs[&id].clone();
    drop(jobs);
    state.update_manager.sync_queue_changed.notify_waiters();
    if control.action == "resume" {
        resume_queue(&state).await;
    }
    Ok(Json(updated))
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SyncCheckpoint {
    pub(super) fingerprint: String,
    pub(super) completed_scopes: usize,
    pub(super) fragments: Vec<alignment::SyncFragment>,
    pub(super) recovery_gaps: Vec<alignment::RecoveryGap>,
    #[serde(default)]
    pub(super) outcomes: Vec<sync_report::ScopeOutcome>,
}

pub(super) fn sync_checkpoint_path(state: &AppState, id: &str) -> PathBuf {
    state
        .database_path
        .with_file_name("sync-checkpoints")
        .join(format!("{id}.json"))
}

pub(super) async fn checkpoint_fingerprint(
    input_fingerprint: &str,
    scopes: &[SyncAlignmentScope],
    runtime: &SyncAddonRuntime,
    recognition: &RecognitionSettings,
) -> anyhow::Result<String> {
    let mut hash = Sha256::new();
    for part in SOURCE_FINGERPRINT_PARTS {
        hash.update(part);
    }
    for part in alignment::SOURCE_FINGERPRINT_PARTS {
        hash.update(part);
    }
    hash.update(format!(
        "{}:{:?}:{:?}:{:?}",
        alignment::MAPPING_REVISION,
        runtime.cli_path,
        runtime.cli_args,
        scopes
    ));
    hash.update(format!("{:?}", runtime.ffmpeg_path));
    hash.update(recognition.describe());
    if runtime.quick_alignment {
        hash.update("quick alignment");
    }
    hash.update(input_fingerprint);
    tokio::time::timeout(inputs::PREPARATION_LIMIT, hash_runtime(&mut hash, runtime))
        .await
        .map_err(|_| anyhow::anyhow!("Checking the sync runtime timed out."))??;
    Ok(hex_digest(hash.finalize()))
}

async fn hash_runtime(hash: &mut Sha256, runtime: &SyncAddonRuntime) -> anyhow::Result<()> {
    let mut budget = inputs::MAX_INPUT_BYTES;
    let mut buffer = vec![0; 128 * 1024];
    for path in std::iter::once(runtime.cli_path.as_path())
        .chain(
            runtime
                .cli_args
                .iter()
                .map(FsPath::new)
                .filter(|path| path.is_file()),
        )
        .chain(runtime.ffmpeg_path.as_deref())
        .chain(runtime.recognizer.as_deref())
    {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let mut file = options.open(path).await?;
        let metadata = file.metadata().await?;
        anyhow::ensure!(metadata.is_file(), "Invalid sync runtime file.");
        budget = budget
            .checked_sub(metadata.len())
            .ok_or_else(|| anyhow::anyhow!("Sync runtime is too large."))?;
        hash.update(format!(
            "{path:?}:{}:{:?}",
            metadata.len(),
            metadata.modified()?
        ));
        let mut remaining = metadata.len();
        while remaining != 0 {
            let count = remaining.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..count]).await?;
            hash.update(&buffer[..count]);
            remaining -= count as u64;
        }
        let after = file.metadata().await?;
        anyhow::ensure!(
            metadata.len() == after.len() && metadata.modified()? == after.modified()?,
            "The sync runtime changed during generation."
        );
    }
    Ok(())
}

#[derive(Debug)]
pub(super) struct SyncPaused;
impl std::fmt::Display for SyncPaused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sync paused")
    }
}
impl std::error::Error for SyncPaused {}

pub(super) async fn wait_for_manual_pause(state: &AppState, id: &str) {
    loop {
        let changed = state.update_manager.sync_queue_changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        if state
            .jobs
            .read()
            .await
            .get(id)
            .is_some_and(|job| job.pause_requested)
        {
            return;
        }
        changed.await;
    }
}

pub(super) async fn pause_at_checkpoint(state: &AppState, id: &str) -> anyhow::Result<()> {
    let mut jobs = state.jobs.write().await;
    if jobs.get(id).is_some_and(|job| job.pause_requested) {
        let previous = jobs[id].clone();
        let job = jobs.get_mut(id).unwrap();
        job.status = "paused".into();
        job.resume_pending = false;
        if let Some(progress) = &mut job.progress {
            progress.step = "Paused; completed sections saved".into();
        }
        if let Err(error) = save_queue(state, &jobs).await {
            jobs.insert(id.to_string(), previous);
            return Err(anyhow::anyhow!(error.message));
        }
        return Err(SyncPaused.into());
    }
    Ok(())
}

pub(crate) struct SyncUpdatePause {
    pub(super) signal: tokio::sync::watch::Sender<u64>,
    pub(super) state: AppState,
    pub(super) token: u64,
    pub(super) _lifecycle: Option<tokio::sync::OwnedRwLockWriteGuard<()>>,
    pub(super) keep: bool,
}

impl SyncUpdatePause {
    pub(crate) fn keep(mut self) {
        self.keep = true;
    }
}

impl Drop for SyncUpdatePause {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        let state = self.state.clone();
        let signal = self.signal.clone();
        let held = self._lifecycle.take();
        let token = self.token;
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            signal.send_if_modified(|current| {
                if *current != token {
                    return false;
                }
                *current = 0;
                true
            });
            return;
        };
        handle.spawn(async move {
            let lifecycle = match held {
                Some(guard) => guard,
                None => {
                    state
                        .update_manager
                        .sync_lifecycle
                        .clone()
                        .write_owned()
                        .await
                }
            };
            if let Err(error) = save_update_queue(&state).await {
                tracing::error!(?error, "could not save sync queue after failed update");
            }
            drop(lifecycle);
            signal.send_if_modified(|current| {
                if *current != token {
                    return false;
                }
                *current = 0;
                true
            });
            resume_queue(&state).await;
        });
    }
}

pub(super) async fn wait_for_update(signal: &mut tokio::sync::watch::Receiver<u64>) {
    let _ = signal.wait_for(|token| *token != 0).await;
}

pub(crate) async fn pause_for_update(state: &AppState) -> anyhow::Result<SyncUpdatePause> {
    let mut pause = SyncUpdatePause {
        signal: state.update_manager.sync_update_pause.clone(),
        state: state.clone(),
        token: random_u64().max(1),
        _lifecycle: None,
        keep: false,
    };
    pause.signal.send_replace(pause.token);
    pause._lifecycle = Some(
        state
            .update_manager
            .sync_lifecycle
            .clone()
            .write_owned()
            .await,
    );
    save_update_queue(state).await?;
    Ok(pause)
}

pub(super) async fn save_update_queue(state: &AppState) -> anyhow::Result<()> {
    let mut jobs = state.jobs.write().await;
    for job in jobs
        .values_mut()
        .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND && is_active_job(job))
    {
        if job.pause_requested {
            job.status = "paused".into();
            job.resume_pending = false;
        } else {
            job.status = "queued".into();
            job.resume_pending = true;
        }
        job.running_at = None;
        if let Some(progress) = &mut job.progress {
            progress.step = if job.status == "paused" {
                "Paused; saved sections available"
            } else {
                "Saved for server update; resumes after restart"
            }
            .into();
        }
    }
    save_queue(state, &jobs)
        .await
        .map_err(|error| anyhow::anyhow!(error.message))?;
    Ok(())
}

pub(crate) const SYNC_GENERATE_JOB_KIND: &str = "sync-generate";

pub(super) fn finished_sync_result(job: &JobStatus) -> bool {
    job.kind == SYNC_GENERATE_JOB_KIND
        && matches!(job.status.as_str(), "completed" | "failed" | "cancelled")
}

pub(crate) fn prune_sync_results(jobs: &mut HashMap<String, JobStatus>) {
    let mut latest: HashMap<String, (u64, String)> = HashMap::new();
    for job in jobs.values().filter(|job| finished_sync_result(job)) {
        if let Some(book_id) = &job.target_id {
            let order = (job_started_timestamp(job), job.id.clone());
            let entry = latest
                .entry(book_id.clone())
                .or_insert_with(|| order.clone());
            if order > *entry {
                *entry = order;
            }
        }
    }
    jobs.retain(|id, job| {
        !finished_sync_result(job)
            || job
                .target_id
                .as_ref()
                .is_none_or(|book_id| latest[book_id].1 == *id)
    });
}

pub(crate) async fn save_queue(
    state: &AppState,
    jobs: &HashMap<String, JobStatus>,
) -> Result<(), ApiError> {
    let entries: Vec<_> = jobs
        .values()
        .filter(|job| job.kind == SYNC_GENERATE_JOB_KIND)
        .collect();
    write_json_atomic(
        &state.database_path.with_file_name("sync-jobs.json"),
        &entries,
    )
    .await
}

pub(crate) async fn restore_queue(state: &AppState) -> Result<(), ApiError> {
    let _schedule_guard = state.sync_schedule_lock.lock().await;
    let path = state.database_path.with_file_name("sync-jobs.json");
    let bytes = match fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let entries: Vec<JobStatus> = match serde_json::from_slice(&bytes) {
        Ok(entries) => entries,
        Err(error) => {
            let mut kept = path.with_extension("json.unreadable");
            let mut copy = 1;
            while fs::try_exists(&kept).await? {
                kept = path.with_extension(format!("json.unreadable.{copy}"));
                copy += 1;
            }
            tracing::error!(
                ?error,
                kept = %kept.display(),
                "the read-along queue could not be read; starting with an empty queue"
            );
            #[expect(
                clippy::disallowed_methods,
                reason = "sets an unreadable queue aside under a unique name"
            )]
            fs::rename(&path, &kept).await?;
            return Ok(());
        }
    };
    let mut jobs = state.jobs.write().await;
    for mut job in entries {
        if job.kind != SYNC_GENERATE_JOB_KIND {
            continue;
        }
        if is_active_job(&job) {
            job.status = if job.pause_requested {
                "paused"
            } else {
                "queued"
            }
            .into();
            job.running_at = None;
            job.resume_pending = job.status == "queued";
            job.progress = Some(JobProgress::new(if job.status == "paused" {
                "Paused; saved sections available after restart"
            } else {
                "Recovered after restart; waiting to resume"
            }));
        }
        jobs.insert(job.id.clone(), job);
    }
    if let Err(error) = crate::sync_schedule::save_finished_results(state, &jobs).await {
        tracing::error!(
            ?error,
            "could not persist recovered scheduled sync outcomes"
        );
    } else {
        prune_sync_results(&mut jobs);
        prune_finished_jobs(&mut jobs);
    }
    Ok(())
}

pub(crate) async fn resume_queue(state: &AppState) {
    if *state.update_manager.sync_update_pause.borrow() != 0
        || !state.library.read().await.catalogue_ready
    {
        return;
    }
    let pending: Vec<_> = state
        .jobs
        .read()
        .await
        .values()
        .filter(|job| job.resume_pending)
        .cloned()
        .collect();
    if pending.is_empty()
        || state
            .update_manager
            .sync_addon_runtime(&state.alignment_config)
            .await
            .is_none()
    {
        return;
    }
    resume_pending_jobs(state, pending).await;
}

pub(crate) async fn resume_pending_jobs(state: &AppState, mut pending: Vec<JobStatus>) {
    pending.sort_by_key(sync_queue_order);
    for job in pending {
        let Some(book_id) = job.target_id else {
            continue;
        };
        let chapters = (!job.chapters.is_empty())
            .then(|| job.chapters.iter().map(|chapter| chapter.index).collect());
        if let Err(error) = enqueue_sync_map_inner(
            state.clone(),
            book_id,
            chapters,
            Some(job.id.clone()),
            false,
        )
        .await
        {
            if error.status == StatusCode::CONFLICT || error.status.is_server_error() {
                tracing::warn!(?error, "sync recovery will retry");
                continue;
            }
            update_job_finished(state, &job.id, "failed", None, Some(error.message)).await;
        }
    }
}

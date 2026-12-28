//! The in-memory background job table: creation, deduplication, progress and
//! completion updates, and the admin endpoints that watch it. Sync jobs also
//! persist their queue and results for restart recovery.

use crate::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobStatus {
    #[serde(skip)]
    pub(crate) resume_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) queue_position: Option<u64>,
    #[serde(default)]
    pub(crate) pause_requested: bool,
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) target_id: Option<String>,
    pub(crate) status: String,
    pub(crate) started_at: String,
    /// When the job left its queue and began doing work. Kept separate from
    /// `started_at`, which records when the request created the job.
    pub(crate) running_at: Option<String>,
    pub(crate) finished_at: Option<String>,
    pub(crate) exit_code: Option<i32>,
    pub(crate) output: String,
    pub(crate) error: Option<String>,
    /// What the job is doing right now, for a progress display. Only set
    /// while it runs; cleared when it reaches a result.
    pub(crate) progress: Option<JobProgress>,
    /// A sync that re-runs only these chapters. Saved with the queue so a
    /// recovered job re-runs the same ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) chapters: Vec<JobChapter>,
    /// Chapters a completed sync could not align.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) failed_chapters: Vec<JobChapter>,
    /// Why a failed sync stopped, beside its raw `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cause: Option<sync_report::Cause>,
    /// For a `language-mismatch` failure, the language the narration was
    /// heard in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) heard_language: Option<String>,
}

/// A chapter as a sync report numbers and names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct JobChapter {
    pub(crate) index: usize,
    pub(crate) label: String,
    /// Why a chapter in `failed_chapters` could not be aligned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cause: Option<sync_report::Cause>,
}

/// A running job's own account of how far it has got. `step` is one short
/// line written for a listener rather than an operator — unlike `output`, it
/// never carries server paths or command text, so it stays readable by
/// whoever started the job. `fraction` is 0.0-1.0 where the job can estimate
/// it, and `completed`/`total` count whole units of work (chapters, tracks)
/// where it can.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobProgress {
    pub(crate) step: String,
    pub(crate) fraction: Option<f64>,
    pub(crate) completed: Option<usize>,
    pub(crate) total: Option<usize>,
}

impl JobProgress {
    pub(crate) fn new(step: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            fraction: None,
            completed: None,
            total: None,
        }
    }

    pub(crate) fn fraction(mut self, fraction: f64) -> Self {
        self.fraction = Some(fraction.clamp(0.0, 1.0));
        self
    }

    pub(crate) fn steps(mut self, completed: usize, total: usize) -> Self {
        self.completed = Some(completed);
        self.total = Some(total);
        self
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobCreated {
    pub(crate) job_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ListJobsQuery {
    pub(crate) kind: Option<String>,
}

pub(crate) async fn list_jobs_response(
    state: State<AppState>,
    admin: AdminUser,
    query: Query<ListJobsQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let Json(list) = list_jobs(state, admin, query).await?;
    json_with_etag(&headers, &list)
}

pub(crate) async fn list_jobs(
    State(state): State<AppState>,
    _: AdminUser,
    Query(query): Query<ListJobsQuery>,
) -> Result<Json<Vec<JobStatus>>, ApiError> {
    let jobs = state.jobs.read().await;
    let mut list: Vec<JobStatus> = jobs
        .values()
        .filter(|job| query.kind.as_ref().is_none_or(|kind| &job.kind == kind))
        .map(job_for_list)
        .collect();
    list.sort_by_key(|job| std::cmp::Reverse(job_started_timestamp(job)));
    Ok(Json(list))
}

pub(crate) fn job_started_timestamp(job: &JobStatus) -> u64 {
    job.started_at.parse().unwrap_or(0)
}

pub(crate) async fn get_job_response(
    state: State<AppState>,
    auth: Extension<AuthUser>,
    job_id: Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let Json(job) = get_job(state, auth, job_id).await?;
    json_with_etag(&headers, &job)
}

pub(crate) async fn get_job(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(job_id): Path<String>,
) -> Result<Json<JobStatus>, ApiError> {
    let job = state
        .jobs
        .read()
        .await
        .get(&job_id)
        .cloned()
        .ok_or(ApiError::not_found("Job not found"))?;
    if auth.is_admin {
        return Ok(Json(job));
    }

    // Non-administrators only learn about jobs whose unguessable IDs were
    // returned to them by a request they initiated. Avoid exposing command
    // output, which can contain server paths or Libation account details.
    let mut summary = job;
    summary.output.clear();
    summary.error = summary
        .error
        .as_ref()
        .map(|_| "The background operation failed.".to_string());
    Ok(Json(summary))
}

/// A job that starts running at once, with no deduplication. Production
/// paths all queue and deduplicate; tests create jobs directly.
#[cfg(test)]
pub(crate) async fn create_job(state: &AppState, kind: &str) -> String {
    create_job_with_state(state, kind, None, "running", false)
        .await
        .0
}

pub(crate) async fn create_queued_job(
    state: &AppState,
    kind: &str,
    target_id: Option<String>,
) -> (String, bool) {
    create_job_with_state(state, kind, target_id, "queued", true).await
}

pub(crate) async fn create_job_with_state(
    state: &AppState,
    kind: &str,
    target_id: Option<String>,
    status: &str,
    deduplicate_pending: bool,
) -> (String, bool) {
    let id = random_hex_id();
    let mut jobs = state.jobs.write().await;

    if deduplicate_pending
        && let Some(existing) = jobs
            .values()
            .filter(|job| job.kind == kind && job.target_id == target_id && is_unfinished_job(job))
            .max_by_key(|job| job_started_timestamp(job))
    {
        return (existing.id.clone(), false);
    }

    let started_at = next_job_timestamp(&jobs).to_string();
    let running_at = (status == "running").then(|| started_at.clone());
    let job = JobStatus {
        resume_pending: false,
        queue_position: None,
        pause_requested: false,
        id: id.clone(),
        kind: kind.to_string(),
        target_id,
        status: status.to_string(),
        started_at,
        running_at,
        finished_at: None,
        exit_code: None,
        output: String::new(),
        error: None,
        progress: None,
        chapters: Vec::new(),
        failed_chapters: Vec::new(),
        cause: None,
        heard_language: None,
    };
    jobs.insert(id.clone(), job);
    prune_finished_jobs(&mut jobs);
    (id, true)
}

pub(crate) const MAX_TRACKED_JOBS: usize = 50;

pub(crate) const MAX_JOB_OUTPUT_BYTES: usize = 64 * 1024;

pub(crate) const JOB_LIST_OUTPUT_BYTES: usize = 4 * 1024;

pub(crate) fn is_active_job(job: &JobStatus) -> bool {
    matches!(job.status.as_str(), "queued" | "running")
}

/// Queued, running, or paused: a job that has not finished and may still run.
pub(crate) fn is_unfinished_job(job: &JobStatus) -> bool {
    is_active_job(job) || job.status == "paused"
}

/// The newest queued or running job of `kind`, if any.
pub(crate) fn active_job_id(jobs: &HashMap<String, JobStatus>, kind: &str) -> Option<String> {
    jobs.values()
        .filter(|job| job.kind == kind && is_active_job(job))
        .max_by_key(|job| job_started_timestamp(job))
        .map(|job| job.id.clone())
}

/// How long a waiter follows a job before giving it up as failed. Generous,
/// because a Libation download of a whole library can run for hours; finite,
/// because a job the table has lost track of would otherwise be waited on
/// for the life of the process.
pub(crate) const JOB_OUTCOME_WAIT_CEILING: Duration = Duration::from_secs(6 * 60 * 60);

/// Waits for a job to leave the queue: `true` once it completed, `false` once
/// it failed. A job missing from the table counts as failed — it can only
/// disappear by being pruned, and active jobs are never pruned. So does one
/// still active at [`JOB_OUTCOME_WAIT_CEILING`].
pub(crate) async fn await_job_outcome(state: &AppState, job_id: &str) -> bool {
    await_job_outcome_within(state, job_id, JOB_OUTCOME_WAIT_CEILING).await
}

pub(crate) async fn await_job_outcome_within(
    state: &AppState,
    job_id: &str,
    ceiling: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + ceiling;
    loop {
        let status = state
            .jobs
            .read()
            .await
            .get(job_id)
            .map(|job| job.status.clone());
        match status.as_deref() {
            Some("completed") => return true,
            Some("failed") | None => return false,
            _ if tokio::time::Instant::now() >= deadline => {
                tracing::warn!("gave up waiting for job {job_id} after {ceiling:?}");
                return false;
            }
            _ => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

/// Marks a job failed if the task running it goes away without reporting.
///
/// A job's future can panic, or be dropped when the runtime shuts down, and
/// the table then showed it running for ever: deduplication pinned every
/// later request of the same kind to it, and waiters polled it until their
/// ceiling. Hold one of these for the life of the task and call
/// [`JobGuard::finish`] on the way out; dropping it any other way marks the
/// job failed. [`run_job`] does both around a future.
///
/// Adopted at the spawn sites one by one: wrap the spawned future in
/// `run_job(state.clone(), job_id.clone(), async move { ... })`.
pub(crate) struct JobGuard {
    state: AppState,
    job_id: String,
    armed: bool,
}

impl JobGuard {
    pub(crate) fn new(state: &AppState, job_id: &str) -> Self {
        Self {
            state: state.clone(),
            job_id: job_id.to_string(),
            armed: true,
        }
    }

    /// A queued task was removed, or deliberately stopped at a saved checkpoint.
    /// Its successor may already be running, so do not inspect its status again.
    pub(crate) fn disarm(mut self) {
        self.armed = false;
    }

    /// The task ran to its end. A job it left active is still marked failed:
    /// it can only be active because nothing recorded a result for it.
    pub(crate) async fn finish(mut self) {
        self.armed = false;
        fail_if_still_active(
            &self.state,
            &self.job_id,
            "The background job ended without reporting a result.",
        )
        .await;
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // Drop cannot wait on the table's lock. Hand the update to the
        // runtime when there is one; during runtime shutdown there is no
        // table left to keep accurate.
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let state = self.state.clone();
        let job_id = std::mem::take(&mut self.job_id);
        handle.spawn(async move {
            fail_if_still_active(
                &state,
                &job_id,
                "The background job stopped before it could report a result.",
            )
            .await;
        });
    }
}

async fn fail_if_still_active(state: &AppState, job_id: &str, error: &str) {
    let mut jobs = state.jobs.write().await;
    if let Some(job) = jobs.get_mut(job_id)
        && is_active_job(job)
    {
        if job.kind == crate::sync::SYNC_GENERATE_JOB_KIND {
            job.status = "queued".into();
            job.resume_pending = true;
            job.running_at = None;
            job.progress = Some(JobProgress::new("Interrupted; waiting to restart"));
        } else {
            job.status = "failed".to_string();
            job.finished_at = Some(unix_now_millis().to_string());
            job.error = Some(error.to_string());
            job.progress = None;
        }
    }
    if jobs
        .get(job_id)
        .is_some_and(|job| job.kind == crate::sync::SYNC_GENERATE_JOB_KIND)
        && let Err(error) = crate::sync::save_queue(state, &jobs).await
    {
        tracing::error!(?error, "could not persist sync completion");
    }
    prune_finished_jobs(&mut jobs);
}

/// Runs a job's future under a [`JobGuard`], so the table can never show the
/// job running once the task is gone. `work` is expected to record its own
/// completion or failure; a job it leaves active is marked failed.
pub(crate) async fn run_job<F>(state: AppState, job_id: String, work: F)
where
    F: std::future::Future<Output = ()>,
{
    let guard = JobGuard::new(&state, &job_id);
    work.await;
    guard.finish().await;
}

pub(crate) fn next_job_timestamp(jobs: &HashMap<String, JobStatus>) -> u64 {
    let latest = jobs.values().map(job_started_timestamp).max().unwrap_or(0);
    unix_now_millis().max(latest.saturating_add(1))
}

pub(crate) fn text_tail(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_string();
    }
    let mut start = value.len() - max_bytes;
    while !value.is_char_boundary(start) {
        start += 1;
    }
    value[start..].to_string()
}

pub(crate) fn job_for_list(job: &JobStatus) -> JobStatus {
    // Copy only the visible tails while the list holds the job table's read lock.
    JobStatus {
        resume_pending: job.resume_pending,
        queue_position: job.queue_position,
        pause_requested: job.pause_requested,
        id: job.id.clone(),
        kind: job.kind.clone(),
        target_id: job.target_id.clone(),
        status: job.status.clone(),
        started_at: job.started_at.clone(),
        running_at: job.running_at.clone(),
        finished_at: job.finished_at.clone(),
        exit_code: job.exit_code,
        output: text_tail(&job.output, JOB_LIST_OUTPUT_BYTES),
        error: job
            .error
            .as_deref()
            .map(|error| text_tail(error, JOB_LIST_OUTPUT_BYTES)),
        progress: job.progress.clone(),
        chapters: job.chapters.clone(),
        failed_chapters: job.failed_chapters.clone(),
        cause: job.cause,
        heard_language: job.heard_language.clone(),
    }
}

/// Drops the oldest finished jobs once the map exceeds the cap, so job
/// history doesn't grow without bound. Active jobs are never removed.
pub(crate) fn prune_finished_jobs(jobs: &mut HashMap<String, JobStatus>) {
    if jobs.len() <= MAX_TRACKED_JOBS {
        return;
    }
    let mut finished: Vec<(String, u64)> = jobs
        .values()
        .filter(|job| matches!(job.status.as_str(), "completed" | "failed" | "cancelled"))
        .map(|job| (job.id.clone(), job_started_timestamp(job)))
        .collect();
    finished.sort_by_key(|(_, started_at)| *started_at);
    for (job_id, _) in finished {
        if jobs.len() <= MAX_TRACKED_JOBS {
            break;
        }
        jobs.remove(&job_id);
    }
}

pub(crate) async fn update_job_running(state: &AppState, job_id: &str) {
    if let Some(job) = state.jobs.write().await.get_mut(job_id) {
        job.status = "running".to_string();
        job.running_at = Some(unix_now_millis().to_string());
    }
}

/// Replaces what a job reports it is doing. Progress is advisory: a job that
/// never calls this simply shows no bar.
pub(crate) async fn update_job_progress(state: &AppState, job_id: &str, progress: JobProgress) {
    if let Some(job) = state.jobs.write().await.get_mut(job_id) {
        job.progress = Some(progress);
    }
}

pub(crate) async fn update_job_output(state: &AppState, job_id: &str, text: &str) {
    if let Some(job) = state.jobs.write().await.get_mut(job_id) {
        job.output.push_str(text);
        if job.output.len() > MAX_JOB_OUTPUT_BYTES {
            job.output = text_tail(&job.output, MAX_JOB_OUTPUT_BYTES);
        }
    }
}

pub(crate) async fn append_job_command_output(
    state: &AppState,
    job_id: &str,
    output: &std::process::Output,
) {
    update_job_output(state, job_id, &command_output_text(output)).await;
}

pub(crate) async fn update_job_finished(
    state: &AppState,
    job_id: &str,
    status: &str,
    exit_code: Option<i32>,
    error: Option<String>,
) {
    let sync_job = state
        .jobs
        .read()
        .await
        .get(job_id)
        .is_some_and(|job| job.kind == crate::sync::SYNC_GENERATE_JOB_KIND);
    // The scheduler takes this lock before reading jobs. Record its outcome
    // before a finished result can disappear from the activity history.
    let _schedule_guard = if sync_job {
        Some(state.sync_schedule_lock.lock().await)
    } else {
        None
    };
    let mut jobs = state.jobs.write().await;
    if let Some(job) = jobs.get_mut(job_id) {
        job.status = status.to_string();
        job.resume_pending = false;
        job.finished_at = Some(unix_now_millis().to_string());
        job.exit_code = exit_code;
        // A run that diagnosed its own failure has set the cause already.
        if job.kind == crate::sync::SYNC_GENERATE_JOB_KIND
            && status == "failed"
            && job.cause.is_none()
        {
            job.cause = error.as_deref().map(sync_report::classify_error);
        }
        job.error = error;
        job.progress = None;
    }
    let mut keep_results = false;
    if sync_job {
        if let Err(error) = crate::sync_schedule::save_finished_results(state, &jobs).await {
            tracing::error!(?error, "could not persist scheduled sync outcome");
            keep_results = true;
        } else {
            crate::sync::prune_sync_results(&mut jobs);
        }
    }
    if !keep_results {
        prune_finished_jobs(&mut jobs);
    }
    if sync_job && let Err(error) = crate::sync::save_queue(state, &jobs).await {
        tracing::error!(?error, "could not persist sync completion");
    }
}

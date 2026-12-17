use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerMetrics {
    pub version: String,
    pub deployment_mode: String,
    pub books: usize,
    pub tracks: usize,
    pub users: usize,
    pub active_sessions: usize,
    pub listening_now: usize,
    pub running_jobs: usize,
    pub database_bytes: u64,
    pub covers_bytes: u64,
    pub library_root: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerUpdateInfo {
    pub channel: String,
    pub current_channel: String,
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub can_auto_update: bool,
    pub platform: Option<String>,
    pub release_url: String,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    pub message: Option<String>,
    pub last_update_result: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FaststartBookSummary {
    pub book_id: String,
    pub title: String,
    pub pending_files: usize,
    pub pending_bytes: u64,
    pub in_use: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FaststartStatus {
    pub enabled: bool,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub verification_limited: bool,
    pub mp4_files: usize,
    pub optimized_files: usize,
    pub pending_files: usize,
    pub unreadable_files: usize,
    pub pending_bytes: u64,
    pub books: Vec<FaststartBookSummary>,
    pub active_job_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AdminUser {
    pub id: String,
    pub username: String,
    pub is_admin: bool,
    pub is_owner: bool,
    pub can_approve_libation_requests: bool,
    pub allowed_book_ids: Option<Vec<String>>,
    pub libation_access: String, // "none" | "approval" | "direct"
    pub share_progress: bool,
    pub announce_finishes: bool,
    pub notify_finishes: bool,
    pub avatar: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BookMetadataUpdate {
    pub tags: Vec<crate::models::BookTag>,
    pub title: String,
    pub author: Option<String>,
    pub narrator: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub published_date: Option<String>,
    pub publisher: Option<String>,
    pub series: Option<String>,
    pub series_position: Option<String>,
    pub asin: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncAddonStatus {
    pub id: String,
    pub installed: bool,
    pub enabled: bool,
    pub managed: bool,
    pub can_toggle: bool,
    pub installed_version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub can_install: bool,
    pub package_bytes: Option<u64>,
    pub release_url: Option<String>,
    pub cli_path: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecognitionGpuStatus {
    pub supported: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SweepStatus {
    pub enabled: bool,
    pub books_per_night: usize,
    pub local_time: String,
    pub time_zone: String,
    pub next_run_at: u64,
    pub last_run_at: Option<u64>,
    pub last_queued: Option<usize>,
    pub last_error: Option<String>,
    pub pending_count: usize,
    pub eligible_count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobProgress {
    pub step: String,
    pub fraction: Option<f64>,
    pub completed: Option<usize>,
    pub total: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobStatus {
    pub id: String,
    pub kind: String,
    pub target_id: Option<String>,
    pub status: String,
    pub started_at: String,
    pub running_at: Option<String>,
    pub finished_at: Option<String>,
    pub queue_position: Option<u64>,
    pub pause_requested: bool,
    pub output: String,
    pub error: Option<String>,
    pub progress: Option<JobProgress>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChapterSyncReport {
    pub index: usize,
    pub label: String,
    pub status: String,
    pub grade: Option<String>,
    #[serde(rename = "textCoverage")]
    pub coverage: Option<f64>,
    pub gap_share: Option<f64>,
    pub duration_seconds: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncReport {
    pub graded: String,
    pub chapters: Vec<ChapterSyncReport>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentAccessStatus {
    pub enabled: bool,
    pub assistants: usize,
    pub listeners: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentTokenSummary {
    pub id: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CreatedAgentToken {
    pub token: String,
    pub agent_token: AgentTokenSummary,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BookGiftsStatus {
    pub enabled: bool,
    pub configured: bool,
    pub can_send: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChapterNotesProviderSummary {
    pub kind: String,
    pub model: String,
    pub base_url: Option<String>,
    pub has_api_key: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChapterNotesStatus {
    pub enabled: bool,
    pub provider: Option<ChapterNotesProviderSummary>,
    pub transcription_available: bool,
    pub can_generate: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibationAccount {
    pub managed: bool,
    pub id: String,
    pub account_id: String,
    pub name: Option<String>,
    pub locale: String,
    pub scan_library: bool,
    pub authenticated: bool,
    pub connection_state: String,
    pub last_successful_refresh: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibationStatus {
    pub auto_import_account_ids: Vec<String>,
    pub pending_login: Option<AudibleLogin>,
    pub enabled: bool,
    pub authenticated: bool,
    pub message: Option<String>,
    pub accounts: Vec<LibationAccount>,
    pub auto_refresh_hours: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibationDownloadRequest {
    pub id: String,
    pub user_id: String,
    pub username: String,
    pub asin: String,
    pub title: String,
    pub authors: Option<String>,
    pub status: String, // "pending" | "approved" | "rejected"
    pub created_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibroImportItem {
    pub name: String,
    pub status: String,
    pub detail: String,
    pub imported_at: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibroStatus {
    pub folder: Option<String>,
    pub last_checked: Option<String>,
    pub items: Vec<LibroImportItem>,
    pub job: Option<JobStatus>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Work {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub book_ids: Vec<String>,
    pub duration_seconds: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkSuggestion {
    pub book_id: String,
    pub work_id: String,
    pub book_title: String,
    pub work_title: String,
    pub book_duration_seconds: Option<f64>,
    pub work_duration_seconds: Option<f64>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkStore {
    pub works: Vec<Work>,
    pub suggestions: Vec<WorkSuggestion>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudRecognitionStatus {
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryMigrationInfo {
    pub library_root: String,
    pub state: String, // "idle" | "moving" | "complete" | "failed"
    pub destination: Option<String>,
    pub completed_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GiftSharingConfig {
    pub configured: bool,
    pub broker_origin: Option<String>,
    pub owner_secret_configured: bool,
    pub allow_readers: bool,
    pub retain_sender_state: bool,
    pub auto_recover_senders: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibationCatalogBook {
    pub catalog_id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub asin: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Option<String>,
    pub narrators: Option<String>,
    pub length_minutes: Option<i64>,
    pub publisher: Option<String>,
    pub book_status: Option<String>,
    pub local_book_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibroAccountSummary {
    pub nickname: String,
    pub email: String,
    pub synced_at: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibroBookInfo {
    pub narrators: Vec<String>,
    pub duration: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibroCatalogBook {
    pub description: String,
    pub isbn: String,
    pub title: String,
    pub authors: Vec<String>,
    pub publisher: String,
    pub audiobook_info: LibroBookInfo,
    #[serde(rename = "accountEmail")]
    pub account_email: String,
    #[serde(rename = "localBookId")]
    pub local_book_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibroAccountStatus {
    pub accounts: Vec<LibroAccountSummary>,
    pub connected: bool,
    pub email: Option<String>,
    pub synced_at: Option<String>,
    pub books: Vec<LibroCatalogBook>,
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudibleLogin {
    pub session_id: String,
    pub login_url: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub book_id: String,
    pub run_at: i64,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesRule {
    pub enabled: bool,
    pub local_time: String,
    pub time_zone: String,
    pub books_per_run: usize,
}

//! Audible / Libation integration: managed accounts, download requests,
//! catalog refresh & cover proxy, book liberation, sidecar metadata, and CLI execution.

use crate::*;

mod accounts;
mod catalog;
mod cli;
mod liberate;
mod requests;
mod sidecar;

pub(crate) use accounts::*;
pub(crate) use catalog::*;
pub(crate) use cli::*;
pub(crate) use liberate::*;
pub(crate) use requests::*;
pub(crate) use sidecar::*;

pub(crate) const LIBATION_METADATA_SIDECAR_SUFFIX: &str = ".metadata.json";

pub(crate) const MAX_LIBATION_METADATA_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) const MAX_PENDING_LIBATION_REQUESTS_PER_USER: usize = 100;

pub(crate) const MAX_TRACKED_LIBATION_REQUESTS: usize = 1_000;

pub(crate) const DEFAULT_LIBATION_AUTO_REFRESH_HOURS: u64 = 24;

pub(crate) const DEFAULT_LIBATION_READER_REFRESHES_PER_HOUR: u64 = 3;

pub(crate) const LIBATION_READER_REFRESH_WINDOW_SECONDS: u64 = 60 * 60;

pub(crate) const LIBATION_REFRESH_SCHEDULER_POLL_SECONDS: u64 = 15 * 60;

pub(crate) const LIBATION_LOGIN_SESSION_SECONDS: u64 = 10 * 60;

pub(crate) const LIBATION_LOGIN_START_TIMEOUT_SECONDS: u64 = 30;

/// How long a sign-in start waits for the Libation job lock. Together with
/// the sign-in URL wait above it must stay under the 90 second request
/// timeout, or the account is left `signing_in` behind a 408.
pub(crate) const LIBATION_LOGIN_LOCK_WAIT_SECONDS: u64 = 2;

/// How long one profile's library export is reused before the CLI is run
/// again. A finished liberate or refresh job ends that early.
pub(crate) const LIBATION_EXPORT_CACHE_SECONDS: u64 = 60;

/// The same for a linked account, whose export only this server's own jobs can
/// put out of date. The limit is for a job that broke off before saying so.
pub(crate) const LIBATION_LINKED_EXPORT_CACHE_SECONDS: u64 = 12 * 60 * 60;

/// How long a listing waits for a job to export an account that has no export
/// yet, before answering without it.
pub(crate) const LIBATION_LISTING_JOB_WAIT_SECONDS: u64 = 10;

/// How long a listing waits for another listing or a status check to finish
/// with the CLI. Clients give up on a listing after 30 seconds.
pub(crate) const LIBATION_LISTING_LOCK_WAIT_SECONDS: u64 = 20;

/// Set on a listing that may be old because Libation is busy.
pub(crate) const LIBATION_STALE_HEADER: &str = "x-operalibre-stale";

pub(crate) const MAX_LIBATION_ACCOUNT_LABEL_CHARS: usize = 80;

pub(crate) const MAX_LIBATION_ACCOUNT_ID_CHARS: usize = 320;

pub(crate) const MAX_LIBATION_RESPONSE_URL_CHARS: usize = 16_384;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LibationAccess {
    Direct,
    #[default]
    Approval,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct LibationRequestStore {
    #[serde(default)]
    pub(crate) requests: Vec<LibationDownloadRequest>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationRefreshStore {
    #[serde(default)]
    pub(crate) last_successful_scan: Option<u64>,
    #[serde(default)]
    pub(crate) manual_refreshes: HashMap<String, Vec<u64>>,
    #[serde(default)]
    pub(crate) legacy_ownership: HashMap<String, LegacyLibationOwnership>,
    #[serde(default)]
    pub(crate) auto_imports: HashMap<String, LibationAutoImport>,
    #[serde(default)]
    pub(crate) pending_downloads: Vec<PendingLibationDownload>,
    #[serde(default)]
    pub(crate) bulk_download_pending: bool,
    #[serde(default)]
    pub(crate) bulk_download_job_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationAutoImport {
    pub(crate) enabled_by: String,
    pub(crate) seen_asins: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingLibationDownload {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) initiated_by: Option<String>,
    #[serde(default)]
    pub(crate) job_id: Option<String>,
    pub(crate) profile_id: Option<String>,
    pub(crate) asin: String,
    pub(crate) grant_to_user: Option<String>,
}

/// Ownership captured immediately after scanning one account in a shared
/// Libation database. Libation itself keeps only one owner per ASIN.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LegacyLibationOwnership {
    pub(crate) account_id: String,
    pub(crate) locale: String,
    pub(crate) asins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) purchased_asins: Option<Vec<String>>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedLibationAccountStore {
    #[serde(default)]
    pub(crate) accounts: Vec<ManagedLibationAccount>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedLibationAccount {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) account_id: String,
    pub(crate) locale: String,
    pub(crate) added_by: String,
    pub(crate) added_at: String,
    #[serde(default = "default_libation_connection_state")]
    pub(crate) connection_state: String,
    #[serde(default)]
    pub(crate) authenticated: bool,
    #[serde(default)]
    pub(crate) last_successful_auth: Option<String>,
    #[serde(default)]
    pub(crate) last_successful_refresh: Option<String>,
    #[serde(default)]
    pub(crate) last_error: Option<String>,
}

pub(crate) fn default_libation_connection_state() -> String {
    "needs_sign_in".to_string()
}

pub(crate) struct PendingLibationLogin {
    pub(crate) profile_id: String,
    /// Only this user, or an owner, may see, finish, or cancel the sign-in.
    /// Otherwise another administrator could finish it with their own Amazon
    /// response and attach their Audible account to this profile.
    pub(crate) started_by: String,
    /// The sign-in created this account, so cancelling it leaves nothing behind.
    pub(crate) created_account: bool,
    pub(crate) login_url: String,
    pub(crate) expires_at: u64,
    pub(crate) response_sender: std::sync::mpsc::Sender<String>,
    pub(crate) completion: tokio::sync::oneshot::Receiver<Result<String, String>>,
    pub(crate) _job_guard: Arc<OwnedMutexGuard<()>>,
}

pub(crate) struct InteractiveLibationLogin {
    pub(crate) started: tokio::sync::oneshot::Receiver<Result<String, String>>,
    pub(crate) response_sender: std::sync::mpsc::Sender<String>,
    pub(crate) completion: tokio::sync::oneshot::Receiver<Result<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationDownloadRequest {
    pub(crate) id: String,
    pub(crate) user_id: String,
    pub(crate) username: String,
    pub(crate) asin: String,
    #[serde(default)]
    pub(crate) profile_id: Option<String>,
    #[serde(default)]
    pub(crate) profile_name: Option<String>,
    #[serde(default)]
    pub(crate) catalog_id: Option<String>,
    pub(crate) title: String,
    pub(crate) status: String,
    pub(crate) requested_at: String,
    pub(crate) decided_at: Option<String>,
    pub(crate) decided_by: Option<String>,
    pub(crate) job_id: Option<String>,
}

#[derive(Debug, Deserialize)]
// Permission payloads reject unknown fields. These types all model an
// absent field as a permissive default -- a missing `allowedBookIds`
// means "no restrictions" -- so a client that misspells a key would
// otherwise silently widen a user's access and still get a 200.
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UpdateLibationAccessRequest {
    pub(crate) libation_access: LibationAccess,
}

#[derive(Debug, Deserialize)]
// Permission payloads reject unknown fields. These types all model an
// absent field as a permissive default -- a missing `allowedBookIds`
// means "no restrictions" -- so a client that misspells a key would
// otherwise silently widen a user's access and still get a 200.
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UpdateLibationApprovalRequest {
    pub(crate) can_approve_libation_requests: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateLibationDownloadRequest {
    // Clients also send a `title`. It is ignored (unknown fields are allowed
    // here): the stored title comes from the Audible library instead.
    #[serde(default)]
    pub(crate) profile_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartLibationLoginRequest {
    #[serde(default)]
    pub(crate) profile_id: Option<String>,
    pub(crate) label: String,
    pub(crate) account_id: String,
    pub(crate) locale: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompleteLibationLoginRequest {
    pub(crate) response_url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateLibationAccountRequest {
    pub(crate) label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationLoginStarted {
    pub(crate) session_id: String,
    pub(crate) profile_id: String,
    pub(crate) login_url: String,
    pub(crate) expires_at: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DecideLibationDownloadRequest {
    pub(crate) approved: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationAccessResponse {
    pub(crate) enabled: bool,
    pub(crate) libation_access: LibationAccess,
    pub(crate) auto_refresh_hours: Option<u64>,
    pub(crate) manual_refreshes_per_hour: u64,
}

/// The raw sidecar Libation can save beside a liberated audiobook. Its schema
/// mirrors Audible responses and has changed over time, so we extract the
/// stable, user-facing fields rather than deserializing one rigid version.
#[derive(Default)]
pub(crate) struct LibationSidecarMetadata {
    pub(crate) title: Option<String>,
    pub(crate) subtitle: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) narrator: Option<String>,
    pub(crate) asin: Option<String>,
    pub(crate) summary: MetadataSummary,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationStatus {
    pub(crate) enabled: bool,
    pub(crate) cli_path: Option<String>,
    pub(crate) libation_files_dir: Option<String>,
    pub(crate) library_root: String,
    pub(crate) accounts: Vec<LibationAccount>,
    pub(crate) authenticated: bool,
    pub(crate) message: Option<String>,
    pub(crate) auto_refresh_hours: Option<u64>,
    pub(crate) manual_refreshes_per_hour: u64,
    pub(crate) last_successful_refresh: Option<u64>,
    pub(crate) auto_import_account_ids: Vec<String>,
    pub(crate) pending_login: Option<LibationLoginStarted>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationAccount {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) name: Option<String>,
    pub(crate) locale: String,
    pub(crate) scan_library: bool,
    pub(crate) authenticated: bool,
    pub(crate) managed: bool,
    pub(crate) connection_state: String,
    pub(crate) last_successful_auth: Option<String>,
    pub(crate) last_successful_refresh: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) added_by: Option<String>,
    pub(crate) added_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibationBook {
    pub(crate) catalog_id: String,
    pub(crate) profile_id: String,
    pub(crate) profile_name: String,
    pub(crate) account_id: Option<String>,
    pub(crate) asin: String,
    pub(crate) title: String,
    pub(crate) subtitle: Option<String>,
    pub(crate) authors: Option<String>,
    pub(crate) narrators: Option<String>,
    pub(crate) length_minutes: Option<i64>,
    pub(crate) description: Option<String>,
    pub(crate) publisher: Option<String>,
    pub(crate) book_status: Option<String>,
    pub(crate) pdf_status: Option<String>,
    pub(crate) content_type: Option<String>,
    pub(crate) locale: Option<String>,
    pub(crate) last_downloaded: Option<String>,
    pub(crate) is_audible_plus: bool,
    pub(crate) cover_art_url: Option<String>,
    pub(crate) local_book_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct LibationExportRecord {
    #[serde(rename = "Account")]
    #[serde(alias = "AccountId")]
    pub(crate) account: Option<String>,
    #[serde(rename = "Audible Product Id")]
    #[serde(alias = "AudibleProductId")]
    pub(crate) audible_product_id: Option<String>,
    #[serde(rename = "Title")]
    pub(crate) title: Option<String>,
    #[serde(rename = "Subtitle")]
    pub(crate) subtitle: Option<String>,
    #[serde(rename = "Authors")]
    #[serde(alias = "AuthorNames")]
    pub(crate) author_names: Option<String>,
    #[serde(rename = "Narrators")]
    #[serde(alias = "NarratorNames")]
    pub(crate) narrator_names: Option<String>,
    #[serde(rename = "Length In Minutes")]
    #[serde(alias = "LengthInMinutes")]
    pub(crate) length_in_minutes: Option<i64>,
    #[serde(rename = "Description")]
    pub(crate) description: Option<String>,
    #[serde(rename = "Publisher")]
    pub(crate) publisher: Option<String>,
    #[serde(rename = "Book Liberated Status")]
    #[serde(alias = "BookStatus")]
    pub(crate) book_status: Option<String>,
    #[serde(rename = "PDF Liberated Status")]
    #[serde(alias = "PdfStatus")]
    pub(crate) pdf_status: Option<String>,
    #[serde(rename = "Content Type")]
    #[serde(alias = "ContentType")]
    pub(crate) content_type: Option<String>,
    #[serde(rename = "Locale")]
    pub(crate) locale: Option<String>,
    #[serde(rename = "Last Downloaded")]
    #[serde(alias = "LastDownloaded")]
    pub(crate) last_downloaded: Option<String>,
    #[serde(rename = "Is Audible Plus?")]
    #[serde(alias = "IsAudiblePlus")]
    pub(crate) is_audible_plus: Option<bool>,
    #[serde(rename = "Cover Id")]
    #[serde(alias = "PictureId")]
    pub(crate) picture_id: Option<String>,
    #[serde(rename = "Cover Id Large")]
    #[serde(alias = "PictureLarge")]
    pub(crate) picture_large: Option<String>,
}

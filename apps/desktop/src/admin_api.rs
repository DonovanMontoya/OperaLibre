use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::Agent;

use crate::admin_models::{
    AdminUser, AgentAccessStatus, AgentTokenSummary, BookGiftsStatus, BookMetadataUpdate,
    ChapterNotesStatus, CloudRecognitionStatus, CreatedAgentToken, FaststartStatus,
    GiftSharingConfig, JobStatus, LibationCatalogBook, LibationDownloadRequest, LibationStatus,
    LibraryMigrationInfo, LibroAccountStatus, LibroStatus, RecognitionGpuStatus, ServerMetrics,
    ServerUpdateInfo, SweepStatus, SyncAddonStatus, SyncReport, WorkStore,
};
use crate::api::Session;
use crate::models::{AuthUser, Book};

fn agent(timeout_secs: u64) -> Agent {
    Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn parse_error_body(status: u16, body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(msg) = val
            .get("message")
            .or_else(|| val.get("error"))
            .and_then(|v| v.as_str())
    {
        return msg.to_owned();
    }
    let clean = body.trim();
    if !clean.is_empty() && clean.len() < 160 {
        format!("HTTP {status}: {clean}")
    } else {
        format!("Server returned HTTP {status}")
    }
}

fn read_json<T: DeserializeOwned>(mut resp: ureq::http::Response<ureq::Body>) -> Result<T, String> {
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading server response: {e}"))?;
    if !(200..300).contains(&status) {
        return Err(parse_error_body(status, &text));
    }
    serde_json::from_str(&text).map_err(|e| format!("Unexpected server response: {e}"))
}

fn check_ok(mut resp: ureq::http::Response<ureq::Body>) -> Result<(), String> {
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(());
    }
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    Err(parse_error_body(status, &text))
}

pub(crate) fn auth_get<T: DeserializeOwned>(
    session: &Session,
    path: &str,
    timeout: u64,
) -> Result<T, String> {
    let url = format!("{}{path}", session.normalized_base());
    let resp = agent(timeout)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Request failed: {e}"))?;
    read_json(resp)
}

pub(crate) fn auth_post_json<B: Serialize, T: DeserializeOwned>(
    session: &Session,
    path: &str,
    body: &B,
    timeout: u64,
) -> Result<T, String> {
    let url = format!("{}{path}", session.normalized_base());
    let resp = agent(timeout)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(body)
        .map_err(|e| format!("Request failed: {e}"))?;
    read_json(resp)
}

pub(crate) fn auth_put_json<B: Serialize, T: DeserializeOwned>(
    session: &Session,
    path: &str,
    body: &B,
    timeout: u64,
) -> Result<T, String> {
    let url = format!("{}{path}", session.normalized_base());
    let resp = agent(timeout)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(body)
        .map_err(|e| format!("Request failed: {e}"))?;
    read_json(resp)
}

pub(crate) fn auth_delete_ok(session: &Session, path: &str, timeout: u64) -> Result<(), String> {
    let url = format!("{}{path}", session.normalized_base());
    let resp = agent(timeout)
        .delete(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Request failed: {e}"))?;
    check_ok(resp)
}

// ── Server metrics, updates & maintenance ───────────────────────────────────

pub fn get_metrics(session: &Session) -> Result<ServerMetrics, String> {
    auth_get(session, "/api/metrics", 12)
}

pub fn get_update_status(session: &Session, force: bool) -> Result<ServerUpdateInfo, String> {
    let path = if force {
        "/api/update?refresh=true"
    } else {
        "/api/update"
    };
    auth_get(session, path, 20)
}

pub fn set_update_channel(session: &Session, channel: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Body<'a> {
        channel: &'a str,
    }
    let url = format!("{}/api/update/channel", session.normalized_base());
    let resp = agent(15)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(Body { channel })
        .map_err(|e| format!("Channel update failed: {e}"))?;
    check_ok(resp)
}

pub fn install_server_update(session: &Session, channel: Option<&str>) -> Result<(), String> {
    #[derive(Serialize)]
    struct Body<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        channel: Option<&'a str>,
    }
    let url = format!("{}/api/update/install", session.normalized_base());
    let resp = agent(30)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(Body { channel })
        .map_err(|e| format!("Install request failed: {e}"))?;
    check_ok(resp)
}

pub fn get_faststart_status(session: &Session) -> Result<FaststartStatus, String> {
    auth_get(session, "/api/library/faststart", 20)
}

pub fn start_faststart(session: &Session) -> Result<(), String> {
    let url = format!("{}/api/library/faststart", session.normalized_base());
    let resp = agent(20)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({ "includeActive": false }))
        .map_err(|e| format!("Faststart request failed: {e}"))?;
    check_ok(resp)
}

pub fn download_backup_bytes(session: &Session) -> Result<Vec<u8>, String> {
    let url = format!("{}/api/admin/backup", session.normalized_base());
    let mut resp = agent(60)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Backup request failed: {e}"))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(parse_error_body(status, &text));
    }
    resp.body_mut()
        .with_config()
        .limit(128 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Failed reading backup archive: {e}"))
}

// ── Users ───────────────────────────────────────────────────────────────────

pub fn list_users(session: &Session) -> Result<Vec<AdminUser>, String> {
    auth_get(session, "/api/users", 12)
}

pub fn create_user(
    session: &Session,
    username: &str,
    password: &str,
    is_admin: bool,
) -> Result<AdminUser, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Body<'a> {
        username: &'a str,
        password: &'a str,
        is_admin: bool,
    }
    auth_post_json(
        session,
        "/api/users",
        &Body {
            username,
            password,
            is_admin,
        },
        15,
    )
}

pub fn delete_user(session: &Session, user_id: &str) -> Result<(), String> {
    auth_delete_ok(
        session,
        &format!("/api/users/{}", urlencoding::encode(user_id)),
        15,
    )
}

pub fn set_user_role(
    session: &Session,
    user_id: &str,
    is_admin: bool,
) -> Result<AdminUser, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Body {
        is_admin: bool,
    }
    auth_put_json(
        session,
        &format!("/api/users/{}/role", urlencoding::encode(user_id)),
        &Body { is_admin },
        15,
    )
}

pub fn set_user_libation_access(
    session: &Session,
    user_id: &str,
    access: &str,
) -> Result<AdminUser, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Body<'a> {
        libation_access: &'a str,
    }
    auth_put_json(
        session,
        &format!(
            "/api/users/{}/libation-access",
            urlencoding::encode(user_id)
        ),
        &Body {
            libation_access: access,
        },
        15,
    )
}

pub fn reset_user_password(session: &Session, user_id: &str, password: &str) -> Result<(), String> {
    let url = format!(
        "{}/api/users/{}/password",
        session.normalized_base(),
        urlencoding::encode(user_id)
    );
    let resp = agent(15)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({"newPassword": password}))
        .map_err(|e| format!("Password reset failed: {e}"))?;
    check_ok(resp)
}

// ── Book metadata, sync reports & works ─────────────────────────────────────

pub fn update_book_metadata(
    session: &Session,
    book_id: &str,
    patch: &BookMetadataUpdate,
) -> Result<Book, String> {
    auth_put_json(
        session,
        &format!("/api/books/{}/metadata", urlencoding::encode(book_id)),
        patch,
        20,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobCreated {
    pub job_id: String,
}

pub fn generate_book_sync(session: &Session, book_id: &str) -> Result<JobStatus, String> {
    let job: JobCreated = auth_post_json(
        session,
        &format!("/api/books/{}/sync/generate", urlencoding::encode(book_id)),
        &serde_json::json!({}),
        20,
    )?;
    auth_get(
        session,
        &format!("/api/jobs/{}", urlencoding::encode(&job.job_id)),
        12,
    )
}

pub fn get_sync_report(session: &Session, book_id: &str) -> Result<SyncReport, String> {
    auth_get(
        session,
        &format!("/api/books/{}/sync/report", urlencoding::encode(book_id)),
        15,
    )
}

pub fn list_works(session: &Session) -> Result<WorkStore, String> {
    auth_get(session, "/api/works", 15)
}

pub fn link_work(session: &Session, book_id: &str, work_id: &str) -> Result<(), String> {
    let url = format!("{}/api/works/link", session.normalized_base());
    let resp = agent(15)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({ "bookId": book_id, "workId": work_id }))
        .map_err(|e| format!("Work link failed: {e}"))?;
    check_ok(resp)
}

pub fn reject_work_suggestion(
    session: &Session,
    book_id: &str,
    work_id: &str,
) -> Result<(), String> {
    let url = format!("{}/api/works/reject", session.normalized_base());
    let resp = agent(15)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({ "bookId": book_id, "workId": work_id }))
        .map_err(|e| format!("Reject suggestion failed: {e}"))?;
    check_ok(resp)
}

// ── Experiments & sync jobs ─────────────────────────────────────────────────

pub fn get_sync_addon_status(session: &Session) -> Result<SyncAddonStatus, String> {
    auth_get(session, "/api/experimental-features/readalong-sync", 15)
}

pub fn set_sync_addon_enabled(session: &Session, enabled: bool) -> Result<SyncAddonStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/readalong-sync/enabled",
        &serde_json::json!({ "enabled": enabled }),
        15,
    )
}

pub fn get_recognition_gpu(session: &Session) -> Result<RecognitionGpuStatus, String> {
    auth_get(session, "/api/experimental-features/readalong-sync/gpu", 12)
}

pub fn set_recognition_gpu(
    session: &Session,
    enabled: bool,
) -> Result<RecognitionGpuStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/readalong-sync/gpu",
        &serde_json::json!({ "enabled": enabled }),
        12,
    )
}

pub fn get_sync_sweep(session: &Session) -> Result<SweepStatus, String> {
    auth_get(session, "/api/sync-sweep", 12)
}

pub fn set_sync_sweep(
    session: &Session,
    enabled: bool,
    books_per_night: usize,
    local_time: &str,
    time_zone: &str,
) -> Result<SweepStatus, String> {
    auth_put_json(
        session,
        "/api/sync-sweep",
        &serde_json::json!({
            "enabled": enabled,
            "booksPerNight": books_per_night,
            "localTime": local_time,
            "timeZone": time_zone,
        }),
        15,
    )
}

pub fn run_sync_sweep_now(session: &Session) -> Result<(), String> {
    let url = format!("{}/api/sync-sweep/run", session.normalized_base());
    let resp = agent(20)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({}))
        .map_err(|e| format!("Sweep run failed: {e}"))?;
    check_ok(resp)
}

pub fn list_jobs(session: &Session) -> Result<Vec<JobStatus>, String> {
    auth_get(session, "/api/jobs", 12)
}

pub fn control_sync_job(session: &Session, job_id: &str, action: &str) -> Result<(), String> {
    let url = format!(
        "{}/api/sync-jobs/{}",
        session.normalized_base(),
        urlencoding::encode(job_id)
    );
    let resp = agent(15)
        .patch(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({ "action": action }))
        .map_err(|e| format!("Job control failed: {e}"))?;
    check_ok(resp)
}

pub fn dismiss_sync_job(session: &Session, job_id: &str) -> Result<(), String> {
    auth_delete_ok(
        session,
        &format!("/api/sync-jobs/{}", urlencoding::encode(job_id)),
        12,
    )
}

pub fn get_agent_access(session: &Session) -> Result<AgentAccessStatus, String> {
    auth_get(session, "/api/experimental-features/agent-access", 12)
}

pub fn set_agent_access_enabled(
    session: &Session,
    enabled: bool,
) -> Result<AgentAccessStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/agent-access/enabled",
        &serde_json::json!({ "enabled": enabled }),
        12,
    )
}

pub fn get_book_gifts(session: &Session) -> Result<BookGiftsStatus, String> {
    auth_get(session, "/api/experimental-features/book-gifts", 12)
}

pub fn set_book_gifts_enabled(session: &Session, enabled: bool) -> Result<BookGiftsStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/book-gifts/enabled",
        &serde_json::json!({ "enabled": enabled }),
        12,
    )
}

pub fn get_chapter_notes_experiment(session: &Session) -> Result<ChapterNotesStatus, String> {
    auth_get(session, "/api/experimental-features/chapter-notes", 12)
}

pub fn set_chapter_notes_enabled(
    session: &Session,
    enabled: bool,
) -> Result<ChapterNotesStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/chapter-notes/enabled",
        &serde_json::json!({ "enabled": enabled }),
        12,
    )
}

pub fn save_chapter_notes_provider(
    session: &Session,
    kind: &str,
    model: &str,
    base_url: Option<&str>,
    api_key: Option<&str>,
) -> Result<ChapterNotesStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/chapter-notes/provider",
        &serde_json::json!({
            "kind": kind,
            "model": model,
            "baseUrl": base_url,
            "apiKey": api_key,
        }),
        15,
    )
}

// ── Imports: Libation & Libro.fm ────────────────────────────────────────────

pub fn get_libation_status(session: &Session) -> Result<LibationStatus, String> {
    auth_get(session, "/api/libation/status", 15)
}

pub fn list_libation_requests(session: &Session) -> Result<Vec<LibationDownloadRequest>, String> {
    auth_get(session, "/api/libation/requests", 15)
}

pub fn decide_libation_request(
    session: &Session,
    request_id: &str,
    approved: bool,
) -> Result<(), String> {
    let url = format!(
        "{}/api/libation/requests/{}/decision",
        session.normalized_base(),
        urlencoding::encode(request_id)
    );
    let resp = agent(20)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({"approved": approved}))
        .map_err(|e| format!("Decision failed: {e}"))?;
    check_ok(resp)
}

pub fn trigger_libation_sync(session: &Session) -> Result<JobCreated, String> {
    auth_post_json(session, "/api/libation/sync", &serde_json::json!({}), 25)
}
pub fn get_libro_status(session: &Session) -> Result<LibroStatus, String> {
    auth_get(session, "/api/libro", 15)
}

pub fn set_libro_folder(session: &Session, folder: Option<&str>) -> Result<LibroStatus, String> {
    auth_put_json(
        session,
        "/api/libro",
        &serde_json::json!({ "folder": folder }),
        15,
    )
}

pub fn scan_libro_folder(session: &Session) -> Result<JobCreated, String> {
    auth_post_json(session, "/api/libro/scan", &serde_json::json!({}), 25)
}

// ── Account Settings: Progress Sharing, Password & Agent Tokens ─────────────

pub fn update_progress_sharing(
    session: &Session,
    share_progress: bool,
    announce_finishes: bool,
    notify_finishes: bool,
) -> Result<AuthUser, String> {
    // The server answers with the updated user itself, not wrapped.
    auth_put_json(
        session,
        "/api/me/progress-sharing",
        &serde_json::json!({
            "shareProgress": share_progress,
            "announceFinishes": announce_finishes,
            "notifyFinishes": notify_finishes,
        }),
        12,
    )
}

pub fn change_own_password(
    session: &Session,
    user_id: &str,
    current_password: &str,
    new_password: &str,
) -> Result<(), String> {
    let url = format!(
        "{}/api/users/{}/password",
        session.normalized_base(),
        urlencoding::encode(user_id)
    );
    let resp = agent(15)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({
            "currentPassword": current_password,
            "newPassword": new_password,
        }))
        .map_err(|e| format!("Password update failed: {e}"))?;
    check_ok(resp)
}

pub fn list_agent_tokens(session: &Session) -> Result<Vec<AgentTokenSummary>, String> {
    auth_get(session, "/api/me/agent-tokens", 12)
}

pub fn create_agent_token(
    session: &Session,
    name: &str,
    scopes: &[String],
) -> Result<CreatedAgentToken, String> {
    auth_post_json(
        session,
        "/api/me/agent-tokens",
        &serde_json::json!({
            "name": name,
            "scopes": scopes,
        }),
        15,
    )
}

pub fn delete_agent_token(session: &Session, token_id: &str) -> Result<(), String> {
    auth_delete_ok(
        session,
        &format!("/api/me/agent-tokens/{}", urlencoding::encode(token_id)),
        12,
    )
}

pub fn update_avatar(session: &Session, avatar: Option<&str>) -> Result<AuthUser, String> {
    auth_put_json(
        session,
        "/api/me/avatar",
        &serde_json::json!({ "avatar": avatar }),
        12,
    )
}

// ── Per-User Book Access ────────────────────────────────────────────────────

pub fn update_user_book_access(
    session: &Session,
    user_id: &str,
    allowed_book_ids: Option<&[String]>,
) -> Result<AdminUser, String> {
    auth_put_json(
        session,
        &format!("/api/users/{}/book-access", urlencoding::encode(user_id)),
        &serde_json::json!({ "allowedBookIds": allowed_book_ids }),
        15,
    )
}

// ── Multipart Uploads, Covers & Kobo Export ─────────────────────────────────

fn build_multipart(
    boundary: &str,
    fields: &[(&str, &str)],
    files: &[(&str, &str, &str, &[u8])],
) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    for (field, filename, content_type, bytes) in files {
        let safe_name = filename.replace(['"', '\r', '\n'], "_");
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{field}\"; filename=\"{safe_name}\"\r\nContent-Type: {content_type}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

#[cfg(test)]
pub fn upload_audiobook(
    session: &Session,
    book_name: &str,
    paths: &[std::path::PathBuf],
) -> Result<Vec<Book>, String> {
    stream_audiobook(session, book_name, paths, |_, _| {})
}

struct MultipartUpload<F> {
    parts: std::collections::VecDeque<Box<dyn std::io::Read>>,
    progress: F,
    total: u64,
    sent: u64,
    last_percent: u64,
}
impl<F: FnMut(u64, u64)> std::io::Read for MultipartUpload<F> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        while let Some(current) = self.parts.front_mut() {
            let n = current.read(buffer)?;
            if n == 0 {
                self.parts.pop_front();
                continue;
            }
            self.sent += n as u64;
            let percent = self.sent.saturating_mul(100) / self.total;
            if self.last_percent != percent {
                self.last_percent = percent;
                (self.progress)(self.sent, self.total);
            }
            return Ok(n);
        }
        Ok(0)
    }
}
pub fn stream_audiobook(
    session: &Session,
    book_name: &str,
    paths: &[std::path::PathBuf],
    progress: impl FnMut(u64, u64),
) -> Result<Vec<Book>, String> {
    use std::io::Cursor;
    let boundary = format!("----OperaLibreDesktop{}", crate::api::next_write_ms());
    let header = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"bookName\"\r\n\r\n{book_name}\r\n"
    );
    let mut body = MultipartUpload {
        parts: Default::default(),
        progress,
        total: header.len() as u64,
        sent: 0,
        last_percent: 0,
    };
    body.parts.push_back(Box::new(Cursor::new(header)));
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("Invalid file name")?
            .replace(['"', '\r', '\n'], "_");
        let part = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        );
        let file = std::fs::File::open(path).map_err(|e| format!("Could not read {name}: {e}"))?;
        body.total += file.metadata().map_err(|e| e.to_string())?.len() + part.len() as u64 + 2;
        body.parts.push_back(Box::new(Cursor::new(part)));
        body.parts.push_back(Box::new(file));
        body.parts.push_back(Box::new(Cursor::new(b"\r\n")));
    }
    let end = format!("--{boundary}--\r\n");
    body.total += end.len() as u64;
    body.parts.push_back(Box::new(Cursor::new(end)));
    let resp = agent(86400)
        .post(format!("{}/api/library/upload", session.normalized_base()))
        .header("Authorization", format!("Bearer {}", session.token))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .send(ureq::SendBody::from_reader(&mut body))
        .map_err(|e| format!("Upload failed: {e}"))?;
    read_json(resp)
}

pub fn upload_ebook(
    session: &Session,
    book_id: &str,
    path: &std::path::Path,
) -> Result<Vec<Book>, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.epub");
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read EPUB: {e}"))?;
    let boundary = format!("----OperaLibreEpub{}", crate::api::now_unix_ms());
    let body = build_multipart(
        &boundary,
        &[],
        &[("file", name, "application/epub+zip", &bytes)],
    );
    let url = format!(
        "{}/api/books/{}/ebook",
        session.normalized_base(),
        urlencoding::encode(book_id)
    );
    let resp = agent(120)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body[..])
        .map_err(|e| format!("EPUB upload failed: {e}"))?;
    read_json(resp)
}

pub fn upload_book_cover(
    session: &Session,
    book_id: &str,
    path: &std::path::Path,
) -> Result<Book, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cover.jpg");
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read cover image: {e}"))?;
    let boundary = format!("----OperaLibreCover{}", crate::api::now_unix_ms());
    let body = build_multipart(&boundary, &[], &[("file", name, mime, &bytes)]);
    let url = format!(
        "{}/api/books/{}/cover",
        session.normalized_base(),
        urlencoding::encode(book_id)
    );
    let resp = agent(45)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body[..])
        .map_err(|e| format!("Cover upload failed: {e}"))?;
    read_json(resp)
}

pub fn remove_book_cover(session: &Session, book_id: &str) -> Result<Book, String> {
    let url = format!(
        "{}/api/books/{}/cover",
        session.normalized_base(),
        urlencoding::encode(book_id)
    );
    let resp = agent(15)
        .delete(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Remove cover failed: {e}"))?;
    read_json(resp)
}

pub fn download_kobo_epub(
    session: &Session,
    book_id: &str,
    dest: &std::path::Path,
) -> Result<(), String> {
    let url = format!(
        "{}/api/books/{}/readalong.epub",
        session.normalized_base(),
        urlencoding::encode(book_id)
    );
    let mut resp = agent(3600)
        .get(&url)
        .header("Authorization", format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Kobo export failed: {e}"))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(parse_error_body(
            status,
            &resp.body_mut().read_to_string().unwrap_or_default(),
        ));
    }
    save_kobo_epub(&mut resp.body_mut().as_reader(), dest)
        .map_err(|e| format!("Kobo export failed: {e}"))
}

fn save_kobo_epub(reader: &mut dyn std::io::Read, dest: &std::path::Path) -> std::io::Result<()> {
    use std::io::{Error, Read, Seek};
    let tmp = dest.with_file_name(format!(".operalibre-{}.part", crate::api::next_write_ms()));
    let mut output = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .read(true)
        .open(&tmp)?;
    let result = (|| {
        let written = std::io::copy(reader, &mut output)?;
        output.sync_all()?;
        output.rewind()?;
        let mut epub = zip::ZipArchive::new(output)?;
        let mut mime = String::new();
        epub.by_name("mimetype")?
            .take(32)
            .read_to_string(&mut mime)?;
        if mime != "application/epub+zip"
            || epub.by_name("META-INF/container.xml").is_err()
            || !epub
                .file_names()
                .any(|name| name.is_ok_and(|n| n.ends_with(".smil")))
        {
            return Err(Error::other("The read-along EPUB is incomplete"));
        }
        drop(epub);
        if std::fs::metadata(&tmp)?.len() != written {
            return Err(Error::other("Transfer size mismatch"));
        }
        std::fs::rename(&tmp, dest)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

// ── Get Books: Audible (Libation) & Libro.fm Purchased Catalogs ─────────────

pub fn list_libation_books(session: &Session) -> Result<Vec<LibationCatalogBook>, String> {
    auth_get(session, "/api/libation/books", 20)
}

pub fn liberate_libation_book(
    session: &Session,
    profile_id: &str,
    asin: &str,
) -> Result<JobCreated, String> {
    let path = if profile_id.is_empty() {
        format!("/api/libation/books/{}/liberate", urlencoding::encode(asin))
    } else {
        format!(
            "/api/libation/accounts/{}/books/{}/liberate",
            urlencoding::encode(profile_id),
            urlencoding::encode(asin)
        )
    };
    auth_post_json(session, &path, &serde_json::json!({}), 30)
}

pub fn request_libation_book(
    session: &Session,
    profile_id: &str,
    asin: &str,
    title: &str,
) -> Result<(), String> {
    let url = format!(
        "{}/api/libation/requests/{}",
        session.normalized_base(),
        urlencoding::encode(asin)
    );
    let resp = agent(20)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({"profileId": profile_id, "title": title}))
        .map_err(|e| format!("Request failed: {e}"))?;
    check_ok(resp)
}

pub fn get_libro_account(session: &Session) -> Result<LibroAccountStatus, String> {
    auth_get(session, "/api/me/libro", 20)
}

pub fn connect_libro_account(
    session: &Session,
    email: &str,
    password: &str,
) -> Result<JobCreated, String> {
    auth_post_json(
        session,
        "/api/me/libro",
        &serde_json::json!({ "email": email, "password": password }),
        30,
    )
}

pub fn refresh_libro_account(session: &Session) -> Result<JobCreated, String> {
    auth_post_json(session, "/api/me/libro/refresh", &serde_json::json!({}), 30)
}
pub fn import_libro_book(
    session: &Session,
    isbn: &str,
    email: Option<&str>,
) -> Result<JobCreated, String> {
    let account = email
        .map(|email| format!("?email={}", urlencoding::encode(email)))
        .unwrap_or_default();
    auth_post_json(
        session,
        &format!(
            "/api/me/libro/books/{}/import{account}",
            urlencoding::encode(isbn)
        ),
        &serde_json::json!({}),
        30,
    )
}

// ── Cloud Recognition, Library Migration & Book Gifts Config ────────────────

pub fn get_cloud_recognition(session: &Session) -> Result<CloudRecognitionStatus, String> {
    auth_get(
        session,
        "/api/experimental-features/readalong-sync/cloud-recognition",
        12,
    )
}

pub fn set_cloud_recognition(
    session: &Session,
    api_key: &str,
    acknowledge_privacy: bool,
) -> Result<CloudRecognitionStatus, String> {
    auth_put_json(
        session,
        "/api/experimental-features/readalong-sync/cloud-recognition",
        &serde_json::json!({
            "apiKey": api_key,
            "acknowledgePrivacy": acknowledge_privacy,
        }),
        15,
    )
}

pub fn clear_cloud_recognition(session: &Session) -> Result<(), String> {
    auth_delete_ok(
        session,
        "/api/experimental-features/readalong-sync/cloud-recognition",
        12,
    )
}

pub fn get_library_migration(session: &Session) -> Result<LibraryMigrationInfo, String> {
    auth_get(session, "/api/library/migration", 12)
}

pub fn validate_library_migration(session: &Session, destination: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Wrap {
        destination: String,
    }
    let w: Wrap = auth_post_json(
        session,
        "/api/library/migration/validate",
        &serde_json::json!({ "destination": destination }),
        20,
    )?;
    Ok(w.destination)
}

pub fn start_library_migration(session: &Session, destination: &str) -> Result<(), String> {
    let url = format!("{}/api/library/migration", session.normalized_base());
    let resp = agent(30)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({
            "destination": destination,
            "confirmed": true,
        }))
        .map_err(|e| format!("Library migration failed: {e}"))?;
    check_ok(resp)
}

pub fn get_gift_config(session: &Session) -> Result<GiftSharingConfig, String> {
    auth_get(session, "/api/admin/shares/config", 12)
}

pub fn save_gift_config(
    session: &Session,
    broker_origin: &str,
    owner_secret: Option<&str>,
    allow_readers: bool,
) -> Result<GiftSharingConfig, String> {
    if !session.normalized_base().starts_with("https://") {
        return Err("Connect over HTTPS to configure book gifts.".into());
    }
    auth_put_json(
        session,
        "/api/admin/shares/config",
        &serde_json::json!({
            "brokerOrigin": broker_origin,
            "ownerSecret": owner_secret,
            "allowReaders": allow_readers,
            "ownerControlsBroker": true,
        }),
        15,
    )
}

pub fn download_stream_to_file(
    session: &Session,
    url: &str,
    dest: &std::path::Path,
) -> Result<u64, String> {
    let mut resp = agent(300)
        .get(url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(parse_error_body(status, &text));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Cache dir error: {e}"))?;
    }
    let tmp = dest.with_extension("part");
    let mut file =
        std::fs::File::create(&tmp).map_err(|e| format!("Could not create cache file: {e}"))?;
    let mut reader = resp.body_mut().as_reader();
    let written =
        std::io::copy(&mut reader, &mut file).map_err(|e| format!("Download write error: {e}"))?;
    if written == 0 {
        return Err("The downloaded track is empty".into());
    }
    std::fs::rename(&tmp, dest).map_err(|e| format!("Finalize cache file error: {e}"))?;
    Ok(written)
}

pub fn restore_backup(
    session: &Session,
    path: &std::path::Path,
) -> Result<serde_json::Value, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Backup unavailable: {e}"))?;
    let response = agent(300)
        .post(format!("{}/api/admin/backup", session.normalized_base()))
        .header("Authorization", format!("Bearer {}", session.token))
        .header("Content-Type", "application/json")
        .send(file)
        .map_err(|e| format!("Restore failed: {e}"))?;
    read_json(response)
}
pub fn rename_libro(session: &Session, email: &str, nickname: &str) -> Result<(), String> {
    let response = agent(20)
        .patch(format!("{}/api/me/libro", session.normalized_base()))
        .header("Authorization", format!("Bearer {}", session.token))
        .send_json(serde_json::json!({"email":email,"nickname":nickname}))
        .map_err(|e| format!("Rename failed: {e}"))?;
    check_ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    #[test]
    fn kobo_export_publishes_only_complete_readalong_archives() {
        let dir = std::env::temp_dir().join(format!(
            "kobo-{}-{}",
            std::process::id(),
            crate::api::next_write_ms()
        ));
        std::fs::create_dir(&dir).unwrap();
        let dest = dir.join("title.kepub.epub");
        std::fs::write(&dest, b"existing").unwrap();
        assert!(save_kobo_epub(&mut &b"incomplete"[..], &dest).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"existing");
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (file, value) in [
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", "<container/>"),
            ("OPS/0.smil", "<smil/>"),
        ] {
            w.start_file(file, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(value.as_bytes()).unwrap();
        }
        let complete = w.finish().unwrap().into_inner();
        save_kobo_epub(&mut &complete[..], &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), complete);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

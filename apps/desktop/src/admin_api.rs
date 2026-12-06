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

fn auth_get<T: DeserializeOwned>(session: &Session, path: &str, timeout: u64) -> Result<T, String> {
    let url = format!("{}{path}", session.normalized_base());
    let resp = agent(timeout)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Request failed: {e}"))?;
    read_json(resp)
}

fn auth_post_json<B: Serialize, T: DeserializeOwned>(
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

fn auth_put_json<B: Serialize, T: DeserializeOwned>(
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

fn auth_delete_ok(session: &Session, path: &str, timeout: u64) -> Result<(), String> {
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
        "/api/update?force=true"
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
    #[derive(Deserialize)]
    struct Wrap {
        users: Vec<AdminUser>,
    }
    let w: Wrap = auth_get(session, "/api/users", 12)?;
    Ok(w.users)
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
    #[derive(Deserialize)]
    struct Wrap {
        user: AdminUser,
    }
    let w: Wrap = auth_post_json(
        session,
        "/api/users",
        &Body {
            username,
            password,
            is_admin,
        },
        15,
    )?;
    Ok(w.user)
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
    #[derive(Deserialize)]
    struct Wrap {
        user: AdminUser,
    }
    let w: Wrap = auth_put_json(
        session,
        &format!("/api/users/{}/role", urlencoding::encode(user_id)),
        &Body { is_admin },
        15,
    )?;
    Ok(w.user)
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
    #[derive(Deserialize)]
    struct Wrap {
        user: AdminUser,
    }
    let w: Wrap = auth_put_json(
        session,
        &format!(
            "/api/users/{}/libation-access",
            urlencoding::encode(user_id)
        ),
        &Body {
            libation_access: access,
        },
        15,
    )?;
    Ok(w.user)
}

pub fn reset_user_password(session: &Session, user_id: &str, password: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Body<'a> {
        password: &'a str,
    }
    let url = format!(
        "{}/api/users/{}/password",
        session.normalized_base(),
        urlencoding::encode(user_id)
    );
    let resp = agent(15)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(Body { password })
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

pub fn generate_book_sync(session: &Session, book_id: &str) -> Result<JobStatus, String> {
    auth_post_json(
        session,
        &format!("/api/books/{}/sync/generate", urlencoding::encode(book_id)),
        &serde_json::json!({}),
        20,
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
    #[derive(Deserialize)]
    struct Wrap {
        jobs: Vec<JobStatus>,
    }
    let w: Wrap = auth_get(session, "/api/jobs", 12)?;
    Ok(w.jobs)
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
    #[derive(Deserialize)]
    struct Wrap {
        requests: Vec<LibationDownloadRequest>,
    }
    let w: Wrap = auth_get(session, "/api/libation/requests", 15)?;
    Ok(w.requests)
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
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({
            "decision": if approved { "approve" } else { "reject" }
        }))
        .map_err(|e| format!("Decision failed: {e}"))?;
    check_ok(resp)
}

pub fn trigger_libation_sync(session: &Session) -> Result<(), String> {
    let url = format!("{}/api/libation/sync", session.normalized_base());
    let resp = agent(25)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({}))
        .map_err(|e| format!("Libation sync failed: {e}"))?;
    check_ok(resp)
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

pub fn scan_libro_folder(session: &Session) -> Result<LibroStatus, String> {
    auth_post_json(session, "/api/libro/scan", &serde_json::json!({}), 25)
}

// ── Account Settings: Progress Sharing, Password & Agent Tokens ─────────────

pub fn update_progress_sharing(
    session: &Session,
    share_progress: bool,
    announce_finishes: bool,
    notify_finishes: bool,
) -> Result<AuthUser, String> {
    #[derive(Deserialize)]
    struct Wrap {
        user: AuthUser,
    }
    let w: Wrap = auth_put_json(
        session,
        "/api/me/progress-sharing",
        &serde_json::json!({
            "shareProgress": share_progress,
            "announceFinishes": announce_finishes,
            "notifyFinishes": notify_finishes,
        }),
        12,
    )?;
    Ok(w.user)
}

pub fn change_own_password(
    session: &Session,
    current_password: &str,
    new_password: &str,
) -> Result<(), String> {
    let url = format!("{}/api/auth/password", session.normalized_base());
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
    #[derive(Deserialize)]
    struct Wrap {
        tokens: Vec<AgentTokenSummary>,
    }
    let w: Wrap = auth_get(session, "/api/me/agent-tokens", 12)?;
    Ok(w.tokens)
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
        let safe_name = filename.replace('"', "_");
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

pub fn upload_audiobook(
    session: &Session,
    book_name: &str,
    paths: &[std::path::PathBuf],
) -> Result<Vec<Book>, String> {
    let mut loaded: Vec<(String, Vec<u8>)> = Vec::with_capacity(paths.len());
    for p in paths {
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Invalid file name".to_owned())?
            .to_owned();
        let bytes = std::fs::read(p).map_err(|e| format!("Could not read {name}: {e}"))?;
        loaded.push((name, bytes));
    }
    let file_refs: Vec<(&str, &str, &str, &[u8])> = loaded
        .iter()
        .map(|(n, b)| {
            (
                "files",
                n.as_str(),
                "application/octet-stream",
                b.as_slice(),
            )
        })
        .collect();
    let boundary = format!("----OperaLibreDesktop{}", crate::api::now_unix_ms());
    let body = build_multipart(&boundary, &[("bookName", book_name)], &file_refs);
    let url = format!("{}/api/library/upload", session.normalized_base());
    let resp = agent(300)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body[..])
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

pub fn download_kobo_epub(session: &Session, book_id: &str) -> Result<Vec<u8>, String> {
    let url = format!(
        "{}/api/books/{}/readalong.epub",
        session.normalized_base(),
        urlencoding::encode(book_id)
    );
    let mut resp = agent(120)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Kobo export failed: {e}"))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(parse_error_body(status, &text));
    }
    resp.body_mut()
        .with_config()
        .limit(128 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Failed reading Kobo EPUB: {e}"))
}

// ── Get Books: Audible (Libation) & Libro.fm Purchased Catalogs ─────────────

pub fn list_libation_books(session: &Session) -> Result<Vec<LibationCatalogBook>, String> {
    #[derive(Deserialize)]
    struct Wrap {
        books: Vec<LibationCatalogBook>,
    }
    let w: Wrap = auth_get(session, "/api/libation/books", 20)?;
    Ok(w.books)
}

pub fn liberate_libation_book(
    session: &Session,
    profile_id: &str,
    asin: &str,
) -> Result<(), String> {
    let path = if profile_id.is_empty() {
        format!("/api/libation/books/{}/liberate", urlencoding::encode(asin))
    } else {
        format!(
            "/api/libation/accounts/{}/books/{}/liberate",
            urlencoding::encode(profile_id),
            urlencoding::encode(asin)
        )
    };
    let url = format!("{}{path}", session.normalized_base());
    let resp = agent(25)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({}))
        .map_err(|e| format!("Download request failed: {e}"))?;
    check_ok(resp)
}

pub fn request_libation_book(session: &Session, asin: &str) -> Result<(), String> {
    let url = format!(
        "{}/api/libation/requests/{}",
        session.normalized_base(),
        urlencoding::encode(asin)
    );
    let resp = agent(20)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({}))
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
) -> Result<LibroAccountStatus, String> {
    auth_post_json(
        session,
        "/api/me/libro",
        &serde_json::json!({ "email": email, "password": password }),
        30,
    )
}

pub fn refresh_libro_account(session: &Session) -> Result<LibroAccountStatus, String> {
    auth_post_json(session, "/api/me/libro/refresh", &serde_json::json!({}), 30)
}

pub fn import_libro_book(session: &Session, isbn: &str, email: Option<&str>) -> Result<(), String> {
    let url = format!(
        "{}/api/me/libro/books/{}/import",
        session.normalized_base(),
        urlencoding::encode(isbn)
    );
    let resp = agent(30)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(serde_json::json!({ "email": email }))
        .map_err(|e| format!("Libro.fm import failed: {e}"))?;
    check_ok(resp)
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
    std::fs::rename(&tmp, dest).map_err(|e| format!("Finalize cache file error: {e}"))?;
    Ok(written)
}

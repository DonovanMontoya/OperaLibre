//! Account requests made from Settings and the book page: progress sharing, password, emblem,
//! and offline downloads.

use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Agent;

use crate::api::Session;
use crate::models::AuthUser;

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

pub fn update_avatar(session: &Session, avatar: Option<&str>) -> Result<AuthUser, String> {
    auth_put_json(
        session,
        "/api/me/avatar",
        &serde_json::json!({ "avatar": avatar }),
        12,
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

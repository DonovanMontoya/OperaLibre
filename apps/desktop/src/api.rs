use std::time::Duration;

use chrono::Local;
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Agent;

use crate::models::{
    AuthStatus, Book, BookChapterNotes, BookProgress, Clip, ClipList, CompletionWritePayload,
    FinishFeed, HealthResponse, LoginResponse, ProfileStats, Progress, ProgressWritePayload,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub server_url: String,
    pub token: String,
    pub media_token: Option<String>,
}

impl Session {
    pub fn normalized_base(&self) -> String {
        normalize_server_url(&self.server_url)
    }

    /// The full URL for a media path from the server, with the media token added. Returns `None`
    /// for an absolute URL on another host, because requests to it would carry this session's
    /// token.
    pub fn resolve_media_url(&self, path: &str) -> Option<String> {
        let base = self.normalized_base();
        let full = if path.starts_with("http://") || path.starts_with("https://") {
            if !is_under_base(path, &base) {
                return None;
            }
            path.to_owned()
        } else if path.starts_with('/') {
            format!("{base}{path}")
        } else {
            format!("{base}/{path}")
        };
        let Some(mt) = self.media_token.as_deref().filter(|t| !t.is_empty()) else {
            return Some(full);
        };
        if full.contains("token=") {
            return Some(full);
        }
        let sep = if full.contains('?') { '&' } else { '?' };
        Some(format!("{full}{sep}token={}", urlencoding::encode(mt)))
    }

    pub fn cover_display_url(&self, cover_path: &str) -> Option<String> {
        let with_size = if cover_path.contains("size=") {
            cover_path.to_owned()
        } else {
            let sep = if cover_path.contains('?') { '&' } else { '?' };
            format!("{cover_path}{sep}size=display")
        };
        self.resolve_media_url(&with_size)
    }
}

/// Whether `url` is `base` itself or a path or query under it. A bare prefix check would let
/// `https://books.example.evil` pass for `https://books.example`.
fn is_under_base(url: &str, base: &str) -> bool {
    !base.is_empty()
        && url
            .strip_prefix(base)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || rest.starts_with('?'))
}

pub fn normalize_server_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else if is_local_host(trimmed) {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    }
}

/// Whether a server typed without a scheme is on this machine or the local network, where plain
/// HTTP is the norm. Only the exact host counts: `localhost.books.example` or `100.books.example`
/// are public names and get HTTPS.
fn is_local_host(address: &str) -> bool {
    let authority = address.split(['/', '?', '#']).next().unwrap_or_default();
    let host = if let Some(rest) = authority.strip_prefix('[') {
        // Bracketed IPv6, with an optional port after the bracket.
        rest.split(']').next().unwrap_or_default()
    } else {
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _port)| host)
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            let [a, b, ..] = ip.octets();
            // 100.64.0.0/10 is the shared range Tailscale addresses come from.
            ip.is_loopback() || ip.is_private() || (a == 100 && (64..128).contains(&b))
        }
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback(),
        Err(_) => false,
    }
}

pub fn local_tz_offset_minutes() -> i32 {
    Local::now().offset().local_minus_utc() / 60
}

pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A timestamp for a progress or completion write: the current time, but always later than the
/// previous one, so two writes made in the same millisecond (finishing a book and then moving on)
/// keep their order when they're kept on disk and replayed.
pub fn next_write_ms() -> u64 {
    static LAST: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *last = now_unix_ms().max(*last + 1);
    *last
}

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

pub fn check_health(server_url: &str) -> Result<HealthResponse, String> {
    let base = normalize_server_url(server_url);
    if base.is_empty() {
        return Err("Enter a server address first.".to_owned());
    }
    let resp = agent(8)
        .get(&format!("{base}/api/health"))
        .call()
        .map_err(|e| format!("Could not reach {base}: {e}"))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Server health check failed (HTTP {status})"));
    }
    let mut resp = resp;
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    let parsed = serde_json::from_str::<HealthResponse>(&body).unwrap_or(HealthResponse {
        ok: true,
        server_id: None,
    });
    Ok(parsed)
}

pub fn auth_status(server_url: &str, token: Option<&str>) -> Result<AuthStatus, String> {
    let base = normalize_server_url(server_url);
    let mut req = agent(10).get(&format!("{base}/api/auth/status"));
    if let Some(tok) = token.filter(|t| !t.is_empty()) {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    let resp = req
        .call()
        .map_err(|e| format!("Could not connect to {base}: {e}"))?;
    read_json(resp)
}

pub fn login(server_url: &str, username: &str, password: &str) -> Result<LoginResponse, String> {
    #[derive(Serialize)]
    struct Body<'a> {
        username: &'a str,
        password: &'a str,
    }
    let base = normalize_server_url(server_url);
    let resp = agent(15)
        .post(&format!("{base}/api/auth/login"))
        .send_json(Body { username, password })
        .map_err(|e| format!("Sign-in request failed: {e}"))?;
    read_json(resp)
}

pub fn setup_admin(
    server_url: &str,
    username: &str,
    password: &str,
    setup_token: Option<&str>,
) -> Result<LoginResponse, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Body<'a> {
        username: &'a str,
        password: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        setup_token: Option<&'a str>,
    }
    let base = normalize_server_url(server_url);
    let resp = agent(15)
        .post(&format!("{base}/api/auth/setup"))
        .send_json(Body {
            username,
            password,
            setup_token: setup_token.filter(|s| !s.trim().is_empty()),
        })
        .map_err(|e| format!("Setup request failed: {e}"))?;
    read_json(resp)
}

pub fn logout(session: &Session) -> Result<(), String> {
    let base = session.normalized_base();
    let _ = agent(8)
        .post(&format!("{base}/api/auth/logout"))
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_empty();
    Ok(())
}

pub fn get_books(session: &Session) -> Result<Vec<Book>, String> {
    let base = session.normalized_base();
    let resp = agent(20)
        .get(&format!("{base}/api/books"))
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Could not load library: {e}"))?;
    read_json(resp)
}

pub fn rescan_library(session: &Session) -> Result<Vec<Book>, String> {
    let base = session.normalized_base();
    let resp = agent(60)
        .post(&format!("{base}/api/library/rescan"))
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_empty()
        .map_err(|e| format!("Library rescan failed: {e}"))?;
    read_json(resp)
}

/// Why a progress write didn't land.
pub enum ProgressSaveError {
    /// The server couldn't be reached or asked to try later; keep the checkpoint and resend it.
    Retry,
    /// The server refused this write for good; resending won't change that.
    Refused,
}

pub fn save_progress(
    session: &Session,
    book_id: &str,
    payload: &ProgressWritePayload,
) -> Result<Progress, ProgressSaveError> {
    let base = session.normalized_base();
    let url = format!("{base}/api/books/{}/progress", urlencoding::encode(book_id));
    let resp = agent(12)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(payload)
        .map_err(|_| ProgressSaveError::Retry)?;
    let status = resp.status().as_u16();
    read_json(resp).map_err(|_| {
        if progress_status_is_retryable(status) {
            ProgressSaveError::Retry
        } else {
            ProgressSaveError::Refused
        }
    })
}

/// Server errors, timeouts, rate limits and an expired sign-in (the checkpoint is resent after
/// signing in again) are worth retrying; other refusals are final.
fn progress_status_is_retryable(status: u16) -> bool {
    status >= 500 || matches!(status, 401 | 408 | 429)
}

pub enum CompletionSaveError {
    /// The server couldn't be reached or asked to try later; keep the choice and resend it.
    Retry,
    /// The server refused this write for good, with its reason.
    Refused(String),
}

pub fn set_completion(
    session: &Session,
    book_id: &str,
    payload: &CompletionWritePayload,
) -> Result<BookProgress, CompletionSaveError> {
    let base = session.normalized_base();
    let url = format!(
        "{base}/api/books/{}/completion",
        urlencoding::encode(book_id)
    );
    let resp = agent(12)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(payload)
        .map_err(|_| CompletionSaveError::Retry)?;
    let status = resp.status().as_u16();
    read_json(resp).map_err(|message| {
        if progress_status_is_retryable(status) {
            CompletionSaveError::Retry
        } else {
            CompletionSaveError::Refused(message)
        }
    })
}

pub fn set_book_volume(session: &Session, book_id: &str, volume_gain: f64) -> Result<Book, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Body {
        volume_gain: f64,
    }
    let base = session.normalized_base();
    let url = format!("{base}/api/books/{}/volume", urlencoding::encode(book_id));
    let resp = agent(12)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(Body { volume_gain })
        .map_err(|e| format!("Could not update book volume: {e}"))?;
    read_json(resp)
}

pub fn set_book_auto_volume(
    session: &Session,
    book_id: &str,
    enabled: bool,
) -> Result<Book, String> {
    #[derive(Serialize)]
    struct Body {
        enabled: bool,
    }
    let base = session.normalized_base();
    let url = format!(
        "{base}/api/books/{}/auto-volume",
        urlencoding::encode(book_id)
    );
    let resp = agent(12)
        .put(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(Body { enabled })
        .map_err(|e| format!("Could not update auto-volume: {e}"))?;
    read_json(resp)
}

pub fn list_clips(session: &Session, book_id: &str) -> Result<ClipList, String> {
    let base = session.normalized_base();
    let url = format!("{base}/api/books/{}/clips", urlencoding::encode(book_id));
    let resp = agent(12)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Could not fetch clips: {e}"))?;
    if resp.status().as_u16() == 404 {
        return Ok(ClipList {
            clips: Vec::new(),
            can_export_audio: false,
        });
    }
    read_json(resp)
}

pub fn create_clip(
    session: &Session,
    book_id: &str,
    start_seconds: f64,
    end_seconds: f64,
    title: Option<String>,
    note: Option<String>,
) -> Result<Clip, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Body {
        start_seconds: f64,
        end_seconds: f64,
        title: Option<String>,
        note: Option<String>,
    }
    let base = session.normalized_base();
    let url = format!("{base}/api/books/{}/clips", urlencoding::encode(book_id));
    let resp = agent(12)
        .post(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .send_json(Body {
            start_seconds,
            end_seconds,
            title,
            note,
        })
        .map_err(|e| format!("Could not save clip: {e}"))?;
    read_json(resp)
}

pub fn delete_clip(session: &Session, book_id: &str, clip_id: &str) -> Result<(), String> {
    let base = session.normalized_base();
    let url = format!(
        "{base}/api/books/{}/clips/{}",
        urlencoding::encode(book_id),
        urlencoding::encode(clip_id)
    );
    let resp = agent(12)
        .delete(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Could not delete clip: {e}"))?;
    let status = resp.status().as_u16();
    if (200..300).contains(&status) || status == 404 {
        Ok(())
    } else {
        Err(format!("Delete clip failed (HTTP {status})"))
    }
}

pub fn get_chapter_notes(
    session: &Session,
    book_id: &str,
) -> Result<Option<BookChapterNotes>, String> {
    let base = session.normalized_base();
    let url = format!(
        "{base}/api/books/{}/chapter-notes",
        urlencoding::encode(book_id)
    );
    let resp = agent(12)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Could not fetch chapter notes: {e}"))?;
    if resp.status().as_u16() == 404 {
        return Ok(None);
    }
    read_json(resp).map(Some)
}

pub fn get_profile_stats(session: &Session) -> Result<ProfileStats, String> {
    let base = session.normalized_base();
    let url = format!(
        "{base}/api/profile/stats?tzOffsetMinutes={}",
        local_tz_offset_minutes()
    );
    let resp = agent(15)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Could not fetch stats: {e}"))?;
    read_json(resp)
}

pub fn get_finish_feed(session: &Session) -> Result<FinishFeed, String> {
    let base = session.normalized_base();
    let resp = agent(12)
        .get(&format!("{base}/api/activity/finishes"))
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Could not fetch finish feed: {e}"))?;
    if resp.status().as_u16() == 404 {
        return Ok(FinishFeed::default());
    }
    read_json(resp)
}

pub fn fetch_cover_bytes(session: &Session, cover_path: &str) -> Result<Vec<u8>, String> {
    let url = session
        .cover_display_url(cover_path)
        .ok_or_else(|| "Cover is not on the signed-in server".to_owned())?;
    let mut resp = agent(15)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|e| format!("Cover fetch failed: {e}"))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Cover HTTP {status}"));
    }
    resp.body_mut()
        .with_config()
        .limit(12 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Cover read failed: {e}"))
}

pub fn get_reader_file(session: &Session, book_id: &str, sync: bool) -> Result<Vec<u8>, String> {
    let endpoint = if sync { "sync" } else { "readalong" };
    let url = format!(
        "{}/api/books/{}/{endpoint}",
        session.normalized_base(),
        urlencoding::encode(book_id)
    );
    let mut response = agent(60)
        .get(&url)
        .header("Authorization", &format!("Bearer {}", session.token))
        .call()
        .map_err(|_| "Could not connect to the server to open this book.".to_owned())?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!(
            "The server could not open this book (HTTP {status})."
        ));
    }
    let limit = if sync { 64 } else { 128 } * 1024 * 1024;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|_| "The file could not be read or exceeded the size limit.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session {
            server_url: "https://books.example/".into(),
            token: "tok".into(),
            media_token: Some("media".into()),
        }
    }

    #[test]
    fn only_local_addresses_default_to_http() {
        for (typed, expected) in [
            ("localhost:4920", "http://localhost:4920"),
            ("127.0.0.1:4920/", "http://127.0.0.1:4920"),
            ("[::1]:4920", "http://[::1]:4920"),
            ("10.0.0.5", "http://10.0.0.5"),
            ("172.20.1.2:4920", "http://172.20.1.2:4920"),
            ("192.168.1.20:4920", "http://192.168.1.20:4920"),
            ("100.101.102.103:4920", "http://100.101.102.103:4920"),
            ("localhost.books.example", "https://localhost.books.example"),
            ("100.books.example", "https://100.books.example"),
            ("10.books.example:443", "https://10.books.example:443"),
            ("100.200.1.1", "https://100.200.1.1"),
            ("books.example", "https://books.example"),
            ("http://books.example", "http://books.example"),
        ] {
            assert_eq!(normalize_server_url(typed), expected, "{typed}");
        }
    }

    #[test]
    fn media_urls_stay_on_the_signed_in_server() {
        let s = session();
        assert_eq!(
            s.resolve_media_url("/api/books/b/cover").as_deref(),
            Some("https://books.example/api/books/b/cover?token=media")
        );
        assert_eq!(
            s.resolve_media_url("https://books.example/api/t?x=1")
                .as_deref(),
            Some("https://books.example/api/t?x=1&token=media")
        );
        for other in [
            "https://attacker.example/c.jpg",
            "https://books.example.evil/c.jpg",
            "http://books.example/c.jpg",
        ] {
            assert_eq!(s.resolve_media_url(other), None, "{other}");
        }
        assert!(fetch_cover_bytes(&s, "https://attacker.example/c.jpg").is_err());
    }
}

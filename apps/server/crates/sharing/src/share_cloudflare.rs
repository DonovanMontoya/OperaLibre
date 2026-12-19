//! Cloudflare TURN credentials and bounded provider requests.
use crate::http_client_builder;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[cfg(any(test, feature = "test-fixtures"))]
static TEST_API: std::sync::OnceLock<std::net::SocketAddr> = std::sync::OnceLock::new();

#[cfg(feature = "test-fixtures")]
pub fn use_local_provider(address: std::net::SocketAddr) {
    assert!(address.ip().is_loopback());
    TEST_API
        .set(address)
        .expect("one local Cloudflare provider");
}

pub fn provider_url(base: &str, path: &str) -> String {
    #[cfg(any(test, feature = "test-fixtures"))]
    if let Some(address) = TEST_API.get() {
        return format!("http://{address}/client/v4{path}");
    }
    format!("{base}{path}")
}

pub fn provider_client(timeout: Duration) -> Result<reqwest::Client, reqwest::Error> {
    let builder = http_client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout);
    #[cfg(not(any(test, feature = "test-fixtures")))]
    let https_only = true;
    #[cfg(any(test, feature = "test-fixtures"))]
    let https_only = TEST_API.get().is_none();
    builder.https_only(https_only).build()
}

pub async fn decode_response(
    mut response: reqwest::Response,
) -> Result<serde_json::Value, &'static str> {
    let oversized = || "Cloudflare returned too much data.";
    let declared_length = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if [declared_length, response.content_length()]
        .into_iter()
        .flatten()
        .any(|size| size > MAX_RESPONSE_BYTES as u64)
    {
        return Err(oversized());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The Cloudflare response was interrupted.")?
    {
        if chunk.len() > MAX_RESPONSE_BYTES - bytes.len() {
            return Err(oversized());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Cloudflare returned an unreadable response.")
}

pub fn account_id_shaped(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Cloudflare no longer accepts the saved relay key, for example because it
/// was deleted in the dashboard. Other failures may be temporary.
#[derive(Debug)]
pub struct RelayKeyRejected;

impl std::fmt::Display for RelayKeyRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cloudflare no longer accepts the gift relay key.")
    }
}

impl std::error::Error for RelayKeyRejected {}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TurnKey {
    id: String,
    token: String,
}

impl TurnKey {
    pub fn new(id: String, token: String) -> Self {
        Self { id, token }
    }

    pub fn valid(&self) -> bool {
        account_id_shaped(&self.id)
            && (20..=512).contains(&self.token.len())
            && self.token.bytes().all(|b| b.is_ascii_graphic())
    }

    pub async fn credentials(&self, ttl: u64) -> anyhow::Result<TurnCredentials> {
        let base = "https://rtc.live.cloudflare.com/v1/turn/keys";
        let invalid = || anyhow::anyhow!("Cloudflare could not issue gift relay credentials.");
        anyhow::ensure!(
            self.valid() && (1..=crate::GIFT_MAX_LIFETIME_SECONDS).contains(&ttl),
            "Invalid gift relay key or lifetime."
        );
        let response = provider_client(Duration::from_secs(10))
            .map_err(|_| invalid())?
            .post(provider_url(
                base,
                &format!("/{}/credentials/generate-ice-servers", self.id),
            ))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "ttl": ttl }))
            .send()
            .await
            .map_err(|_| invalid())?;
        if matches!(response.status().as_u16(), 401 | 403 | 404) {
            return Err(RelayKeyRejected.into());
        }
        anyhow::ensure!(
            response.status().is_success(),
            "Cloudflare refused gift relay credentials."
        );
        let body = decode_response(response).await.map_err(|_| invalid())?;
        let entry = body["iceServers"]
            .as_array()
            .and_then(|servers| {
                servers.iter().find(|entry| {
                    entry["urls"]
                        .as_array()
                        .is_some_and(|urls| urls.iter().any(|url| url == TURN_UDP))
                })
            })
            .ok_or_else(invalid)?;
        let read = |field: &str| {
            entry[field]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 512
                        && s.bytes().all(|b| b.is_ascii_graphic())
                        && *s != self.token
                })
                .map(str::to_owned)
                .ok_or_else(invalid)
        };
        anyhow::ensure!(
            entry["urls"]
                .as_array()
                .is_some_and(|urls| urls.iter().any(|url| url == TURN_TLS)),
            "Cloudflare did not offer the gift TLS relay."
        );
        Ok(TurnCredentials {
            username: read("username")?,
            credential: read("credential")?,
        })
    }
}

pub const TURN_UDP: &str = "turn:turn.cloudflare.com:3478?transport=udp";
const TURN_TLS: &str = "turns:turn.cloudflare.com:443?transport=tcp";

/// These short-lived credentials can only be used at the provider's TURN endpoints.
#[derive(Serialize)]
pub struct TurnCredentials {
    pub username: String,
    pub credential: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn provider_responses_are_bounded_before_json_parsing() {
        let response = reqwest::Response::from(axum::http::Response::new(r#"{"success":true}"#));
        assert_eq!(
            decode_response(response).await.ok().unwrap()["success"],
            true
        );
        let response = reqwest::Response::from(
            axum::http::Response::builder()
                .header("content-length", MAX_RESPONSE_BYTES + 1)
                .body("")
                .unwrap(),
        );
        assert!(
            matches!(decode_response(response).await, Err(message) if message.contains("too much data"))
        );
        for status in [200, 500] {
            let chunks = tokio_util::io::ReaderStream::new(std::io::Cursor::new(vec![
                b' ';
                MAX_RESPONSE_BYTES
                    + 1
            ]));
            let response = reqwest::Response::from(
                axum::http::Response::builder()
                    .status(status)
                    .body(reqwest::Body::wrap_stream(chunks))
                    .unwrap(),
            );
            assert!(
                matches!(decode_response(response).await, Err(message) if message.contains("too much data"))
            );
        }
    }
}

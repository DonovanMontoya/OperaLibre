//! End-to-end tests that drive the real router.
//!
//! Everything here goes through `build_router`, so authentication middleware,
//! CSRF enforcement, extractors, and route matching are all exercised the way a
//! real client hits them. Unit tests that call handlers directly cannot catch a
//! route wired to the wrong method, an auth layer applied to the wrong branch,
//! or a guard that was never reached.
//!
//! This lives inside the crate rather than in `tests/` because the server is
//! currently a binary-only target with no public API. When the crate gains a
//! library target it should move to `tests/` unchanged.

use super::*;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use tower::ServiceExt;

#[path = "../chapter_notes_http_tests.rs"]
mod chapter_notes_http_tests;
#[path = "../cloud_recognition_http_tests.rs"]
mod cloud_recognition_http_tests;
#[path = "../performance_tests.rs"]
mod performance_tests;
#[path = "../share_recovery_service_tests.rs"]
mod share_recovery_service_tests;
#[path = "../share_setup_http_tests.rs"]
mod share_setup_http_tests;

mod agent;
mod auth_and_media;
mod backup_and_accounts;
mod catalogue_and_security;
mod clips;
mod companions_and_sync;
mod highlights;
mod libro_and_users;
mod progress_and_rbac;
mod readalong_export;
mod sharing;
mod third_party;
mod update_drain;
mod updates_and_covers;
mod uploads;

use agent::{call_agent_tool, create_agent};
use companions_and_sync::long_chapter_text;

pub(crate) struct TestServer {
    pub(crate) router: Router,
    pub(crate) state: AppState,
    /// Where the scanned library lives, for tests that grow it mid-flight.
    pub(crate) library_root: PathBuf,
    /// Held so the temporary directory outlives the server.
    pub(crate) _root: tempfile::TempDir,
}

/// Minimal valid WAV the library scanner can read a duration from.
fn fixture_wav() -> Vec<u8> {
    silent_wav(10)
}

fn silent_wav(seconds: usize) -> Vec<u8> {
    // 16_000 bytes per second at this format.
    let samples = vec![0u8; 16_000 * seconds];
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(&samples);
    wav
}

impl TestServer {
    /// Boot a server whose library holds `book_count` two-track books.
    async fn start(book_count: usize) -> Self {
        Self::start_with_download_reserve(
            book_count,
            DEFAULT_MIN_DOWNLOAD_FREE_GIB * GIBIBYTE_BYTES,
        )
        .await
    }

    pub(crate) async fn start_with_download_reserve(
        book_count: usize,
        min_download_free_bytes: u64,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let mut config = crate::test_support::test_config(root.path());
        config.min_download_free_bytes = min_download_free_bytes;
        std::fs::create_dir_all(&config.library_root).unwrap();
        // Startup creates this; a harness that skips it makes the download
        // route fail for a reason that has nothing to do with the test.
        std::fs::create_dir_all(&config.download_temp_dir).unwrap();

        let audio = fixture_wav();
        for book in 0..book_count {
            let folder = config.library_root.join(format!("Book {book:02}"));
            std::fs::create_dir_all(&folder).unwrap();
            for track in 1..=2 {
                std::fs::write(folder.join(format!("{track:02} Track.wav")), &audio).unwrap();
            }
        }

        let server_id = load_or_create_server_id(&config.data_dir).await.unwrap();
        let state = crate::test_support::test_app_state(&config, server_id);

        rescan_library(&state).await.unwrap();
        // The gift suites exercise an experiment the owner has turned on;
        // `book_gifts_stay_off_until_the_owner_turns_them_on` covers off.
        crate::share_setup::enable_experiment_for_test(&state).await;

        let library_root = state.library_root.clone();
        Self {
            router: build_router(state.clone(), None, &[]).unwrap(),
            state,
            library_root,
            _root: root,
        }
    }

    async fn send(&self, mut request: Request<Body>) -> TestResponse {
        // `axum::serve` adds this via `into_make_service_with_connect_info`.
        // The per-IP login throttle reads it, so a bare `oneshot` would 500
        // before reaching any handler.
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                51234,
            ))));
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
            .await
            .unwrap()
            .to_vec();
        TestResponse {
            status,
            headers,
            body,
        }
    }

    /// Create the first owner account and return its bearer token.
    async fn setup_owner(&self) -> String {
        let response = self
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/setup")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "username": "owner",
                            "password": "owner-password-1234"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
        response.json()["token"].as_str().unwrap().to_string()
    }

    /// Create a reader account and return its bearer token.
    async fn add_reader(&self, admin_token: &str, username: &str) -> String {
        let created = self
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/users")
                    .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "username": username,
                            "password": "reader-password-1234",
                            "isAdmin": false
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.text());

        let login = self
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "username": username,
                            "password": "reader-password-1234"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(login.status, StatusCode::OK, "{}", login.text());
        login.json()["token"].as_str().unwrap().to_string()
    }

    /// Log in as an already-created user and return the bearer token.
    async fn add_reader_login(&self, username: &str) -> String {
        let login = self
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "username": username,
                            "password": "deputy-password-1234"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(login.status, StatusCode::OK, "{}", login.text());
        login.json()["token"].as_str().unwrap().to_string()
    }

    async fn get(&self, uri: &str, token: &str) -> TestResponse {
        self.send(
            Request::builder()
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn send_json(
        &self,
        method: &str,
        uri: &str,
        token: &str,
        payload: serde_json::Value,
    ) -> TestResponse {
        self.send(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn upload_ebook(
        &self,
        book_id: &str,
        token: &str,
        name: &str,
        bytes: Vec<u8>,
    ) -> TestResponse {
        let boundary = "operalibre-ebook-test-boundary";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/epub+zip\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(&bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.send(
            Request::builder()
                .method("POST")
                .uri(format!("/api/books/{book_id}/ebook"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }

    /// Drops companion files into the first book's folder and rescans.
    async fn add_companions_to_first_book(&self, token: &str, files: &[(&str, Vec<u8>)]) {
        let folder = self.library_root.join("Book 00");
        for (name, bytes) in files {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        let response = self
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/library/rescan")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    }

    async fn first_book_and_track(&self, token: &str) -> (String, String) {
        let books = self.get("/api/books", token).await;
        assert_eq!(books.status, StatusCode::OK, "{}", books.text());
        let books = books.json();
        let book = &books.as_array().unwrap()[0];
        (
            book["id"].as_str().unwrap().to_string(),
            book["tracks"].as_array().unwrap()[0]["id"]
                .as_str()
                .unwrap()
                .to_string(),
        )
    }
}

struct TestResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl TestResponse {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("expected JSON, got {}: {error}", self.text()))
    }

    fn header(&self, name: header::HeaderName) -> String {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string()
    }
}

/// Save a position and return the progress the server reports back.
async fn save_position(
    server: &TestServer,
    token: &str,
    book: &str,
    track: &str,
    seconds: f64,
    extra: serde_json::Value,
) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "trackId": track,
        "positionSeconds": seconds,
        "bookPositionSeconds": seconds,
    });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        payload[key] = value;
    }
    let response = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            token,
            payload,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    response.json()
}

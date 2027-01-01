use super::*;

// ---------------------------------------------------------------------------
// Companions and read-along sync
// ---------------------------------------------------------------------------

#[tokio::test]
async fn exported_cover_alone_does_not_create_companions() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    server
        .add_companions_to_first_book(&token, &[("Book 00.jpg", vec![0xff, 0xd8])])
        .await;
    let response = server.get("/api/books", &token).await;
    assert_eq!(response.status, StatusCode::OK);
    let books = response.json();
    let book = books
        .as_array()
        .unwrap()
        .iter()
        .find(|book| book["title"] == "Book 00")
        .unwrap();
    assert!(book["companions"].as_array().unwrap().is_empty());
    assert!(book["readingFile"].is_null());
}

#[tokio::test]
async fn overridden_title_cover_is_excluded_after_rescan() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&token).await;
    let response = server
        .send_json(
            "PUT",
            &format!("/api/books/{book_id}/metadata"),
            &token,
            serde_json::json!({ "title": "Edited Title", "genres": [] }),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    server
        .add_companions_to_first_book(
            &token,
            &[
                ("Edited Title.jpg", vec![0xff, 0xd8]),
                ("map.png", vec![0x89, b'P', b'N', b'G']),
            ],
        )
        .await;
    let response = server.get("/api/books", &token).await;
    assert_eq!(response.status, StatusCode::OK);
    let books = response.json();
    let book = &books.as_array().unwrap()[0];
    assert_eq!(book["title"], "Edited Title");
    let companions = book["companions"].as_array().unwrap();
    assert_eq!(companions.len(), 1);
    assert_eq!(companions[0]["fileName"], "map.png");
}

/// An Audible download often lands a picture PDF beside the audio. The book
/// response must call the EPUB the book and the PDF a supplement, and serve
/// both. Without a forced alignment the book offers no sync map at all: an
/// interpolated guess is worse than following by chapter.
#[tokio::test]
async fn companions_are_classified_and_served_without_a_sync_map() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let long_text = "<h1>Chapter 1</h1>".to_string()
        + &"<p>The meadow was quiet in the early morning light, and the bees drifted between the flowers.</p>".repeat(60);
    server
        .add_companions_to_first_book(
            &token,
            &[
                (
                    "Book 00.epub",
                    alignment::build_test_epub_with_text(
                        &long_text,
                        "<h1>Chapter 2</h1><p>The river ran fast and cold.</p>",
                    ),
                ),
                (
                    "Book 00 - Maps.pdf",
                    companions::build_test_pdf(&[companions::PdfPage::Image; 4]),
                ),
                ("map-of-the-north.png", vec![0x89, b'P', b'N', b'G']),
                ("cover.jpg", vec![0xff, 0xd8]),
                ("Book 00.jpg", vec![0xff, 0xd8]),
            ],
        )
        .await;

    let books = server.get("/api/books", &token).await;
    assert_eq!(books.status, StatusCode::OK, "{}", books.text());
    let books = books.json();
    let book = books
        .as_array()
        .unwrap()
        .iter()
        .find(|book| book["title"] == "Book 00")
        .expect("the fixture book");
    let book_id = book["id"].as_str().unwrap();

    let companions = book["companions"].as_array().unwrap();
    let kinds = companions
        .iter()
        .map(|companion| {
            (
                companion["fileName"].as_str().unwrap().to_string(),
                companion["kind"].as_str().unwrap().to_string(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        vec![
            ("Book 00 - Maps.pdf".to_string(), "supplement".to_string()),
            ("Book 00.epub".to_string(), "book".to_string()),
            ("map-of-the-north.png".to_string(), "image".to_string()),
        ],
        "cover art is not a companion, and the PDF of pictures is not the book"
    );
    let pdf = &companions[0];
    assert_eq!(pdf["pageCount"], 4);
    assert_eq!(pdf["imageCount"], 4);
    assert_eq!(pdf["textCharacters"], 0);
    assert_eq!(book["readingFile"]["extension"], "epub");
    assert!(
        book["syncFile"].is_null(),
        "an unaligned book must not advertise follow-along: {}",
        book["syncFile"]
    );

    let pdf_id = pdf["id"].as_str().unwrap();
    let response = server
        .get(&format!("/api/books/{book_id}/companions/{pdf_id}"), &token)
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header(header::CONTENT_TYPE), "application/pdf");
    assert_eq!(
        response.header(header::HeaderName::from_static("x-content-type-options")),
        "nosniff"
    );
    let missing = server
        .get(&format!("/api/books/{book_id}/companions/nope"), &token)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    let readalong = server
        .get(&format!("/api/books/{book_id}/readalong"), &token)
        .await;
    assert_eq!(readalong.status, StatusCode::OK);
    assert_eq!(
        readalong.header(header::CONTENT_TYPE),
        "application/epub+zip"
    );

    // Nothing has aligned this book, so there is no map to follow.
    let sync = server
        .get(&format!("/api/books/{book_id}/sync"), &token)
        .await;
    assert_eq!(sync.status, StatusCode::NOT_FOUND, "{}", sync.text());

    let readalong_compressed = server
        .send(
            Request::builder()
                .uri(format!("/api/books/{book_id}/readalong"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(readalong_compressed.status, StatusCode::OK);
    assert_eq!(readalong_compressed.header(header::CONTENT_ENCODING), "");
}

/// A sync sidecar, written beside the audio for the scan to find. Long enough
/// that compressing it is worthwhile.
pub(super) fn build_test_sync_sidecar(fragment_count: usize, precision: &str) -> Vec<u8> {
    let fragments = (0..fragment_count)
        .map(|index| {
            let start = index as f64 * 3.0;
            serde_json::json!({
                "startSeconds": start,
                "endSeconds": start + 3.0,
                "href": "text/ch1.xhtml",
                "text": format!(
                    "The meadow was quiet in the early morning light, and the bees drifted between the flowers, sentence {index}."
                ),
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({
        "version": alignment::SYNC_MAP_VERSION,
        "generator": "echogarden",
        "precision": precision,
        "fragments": fragments,
    }))
    .unwrap()
}

/// A `.sync.json` beside the audio is only an alignment if it says so. One
/// carrying an interpolated map must not make the book advertise follow-along:
/// the reader would fetch it, reject it and fall back to chapter sync anyway,
/// and it would be downloaded for offline use for nothing.
#[tokio::test]
async fn an_estimated_sidecar_does_not_advertise_follow_along() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    server
        .add_companions_to_first_book(
            &token,
            &[
                (
                    "Book 00.epub",
                    alignment::build_test_epub_with_text(
                        &long_chapter_text(),
                        "<h1>Chapter 2</h1><p>The river ran fast and cold.</p>",
                    ),
                ),
                ("Book 00.sync.json", build_test_sync_sidecar(8, "estimated")),
            ],
        )
        .await;
    let (book_id, _) = server.first_book_and_track(&token).await;

    let books = server.get("/api/books", &token).await;
    assert_eq!(books.status, StatusCode::OK, "{}", books.text());
    let books = books.json();
    let book = &books.as_array().unwrap()[0];
    assert!(
        book["syncFile"].is_null(),
        "an interpolated sidecar is not an alignment: {}",
        book["syncFile"]
    );

    let sync = server
        .get(&format!("/api/books/{book_id}/sync"), &token)
        .await;
    assert_eq!(sync.status, StatusCode::NOT_FOUND, "{}", sync.text());
}

/// Enough prose that the classifier calls the EPUB the book being narrated
/// rather than a picture supplement.
pub(super) fn long_chapter_text() -> String {
    "<h1>Chapter 1</h1>".to_string()
        + &"<p>The meadow was quiet in the early morning light, and the bees drifted between the flowers.</p>".repeat(60)
}

/// Reopening the reader must not pull the whole ebook down again: the
/// companion and its sync map carry a validator, and a client that offers it
/// back is told the file has not changed.
#[tokio::test]
async fn companions_and_sync_maps_are_revalidated_rather_than_refetched() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    server
        .add_companions_to_first_book(
            &token,
            &[
                (
                    "Book 00.epub",
                    alignment::build_test_epub_with_text(
                        &long_chapter_text(),
                        "<h1>Chapter 2</h1><p>The river ran fast and cold.</p>",
                    ),
                ),
                (
                    "Book 00.sync.json",
                    build_test_sync_sidecar(400, alignment::PRECISION_SENTENCE),
                ),
            ],
        )
        .await;
    let (book_id, _) = server.first_book_and_track(&token).await;

    for path in [
        format!("/api/books/{book_id}/readalong"),
        format!("/api/books/{book_id}/sync"),
    ] {
        let first = server.get(&path, &token).await;
        assert_eq!(first.status, StatusCode::OK, "{path}: {}", first.text());
        let etag = first.header(header::ETAG);
        assert!(!etag.is_empty(), "{path} carries no validator");
        assert_eq!(first.header(header::CACHE_CONTROL), "private, no-cache");
        assert!(!first.body.is_empty());

        let again = server
            .send(
                Request::builder()
                    .uri(&path)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::IF_NONE_MATCH, &etag)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(again.status, StatusCode::NOT_MODIFIED, "{path}");
        assert!(again.body.is_empty(), "{path} sent the file again");
        assert_eq!(again.header(header::ETAG), etag);
    }

    // A track stream stays uncacheable: its URL carries the media token. Its
    // ETag only lets a download resume with If-Range; it never earns a 304.
    let (_, track_id) = server.first_book_and_track(&token).await;
    let track_path = format!("/api/books/{book_id}/tracks/{track_id}/stream");
    let track = server.get(&track_path, &token).await;
    assert_eq!(track.header(header::CACHE_CONTROL), "private");
    let track_etag = track.header(header::ETAG);
    assert!(!track_etag.is_empty());
    let again = server
        .send(
            Request::builder()
                .uri(&track_path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, &track_etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body.len(), track.body.len());
}

/// A finished regeneration replaces the map atomically. Clients offering
/// the old validator must receive its new timings without a library rescan.
#[tokio::test]
async fn regenerated_sync_map_replaces_cached_timings_without_a_rescan() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let original = build_test_sync_sidecar(8, alignment::PRECISION_SENTENCE);
    server
        .add_companions_to_first_book(&token, &[("Book 00.sync.json", original.clone())])
        .await;
    let (book_id, _) = server.first_book_and_track(&token).await;
    let uri = format!("/api/books/{book_id}/sync");
    let first = server.get(&uri, &token).await;
    assert_eq!(first.status, StatusCode::OK);
    let previous_etag = first.header(header::ETAG);
    let path = server.state.library.read().await.sync_paths[&book_id].clone();
    let mut replacement: serde_json::Value = serde_json::from_slice(&original).unwrap();
    replacement["fragments"][0]["startSeconds"] = serde_json::json!(1.0);
    let bytes = serde_json::to_vec(&replacement).unwrap();
    // The byte count stays the same: replacing timings must invalidate the
    // validator even when no sentence is added or removed.
    assert_eq!(bytes.len(), original.len());
    write_bytes_atomic(&path, &bytes).await.unwrap();
    let updated = server
        .send(
            Request::builder()
                .uri(&uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, &previous_etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK);
    assert_ne!(updated.header(header::ETAG), previous_etag);
    assert_eq!(updated.json()["fragments"][0]["startSeconds"], 1.0);
    let cached = server
        .send(
            Request::builder()
                .uri(&uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, updated.header(header::ETAG))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(cached.status, StatusCode::NOT_MODIFIED);
}

/// A book whose only companion is a picture PDF has nothing to read along
/// with: no reading file, no sync map, but the supplement is still listed.
#[tokio::test]
async fn a_supplement_alone_is_not_offered_as_the_book() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    server
        .add_companions_to_first_book(
            &token,
            &[(
                "Book 00.pdf",
                companions::build_test_pdf(&[companions::PdfPage::Image; 3]),
            )],
        )
        .await;
    let (book_id, _) = server.first_book_and_track(&token).await;
    let book = server
        .get(&format!("/api/books/{book_id}"), &token)
        .await
        .json();
    assert!(book["readingFile"].is_null(), "{book}");
    assert!(book["syncFile"].is_null(), "{book}");
    assert_eq!(book["companions"][0]["kind"], "supplement");
    let sync = server
        .get(&format!("/api/books/{book_id}/sync"), &token)
        .await;
    assert_eq!(sync.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn restoring_a_backup_signs_every_other_session_out() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;
    assert_eq!(
        server.get("/api/auth/me", &reader).await.status,
        StatusCode::OK
    );

    // The reader's session is in the file, by digest only. Restoring must not
    // revive it, and the file must not hold a token anyone could present.
    let exported = server.get("/api/admin/backup", &owner).await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.text());
    let backup: serde_json::Value = exported.json();
    let exported_sessions = backup["data"]["sessions"].as_object().unwrap();
    assert!(
        exported_sessions.contains_key(&super::session_id_for_token(&reader)),
        "the export no longer carries sessions; adjust this test"
    );
    for token in [&owner, &reader] {
        assert!(
            !exported.text().contains(token.as_str()),
            "a live session token leaked into the backup"
        );
        assert!(
            !exported
                .text()
                .contains(&super::media_token_for_session(token)),
            "a live media token leaked into the backup"
        );
    }

    let restored = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/admin/backup")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(exported.body.clone()))
                .unwrap(),
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    assert_eq!(restored.json()["sessionRetained"], true);

    // The owner who ran the restore is still signed in; nobody else is.
    assert_eq!(
        server.get("/api/auth/me", &owner).await.status,
        StatusCode::OK
    );
    assert_eq!(
        server.get("/api/auth/me", &reader).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn restoring_a_backup_only_retains_a_session_for_an_account_in_the_backup() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;

    let other_server = TestServer::start(1).await;
    let other_setup = other_server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "username": "other-owner",
                        "password": "owner-password-1234"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(other_setup.status, StatusCode::OK, "{}", other_setup.text());
    let other_owner = other_setup.json()["token"].as_str().unwrap().to_string();
    let exported = other_server.get("/api/admin/backup", &other_owner).await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.text());

    let restored = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/admin/backup")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(exported.body))
                .unwrap(),
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    assert_eq!(restored.json()["sessionRetained"], false);
    assert_eq!(
        server.get("/api/auth/me", &owner).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn health_reports_whether_the_library_is_still_being_scanned() {
    let server = TestServer::start(1).await;

    let response = server
        .send(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    let body = response.json();
    assert_eq!(body["ok"], true);
    // The harness scanned before building the router, and nothing is
    // scanning now.
    assert_eq!(body["scanning"], false);
    assert_eq!(body["ready"], true);
    assert_eq!(body["catalogueError"], false);
    assert!(body.get("launcherProof").is_none());
}

#[tokio::test]
async fn health_signs_only_local_launcher_challenges() {
    let server = TestServer::start(1).await;
    let challenge = "a".repeat(64);
    let health = async |ip, challenge: &str| {
        let mut request = Request::builder()
            .uri("/api/health")
            .header(launcher_health::CHALLENGE, challenge)
            .body(Body::empty())
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from((ip, 51234))));
        let response = server.router.clone().oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(response.into_body(), 2048)
            .await
            .unwrap();
        serde_json::from_slice::<launcher_health::Health>(&body).unwrap()
    };
    let local = [127, 0, 0, 1];
    let reply = health(local, &challenge).await;
    let message = reply.message(
        &challenge,
        std::process::id(),
        server.state.launcher_port,
        51234,
    );
    server
        .state
        .launcher_key
        .verifying_key()
        .verify(message.as_bytes(), reply.launcher_proof.as_deref().unwrap())
        .unwrap();
    assert!(health(local, "invalid").await.launcher_proof.is_none());
    assert!(
        health([192, 0, 2, 2], &challenge)
            .await
            .launcher_proof
            .is_none()
    );
}

/// Apps compare this across a server's saved addresses to keep one library's
/// data together, so it has to survive restarts and differ per install.
#[tokio::test]
async fn health_reports_a_stable_identity_unique_to_the_installation() {
    async fn reported_identity(server: &TestServer) -> String {
        let request = Request::builder()
            .uri("/api/health")
            .body(Body::empty())
            .unwrap();
        let body = server.send(request).await.json();
        body["serverId"].as_str().unwrap().to_string()
    }
    let server = TestServer::start(1).await;
    let other = TestServer::start(1).await;

    let server_id = reported_identity(&server).await;
    assert!(server_id.len() >= 16);
    assert_ne!(reported_identity(&other).await, server_id);

    // A restart reads the identity back from the data directory.
    let data_dir = server.state.database_path.parent().unwrap();
    assert_eq!(load_or_create_server_id(data_dir).await.unwrap(), server_id);
}

/// A range the server does not serve is ignored, as RFC 9110 allows, rather
/// than refused: several ranges and other units both get the whole file.
#[tokio::test]
async fn book_downloads_name_the_archive_in_both_disposition_forms() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&token).await;

    let response = server
        .get(&format!("/api/books/{book}/download"), &token)
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let disposition = response.header(header::CONTENT_DISPOSITION);
    assert!(
        disposition.starts_with("attachment; filename=\""),
        "{disposition}"
    );
    assert!(disposition.contains("; filename*=UTF-8''"), "{disposition}");
    assert_eq!(response.header(header::CACHE_CONTROL), "private");
}

/// Direct Libation access is an owner's grant on every path: the dedicated
/// route already refuses it from an administrator, and account creation must
/// not be the way around that.
#[tokio::test]
async fn only_an_owner_can_create_a_reader_with_direct_libation_access() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;

    let created = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "deputy",
                "password": "deputy-password-1234",
                "isAdmin": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let admin = server.add_reader_login("deputy").await;

    let refused = server
        .send_json(
            "POST",
            "/api/users",
            &admin,
            serde_json::json!({
                "username": "downloader",
                "password": "downloader-password-1234",
                "libationAccess": "direct"
            }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());

    // Asking for approval, or not asking at all, still works for an
    // administrator.
    let allowed = server
        .send_json(
            "POST",
            "/api/users",
            &admin,
            serde_json::json!({
                "username": "requester",
                "password": "requester-password-1234",
                "libationAccess": "approval"
            }),
        )
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());
    assert_eq!(allowed.json()["libationAccess"], "approval");

    let granted = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "trusted",
                "password": "trusted-password-1234",
                "libationAccess": "direct"
            }),
        )
        .await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.text());
    assert_eq!(granted.json()["libationAccess"], "direct");
}

/// A password reset is a way to sign in as the account, so an administrator
/// must not reach direct Libation access by resetting a reader who holds it.
#[tokio::test]
async fn only_an_owner_can_reset_the_password_of_a_direct_access_reader() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let create = |username: &str, extra: serde_json::Value| {
        let mut body = serde_json::json!({
            "username": username,
            "password": format!("{username}-password-1234"),
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    for (username, extra) in [
        ("deputy", serde_json::json!({"isAdmin": true})),
        ("trusted", serde_json::json!({"libationAccess": "direct"})),
        ("requester", serde_json::json!({})),
    ] {
        let created = server
            .send_json("POST", "/api/users", &owner, create(username, extra))
            .await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    }
    let users = server.get("/api/users", &owner).await.json();
    let id_of = |name: &str| {
        users
            .as_array()
            .unwrap()
            .iter()
            .find(|user| user["username"] == name)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let admin = server.add_reader_login("deputy").await;
    let reset = |id: String| format!("/api/users/{id}/password");
    let body = serde_json::json!({"newPassword": "taken-over-password-1234"});

    let refused = server
        .send_json("POST", &reset(id_of("trusted")), &admin, body.clone())
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());

    let allowed = server
        .send_json("POST", &reset(id_of("requester")), &admin, body.clone())
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());

    let by_owner = server
        .send_json("POST", &reset(id_of("trusted")), &owner, body)
        .await;
    assert_eq!(by_owner.status, StatusCode::OK, "{}", by_owner.text());
}

/// Administrators download directly by default. A demotion to reader gives
/// that up along with the rest of the tier.
#[tokio::test]
async fn demoting_an_administrator_resets_libation_access_to_approval() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;

    let created = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "deputy",
                "password": "deputy-password-1234",
                "isAdmin": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    assert_eq!(created["libationAccess"], "direct");
    let user_id = created["id"].as_str().unwrap().to_string();

    let demoted = server
        .send_json(
            "PUT",
            &format!("/api/users/{user_id}/role"),
            &owner,
            serde_json::json!({ "isAdmin": false, "isOwner": false }),
        )
        .await;
    assert_eq!(demoted.status, StatusCode::OK, "{}", demoted.text());
    let demoted = demoted.json();
    assert_eq!(demoted["isAdmin"], false);
    assert_eq!(demoted["libationAccess"], "approval");

    // A reader whose access an owner granted keeps it across a role update
    // that does not leave the administrator tier, because it never entered it.
    let reader = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "trusted",
                "password": "trusted-password-1234",
                "libationAccess": "direct"
            }),
        )
        .await;
    assert_eq!(reader.status, StatusCode::OK, "{}", reader.text());
    let reader_id = reader.json()["id"].as_str().unwrap().to_string();
    let unchanged = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/role"),
            &owner,
            serde_json::json!({ "isAdmin": false, "isOwner": false }),
        )
        .await;
    assert_eq!(unchanged.status, StatusCode::OK, "{}", unchanged.text());
    assert_eq!(unchanged.json()["libationAccess"], "direct");
}

#[tokio::test]
async fn only_an_owner_can_grant_direct_libation_access_to_an_existing_reader() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;

    let created = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "deputy",
                "password": "deputy-password-1234",
                "isAdmin": true
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let admin = server.add_reader_login("deputy").await;

    let reader = server
        .send_json(
            "POST",
            "/api/users",
            &admin,
            serde_json::json!({
                "username": "requester",
                "password": "requester-password-1234"
            }),
        )
        .await;
    assert_eq!(reader.status, StatusCode::OK, "{}", reader.text());
    let reader_id = reader.json()["id"].as_str().unwrap().to_string();

    // An administrator held to approval cannot route around it by upgrading
    // a reader they control.
    let refused = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/libation-access"),
            &admin,
            serde_json::json!({ "libationAccess": "direct" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());

    let allowed = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/libation-access"),
            &owner,
            serde_json::json!({ "libationAccess": "direct" }),
        )
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text());
    assert_eq!(allowed.json()["libationAccess"], "direct");

    // Setting a reader back to approval stays an administrator action.
    let downgraded = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/libation-access"),
            &admin,
            serde_json::json!({ "libationAccess": "approval" }),
        )
        .await;
    assert_eq!(downgraded.status, StatusCode::OK, "{}", downgraded.text());
}

/// A listing asked for while the startup scan is still running is refused
/// with `503` and `Retry-After`, not answered with an empty catalogue a
/// client would take as the truth. A book the client already knows keeps
/// streaming meanwhile, and the listing answers once the scan lands.
#[tokio::test]
async fn catalogue_listings_are_unavailable_until_the_startup_scan_finishes() {
    let root = tempfile::tempdir().unwrap();
    let library_root = root.path().join("library");
    let data_dir = root.path().join("data");
    std::fs::create_dir_all(&library_root).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(data_dir.join("download-temp")).unwrap();
    let folder = library_root.join("Book 00");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("01 Track.wav"), fixture_wav()).unwrap();

    // Assembled through the real startup builder rather than the harness so
    // the test keeps the state the router shares and can flip the scan flag
    // mid-flight, the way the startup scan task does.
    let config = crate::test_support::test_config(root.path());
    let database_path = data_dir.join("operalibre.db");
    let database = Database::open(&database_path).unwrap();
    let state = build_app_state(
        &config,
        database,
        database_path,
        CachedSnapshot::default(),
        None,
        data_dir.join("libation-accounts"),
        load_or_create_server_id(&data_dir).await.unwrap(),
    )
    .unwrap();
    rescan_library(&state).await.unwrap();
    let server = TestServer {
        router: build_router(state.clone(), None, &[]).unwrap(),
        state: state.clone(),
        library_root,
        _root: root,
    };
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;

    {
        let mut library = state.library.write().await;
        library.startup_scan_pending = true;
        library.catalogue_ready = false;
    }
    for uri in [
        "/api/books".to_string(),
        "/api/opds/books".to_string(),
        format!("/abs/api/libraries/{ABS_LIBRARY_ID}/items"),
        format!("/abs/api/libraries/{ABS_LIBRARY_ID}/filterdata"),
        format!("/abs/api/libraries/{ABS_LIBRARY_ID}/search?q=book"),
    ] {
        let response = server.get(&uri, &token).await;
        assert_eq!(
            response.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{uri}: {}",
            response.text()
        );
        assert_eq!(response.headers[header::RETRY_AFTER], "5", "{uri}");
        assert_eq!(
            response.json()["message"],
            "The library is still being scanned.",
            "{uri}"
        );
    }
    // Per-book routes are not gated: a known book keeps playing.
    let stream = server
        .get(&format!("/api/books/{book}/tracks/{track}/stream"), &token)
        .await;
    assert_eq!(stream.status, StatusCode::OK, "{}", stream.text());

    {
        let mut library = state.library.write().await;
        library.startup_scan_pending = false;
        library.catalogue_ready = true;
    }
    let books = server.get("/api/books", &token).await;
    assert_eq!(books.status, StatusCode::OK, "{}", books.text());
    assert!(books.headers.get(header::RETRY_AFTER).is_none());
    assert_eq!(books.json().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn sync_map_supports_chapter_slicing_word_stripping_and_lightweight_index() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&token).await;
    let sync_path = server
        .state
        .sync_dir
        .join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}"));
    let fixture = serde_json::json!({
        "version": 2,
        "precision": "sentence",
        "generatedAt": "2026-01-01T00:00:00Z",
        "fragments": [
            {
                "startSeconds": 0.5,
                "endSeconds": 3.25,
                "href": "Text/ch01.xhtml",
                "text": "First chapter sentence.",
                "words": [[0.5, 1.0, 0, 5], [1.1, 2.0, 6, 7]]
            },
            {
                "startSeconds": 10.0,
                "endSeconds": 14.5,
                "href": "Text/ch02.xhtml",
                "text": "Second chapter sentence.",
                "words": [[10.0, 11.0, 0, 6]]
            }
        ],
        "recoveryGaps": [
            { "startSeconds": 1.0, "endSeconds": 2.0 },
            { "startSeconds": 11.0, "endSeconds": 12.0 }
        ]
    });
    fs::create_dir_all(&server.state.sync_dir).await.unwrap();
    fs::write(&sync_path, serde_json::to_vec(&fixture).unwrap())
        .await
        .unwrap();
    server
        .state
        .library
        .write()
        .await
        .sync_paths
        .insert(book_id.clone(), sync_path.clone());

    // Lightweight chapter index returns both chapters and supports 304.
    let index_uri = format!("/api/books/{book_id}/sync/index");
    let index_resp = server.get(&index_uri, &token).await;
    assert_eq!(index_resp.status, StatusCode::OK, "{}", index_resp.text());
    let index_etag = index_resp.header(header::ETAG);
    assert!(!index_etag.is_empty());
    let index = index_resp.json();
    assert_eq!(index["totalFragments"], 2);
    assert_eq!(index["chapters"].as_array().unwrap().len(), 2);
    assert_eq!(index["chapters"][0]["href"], "Text/ch01.xhtml");
    assert_eq!(index["chapters"][1]["href"], "Text/ch02.xhtml");

    let index_304 = server
        .send(
            Request::builder()
                .uri(&index_uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, &index_etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(index_304.status, StatusCode::NOT_MODIFIED);
    assert!(index_304.body.is_empty());

    // Per-chapter slice with words=0 returns only chapter 2 without words and only its gap.
    let slice_uri = format!("/api/books/{book_id}/sync?href=Text/ch02.xhtml&words=0");
    let slice_resp = server.get(&slice_uri, &token).await;
    assert_eq!(slice_resp.status, StatusCode::OK, "{}", slice_resp.text());
    let slice = slice_resp.json();
    let fragments = slice["fragments"].as_array().unwrap();
    assert_eq!(fragments.len(), 1);
    assert_eq!(fragments[0]["href"], "Text/ch02.xhtml");
    assert!(fragments[0].get("words").is_none());
    let gaps = slice["recoveryGaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0]["startSeconds"], 11.0);

    // Slicing must leave the cached words intact and a replacement must be visible.
    let with_words = server
        .get(
            &format!("/api/books/{book_id}/sync?href=Text/ch02.xhtml"),
            &token,
        )
        .await;
    assert_eq!(
        with_words.json()["fragments"][0]["words"],
        fixture["fragments"][1]["words"]
    );
    fs::write(&sync_path, br#"{"version":2,"fragments":[]}"#)
        .await
        .unwrap();
    assert_eq!(
        server.get(&index_uri, &token).await.json()["totalFragments"],
        0
    );
}

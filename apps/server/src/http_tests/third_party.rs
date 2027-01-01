use super::*;

// ---------------------------------------------------------------------------
// Third-party client surfaces
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_opds_catalogue_lists_only_what_the_reader_may_hear() {
    let server = TestServer::start(3).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "opds-reader").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let books = server.get("/api/books", &owner).await.json();
    let allowed = books.as_array().unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": [allowed] }),
        )
        .await;

    let root = server.get("/api/opds", &reader).await;
    assert_eq!(root.status, StatusCode::OK);
    assert!(root.header(header::CONTENT_TYPE).contains("opds-catalog"));
    assert!(root.text().contains("/api/opds/books"));

    let feed = server.get("/api/opds/books", &reader).await;
    assert_eq!(feed.status, StatusCode::OK, "{}", feed.text());
    let body = feed.text();
    assert_eq!(
        body.matches("<entry>").count(),
        1,
        "the feed showed books the reader cannot hear"
    );
    assert!(body.contains(&format!("urn:operalibre:book:{allowed}")));
    assert!(body.contains("opds-spec.org/acquisition"));
    // Well-formed enough that a reader will not choke on the declaration.
    assert!(body.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));

    // Many OPDS readers cannot attach a Bearer header while following feed
    // links, so the same read-only media credential used by playback must be
    // accepted on both catalogue routes.
    let media_token = media_token_for_session(&reader);
    let root_uri = format!("/api/opds?token={media_token}");
    let root = server
        .send(
            Request::builder()
                .uri(&root_uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(root.status, StatusCode::OK, "{}", root.text());
    assert!(
        root.text()
            .contains(&format!("/api/opds/books?token={media_token}"))
    );

    let books_uri = format!("/api/opds/books?token={media_token}");
    let books = server
        .send(
            Request::builder()
                .uri(&books_uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(books.status, StatusCode::OK, "{}", books.text());
    assert!(
        books
            .text()
            .contains(&format!("stream?token={media_token}"))
    );
}

#[test]
fn opds_entries_escape_text_that_would_break_the_feed() {
    // The title comes from a file name or a tag, so it can contain anything.
    assert_eq!(
        super::xml_escape("Tom & Jerry <\"quoted\">"),
        "Tom &amp; Jerry &lt;&quot;quoted&quot;&gt;"
    );
    assert_eq!(super::xml_escape("bell\u{7}here"), "bellhere");
    assert_eq!(
        super::xml_escape("before\u{FFFE}\u{FFFF}after"),
        "beforeafter"
    );
}

#[tokio::test]
async fn an_audiobookshelf_client_can_sign_in_and_browse() {
    let server = TestServer::start(2).await;
    server.setup_owner().await;

    // The official client performs both discovery checks without credentials
    // before it will present or reuse the login form.
    let status = server
        .send(
            Request::builder()
                .uri("/abs/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(status.status, StatusCode::OK, "{}", status.text());
    let status = status.json();
    assert_eq!(status["isInit"], true);
    assert_eq!(status["language"], "en-us");
    assert_eq!(status["authMethods"], serde_json::json!(["local"]));

    let ping = server
        .send(
            Request::builder()
                .uri("/abs/ping")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(ping.status, StatusCode::OK, "{}", ping.text());
    assert_eq!(ping.json()["success"], true);

    let login = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/abs/login")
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
    assert_eq!(login.status, StatusCode::OK, "{}", login.text());
    let login = login.json();
    let token = login["user"]["token"].as_str().unwrap().to_string();
    assert_eq!(login["userDefaultLibraryId"], super::ABS_LIBRARY_ID);
    assert_eq!(login["user"]["username"], "owner");

    let libraries = server.get("/abs/api/libraries", &token).await.json();
    assert_eq!(libraries["libraries"][0]["id"], super::ABS_LIBRARY_ID);
    assert_eq!(libraries["libraries"][0]["mediaType"], "book");
    assert_eq!(libraries["libraries"][0]["folders"], serde_json::json!([]));
    assert_eq!(libraries["libraries"][0]["displayOrder"], 1);
    assert_eq!(libraries["libraries"][0]["icon"], "audiobookshelf");

    let items = server
        .get(
            &format!("/abs/api/libraries/{}/items", super::ABS_LIBRARY_ID),
            &token,
        )
        .await
        .json();
    assert_eq!(items["total"], 2);
    assert_eq!(items["results"][0]["kind"], "book");
    assert_eq!(items["results"][0]["title"], "Book 00");
    let item_id = items["results"][0]["id"].as_str().unwrap().to_string();

    let item = server
        .get(&format!("/abs/api/items/{item_id}"), &token)
        .await
        .json();
    assert_eq!(item["mediaType"], "book");
    assert_eq!(item["kind"], "book");
    assert_eq!(item["title"], "Book 00");
    assert_eq!(item["duration"], 20.0);
    let files = item["media"]["audioFiles"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["title"], "01 Track.wav");
    assert_eq!(files[0]["mimeType"], "audio/wav");
    // A player hands this URL to the platform's audio stack, which cannot
    // attach a header, so the credential has to be in the address.
    let content_url = files[0]["contentUrl"].as_str().unwrap();
    assert!(content_url.contains("token="));
    assert!((files[1]["startOffset"].as_f64().unwrap() - 10.0).abs() < 0.5);
    // BookPlayer decodes the expanded item with the native Audiobookshelf
    // detail model, which requires these file metadata fields and the
    // item-level libraryFiles array.
    assert_eq!(item["libraryFiles"].as_array().unwrap().len(), 2);
    assert_eq!(files[0]["metadata"]["ext"], "wav");
    assert_eq!(files[0]["metadata"]["path"], "01 Track.wav");
    assert!(files[0]["metadata"].get("size").is_some());

    // BookPlayer's download flow uses the ABS item-download endpoint rather
    // than the playback-session endpoint.
    let download = server
        .get(&format!("/abs/api/items/{item_id}/download"), &token)
        .await;
    assert_eq!(download.status, StatusCode::OK, "{}", download.text());
    assert_eq!(download.headers[header::CONTENT_TYPE], "application/zip");

    let filter_data = server
        .get(
            &format!("/abs/api/libraries/{}/filterdata", super::ABS_LIBRARY_ID),
            &token,
        )
        .await;
    assert_eq!(filter_data.status, StatusCode::OK, "{}", filter_data.text());
    let filter_data = filter_data.json();
    for field in [
        "authors",
        "genres",
        "tags",
        "series",
        "narrators",
        "languages",
    ] {
        assert!(
            filter_data[field].is_array(),
            "missing filter field {field}"
        );
    }

    let search = server
        .get(
            &format!(
                "/abs/api/libraries/{}/search?q=Book%2000",
                super::ABS_LIBRARY_ID
            ),
            &token,
        )
        .await;
    assert_eq!(search.status, StatusCode::OK, "{}", search.text());
    assert_eq!(search.json()["book"].as_array().unwrap().len(), 1);

    // A genre advertised by filterdata must be usable as a BookPlayer filter.
    let genre = filter_data["genres"]
        .as_array()
        .and_then(|genres| genres.first())
        .and_then(serde_json::Value::as_str);
    if let Some(genre) = genre {
        let encoded = general_purpose::STANDARD.encode(genre);
        let filtered = server
            .get(
                &format!(
                    "/abs/api/libraries/{}/items?filter=genres.{encoded}",
                    super::ABS_LIBRARY_ID
                ),
                &token,
            )
            .await;
        assert_eq!(filtered.status, StatusCode::OK, "{}", filtered.text());
        assert!(!filtered.json()["results"].as_array().unwrap().is_empty());
    }

    // Clients configured with `https://server/abs` concatenate that base with
    // the returned path. The composed URL must remain a working, query-token
    // authenticated stream without an Authorization header.
    let composed_url = format!("/abs{content_url}");
    let streamed = server
        .send(
            Request::builder()
                .uri(&composed_url)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(streamed.status, StatusCode::OK, "{}", streamed.text());
    assert_eq!(streamed.body.len(), fixture_wav().len());

    // The same derived credential is accepted by the ABS-prefixed cover
    // alias. This fixture has no cover, so reaching the handler is a 404; an
    // auth wiring failure would be a 401.
    let media_token = media_token_for_session(&token);
    let cover = server
        .send(
            Request::builder()
                .uri(format!(
                    "/abs/api/books/{item_id}/cover?token={media_token}"
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(cover.status, StatusCode::NOT_FOUND, "{}", cover.text());

    let unknown = server
        .get("/abs/api/libraries/not-a-library/items", &token)
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

/// The compatibility layer is a translation, not a second copy of the data: a
/// position saved by a third-party player has to be the same position the web
/// app resumes from.
#[tokio::test]
async fn a_position_synced_by_an_audiobookshelf_client_is_the_same_position() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&token).await;

    let missing = server
        .get(&format!("/abs/api/me/progress/{book}"), &token)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text());

    let patched = server
        .send(
            Request::builder()
                .method("PATCH")
                .uri(format!("/abs/api/me/progress/{book}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "currentTime": 14.0, "duration": 20.0 }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.text());

    // Second track of two ten-second tracks: four seconds into it.
    let native = server.get("/api/books", &token).await.json();
    let progress = &native.as_array().unwrap()[0]["progress"];
    assert!((progress["bookPositionSeconds"].as_f64().unwrap() - 14.0).abs() < 0.01);

    let synced = server
        .get(&format!("/abs/api/me/progress/{book}"), &token)
        .await
        .json();
    assert!((synced["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert!((synced["progress"].as_f64().unwrap() - 0.7).abs() < 0.01);

    let items = server
        .get(
            &format!("/abs/api/libraries/{}/items", super::ABS_LIBRARY_ID),
            &token,
        )
        .await
        .json();
    let listed = &items["results"][0];
    assert!((listed["progress"].as_f64().unwrap() - 0.7).abs() < 0.01);
    assert!((listed["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert_eq!(listed["isFinished"], true);
    assert_eq!(
        listed["userMediaProgress"]["currentTime"],
        listed["currentTime"]
    );
    assert_eq!(listed["userMediaProgress"]["progress"], listed["progress"]);
    assert_eq!(listed["userMediaProgress"]["isFinished"], true);

    let detailed = server
        .get(&format!("/abs/api/items/{book}"), &token)
        .await
        .json();
    assert!((detailed["progress"].as_f64().unwrap() - 0.7).abs() < 0.01);
    assert!((detailed["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    let before_completion_update = synced["lastUpdate"].as_u64().unwrap();

    let session = server
        .send_json(
            "POST",
            &format!("/abs/api/items/{book}/play"),
            &token,
            serde_json::json!({}),
        )
        .await
        .json();
    assert!((session["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert!((session["startTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert_eq!(session["playMethod"], 0);

    // A stale automatic checkpoint cannot roll the listener back.
    let rejected_regression = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "currentTime": 4.0, "lastUpdate": 1 }),
        )
        .await;
    assert_eq!(rejected_regression.status, StatusCode::OK);
    assert!((rejected_regression.json()["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);

    let rejected_stale = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "currentTime": 16.0, "lastUpdate": 1 }),
        )
        .await;
    assert_eq!(rejected_stale.status, StatusCode::OK);
    assert!((rejected_stale.json()["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);

    // A fresh small rewind into the first minute is accepted and shared with
    // the native API, even though Audiobookshelf clients send no seek flag.
    let rewound = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "currentTime": 4.0, "lastUpdate": super::unix_now_millis() }),
        )
        .await;
    assert_eq!(rewound.status, StatusCode::OK);
    assert!((rewound.json()["currentTime"].as_f64().unwrap() - 4.0).abs() < 0.01);
    let native_rewind = server
        .get(&format!("/api/books/{book}/progress"), &token)
        .await
        .json();
    assert!((native_rewind["bookPositionSeconds"].as_f64().unwrap() - 4.0).abs() < 0.01);
    let resumed = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "currentTime": 14.0 }),
        )
        .await;
    assert_eq!(resumed.status, StatusCode::OK);
    assert!((resumed.json()["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);

    // Completion-only PATCHes preserve the position, and false is an explicit
    // state rather than being ignored after true.
    let finished = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "isFinished": true }),
        )
        .await
        .json();
    assert!((finished["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert_eq!(finished["isFinished"], true);
    let finished_revision = finished["lastUpdate"].as_u64().unwrap();
    assert!(finished_revision > before_completion_update);

    let unfinished = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "isFinished": false }),
        )
        .await
        .json();
    assert!((unfinished["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert_eq!(unfinished["isFinished"], false);
    assert!(unfinished["lastUpdate"].as_u64().unwrap() > finished_revision);

    // A later forward checkpoint contributes to the native activity and
    // reading-history surfaces instead of updating only the resume point.
    let forward = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "currentTime": 16.0, "isFinished": false }),
        )
        .await;
    assert_eq!(forward.status, StatusCode::OK, "{}", forward.text());
    let stats = server.get("/api/profile/stats", &token).await.json();
    assert!(stats["totalHoursRead"].as_f64().unwrap() > 0.0);
    let completions = server.get("/api/profile/completions", &token).await.json();
    assert_eq!(completions.as_array().unwrap().len(), 1);
    let metrics = server.get("/api/metrics", &token).await.json();
    assert_eq!(metrics["listeningNow"], 1);
}

#[tokio::test]
async fn audiobookshelf_checkpoints_follow_catalogue_changes() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&token).await;
    let uri = format!("/abs/api/me/progress/{id}");
    let checkpoint =
        || server.send_json("PATCH", &uri, &token, serde_json::json!({"progress": 0.5}));
    let first = checkpoint().await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    assert_eq!(first.json()["currentTime"], 10.0);

    // A player can keep sending fractions after the catalogue changes.
    {
        let mut library = server.state.library.write().await;
        let book = library.book_mut(&id).unwrap();
        book.tracks[1].duration_seconds = Some(30.0);
        book.duration_seconds = Some(40.0);
    }
    let updated = checkpoint().await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.text());
    assert_eq!(updated.json()["currentTime"], 20.0);

    {
        let mut library = server.state.library.write().await;
        library.book_mut(&id).unwrap().tracks.clear();
    }
    let empty = checkpoint().await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);
    assert_eq!(empty.json()["message"], "This book has no playable tracks.");

    {
        let mut library = server.state.library.write().await;
        library.books.clear();
        library.rebuild_book_indices();
    }
    let missing = checkpoint().await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.json()["message"], "Library item not found.");
}

#[tokio::test]
async fn an_audiobookshelf_completion_only_update_does_not_invent_a_read_date() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    for track in 3..=6 {
        std::fs::write(
            server
                .library_root
                .join("Book 00")
                .join(format!("{track:02} Track.wav")),
            fixture_wav(),
        )
        .unwrap();
    }
    let rescan = server
        .send_json("POST", "/api/library/rescan", &token, serde_json::json!({}))
        .await;
    assert_eq!(rescan.status, StatusCode::OK, "{}", rescan.text());
    let (book, _) = server.first_book_and_track(&token).await;

    let marked = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "isFinished": true }),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{}", marked.text());
    assert_eq!(marked.json()["isFinished"], true);
    assert!(
        server
            .get("/api/profile/completions", &token)
            .await
            .json()
            .as_array()
            .unwrap()
            .is_empty()
    );

    let reached = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &token,
            serde_json::json!({ "currentTime": 60.0 }),
        )
        .await;
    assert_eq!(reached.status, StatusCode::OK, "{}", reached.text());
    assert_eq!(
        server
            .get("/api/profile/completions", &token)
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        1,
        "the later position-based completion was suppressed by the manual mark"
    );
}

#[tokio::test]
async fn only_an_owner_can_export_server_backups() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;

    let denied = server.get("/api/admin/backup", &reader).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text());

    let exported = server.get("/api/admin/backup", &owner).await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.text());
    assert_eq!(exported.header(header::CONTENT_TYPE), "application/json");
    assert!(
        exported
            .header(header::CONTENT_DISPOSITION)
            .contains("operalibre-backup-")
    );
    assert_eq!(exported.json()["kind"], "operalibre-server-backup");
}

#[tokio::test]
async fn a_backup_archives_recording_receipts_but_restoration_ends_the_live_lineage() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&owner).await;
    let recording = serde_json::json!({"id": "11111111111111111111111111111111", "sequence": 1});
    let saved = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            &owner,
            serde_json::json!({"trackId": track, "positionSeconds": 14.0, "recording": recording}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK);
    let exported = server.get("/api/admin/backup", &owner).await;
    assert_eq!(
        exported.json()["data"]["progress"][0]["progress"]["recording"],
        recording
    );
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
    let current = server
        .get(&format!("/api/books/{book}/progress"), &owner)
        .await
        .json();
    assert_eq!(current["positionSeconds"], saved.json()["positionSeconds"]);
    assert!(current["recording"].is_null());
}

/// Account ids become folder names under the Libation accounts directory, so a
/// crafted backup must not be able to aim them outside it.
#[tokio::test]
async fn backup_restore_rejects_audible_account_ids_that_escape_their_folder() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let mut backup = server.get("/api/admin/backup", &owner).await.json();
    backup["data"]["documents"]["libation-accounts"] = serde_json::json!({
        "accounts": [{
            "id": "../../library", "label": "Personal", "accountId": "me@example.test",
            "locale": "us", "addedBy": "owner", "addedAt": "0"
        }]
    });

    let restored = server
        .send_json("POST", "/api/admin/backup", &owner, backup)
        .await;
    assert!(
        restored.status.is_client_error() || restored.status.is_server_error(),
        "{}",
        restored.text()
    );
    assert!(
        server
            .state
            .libation_accounts
            .read()
            .await
            .accounts
            .is_empty()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn failed_backup_restore_preserves_recording_receipts_for_lost_confirmation_recovery() {
    use std::os::unix::fs::PermissionsExt;

    let mut server = TestServer::start(1).await;
    let identity_dir = server._root.path().join("identities");
    std::fs::create_dir_all(&identity_dir).unwrap();
    let identities = load_library_identities(&server.state.library_identities_file)
        .await
        .unwrap();
    server.state.library_identities_file = identity_dir.join("library-identities.json");
    write_json_atomic(&server.state.library_identities_file, &identities)
        .await
        .unwrap();
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let owner = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&owner).await;
    let path = format!("/api/books/{book}/progress");
    let initial = server
        .send_json(
            "PUT",
            &path,
            &owner,
            serde_json::json!({"trackId": track, "positionSeconds": 2.0}),
        )
        .await
        .json();
    let recording = serde_json::json!({"id": "11111111111111111111111111111111", "sequence": 1});
    let committed = server
        .send_json(
            "PUT",
            &path,
            &owner,
            serde_json::json!({
                "trackId": track, "positionSeconds": 4.0,
                "baseUpdatedAt": initial["updatedAt"], "recording": recording
            }),
        )
        .await
        .json();
    assert_eq!(committed["accepted"], true);
    let mut backup = server.get("/api/admin/backup", &owner).await.json();
    backup["data"]["progress"][0]["progress"]["positionSeconds"] = serde_json::json!(1.0);
    backup["data"]["progress"][0]["progress"]["bookPositionSeconds"] = serde_json::json!(1.0);

    // Only the identity write fails; the database replacement and rollback
    // can still commit in the fixture's separate writable data directory.
    std::fs::set_permissions(&identity_dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    let restored = server
        .send_json("POST", "/api/admin/backup", &owner, backup)
        .await;
    std::fs::set_permissions(&identity_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        restored.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        restored.text()
    );
    let current = server.get(&path, &owner).await.json();
    assert_eq!(current["positionSeconds"], committed["positionSeconds"]);
    assert_eq!(current["updatedAt"], committed["updatedAt"]);
    assert_eq!(current["recording"], recording);

    // The phone missed the committed reply and still has the original base.
    let recovered = server
        .send_json(
            "PUT",
            &path,
            &owner,
            serde_json::json!({
                "trackId": track, "positionSeconds": 6.0,
                "baseUpdatedAt": initial["updatedAt"],
                "recording": {"id": recording["id"], "sequence": 2}
            }),
        )
        .await
        .json();
    assert_eq!(recovered["accepted"], true);
    assert_eq!(recovered["positionSeconds"], 6.0);
}

#[tokio::test]
async fn restoring_a_backup_replaces_progress_accounts_and_reading_history() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let _reader = server.add_reader(&owner, "kept-reader").await;
    let (book, _) = server.first_book_and_track(&owner).await;

    let positioned = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &owner,
            serde_json::json!({ "currentTime": 14.0, "duration": 20.0 }),
        )
        .await;
    assert_eq!(positioned.status, StatusCode::OK, "{}", positioned.text());
    let finished = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &owner,
            serde_json::json!({ "isFinished": true }),
        )
        .await;
    assert_eq!(finished.status, StatusCode::OK, "{}", finished.text());

    let exported = server.get("/api/admin/backup", &owner).await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.text());
    let backup_body = exported.body.clone();

    let added_later = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "not-in-backup",
                "password": "reader-password-1234",
                "isAdmin": false
            }),
        )
        .await;
    assert_eq!(added_later.status, StatusCode::OK, "{}", added_later.text());
    let moved = server
        .send_json(
            "PATCH",
            &format!("/abs/api/me/progress/{book}"),
            &owner,
            serde_json::json!({ "currentTime": 18.0, "isFinished": false }),
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.text());

    let restored = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/admin/backup")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(backup_body))
                .unwrap(),
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    assert_eq!(restored.json()["accounts"], 2);
    assert_eq!(restored.json()["completions"], 1);
    assert_eq!(restored.json()["sessionRetained"], true);

    let users = server.get("/api/users", &owner).await.json();
    let names = users
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|user| user["username"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"kept-reader"));
    assert!(!names.contains(&"not-in-backup"));

    let progress = server
        .get(&format!("/abs/api/me/progress/{book}"), &owner)
        .await
        .json();
    assert!((progress["currentTime"].as_f64().unwrap() - 14.0).abs() < 0.01);
    assert_eq!(progress["isFinished"], true);
    let completions = server.get("/api/profile/completions", &owner).await.json();
    assert_eq!(completions.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_compatibility_layer_honours_book_access() {
    let server = TestServer::start(3).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "abs-reader").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let books = server.get("/api/books", &owner).await.json();
    let books = books.as_array().unwrap();
    let allowed = books[0]["id"].as_str().unwrap().to_string();
    let denied = books[1]["id"].as_str().unwrap().to_string();
    let grant = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": [allowed] }),
        )
        .await;
    assert_eq!(grant.status, StatusCode::OK, "{}", grant.text());

    for uri in ["/abs/api/me", "/abs/api/libraries"] {
        let response = server
            .send(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED, "{uri}");
    }

    let items = server
        .get(
            &format!("/abs/api/libraries/{}/items", super::ABS_LIBRARY_ID),
            &reader,
        )
        .await
        .json();
    assert_eq!(items["total"], 1);

    for uri in [
        format!("/abs/api/items/{denied}"),
        format!("/abs/api/me/progress/{denied}"),
    ] {
        let response = server.get(&uri, &reader).await;
        assert!(
            response.status == StatusCode::FORBIDDEN || response.status == StatusCode::NOT_FOUND,
            "{uri} leaked to a reader without access: {}",
            response.status
        );
    }
}

/// A book ripped to a thousand files passes the per-book budget with the
/// tracks, chapters and tag fields that these listings never send.
#[tokio::test]
async fn a_book_of_many_files_does_not_hide_the_audiobookshelf_library() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let id = {
        let mut library = server.state.library.write().await;
        let book = &mut library.books[0];
        book.author = Some("Author".into());
        let mut track = book.tracks[0].clone();
        track.chapters = vec![super::Chapter {
            id: "chapter".into(),
            title: "Chapter".into(),
            track_id: track.id.clone(),
            track_index: 0,
            start_seconds: 0.0,
            end_seconds: Some(10.0),
            source: "tags".into(),
        }];
        track.metadata.description = Some("A long comment. ".repeat(128));
        book.tracks = (0..1000)
            .map(|index| super::Track {
                id: format!("track-{index}"),
                index,
                ..track.clone()
            })
            .collect();
        book.track_count = book.tracks.len();
        book.metadata.raw_fields = (0..1000)
            .map(|index| super::MetadataField {
                key: "Comment".into(),
                value: format!("{index} {}", "x".repeat(3000)),
                description: None,
            })
            .collect();
        assert!(serde_json::to_vec(book).unwrap().len() as u64 > super::CATALOGUE_BOOK_BYTES);
        book.id.clone()
    };

    for (route, books) in [
        ("libraries/operalibre/items", "/results"),
        ("libraries/operalibre/search?q=book", "/book"),
        ("libraries/operalibre/filterdata", ""),
        ("authors/Author", "/libraryItems"),
    ] {
        let response = server.get(&format!("/abs/api/{route}"), &owner).await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "{route}: {}",
            response.text()
        );
        assert!(response.body.len() < 16 * 1024, "{route} sent file detail");
        let listed = response.json();
        match listed.pointer(books).and_then(|books| books.as_array()) {
            Some(listed) => {
                let expected = if books == "/libraryItems" { 1 } else { 2 };
                assert_eq!(listed.len(), expected, "{route}");
            }
            None => assert_eq!(listed["authors"][0]["name"], "Author"),
        }
    }
    let items = server
        .get("/abs/api/libraries/operalibre/items", &owner)
        .await
        .json();
    let big = items["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id.as_str())
        .unwrap();
    assert_eq!(big["media"]["numTracks"], 1000);
}

#[tokio::test]
async fn cue_rescans_update_native_and_abs_chapters_and_preserve_reader_progress() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "listener").await;
    let books = server.get("/api/books", &reader).await.json();
    let id = books[0]["id"].as_str().unwrap();
    let track = &books[0]["tracks"][1]["id"];
    let url = format!("/api/books/{id}");
    let saved = server
        .send_json(
            "PUT",
            &format!("{url}/progress"),
            &reader,
            serde_json::json!({
                "trackId": track, "positionSeconds": 6.0, "bookPositionSeconds": 16.0
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let before = server.get(&url, &reader).await.json();
    assert_eq!(before["progress"]["bookPositionSeconds"], 16.0);

    let sheet = server.library_root.join("Book 00/Disc.CUE");
    std::fs::write(
        &sheet,
        "FILE \"02 Track.wav\" WAVE\nTRACK 01 AUDIO\nTITLE Shore\nINDEX 01 00:00:00\n\
        TRACK 02 AUDIO\nTITLE Inland\nINDEX 00 00:04:00\nINDEX 01 00:04:15",
    )
    .unwrap();
    rescan_library(&server.state).await.unwrap();
    let book = server.get(&url, &reader).await.json();
    assert_eq!(book["progress"], before["progress"]);
    assert_eq!(book["tracks"][1]["id"], before["tracks"][1]["id"]);
    assert_eq!(book["tracks"][1]["chapters"][1]["startSeconds"], 4.2);
    assert_eq!(book["chapters"].as_array().unwrap().len(), 3);
    assert_eq!(book["chapters"][0], before["chapters"][0]);
    assert_eq!(book["chapters"][1]["startSeconds"], 10.0);
    assert_eq!(book["chapters"][1]["endSeconds"], 14.2);
    assert_eq!(book["chapters"][2]["source"], "cue-sheet");
    let abs = server
        .get(&format!("/abs/api/items/{id}"), &reader)
        .await
        .json();
    assert_eq!(
        abs["media"]["chapters"][2],
        serde_json::json!({
            "id": 2, "title": "Inland", "start": 14.2, "end": 20.0
        })
    );

    std::fs::remove_file(sheet).unwrap();
    rescan_library(&server.state).await.unwrap();
    let restored = server.get(&url, &reader).await.json();
    assert_eq!(restored["chapters"], before["chapters"]);
    assert_eq!(restored["tracks"], before["tracks"]);
    assert_eq!(restored["progress"], before["progress"]);
    assert_eq!(
        std::fs::read(server.library_root.join("Book 00/02 Track.wav")).unwrap(),
        fixture_wav()
    );
}

use super::*;

// ---------------------------------------------------------------------------
// Clips
// ---------------------------------------------------------------------------

const CLIP_ID: &str = "0123456789abcdef0123456789abcdef";

async fn save_clip(
    server: &TestServer,
    token: &str,
    book: &str,
    payload: serde_json::Value,
) -> TestResponse {
    server
        .send_json("POST", &format!("/api/books/{book}/clips"), token, payload)
        .await
}

async fn listed_clips(server: &TestServer, token: &str, book: &str) -> Vec<serde_json::Value> {
    let response = server.get(&format!("/api/books/{book}/clips"), token).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    response.json()["clips"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_clip_is_saved_trimmed_and_removed() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;

    let saved = save_clip(
        &server,
        &owner,
        &book,
        serde_json::json!({ "startSeconds": 2.0, "endSeconds": 12.0 }),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let id = saved.json()["id"].as_str().unwrap().to_string();

    let trimmed = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/clips/{id}"),
            &owner,
            serde_json::json!({
                "startSeconds": 4.0,
                "endSeconds": 9.5,
                "title": "  The reveal  ",
                "note": " "
            }),
        )
        .await;
    assert_eq!(trimmed.status, StatusCode::OK, "{}", trimmed.text());

    let clips = listed_clips(&server, &owner, &book).await;
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0]["startSeconds"], 4.0);
    assert_eq!(clips[0]["endSeconds"], 9.5);
    assert_eq!(clips[0]["title"], "The reveal");
    assert!(clips[0]["note"].is_null(), "a blank note was kept");

    for _ in 0..2 {
        let removed = server
            .send(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/books/{book}/clips/{id}"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.text());
    }
    assert!(listed_clips(&server, &owner, &book).await.is_empty());
}

#[tokio::test]
async fn a_repeated_clip_save_lands_once_and_keeps_a_later_trim() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    let payload = serde_json::json!({ "id": CLIP_ID, "startSeconds": 1.0, "endSeconds": 11.0 });

    let first = save_clip(&server, &owner, &book, payload.clone()).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/clips/{CLIP_ID}"),
            &owner,
            serde_json::json!({ "startSeconds": 3.0, "endSeconds": 8.0 }),
        )
        .await;

    // The phone never saw the first reply and sends the save again.
    let retried = save_clip(&server, &owner, &book, payload).await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.text());

    let clips = listed_clips(&server, &owner, &book).await;
    assert_eq!(clips.len(), 1, "a retried save made a second clip");
    assert_eq!(clips[0]["startSeconds"], 3.0, "a retried save undid a trim");
}

#[tokio::test]
async fn a_clip_is_fitted_to_the_book_and_bounded() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;

    // Ten seconds past the last moment of a twenty-second book.
    let fitted = save_clip(
        &server,
        &owner,
        &book,
        serde_json::json!({ "startSeconds": -4.0, "endSeconds": 30.0 }),
    )
    .await;
    assert_eq!(fitted.status, StatusCode::OK, "{}", fitted.text());
    let fitted = fitted.json();
    assert_eq!(fitted["startSeconds"], 0.0);
    assert_eq!(fitted["endSeconds"], 20.0);

    for (payload, why) in [
        (
            serde_json::json!({ "startSeconds": 5.0, "endSeconds": 5.5 }),
            "shorter than a second",
        ),
        (
            serde_json::json!({ "startSeconds": 9.0, "endSeconds": 4.0 }),
            "ends before it starts",
        ),
        (
            serde_json::json!({ "startSeconds": 19.8, "endSeconds": 60.0 }),
            "nothing left after fitting to the book",
        ),
        (
            serde_json::json!({ "id": "not-an-id", "startSeconds": 1.0, "endSeconds": 5.0 }),
            "a malformed id",
        ),
        (
            serde_json::json!({ "startSeconds": 1.0, "endSeconds": 5.0, "title": "x".repeat(201) }),
            "an overlong title",
        ),
    ] {
        let refused = save_clip(&server, &owner, &book, payload).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "accepted: {why}");
    }
    assert_eq!(listed_clips(&server, &owner, &book).await.len(), 1);

    // At edit time only the first track's duration is still known.
    {
        let mut library = server.state.library.write().await;
        let current = library.book_mut(&book).unwrap();
        current.duration_seconds = None;
        current.tracks[1].duration_seconds = None;
    }
    let id = fitted["id"].as_str().unwrap();
    let edited = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/clips/{id}"),
            &owner,
            serde_json::json!({ "startSeconds": 3.0, "endSeconds": 30.0 }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    assert_eq!(edited.json()["endSeconds"], 10.0);
}

#[tokio::test]
async fn clips_are_private_and_follow_book_access() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "clip-reader").await;
    let books = server.get("/api/books", &owner).await.json();
    let books = books.as_array().unwrap();
    let shared = books[0]["id"].as_str().unwrap().to_string();
    let denied = books[1]["id"].as_str().unwrap().to_string();

    let saved = save_clip(
        &server,
        &owner,
        &shared,
        serde_json::json!({ "id": CLIP_ID, "startSeconds": 2.0, "endSeconds": 9.0 }),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    assert!(
        listed_clips(&server, &reader, &shared).await.is_empty(),
        "one listener's clips were shown to another"
    );
    let clip_path = format!("/api/books/{shared}/clips/{CLIP_ID}");
    let edited = server
        .send_json(
            "PUT",
            &clip_path,
            &reader,
            serde_json::json!({ "startSeconds": 0.0, "endSeconds": 3.0 }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::NOT_FOUND, "{}", edited.text());
    server
        .send(
            Request::builder()
                .method("DELETE")
                .uri(&clip_path)
                .header(header::AUTHORIZATION, format!("Bearer {reader}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let kept = listed_clips(&server, &owner, &shared).await;
    assert_eq!(kept.len(), 1, "another listener removed the clip");
    assert_eq!(kept[0]["startSeconds"], 2.0);

    // The reader may have the same id for a clip of their own.
    let own = save_clip(
        &server,
        &reader,
        &shared,
        serde_json::json!({ "id": CLIP_ID, "startSeconds": 5.0, "endSeconds": 7.0 }),
    )
    .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.text());
    assert_eq!(own.json()["startSeconds"], 5.0);

    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let grant = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": [shared] }),
        )
        .await;
    assert_eq!(grant.status, StatusCode::OK, "{}", grant.text());
    let hidden = server
        .get(&format!("/api/books/{denied}/clips"), &reader)
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text());
    let refused = save_clip(
        &server,
        &reader,
        &denied,
        serde_json::json!({ "startSeconds": 1.0, "endSeconds": 5.0 }),
    )
    .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
}

#[tokio::test]
async fn clips_leave_with_their_listener_and_return_with_a_backup() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "clip-keeper").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (book, _) = server.first_book_and_track(&owner).await;
    for token in [&owner, &reader] {
        let saved = save_clip(
            &server,
            token,
            &book,
            serde_json::json!({ "startSeconds": 3.0, "endSeconds": 13.0, "title": "Kept" }),
        )
        .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    }
    let backup = server.get("/api/admin/backup", &owner).await;
    assert_eq!(backup.status, StatusCode::OK, "{}", backup.text());

    let deleted = server
        .send(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/users/{reader_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.text());
    let stored = |server: &TestServer| {
        let database = server.state.database.clone();
        async move {
            database
                .call(|connection| {
                    connection
                        .query_row("SELECT COUNT(*) FROM clips", [], |row| row.get::<_, i64>(0))
                })
                .await
                .unwrap()
        }
    };
    assert_eq!(stored(&server).await, 1, "a deleted listener's clip stayed");

    let restored = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/admin/backup")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(backup.body.clone()))
                .unwrap(),
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    assert_eq!(stored(&server).await, 2, "the backup dropped a clip");
    let clips = listed_clips(&server, &owner, &book).await;
    assert_eq!(clips[0]["title"], "Kept");
}

#[tokio::test]
async fn a_backup_without_clips_keeps_the_format_older_servers_restore() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let backup = server.get("/api/admin/backup", &owner).await.json();
    assert!(
        backup["data"].get("clips").is_none(),
        "servers from before clips reject a backup that names them"
    );

    let restored = server
        .send_json("POST", "/api/admin/backup", &owner, backup)
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
}

#[tokio::test]
async fn a_clip_across_two_tracks_exports_as_one_audio_file() {
    let Some(tools) = faststart::discover_tools(None, None) else {
        eprintln!("skipping: ffmpeg is not installed");
        return;
    };
    let Some(ffprobe) = tools.ffprobe.clone() else {
        eprintln!("skipping: ffprobe is not installed");
        return;
    };
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    {
        let mut library = server.state.library.write().await;
        let item = library.book_mut(&book).unwrap();
        item.title = "A Long Voyage".into();
        item.author = Some("M. Lake".into());
    }
    let saved = save_clip(
        &server,
        &owner,
        &book,
        // Each track is ten seconds, so this takes four from the first and
        // three from the second.
        serde_json::json!({ "id": CLIP_ID, "startSeconds": 6.0, "endSeconds": 13.0 }),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let audio_path = format!("/api/books/{book}/clips/{CLIP_ID}/audio");

    let unavailable = server.get(&audio_path, &owner).await;
    assert_eq!(unavailable.status, StatusCode::NOT_FOUND);
    let listing = server
        .get(&format!("/api/books/{book}/clips"), &owner)
        .await
        .json();
    assert_eq!(listing["canExportAudio"], false);

    server.state.faststart_tools = Some(tools);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();

    let exported = server.get(&audio_path, &owner).await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.text());
    assert_eq!(exported.header(header::CONTENT_TYPE), "audio/mp4");
    assert!(
        exported
            .header(header::CONTENT_DISPOSITION)
            .contains("A Long Voyage - 0m06s.m4a"),
        "an untitled clip should use the book title and timestamp"
    );

    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("clip.m4a");
    std::fs::write(&file, &exported.body).unwrap();
    let probed = std::process::Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:format_tags=title,album,artist",
            "-of",
            "json",
        ])
        .arg(&file)
        .output()
        .expect("ffprobe should run");
    let metadata: serde_json::Value =
        serde_json::from_slice(&probed.stdout).expect("ffprobe should return JSON");
    let tags = &metadata["format"]["tags"];
    assert_eq!(tags["title"], "A Long Voyage at 0m06s");
    assert_eq!(tags["album"], "A Long Voyage");
    assert_eq!(tags["artist"], "M. Lake");
    let duration: f64 = metadata["format"]["duration"]
        .as_str()
        .unwrap()
        .parse()
        .expect("the export is not readable audio");
    assert!(
        (duration - 7.0).abs() < 0.5,
        "expected seven seconds of audio, got {duration}"
    );

    let leftovers = std::fs::read_dir(&server.state.download_temp_dir)
        .unwrap()
        .count();
    assert_eq!(leftovers, 0, "the export left its working file behind");

    let reader = server.add_reader(&owner, "clip-borrower").await;
    let borrowed = server.get(&audio_path, &reader).await;
    assert_eq!(
        borrowed.status,
        StatusCode::NOT_FOUND,
        "{}",
        borrowed.text()
    );
}

#[tokio::test]
async fn existing_sync_maps_are_graded_in_the_background_for_administrators() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let epub = server.library_root.join("book.epub");
    std::fs::write(&epub, alignment::build_test_epub()).unwrap();
    let map_path = server
        .state
        .sync_dir
        .join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}"));
    let write_map = |generated_at: &str| {
        let fragments = [
            (1.0, "Chapter 1"),
            (3.0, "The meadow was quiet."),
            (5.0, "Bees drifted between flowers."),
            (11.0, "Chapter 2"),
        ]
        .map(|(start, text)| {
            serde_json::json!({"startSeconds": start, "endSeconds": start + 1.0, "href": if start < 10.0 { "text/ch1.xhtml" } else { "text/ch2.xhtml" }, "text": text})
        });
        std::fs::create_dir_all(map_path.parent().unwrap()).unwrap();
        std::fs::write(
            &map_path,
            serde_json::to_vec(&serde_json::json!({
                "version": 2, "generator": "echogarden", "generatedAt": generated_at,
                "mappingRevision": alignment::MAPPING_REVISION, "fragments": fragments,
            }))
            .unwrap(),
        )
        .unwrap();
    };
    write_map("100");
    {
        let mut library = server.state.library.write().await;
        let book = &mut library.books[0];
        book.reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
        for (index, track) in book.tracks.iter_mut().enumerate() {
            track.title = format!("Chapter {}", index + 1);
            track.duration_seconds = Some(10.0);
        }
        book.sync_file = Some(SyncFile {
            readalong_export_url: "/export".into(),
            outdated: false,
            file_name: "map.sync.json".into(),
            source: "generated".into(),
            url: "/sync".into(),
            quality: None,
            report_current: false,
        });
        library.reading_paths.insert("epub".into(), epub.clone());
        library.sync_paths.insert(book_id.clone(), map_path.clone());
    }
    let report_uri = format!("/api/books/{book_id}/sync/report");
    assert_eq!(
        server.get(&report_uri, &reader).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server.get(&report_uri, &owner).await.status,
        StatusCode::NOT_FOUND
    );

    sync_report::schedule_backfill(&server.state);
    tokio::time::timeout(Duration::from_secs(10), async {
        while !server.state.library.read().await.books[0]
            .sync_file
            .as_ref()
            .unwrap()
            .report_current
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the backfill grades the map");

    let report = server.get(&report_uri, &owner).await;
    assert_eq!(report.status, StatusCode::OK, "{}", report.text());
    let report = report.json();
    assert_eq!(report["graded"], "estimate");
    assert_eq!(report["grade"], "poor");
    assert_eq!(report["chapters"][0]["label"], "Chapter 1");
    assert_eq!(report["chapters"][0]["grade"], "good");
    assert_eq!(report["chapters"][1]["startSeconds"], 10.0);
    assert_eq!(report["chapters"][1]["grade"], "poor");
    // Readers see the compact grade in the listing, never the chapter detail.
    let book = server
        .get(&format!("/api/books/{book_id}"), &reader)
        .await
        .json();
    assert_eq!(
        book["syncFile"]["quality"],
        serde_json::json!({"grade": "poor", "flagged": 1})
    );
    assert_eq!(
        server.get(&report_uri, &reader).await.status,
        StatusCode::FORBIDDEN
    );

    assert!(report["languageOverride"].is_null());

    // An administrator can tell sync which language the narration is in,
    // see it beside the chapters, and take it back.
    let language_uri = format!("/api/books/{book_id}/sync/language");
    let set_language = |user: &str, language: serde_json::Value| {
        let (server, uri, user) = (&server, language_uri.clone(), user.to_string());
        async move {
            server
                .send_json(
                    "PUT",
                    &uri,
                    &user,
                    serde_json::json!({ "language": language }),
                )
                .await
        }
    };
    assert_eq!(
        set_language(&reader, "en".into()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        set_language(&owner, "English!".into()).await.status,
        StatusCode::BAD_REQUEST
    );
    let saved = set_language(&owner, "en-GB".into()).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    assert_eq!(saved.json()["languageOverride"], "en");
    assert!(saved.json()["previousLanguageOverride"].is_null());
    // Editing the book's details leaves it alone.
    let edited = server
        .send_json(
            "PUT",
            &format!("/api/books/{book_id}/metadata"),
            &owner,
            serde_json::json!({"title": "Renamed", "genres": []}),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    assert_eq!(
        server.get(&report_uri, &owner).await.json()["languageOverride"],
        "en"
    );
    assert_eq!(
        sync_report::language_override(&server.state, &book_id)
            .await
            .as_deref(),
        Some("en")
    );
    let cleared = set_language(&owner, serde_json::Value::Null).await;
    assert_eq!(cleared.status, StatusCode::OK);
    assert!(cleared.json()["languageOverride"].is_null());
    assert_eq!(cleared.json()["previousLanguageOverride"], "en");
    assert!(server.get(&report_uri, &owner).await.json()["languageOverride"].is_null());

    // A failed queue request can restore the setting it replaced, while a
    // later administrator's edit defeats that conditional rollback.
    set_language(&owner, "fr".into()).await;
    let changed = set_language(&owner, "en".into()).await;
    assert_eq!(changed.json()["previousLanguageOverride"], "fr");
    let rollback = server
        .send_json(
            "PUT",
            &language_uri,
            &owner,
            serde_json::json!({ "language": "fr", "expectedLanguage": "en" }),
        )
        .await;
    assert_eq!(rollback.status, StatusCode::OK, "{}", rollback.text());
    assert_eq!(
        server.get(&report_uri, &owner).await.json()["languageOverride"],
        "fr"
    );
    set_language(&owner, "en".into()).await;
    set_language(&owner, "nl".into()).await;
    let stale = server
        .send_json(
            "PUT",
            &language_uri,
            &owner,
            serde_json::json!({ "language": "fr", "expectedLanguage": "en" }),
        )
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert_eq!(
        server.get(&report_uri, &owner).await.json()["languageOverride"],
        "nl"
    );
    set_language(&owner, serde_json::Value::Null).await;

    // A replaced map is not described by the old report.
    let tracks = {
        let library = server.state.library.read().await;
        sync_inputs(&library, &book_id).unwrap().1
    };
    let old_estimate = sync_report::estimate_report(&epub, &tracks, &map_path).unwrap();
    write_map("200");
    assert_eq!(
        server.get(&report_uri, &owner).await.status,
        StatusCode::NOT_FOUND
    );

    // A run that finishes while an estimate is in flight owns its report.
    let mut fresh = sync_report::estimate_report(&epub, &tracks, &map_path).unwrap();
    fresh.graded = sync_report::Graded::Run;
    sync_report::write_report(&server.state.sync_dir, &book_id, &fresh)
        .await
        .unwrap();
    let report_path = server.state.sync_dir.join(format!("{book_id}.report.json"));
    let run_bytes = std::fs::read(&report_path).unwrap();
    for estimate in [
        &old_estimate,
        &sync_report::estimate_report(&epub, &tracks, &map_path).unwrap(),
    ] {
        sync_report::publish_backfill(&server.state, &book_id, &map_path, estimate)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&report_path).unwrap(), run_bytes);
        assert_eq!(
            server.get(&report_uri, &owner).await.json()["graded"],
            "run"
        );
    }

    // Starting a sync after estimation also prevents publication, even when
    // no report exists yet. Once it ends without publishing, backfill can retry.
    std::fs::remove_file(&report_path).unwrap();
    server.state.library.write().await.books[0]
        .sync_file
        .as_mut()
        .unwrap()
        .report_current = false;
    let (job_id, _) =
        create_queued_job(&server.state, SYNC_GENERATE_JOB_KIND, Some(book_id.clone())).await;
    for status in ["queued", "running", "paused"] {
        server
            .state
            .jobs
            .write()
            .await
            .get_mut(&job_id)
            .unwrap()
            .status = status.into();
        sync_report::publish_backfill(&server.state, &book_id, &map_path, &fresh)
            .await
            .unwrap();
        assert!(!report_path.exists());
        assert!(
            !server.state.library.read().await.books[0]
                .sync_file
                .as_ref()
                .unwrap()
                .report_current
        );
    }
    server
        .state
        .jobs
        .write()
        .await
        .get_mut(&job_id)
        .unwrap()
        .status = "completed".into();
    // A new job waits until the final check and report publication finish.
    let library_guard = server.state.library.write().await;
    let mut publication = Box::pin(sync_report::publish_backfill(
        &server.state,
        &book_id,
        &map_path,
        &fresh,
    ));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(std::future::Future::poll(publication.as_mut(), &mut context).is_pending());
    let mut enqueue = Box::pin(create_queued_job(
        &server.state,
        SYNC_GENERATE_JOB_KIND,
        Some(book_id.clone()),
    ));
    assert!(std::future::Future::poll(enqueue.as_mut(), &mut context).is_pending());
    drop(library_guard);
    let (published, _) = tokio::join!(publication, enqueue);
    published.unwrap();
    assert!(report_path.exists());
    assert!(
        server.state.library.read().await.books[0]
            .sync_file
            .as_ref()
            .unwrap()
            .report_current
    );
}

/// One book serving a generated map, with no report saved yet.
struct UngradedMap {
    server: TestServer,
    book_id: String,
    map_path: PathBuf,
    report_path: PathBuf,
}

impl UngradedMap {
    async fn start() -> Self {
        let server = TestServer::start(1).await;
        let owner = server.setup_owner().await;
        let (book_id, _) = server.first_book_and_track(&owner).await;
        let sync_dir = server.state.sync_dir.clone();
        std::fs::create_dir_all(&sync_dir).unwrap();
        let fixture = Self {
            map_path: sync_dir.join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}")),
            report_path: sync_dir.join(format!("{book_id}.report.json")),
            server,
            book_id,
        };
        fixture.write_map("100");
        fixture.publish_scan(&fixture.map_path).await;
        fixture
    }

    fn write_map(&self, generated_at: &str) {
        let map = serde_json::json!({
            "version": 2, "generator": "echogarden", "generatedAt": generated_at,
            "mappingRevision": alignment::MAPPING_REVISION, "fragments": [],
        });
        std::fs::write(&self.map_path, map.to_string()).unwrap();
    }

    /// What a scan leaves behind when it saw a map without a current report.
    async fn publish_scan(&self, map_path: &FsPath) {
        let mut library = self.server.state.library.write().await;
        if library.books[0]
            .sync_file
            .as_ref()
            .is_none_or(|file| file.report_current)
        {
            library.books[0].sync_file = Some(SyncFile {
                readalong_export_url: "/export".into(),
                outdated: false,
                file_name: "map.sync.json".into(),
                source: "generated".into(),
                url: "/sync".into(),
                quality: None,
                report_current: false,
            });
        }
        library
            .sync_paths
            .insert(self.book_id.clone(), map_path.to_path_buf());
        library.sync_scan_generation = library.sync_scan_generation.wrapping_add(1);
    }

    fn report(&self, graded: sync_report::Graded) -> sync_report::SyncReport {
        let map = probe_sync_map(&self.map_path, true).unwrap().identity;
        sync_report::SyncReport::new(map, graded, Vec::new())
    }

    async fn save(&self, report: &sync_report::SyncReport) -> Option<sync_report::SavedGrade> {
        sync_report::save_backfill(&self.server.state, &self.book_id, &self.map_path, report)
            .await
            .unwrap()
    }

    async fn show(&self, saved: &sync_report::SavedGrade) -> bool {
        sync_report::show_saved_grade(&self.server.state, &self.book_id, saved).await
    }

    async fn publish(&self, report: &sync_report::SyncReport) {
        sync_report::publish_backfill(&self.server.state, &self.book_id, &self.map_path, report)
            .await
            .unwrap();
    }

    async fn shows_a_grade(&self) -> bool {
        let library = self.server.state.library.read().await;
        library.books[0].sync_file.as_ref().unwrap().report_current
    }
}

#[tokio::test]
async fn grading_a_map_leaves_the_library_available() {
    let fixture = UngradedMap::start().await;
    let report = fixture.report(sync_report::Graded::Estimate);
    // A request reading the library neither waits for the report nor delays it.
    let request = fixture.server.state.library.read().await;
    let publication = fixture.publish(&report);
    tokio::pin!(publication);
    tokio::time::timeout(Duration::from_secs(10), async {
        while !fixture.report_path.exists() {
            tokio::select! {
                () = &mut publication => panic!("the grade was shown during a request"),
                () = tokio::time::sleep(Duration::from_millis(1)) => {}
            }
        }
    })
    .await
    .expect("the report is written while a request reads the library");
    drop(request);
    publication.await;
    assert!(fixture.shows_a_grade().await);
}

#[tokio::test]
async fn a_scan_during_grading_decides_which_map_the_grade_is_shown_for() {
    for same_map in [true, false] {
        let fixture = UngradedMap::start().await;
        let report = fixture.report(sync_report::Graded::Estimate);
        let mut publication = Box::pin(fixture.publish(&report));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        // The first poll stops where the map is being read.
        assert!(std::future::Future::poll(publication.as_mut(), &mut context).is_pending());
        let served = if same_map {
            fixture.map_path.clone()
        } else {
            fixture.server.library_root.join("other.sync.json")
        };
        tokio::time::timeout(Duration::from_secs(10), fixture.publish_scan(&served))
            .await
            .expect("a scan publishes while a map is read");
        publication.await;
        assert_eq!(fixture.shows_a_grade().await, same_map);
    }
}

#[tokio::test]
async fn a_map_replaced_or_deleted_during_grading_does_not_get_the_old_grade() {
    let fixture = UngradedMap::start().await;
    let report = fixture.report(sync_report::Graded::Estimate);
    let saved = fixture.save(&report).await.unwrap();
    let listing_stamp = fixture.server.state.library.read().await.books.stamp();
    // The new map keeps the old one's path, so only its contents tell them apart.
    fixture.write_map("200");
    fixture.publish_scan(&fixture.map_path).await;
    assert_eq!(
        fixture.server.state.library.read().await.books.stamp(),
        listing_stamp,
        "an ungraded replacement may leave the visible listing exactly the same"
    );
    assert!(!fixture.show(&saved).await);
    assert!(fixture.save(&report).await.is_none());
    fixture.publish(&report).await;
    assert!(!fixture.shows_a_grade().await);
    // The next pass grades the new map and replaces the leftover report.
    fixture
        .publish(&fixture.report(sync_report::Graded::Estimate))
        .await;
    assert!(fixture.shows_a_grade().await);

    let fixture = UngradedMap::start().await;
    let report = fixture.report(sync_report::Graded::Estimate);
    std::fs::remove_file(&fixture.map_path).unwrap();
    fixture.publish(&report).await;
    assert!(!fixture.report_path.exists());
    assert!(!fixture.shows_a_grade().await);
}

#[tokio::test]
async fn a_saved_report_is_never_replaced_by_a_backfill() {
    // Two passes over one map write one report.
    let fixture = UngradedMap::start().await;
    let first = fixture.report(sync_report::Graded::Estimate);
    let second = fixture.report(sync_report::Graded::Run);
    fixture.save(&first).await.unwrap();
    let bytes = std::fs::read(&fixture.report_path).unwrap();
    fixture.publish(&second).await;
    assert_eq!(std::fs::read(&fixture.report_path).unwrap(), bytes);
    assert!(fixture.shows_a_grade().await);

    // A sync that finished first keeps its own grades, before and after the
    // rescan that follows it.
    let fixture = UngradedMap::start().await;
    let estimate = fixture.report(sync_report::Graded::Estimate);
    let run = fixture.report(sync_report::Graded::Run);
    sync_report::publish_report(&fixture.server.state, &fixture.book_id, &run)
        .await
        .unwrap();
    let bytes = std::fs::read(&fixture.report_path).unwrap();
    for _ in 0..2 {
        fixture.publish(&estimate).await;
        assert_eq!(std::fs::read(&fixture.report_path).unwrap(), bytes);
        assert!(fixture.shows_a_grade().await);
        fixture.publish_scan(&fixture.map_path).await;
    }
}

#[tokio::test]
async fn chapter_reruns_need_a_current_generated_map_and_survive_restarts() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let epub = server.state.library_root.join("book.epub");
    std::fs::write(&epub, alignment::build_test_epub()).unwrap();
    let map_path = server
        .state
        .sync_dir
        .join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}"));
    let write_map = |generated_at: &str| {
        std::fs::create_dir_all(map_path.parent().unwrap()).unwrap();
        std::fs::write(
            &map_path,
            serde_json::to_vec(&serde_json::json!({
                "version": 2, "generator": "echogarden", "generatedAt": generated_at,
                "mappingRevision": alignment::MAPPING_REVISION,
                "fragments": [{"startSeconds": 3.0, "endSeconds": 4.0, "href": "x", "text": "The meadow was quiet."}],
            }))
            .unwrap(),
        )
        .unwrap();
    };
    write_map("100");
    {
        let mut library = server.state.library.write().await;
        let book = &mut library.books[0];
        book.reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
        for (index, track) in book.tracks.iter_mut().enumerate() {
            track.title = format!("Chapter {}", index + 1);
            track.duration_seconds = Some(10.0);
        }
        book.sync_file = Some(SyncFile {
            readalong_export_url: "/export".into(),
            outdated: false,
            file_name: "map.sync.json".into(),
            source: "generated".into(),
            url: "/sync".into(),
            quality: None,
            report_current: false,
        });
        library.reading_paths.insert("epub".into(), epub.clone());
        library.sync_paths.insert(book_id.clone(), map_path.clone());
        let (_, tracks) = crate::sync::sync_inputs(&library, &book_id).unwrap();
        let report = sync_report::estimate_report(&epub, &tracks, &map_path).unwrap();
        sync_report::write_report(&server.state.sync_dir, &book_id, &report)
            .await
            .unwrap();
    }
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    // Keep accepted jobs queued rather than running the fixture.
    let _slot = server
        .state
        .update_manager
        .sync_slots
        .acquire()
        .await
        .unwrap();
    let uri = format!("/api/books/{book_id}/sync/generate");
    let rerun = |chapters: serde_json::Value| {
        let server = &server;
        let uri = uri.clone();
        let owner = owner.clone();
        async move {
            server
                .send_json(
                    "POST",
                    &uri,
                    &owner,
                    serde_json::json!({ "chapters": chapters }),
                )
                .await
        }
    };

    let refused = server
        .send_json("POST", &uri, &reader, serde_json::json!({"chapters": [1]}))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(
        rerun(serde_json::json!([])).await.status,
        StatusCode::BAD_REQUEST
    );

    // An update that begins after admission but before rerun planning
    // must not have to wait for a full EPUB copy or enqueue a new job.
    let library = server.state.library.write().await;
    let manager = &server.state.update_manager;
    let interrupt = async {
        while manager.sync_lifecycle.try_write().is_ok() {
            tokio::task::yield_now().await;
        }
        manager.sync_update_pause.send_replace(1);
        drop(library);
    };
    let (interrupted, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(rerun(serde_json::json!([1])), interrupt)
    })
    .await
    .unwrap();
    assert_eq!(interrupted.status, StatusCode::CONFLICT);
    assert!(interrupted.text().contains("server update"));
    manager.sync_update_pause.send_replace(0);

    let created = rerun(serde_json::json!([1, 1])).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let job_id = created.json()["jobId"].as_str().unwrap().to_string();
    let job = server
        .get(&format!("/api/jobs/{job_id}"), &owner)
        .await
        .json();
    assert_eq!(
        job["chapters"],
        serde_json::json!([{"index": 1, "label": "Chapter 2"}])
    );
    // The queued re-run covers the same chapters, but not the whole book.
    assert_eq!(rerun(serde_json::json!([1])).await.json()["jobId"], job_id);
    let whole = server
        .send(
            Request::builder()
                .method("POST")
                .uri(&uri)
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(whole.status, StatusCode::CONFLICT, "{}", whole.text());
    assert_eq!(
        rerun(serde_json::json!([0])).await.status,
        StatusCode::CONFLICT
    );
    // Recovery after a restart re-runs the same chapters.
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert_eq!(
        server.state.jobs.read().await[&job_id].chapters,
        [JobChapter {
            index: 1,
            label: "Chapter 2".into(),
            cause: None
        }]
    );
    server.state.jobs.write().await.clear();

    let conflict = |response: TestResponse, expected: &str| {
        assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text());
        assert!(response.text().contains(expected), "{}", response.text());
    };
    // A report for an earlier map, a changed book, an outdated map, and a
    // map the owner supplied cannot take a single chapter.
    write_map("200");
    conflict(
        rerun(serde_json::json!([1])).await,
        "grades are still being updated",
    );
    write_map("100");
    server.state.library.write().await.books[0].tracks[0].duration_seconds = Some(12.0);
    conflict(
        rerun(serde_json::json!([1])).await,
        sync_report::BOOK_CHANGED,
    );
    server.state.library.write().await.books[0].tracks[0].duration_seconds = Some(10.0);
    let edit_file = async |change: fn(&mut SyncFile)| {
        let mut library = server.state.library.write().await;
        change(library.books[0].sync_file.as_mut().unwrap());
    };
    edit_file(|file| file.outdated = true).await;
    conflict(rerun(serde_json::json!([1])).await, "outdated");
    edit_file(|file| {
        file.outdated = false;
        file.source = "sidecar".into();
    })
    .await;
    conflict(
        rerun(serde_json::json!([1])).await,
        "Only maps OperaLibre generated",
    );
    assert!(server.state.jobs.read().await.is_empty());
}

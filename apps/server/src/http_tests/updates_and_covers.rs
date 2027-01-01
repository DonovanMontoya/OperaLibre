use super::*;

fn start_update_trial(server: &mut TestServer, token: &str) -> std::path::PathBuf {
    let web = server._root.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "<!doctype html><title>app</title>").unwrap();
    server.state.update_trial = Arc::new(UpdateTrial::with_token(Some(token.to_string())));
    server.router = build_router(server.state.clone(), Some(&web), &[]).unwrap();
    web
}

fn commit_request(token: Option<&str>, peer: impl Into<std::net::IpAddr>) -> Request<Body> {
    let mut request = Request::builder()
        .method("POST")
        .uri(super::UPDATE_TRIAL_COMMIT_PATH);
    if let Some(token) = token {
        request = request.header(super::UPDATE_TRIAL_HEADER, token);
    }
    let mut request = request.body(Body::empty()).unwrap();
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((peer, 51234))));
    request
}

async fn send_raw(server: &TestServer, request: Request<Body>) -> StatusCode {
    server
        .router
        .clone()
        .oneshot(request)
        .await
        .unwrap()
        .status()
}

/// Until the updater commits a trial nothing a client sends is acknowledged,
/// sign-in included, while the health check and the web app's files answer.
#[tokio::test]
async fn an_update_trial_refuses_every_dynamic_route_until_committed() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    start_update_trial(&mut server, "trial-token");
    let get = |uri: &str| {
        Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {owner}"))
            .body(Body::empty())
            .unwrap()
    };

    for request in [
        get("/api/books"),
        get("/api/auth/me"),
        get("/abs/api/libraries"),
        get("/api/opds"),
        Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"username":"owner","password":"owner-password-1234"}"#,
            ))
            .unwrap(),
        Request::builder()
            .method("POST")
            .uri("/abs/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"username":"owner","password":"owner-password-1234"}"#,
            ))
            .unwrap(),
    ] {
        let uri = request.uri().to_string();
        let response = server.send(request).await;
        assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE, "{uri}");
        assert!(
            response.headers.contains_key(header::RETRY_AFTER),
            "{uri} must say when to retry"
        );
    }
    assert_eq!(server.send(get("/api/health")).await.status, StatusCode::OK);
    let page = server.send(get("/")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.text().contains("<title>app</title>"));

    // Only the updater, on loopback with the token, can commit.
    assert_eq!(
        send_raw(&server, commit_request(None, [127, 0, 0, 1])).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send_raw(&server, commit_request(Some("guess"), [127, 0, 0, 1])).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send_raw(
            &server,
            commit_request(Some("trial-token"), [192, 168, 1, 20])
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server.send(get("/api/books")).await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );

    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), [127, 0, 0, 1])).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(server.send(get("/api/books")).await.status, StatusCode::OK);
    // A repeated commit, say after a lost response, still succeeds. A server
    // that listens on `::` sees the updater's address in this form.
    let mapped = std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped();
    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), mapped)).await,
        StatusCode::NO_CONTENT
    );
}

/// The commit is recorded on disk, with the trial's token, before any route
/// opens, so an updater whose reply was lost can still learn that it took
/// effect after the trial has gone. Publishing the record is the commit: a
/// failure before it leaves the trial closed with no record, and nothing
/// after it can turn the commit back into a refusal.
#[tokio::test]
async fn an_update_trial_records_its_commit_before_opening() {
    let mut server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    start_update_trial(&mut server, "trial-token");
    let record = server
        .state
        .database_path
        .with_file_name(super::UPDATE_TRIAL_COMMITTED_FILE);
    let books = || {
        Request::builder()
            .uri("/api/books")
            .header(header::AUTHORIZATION, format!("Bearer {owner}"))
            .body(Body::empty())
            .unwrap()
    };

    std::fs::create_dir(&record).unwrap();
    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), [127, 0, 0, 1])).await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        server.send(books()).await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );

    std::fs::remove_dir(&record).unwrap();

    // A record that cannot be prepared is never published.
    let fault = &server.state.update_trial.record_fault;
    fault.store(
        super::RecordFault::BeforePublishing as u8,
        std::sync::atomic::Ordering::SeqCst,
    );
    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), [127, 0, 0, 1])).await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert!(!record.exists(), "a failed commit published its record");
    assert!(!record.with_extension("tmp").exists());
    assert_eq!(
        server.send(books()).await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );

    // Once published the record is the commit: a later failure cannot undo it.
    fault.store(
        super::RecordFault::AfterPublishing as u8,
        std::sync::atomic::Ordering::SeqCst,
    );
    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), [127, 0, 0, 1])).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "trial-token");
    assert_eq!(server.send(books()).await.status, StatusCode::OK);
}

/// Without a trial the commit route does not exist, so an updater can tell
/// a build that predates trials from one that refused it.
#[tokio::test]
async fn the_commit_route_is_absent_outside_an_update_trial() {
    let server = TestServer::start(0).await;
    assert_eq!(
        send_raw(&server, commit_request(Some("anything"), [127, 0, 0, 1])).await,
        StatusCode::NOT_FOUND
    );
}

/// The read-along queue lives outside the snapshot a rollback restores, so a
/// trial leaves it alone and restores it as part of the commit, before any
/// request could persist a queue over it.
#[tokio::test]
async fn an_update_trial_restores_the_read_along_queue_at_commit() {
    let mut server = TestServer::start(0).await;
    let queue = server.state.database_path.with_file_name("sync-jobs.json");
    std::fs::write(&queue, b"not json").unwrap();
    server.state.jobs = Arc::new(RwLock::new(HashMap::new()));
    start_update_trial(&mut server, "trial-token");
    assert!(queue.exists(), "a trial must not touch the queue");

    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), [127, 0, 0, 1])).await,
        StatusCode::NO_CONTENT
    );
    assert!(!queue.exists());
    assert_eq!(
        std::fs::read(queue.with_extension("json.unreadable")).unwrap(),
        b"not json"
    );
}

/// Work that persists outside the snapshot waits for the commit.
#[tokio::test]
async fn deferred_startup_work_waits_for_the_commit() {
    let trial = Arc::new(UpdateTrial::with_token(Some("trial-token".to_string())));
    let waiting = tokio::spawn({
        let trial = trial.clone();
        async move { trial.wait_for_commit().await }
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());

    let mut server = TestServer::start(0).await;
    server.state.update_trial = trial.clone();
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    assert_eq!(
        send_raw(&server, commit_request(Some("trial-token"), [127, 0, 0, 1])).await,
        StatusCode::NO_CONTENT
    );
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("committing releases deferred work")
        .unwrap();
    UpdateTrial::none().wait_for_commit().await;
}

#[tokio::test]
async fn unreadable_sync_queue_is_kept_aside_and_startup_continues() {
    let mut server = TestServer::start(1).await;
    let queue = server.state.database_path.with_file_name("sync-jobs.json");
    std::fs::write(&queue, br#"[{"id":"from-a-newer-version"}]"#).unwrap();
    server.state.jobs = Arc::new(RwLock::new(HashMap::new()));

    crate::sync::restore_queue(&server.state).await.unwrap();

    assert!(server.state.jobs.read().await.is_empty());
    assert!(!queue.exists());
    assert_eq!(
        std::fs::read(queue.with_extension("json.unreadable")).unwrap(),
        br#"[{"id":"from-a-newer-version"}]"#
    );

    // A second unreadable queue is kept beside the first, not over it.
    std::fs::write(&queue, b"not json").unwrap();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert_eq!(
        std::fs::read(queue.with_extension("json.unreadable")).unwrap(),
        br#"[{"id":"from-a-newer-version"}]"#
    );
    assert_eq!(
        std::fs::read(queue.with_extension("json.unreadable.1")).unwrap(),
        b"not json"
    );
}

#[tokio::test]
async fn accepted_sync_queue_is_durable_and_deduplicated_before_work_starts() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let epub = alignment::build_test_epub_with_text(&long_chapter_text(), "<p>Second chapter.</p>");
    server
        .add_companions_to_first_book(&owner, &[("Book 00.epub", epub)])
        .await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    let _slot = server
        .state
        .update_manager
        .sync_slots
        .acquire()
        .await
        .unwrap();
    let queue_path = server.state.database_path.with_file_name("sync-jobs.json");
    fs::create_dir(&queue_path).await.unwrap();
    assert!(
        crate::sync::enqueue_sync_map(server.state.clone(), book_id.clone())
            .await
            .is_err()
    );
    assert!(server.state.jobs.read().await.is_empty());
    fs::remove_dir(&queue_path).await.unwrap();
    let Json(first) = crate::sync::enqueue_sync_map(server.state.clone(), book_id.clone())
        .await
        .unwrap();
    let Json(second) = crate::sync::enqueue_sync_map(server.state.clone(), book_id)
        .await
        .unwrap();
    assert_eq!(first.job_id, second.job_id);
    let bytes = fs::read(server.state.database_path.with_file_name("sync-jobs.json"))
        .await
        .unwrap();
    let entries: Vec<JobStatus> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, first.job_id);
    assert_eq!(entries[0].status, "queued");
}

#[tokio::test]
async fn nightly_sync_limits_batches_and_includes_outdated_maps() {
    let mut server = TestServer::start(4).await;
    let owner = server.setup_owner().await;
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    {
        let mut library = server.state.library.write().await;
        for book in &mut library.books {
            book.reading_file = Some(ReadingFile {
                id: "epub".into(),
                file_name: "book.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: "/readalong".into(),
            });
            book.sync_file = Some(SyncFile {
                readalong_export_url: "/export".into(),
                outdated: true,
                file_name: "map.json".into(),
                source: "generated".into(),
                url: "/sync".into(),
                quality: None,
                report_current: false,
            });
        }
        library
            .reading_paths
            .insert("epub".into(), server._root.path().join("book.epub"));
    }
    let _slot = server
        .state
        .update_manager
        .sync_slots
        .acquire()
        .await
        .unwrap();
    let path = server.state.database_path.with_file_name("sync-sweep.json");
    write_json_atomic(&path, &serde_json::json!({
        "enabled": true, "booksPerNight": 2, "localTime": "01:00", "timeZone": "UTC", "nextRunAt": unix_now_millis(),
    })).await.unwrap();
    sync_schedule::tick(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await.len(), 2);
    let persisted: Vec<JobStatus> = serde_json::from_slice(
        &fs::read(server.state.database_path.with_file_name("sync-jobs.json"))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(persisted.len(), 2);
    let status = server.get("/api/sync-sweep", &owner).await.json();
    assert_eq!(status["pendingCount"], 4);
    assert_eq!(status["lastQueued"], 2);
    assert_eq!(status["booksPerNight"], 2);
    sync_schedule::tick(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await.len(), 2);
}

#[tokio::test]
async fn full_sync_accepts_a_durable_batch_or_none_when_storage_fails() {
    let mut server = TestServer::start(4).await;
    let owner = server.setup_owner().await;
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    {
        let mut library = server.state.library.write().await;
        for book in &mut library.books {
            book.reading_file = Some(ReadingFile {
                id: "epub".into(),
                file_name: "book.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: "/readalong".into(),
            });
        }
        library
            .reading_paths
            .insert("epub".into(), server._root.path().join("book.epub"));
    }
    let _slot = server
        .state
        .update_manager
        .sync_slots
        .acquire()
        .await
        .unwrap();
    let path = server.state.database_path.with_file_name("sync-jobs.json");
    fs::create_dir(&path).await.unwrap();
    let failed = server
        .send_json("POST", "/api/sync-sweep/run", &owner, serde_json::json!({}))
        .await;
    assert_eq!(failed.status, StatusCode::OK);
    assert_eq!(failed.json()["queued"], 0);
    assert!(failed.json()["error"].is_string());
    assert!(server.state.jobs.read().await.is_empty());
    fs::remove_dir(&path).await.unwrap();

    let accepted = server
        .send_json("POST", "/api/sync-sweep/run", &owner, serde_json::json!({}))
        .await;
    assert_eq!(accepted.status, StatusCode::OK);
    assert_eq!(accepted.json()["queued"], 4);
    let persisted: Vec<JobStatus> =
        serde_json::from_slice(&fs::read(&path).await.unwrap()).unwrap();
    let jobs = server.state.jobs.read().await;
    assert_eq!(persisted.len(), 4);
    assert_eq!(jobs.len(), 4);
    for job in persisted {
        assert_eq!(job.status, "queued");
        assert_eq!(jobs[&job.id].target_id, job.target_id);
    }
}

#[tokio::test]
async fn update_before_batch_dispatch_preserves_every_accepted_job() {
    let mut server = TestServer::start(3).await;
    let cli = server._root.path().join("sync-cli");
    fs::write(&cli, "fixture").await.unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    let book_ids = server
        .state
        .library
        .read()
        .await
        .books
        .iter()
        .map(|book| book.id.clone())
        .collect();
    assert_eq!(
        crate::sync::enqueue_sync_batch(server.state.clone(), book_ids)
            .await
            .unwrap(),
        (3, 0)
    );
    // This current-thread test signals the pause before the detached dispatcher
    // gets a turn. The pause must wait for that dispatcher to release its guard.
    let pause = tokio::time::timeout(
        Duration::from_secs(5),
        crate::sync::pause_for_update(&server.state),
    )
    .await
    .unwrap()
    .unwrap();
    let accepted = server.state.jobs.read().await.clone();
    assert_eq!(accepted.len(), 3);
    for job in accepted.values() {
        assert_eq!(job.status, "queued");
        assert!(job.resume_pending);
        assert!(job.error.is_none());
    }
    pause.keep();
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    let recovered = server.state.jobs.read().await;
    assert_eq!(recovered.len(), accepted.len());
    for (id, original) in accepted {
        assert_eq!(recovered[&id].target_id, original.target_id);
        assert_eq!(recovered[&id].status, "queued");
        assert!(recovered[&id].resume_pending);
    }
}

#[tokio::test]
async fn recovered_sync_starts_work_once_under_its_original_id() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    {
        let mut library = server.state.library.write().await;
        library.books[0].reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
        // An unreadable EPUB makes the resumed worker finish deterministically
        // without executing an external aligner or downloading models.
        library
            .reading_paths
            .insert("epub".into(), server._root.path().join("missing.epub"));
    }
    let (id, _) = create_queued_job(&server.state, "sync-generate", Some(book_id.clone())).await;
    update_job_running(&server.state, &id).await;
    crate::sync::save_queue(&server.state, &*server.state.jobs.read().await)
        .await
        .unwrap();
    server.state.jobs = Arc::new(RwLock::new(HashMap::new()));
    crate::sync::restore_queue(&server.state).await.unwrap();
    let slot = server
        .state
        .update_manager
        .sync_slots
        .acquire()
        .await
        .unwrap();
    crate::sync::resume_queue(&server.state).await;
    crate::sync::resume_queue(&server.state).await;
    let Json(duplicate) = crate::sync::enqueue_sync_map(server.state.clone(), book_id)
        .await
        .unwrap();
    assert_eq!(duplicate.job_id, id);
    assert_eq!(server.state.jobs.read().await.len(), 1);
    assert!(!server.state.jobs.read().await[&id].resume_pending);
    drop(slot);
    assert!(!await_job_outcome_within(&server.state, &id, Duration::from_secs(5)).await);
    let jobs = server.state.jobs.read().await;
    assert_eq!(jobs[&id].status, "failed");
    assert!(jobs[&id].running_at.is_some());
    assert!(
        jobs[&id]
            .output
            .contains("Starting readalong sync generation")
    );
}

pub(super) fn cover_fixture(color: [u8; 3]) -> Vec<u8> {
    let mut bytes = io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 40, image::Rgb(color)))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn cover_multipart(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut body = format!("--cover-test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n").into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(b"\r\n--cover-test--\r\n");
    body
}

impl TestServer {
    pub(super) async fn upload_cover(
        &self,
        id: &str,
        token: &str,
        name: &str,
        bytes: &[u8],
    ) -> TestResponse {
        self.send(
            Request::builder()
                .method("POST")
                .uri(format!("/api/books/{id}/cover"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(
                    header::CONTENT_TYPE,
                    "multipart/form-data; boundary=cover-test",
                )
                .body(Body::from(cover_multipart(name, bytes)))
                .unwrap(),
        )
        .await
    }
}

#[tokio::test]
async fn cover_upload_persists_rescans_restarts_metadata_edits_and_restores_original() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, track) = server.first_book_and_track(&owner).await;
    let audio_path = server.state.library.read().await.track_paths[&track].clone();
    let audio_before = std::fs::read(&audio_path).unwrap();
    let upload = server
        .upload_cover(
            &id,
            &owner,
            "../../outside.html",
            &cover_fixture([100, 20, 30]),
        )
        .await;
    assert_eq!(upload.status, StatusCode::OK, "{}", upload.text());
    assert_eq!(upload.json()["hasCoverOverride"], true);
    assert_eq!(upload.json()["coverArtContentType"], "image/png");
    let url = upload.json()["coverArtUrl"].as_str().unwrap().to_string();
    assert!(url.contains("?v="));
    let cover = server.get(&url, &owner).await;
    assert_eq!(cover.status, StatusCode::OK);
    assert_eq!(cover.headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(cover.headers["x-content-type-options"], "nosniff");
    let etag = cover.headers[header::ETAG].clone();
    assert!(image::load_from_memory(&cover.body).is_ok());
    let conditional = server
        .send(
            Request::builder()
                .uri(&url)
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(conditional.status, StatusCode::NOT_MODIFIED);
    let saved = server
        .send_json(
            "PUT",
            &format!("/api/books/{id}/metadata"),
            &owner,
            serde_json::json!({"title":"Edited title","genres":[]}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    rescan_library(&server.state).await.unwrap();
    assert_eq!(
        server.get(&format!("/api/books/{id}"), &owner).await.json()["coverArtUrl"],
        url
    );
    assert_eq!(
        server.get(&format!("/api/books/{id}"), &owner).await.json()["companions"],
        serde_json::json!([])
    );
    // Reopen the durable metadata store and rebuild the catalogue as startup does.
    let connection = db::open(&server.state.database_path).unwrap();
    let metadata = read_document_store(&connection, METADATA_OVERRIDES_DOCUMENT).unwrap();
    server.state.metadata_overrides = Arc::new(MetadataOverrides::new(
        server.state.database.clone(),
        StoreShape::Document(METADATA_OVERRIDES_DOCUMENT),
        metadata,
    ));
    *server.state.library.write().await = LibraryState::default();
    rescan_library(&server.state).await.unwrap();
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    assert_eq!(
        server.get(&format!("/api/books/{id}"), &owner).await.json()["coverArtUrl"],
        url
    );
    let replacement = server
        .upload_cover(&id, &owner, "next.png", &cover_fixture([0, 200, 30]))
        .await;
    assert_eq!(replacement.status, StatusCode::OK);
    assert_ne!(replacement.json()["coverArtUrl"], url);
    let stale = server
        .send(
            Request::builder()
                .uri(&url)
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(stale.status, StatusCode::OK);
    assert_ne!(stale.body, cover.body);
    assert_eq!(std::fs::read(&audio_path).unwrap(), audio_before);
    let folder = audio_path.parent().unwrap();
    let managed_count = || {
        std::fs::read_dir(folder)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".operalibre-cover-")
            })
            .count()
    };
    assert_eq!(managed_count(), 1);
    let removed = server
        .send_json(
            "DELETE",
            &format!("/api/books/{id}/cover"),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text());
    assert_eq!(removed.json()["hasCoverOverride"], false);
    assert!(removed.json()["coverArtUrl"].is_null());
    assert_eq!(managed_count(), 0);
    assert_eq!(server.get(&url, &owner).await.status, StatusCode::NOT_FOUND);
    rescan_library(&server.state).await.unwrap();
    assert!(server.get(&format!("/api/books/{id}"), &owner).await.json()["coverArtUrl"].is_null());
}

#[tokio::test]
async fn cover_responses_only_send_the_adopted_revision() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let upload = server
        .upload_cover(&id, &owner, "cover.png", &cover_fixture([10, 20, 30]))
        .await;
    assert_eq!(upload.status, StatusCode::OK);
    let url = upload.json()["coverArtUrl"].as_str().unwrap().to_owned();
    let path = server.state.library.read().await.cover_art[&id]
        .path
        .clone();
    let original = std::fs::read(&path).unwrap();
    assert_eq!(server.get(&url, &owner).await.body, original);

    // Both a regular replacement of identical size and a truncated file
    // must fail, including the original served when resizing fails.
    let mut changed = original.clone();
    changed[0] ^= 1;
    for replacement in [&changed[..], &changed[..1]] {
        std::fs::write(&path, replacement).unwrap();
        for suffix in ["", "&size=display", "&width=300"] {
            let response = server.get(&format!("{url}{suffix}"), &owner).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{suffix}");
        }
    }
    #[cfg(unix)]
    {
        // Even identical bytes must be opened under the approved roots.
        let copy = server.state.database_path.with_file_name("duplicate.png");
        std::fs::write(&copy, &original).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&copy, &path).unwrap();
        for suffix in ["", "&size=display"] {
            let response = server.get(&format!("{url}{suffix}"), &owner).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND);
        }
        std::fs::remove_file(&path).unwrap();
    }
    std::fs::write(&path, &original).unwrap();
    assert_eq!(server.get(&url, &owner).await.body, original);
    let display = server.get(&format!("{url}&size=display"), &owner).await;
    assert_eq!(display.status, StatusCode::OK);
    assert_eq!(display.header(header::CONTENT_TYPE), "image/jpeg");
}

/// Reopening the app must show covers from the device's cache without waiting
/// on the server. A URL under the current revision may be kept; anything else
/// is revalidated, so a replaced cover never sticks.
#[tokio::test]
async fn only_current_cover_revisions_are_cacheable_without_revalidation() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let upload = server
        .upload_cover(&id, &owner, "first.png", &cover_fixture([10, 20, 30]))
        .await;
    assert_eq!(upload.status, StatusCode::OK, "{}", upload.text());
    let url = upload.json()["coverArtUrl"].as_str().unwrap().to_string();
    let immutable = VERSIONED_COVER_CACHE_CONTROL;

    let versioned = server.get(&url, &owner).await;
    assert_eq!(versioned.status, StatusCode::OK);
    assert_eq!(versioned.header(header::CACHE_CONTROL), immutable);
    // The media token rides beside the revision on app image requests.
    let with_token = server.get(&format!("{url}&token=ignored"), &owner).await;
    assert_eq!(with_token.header(header::CACHE_CONTROL), immutable);
    let revalidated = server
        .send(
            Request::builder()
                .uri(&url)
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, versioned.header(header::ETAG))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(revalidated.status, StatusCode::NOT_MODIFIED);
    assert_eq!(revalidated.header(header::CACHE_CONTROL), immutable);

    let display_url = format!("{url}&size=display");
    let display = server.get(&display_url, &owner).await;
    assert_eq!(display.status, StatusCode::OK);
    assert_eq!(display.header(header::CONTENT_TYPE), "image/jpeg");
    assert_eq!(display.header(header::CACHE_CONTROL), immutable);
    assert_ne!(display.header(header::ETAG), versioned.header(header::ETAG));
    assert!(image::load_from_memory(&display.body).is_ok());
    let display_revalidated = server
        .send(
            Request::builder()
                .uri(&display_url)
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, display.header(header::ETAG))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(display_revalidated.status, StatusCode::NOT_MODIFIED);

    let thumb_url = format!("{url}&size=thumb");
    let thumb = server.get(&thumb_url, &owner).await;
    assert_eq!(thumb.status, StatusCode::OK);
    assert_eq!(thumb.header(header::CONTENT_TYPE), "image/jpeg");
    assert_eq!(thumb.header(header::CACHE_CONTROL), immutable);
    assert_ne!(thumb.header(header::ETAG), display.header(header::ETAG));
    assert_ne!(thumb.header(header::ETAG), versioned.header(header::ETAG));
    let thumb_decoded = image::load_from_memory(&thumb.body).unwrap();
    assert!(thumb_decoded.width() <= 360 && thumb_decoded.height() <= 360);
    let thumb_revalidated = server
        .send(
            Request::builder()
                .uri(&thumb_url)
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, thumb.header(header::ETAG))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(thumb_revalidated.status, StatusCode::NOT_MODIFIED);
    assert_eq!(thumb_revalidated.header(header::CACHE_CONTROL), immutable);
    // The app asks for `size=thumb&size=display` so older servers, which only
    // know `size=display`, still resize; this server takes the first size.
    let thumb_with_fallback = server
        .get(&format!("{url}&size=thumb&size=display"), &owner)
        .await;
    assert_eq!(thumb_with_fallback.status, StatusCode::OK);
    assert_eq!(
        thumb_with_fallback.header(header::ETAG),
        thumb.header(header::ETAG)
    );

    // ABS-style width queries map small widths to the thumbnail variant and
    // larger widths to the display variant.
    let abs_small = server.get(&format!("{url}&width=300"), &owner).await;
    assert_eq!(abs_small.status, StatusCode::OK);
    assert_eq!(abs_small.header(header::ETAG), thumb.header(header::ETAG));
    let abs_large = server.get(&format!("{url}&width=800"), &owner).await;
    assert_eq!(abs_large.status, StatusCode::OK);
    assert_eq!(abs_large.header(header::ETAG), display.header(header::ETAG));

    assert_eq!(server.get(&url, &owner).await.body, versioned.body);

    let unversioned = format!("/api/books/{id}/cover");
    for path in [
        unversioned.clone(),
        format!("{unversioned}?v="),
        format!("{unversioned}?v=other"),
        format!("{unversioned}?token=x"),
    ] {
        let response = server.get(&path, &owner).await;
        assert_eq!(response.status, StatusCode::OK, "{path}");
        assert_eq!(
            response.header(header::CACHE_CONTROL),
            COVER_CACHE_CONTROL,
            "{path}"
        );
    }

    let replacement = server
        .upload_cover(&id, &owner, "next.png", &cover_fixture([0, 200, 30]))
        .await;
    assert_eq!(replacement.status, StatusCode::OK);
    let stale = server.get(&url, &owner).await;
    assert_eq!(stale.status, StatusCode::OK);
    assert_eq!(stale.header(header::CACHE_CONTROL), COVER_CACHE_CONTROL);
    let current = replacement.json()["coverArtUrl"]
        .as_str()
        .unwrap()
        .to_string();
    let replaced_display = server.get(&format!("{current}&size=display"), &owner).await;
    assert_eq!(replaced_display.status, StatusCode::OK);
    assert_ne!(
        replaced_display.header(header::ETAG),
        display.header(header::ETAG)
    );
    assert_eq!(
        server
            .get(&current, &owner)
            .await
            .header(header::CACHE_CONTROL),
        immutable
    );
}

#[tokio::test]
async fn libation_cover_art_prefers_thumbnail_when_requested_and_revalidates() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let libation_dir = server._root.path().join("libation-files");
    let images_dir = libation_dir.join("Images");
    fs::create_dir_all(&images_dir).await.unwrap();
    let native_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let thumb_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 42, 43];
    fs::write(images_dir.join("pic123Native.jpg"), &native_bytes)
        .await
        .unwrap();
    fs::write(images_dir.join("pic123_300x300.jpg"), &thumb_bytes)
        .await
        .unwrap();
    server.state.libation_config.libation_files_dir = Some(libation_dir);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();

    let default_cover = server.get("/api/libation/covers/pic123", &owner).await;
    assert_eq!(default_cover.status, StatusCode::OK);
    assert_eq!(default_cover.body, native_bytes);

    let thumb_cover = server
        .get("/api/libation/covers/pic123?size=thumb", &owner)
        .await;
    assert_eq!(thumb_cover.status, StatusCode::OK);
    assert_eq!(thumb_cover.header(header::CONTENT_TYPE), "image/jpeg");
    assert_eq!(thumb_cover.body, thumb_bytes);
    let etag = thumb_cover.header(header::ETAG).to_string();
    assert!(!etag.is_empty());

    let revalidated = server
        .send(
            Request::builder()
                .uri("/api/libation/covers/pic123?size=thumb")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(revalidated.status, StatusCode::NOT_MODIFIED);
    assert!(revalidated.body.is_empty());

    let thumb_with_fallback = server
        .get(
            "/api/libation/covers/pic123?size=thumb&size=display",
            &owner,
        )
        .await;
    assert_eq!(thumb_with_fallback.status, StatusCode::OK);
    assert_eq!(thumb_with_fallback.body, thumb_bytes);
}

#[tokio::test]
async fn cover_upload_enforces_auth_csrf_access_and_size_limits() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "cover-reader").await;
    let (id, _) = server.first_book_and_track(&owner).await;
    for (token, status) in [
        ("", StatusCode::UNAUTHORIZED),
        (&reader, StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            server
                .upload_cover(&id, token, "cover.png", &cover_fixture([1, 2, 3]))
                .await
                .status,
            status
        );
        assert_eq!(
            server
                .send_json(
                    "DELETE",
                    &format!("/api/books/{id}/cover"),
                    token,
                    serde_json::json!({})
                )
                .await
                .status,
            status
        );
    }
    assert_eq!(
        server
            .upload_cover("missing", &owner, "cover.png", &cover_fixture([1, 2, 3]))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let cross_site = server
        .send(
            Request::builder()
                .method("POST")
                .uri(format!("/api/books/{id}/cover"))
                .header(header::COOKIE, format!("operalibre_session={owner}"))
                .header(header::ORIGIN, "https://attacker.example")
                .header(
                    header::CONTENT_TYPE,
                    "multipart/form-data; boundary=cover-test",
                )
                .body(Body::from(cover_multipart(
                    "cover.png",
                    &cover_fixture([1, 2, 3]),
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(cross_site.status, StatusCode::FORBIDDEN);
    assert_eq!(
        server
            .upload_cover(
                &id,
                &owner,
                "huge.png",
                &vec![0; MAX_COVER_UPLOAD_BYTES + 1]
            )
            .await
            .status,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    server.state.max_upload_bytes = Some(10);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    assert_eq!(
        server
            .upload_cover(&id, &owner, "cover.png", &cover_fixture([1, 2, 3]))
            .await
            .status,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    server.state.max_upload_bytes = None;
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    assert_eq!(
        server
            .upload_cover(&id, &owner, "cover.png", &cover_fixture([1, 2, 3]))
            .await
            .status,
        StatusCode::OK
    );
    let user_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let restricted = server
        .send_json(
            "PUT",
            &format!("/api/users/{user_id}/book-access"),
            &owner,
            serde_json::json!({"allowedBookIds":[]}),
        )
        .await;
    assert_eq!(restricted.status, StatusCode::OK, "{}", restricted.text());
    assert_eq!(
        server
            .get(&format!("/api/books/{id}/cover"), &reader)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .get(&format!("/abs/api/items/{id}/cover"), &reader)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn invalid_cover_uploads_never_change_saved_art() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let initial = server
        .upload_cover(&id, &owner, "cover.png", &cover_fixture([1, 2, 3]))
        .await
        .json();
    for invalid in [
        b"<svg><script>alert(1)</script></svg>".as_slice(),
        b"<html>bad</html>",
        b"",
        b"\x89PNG\r\n\x1a\n",
    ] {
        let response = server.upload_cover(&id, &owner, "cover.png", invalid).await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{}",
            response.text()
        );
    }
    let body = cover_multipart("cover.png", &cover_fixture([2, 3, 4]));
    for invalid in [
        body[..body.len() - 20].to_vec(),
        [body[..body.len() - 16].to_vec(), body.clone()].concat(),
    ] {
        let response = server
            .send(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/books/{id}/cover"))
                    .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                    .header(
                        header::CONTENT_TYPE,
                        "multipart/form-data; boundary=cover-test",
                    )
                    .body(Body::from(invalid))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{}",
            response.text()
        );
    }
    assert_eq!(
        server.get(&format!("/api/books/{id}"), &owner).await.json()["coverArtUrl"],
        initial["coverArtUrl"]
    );
}

#[tokio::test]
async fn uploaded_cover_restores_real_embedded_art_and_leaves_audio_intact() {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture};
    use lofty::tag::{TagExt, TagType};
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (_, track) = server.first_book_and_track(&owner).await;
    let audio = server.state.library.read().await.track_paths[&track].clone();
    let embedded = cover_fixture([180, 60, 10]);
    let mut tag = Tag::new(TagType::Id3v2);
    tag.push_picture(
        Picture::unchecked(embedded.clone())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(&audio, WriteOptions::default()).unwrap();
    rescan_library(&server.state).await.unwrap();
    let (id, _) = server.first_book_and_track(&owner).await;
    let before = server.get(&format!("/api/books/{id}"), &owner).await.json();
    assert!(before["coverArtUrl"].is_string(), "{before}");
    let bytes = std::fs::read(&audio).unwrap();
    let upload = server
        .upload_cover(&id, &owner, "new.webp", &cover_fixture([2, 200, 4]))
        .await;
    assert_eq!(upload.status, StatusCode::OK);
    rescan_library(&server.state).await.unwrap();
    let restored = server
        .send_json(
            "DELETE",
            &format!("/api/books/{id}/cover"),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK);
    assert_eq!(restored.json()["coverArtUrl"], before["coverArtUrl"]);
    let restored_art = server
        .get(before["coverArtUrl"].as_str().unwrap(), &owner)
        .await
        .body;
    assert_eq!(
        image::load_from_memory(&restored_art).unwrap().to_rgba8(),
        image::load_from_memory(&embedded).unwrap().to_rgba8()
    );
    assert_eq!(std::fs::read(audio).unwrap(), bytes);
}

#[tokio::test]
async fn remembered_covers_follow_the_art_and_repair_the_stored_copies() {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture};
    use lofty::tag::{TagExt, TagType};
    let set_art = |audio: &FsPath, picture: Vec<u8>| {
        let mut tag = Tag::new(TagType::Id3v2);
        tag.push_picture(
            Picture::unchecked(picture)
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
        tag.save_to_path(audio, WriteOptions::default()).unwrap();
    };
    let etag = |picture: &[u8]| bytes_etag(&normalize_cover(picture).unwrap());
    let server = TestServer::start(2).await;
    let state = &server.state;
    let library = state.library.read().await.clone();
    let files = library
        .books
        .iter()
        .map(|book| library.track_paths[&book.tracks[0].id].clone())
        .collect::<Vec<_>>();
    let scanned = async |restart: bool| {
        if restart {
            *state.library.write().await = LibraryState::default();
        }
        rescan_library(state).await.unwrap();
        let library = state.library.read().await;
        files
            .iter()
            .map(|file| {
                let book = library
                    .books
                    .iter()
                    .find(|book| library.track_paths[&book.tracks[0].id] == *file)
                    .unwrap();
                library.cover_art[&book.id].clone()
            })
            .collect::<Vec<_>>()
    };

    // Two books sharing one picture each keep their own copy of it.
    let (shared, other) = (cover_fixture([180, 60, 10]), cover_fixture([2, 200, 4]));
    for file in &files {
        set_art(file, shared.clone());
    }
    let first = scanned(false).await;
    assert_ne!(first[0].path, first[1].path);
    for cover in &first {
        assert_eq!(cover.etag, etag(&shared));
    }

    // The next scan uses what was saved, proven by a planted answer. The
    // stored copy disagrees with it, so the real cover is still published and
    // the wrong entry is dropped rather than trusted again.
    let cache = state.covers_dir.join("normalized.json");
    let saved = std::fs::read_to_string(&cache).unwrap();
    let digest = etag(&shared).trim_matches('"').to_string();
    assert!(saved.contains(&digest));
    std::fs::write(&cache, saved.replace(&digest, &"0".repeat(40))).unwrap();
    assert_eq!(scanned(true).await[0].etag, etag(&shared));
    assert!(
        !std::fs::read_to_string(&cache)
            .unwrap()
            .contains(&"0".repeat(40))
    );
    assert_eq!(scanned(true).await[0].etag, etag(&shared));
    assert_eq!(std::fs::read_to_string(&cache).unwrap(), saved);

    // Missing and damaged copies come back from the audio file.
    std::fs::remove_file(&first[0].path).unwrap();
    let mut damaged = std::fs::read(&first[1].path).unwrap();
    damaged[40] ^= 0xff;
    std::fs::write(&first[1].path, damaged).unwrap();
    for cover in scanned(true).await {
        assert_eq!(
            bytes_etag(&std::fs::read(&cover.path).unwrap()),
            etag(&shared)
        );
    }

    // Art changed inside one file changes that book only, and a broken cache
    // never stops a scan.
    set_art(&files[0], other.clone());
    std::fs::write(&cache, "{ broken").unwrap();
    let after = scanned(false).await;
    assert_eq!(after[0].etag, etag(&other));
    assert_eq!(after[1].etag, etag(&shared));
    assert_eq!(
        bytes_etag(&std::fs::read(&after[0].path).unwrap()),
        etag(&other)
    );
}

#[tokio::test]
async fn sync_queue_controls_are_durable_and_reject_running_jobs() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let (first, _) = create_queued_job(&server.state, "sync-generate", Some("first".into())).await;
    let (second, _) =
        create_queued_job(&server.state, "sync-generate", Some("second".into())).await;
    let (third, _) = create_queued_job(&server.state, "sync-generate", Some("third".into())).await;
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{third}"),
            &owner,
            serde_json::json!({"action":"up"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()["queuePosition"], 1);
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{first}"),
            &owner,
            serde_json::json!({"action":"down"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json()["queuePosition"], 1);
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{second}"),
            &owner,
            serde_json::json!({"action":"pause"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json()["status"], "paused");
    let (_, created) =
        create_queued_job(&server.state, "sync-generate", Some("second".into())).await;
    assert!(!created, "paused books must not be duplicated");
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await[&second].status, "paused");
    assert!(!server.state.jobs.read().await[&second].resume_pending);
    // Claiming a slot uses the saved order, not spawn order or creation time.
    let slot = crate::sync::claim_sync_slot(&server.state, &third)
        .await
        .unwrap();
    assert_eq!(server.state.jobs.read().await[&third].status, "running");
    let response = server
        .send_json(
            "DELETE",
            &format!("/api/sync-jobs/{third}"),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{third}"),
            &owner,
            serde_json::json!({"action":"up"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{third}"),
            &owner,
            serde_json::json!({"action":"pause"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json()["status"], "running");
    assert_eq!(response.json()["pauseRequested"], true);
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{second}"),
            &owner,
            serde_json::json!({"action":"resume"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json()["status"], "queued");
    assert!(!response.json()["pauseRequested"].as_bool().unwrap());
    // Simulate a restart while the running book is waiting to pause.
    drop(slot);
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await[&third].status, "paused");
    let response = server
        .send_json(
            "DELETE",
            &format!("/api/sync-jobs/{first}"),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert!(!server.state.jobs.read().await.contains_key(&first));
}

#[tokio::test]
async fn sync_results_replace_older_results_only_when_a_new_sync_finishes() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let (failed, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    update_job_finished(
        &server.state,
        &failed,
        "failed",
        None,
        Some("worker crashed".into()),
    )
    .await;
    let (other, _) = create_queued_job(&server.state, "sync-generate", Some("other".into())).await;
    update_job_finished(
        &server.state,
        &other,
        "failed",
        None,
        Some("other failure".into()),
    )
    .await;
    let unrelated = create_job(&server.state, "library-scan").await;
    server
        .state
        .jobs
        .write()
        .await
        .get_mut(&unrelated)
        .unwrap()
        .target_id = Some("book".into());
    update_job_finished(&server.state, &unrelated, "completed", Some(0), None).await;
    let (retry, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    update_job_running(&server.state, &retry).await;
    assert!(
        server.state.jobs.read().await.contains_key(&failed),
        "keep the error while a retry runs"
    );
    // Chapter re-runs obey the same rule as whole-book syncs.
    server
        .state
        .jobs
        .write()
        .await
        .get_mut(&retry)
        .unwrap()
        .chapters = vec![JobChapter {
        index: 1,
        label: "Chapter 2".into(),
        cause: None,
    }];
    update_job_finished(&server.state, &retry, "completed", Some(0), None).await;
    let jobs = server
        .get("/api/jobs?kind=sync-generate", &owner)
        .await
        .json();
    assert_eq!(jobs.as_array().unwrap().len(), 2);
    assert!(!server.state.jobs.read().await.contains_key(&failed));
    assert!(server.state.jobs.read().await.contains_key(&unrelated));
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert!(!server.state.jobs.read().await.contains_key(&failed));
    assert_eq!(server.state.jobs.read().await[&retry].status, "completed");
    assert!(server.state.jobs.read().await.contains_key(&other));
    // A fresh failure replaces the previous result, rather than piling up.
    let (new_failure, _) =
        create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    update_job_finished(
        &server.state,
        &new_failure,
        "failed",
        None,
        Some("new failure".into()),
    )
    .await;
    assert!(!server.state.jobs.read().await.contains_key(&retry));
    assert_eq!(
        server.state.jobs.read().await[&new_failure]
            .error
            .as_deref(),
        Some("new failure")
    );
}

#[tokio::test]
async fn legacy_sync_history_is_consolidated_without_losing_active_jobs() {
    let server = TestServer::start(0).await;
    let (old, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    // Seed a pre-upgrade snapshot, without invoking completion's cleanup.
    server
        .state
        .jobs
        .write()
        .await
        .get_mut(&old)
        .unwrap()
        .status = "failed".into();
    let (recent, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    server
        .state
        .jobs
        .write()
        .await
        .get_mut(&recent)
        .unwrap()
        .status = "completed".into();
    let (active, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    let (paused, _) =
        create_queued_job(&server.state, "sync-generate", Some("paused-book".into())).await;
    server
        .state
        .jobs
        .write()
        .await
        .get_mut(&paused)
        .unwrap()
        .status = "paused".into();
    crate::sync::save_queue(&server.state, &*server.state.jobs.read().await)
        .await
        .unwrap();
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    let jobs = server.state.jobs.read().await;
    assert!(!jobs.contains_key(&old));
    assert_eq!(jobs[&recent].status, "completed");
    assert_eq!(jobs[&active].status, "queued");
    assert_eq!(jobs[&paused].status, "paused");
}

#[tokio::test]
async fn finished_sync_results_can_be_dismissed_durably_without_changing_books() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let before = server.get("/api/books", &owner).await.json();
    let map = server.state.sync_dir.join(format!("{book_id}.sync.json"));
    fs::create_dir_all(&server.state.sync_dir).await.unwrap();
    fs::write(&map, b"existing timing").await.unwrap();
    let report = server.state.sync_dir.join(format!("{book_id}.report.json"));
    fs::write(&report, b"existing chapter grades")
        .await
        .unwrap();
    for status in ["completed", "failed", "cancelled"] {
        let (id, _) =
            create_queued_job(&server.state, "sync-generate", Some(book_id.clone())).await;
        update_job_finished(&server.state, &id, status, None, None).await;
        let uri = format!("/api/sync-jobs/{id}");
        assert_eq!(
            server
                .send_json("DELETE", &uri, &reader, serde_json::json!({}))
                .await
                .status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            server
                .send_json("DELETE", &uri, &owner, serde_json::json!({}))
                .await
                .status,
            StatusCode::NO_CONTENT
        );
        server.state.jobs.write().await.clear();
        crate::sync::restore_queue(&server.state).await.unwrap();
        assert!(!server.state.jobs.read().await.contains_key(&id));
        assert_eq!(
            server.get(&format!("/api/jobs/{id}"), &owner).await.status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(server.get("/api/books", &owner).await.json(), before);
        assert_eq!(fs::read(&map).await.unwrap(), b"existing timing");
        assert_eq!(fs::read(&report).await.unwrap(), b"existing chapter grades");
    }
    let (id, _) = create_queued_job(&server.state, "sync-generate", Some(book_id)).await;
    update_job_finished(
        &server.state,
        &id,
        "failed",
        None,
        Some("still failed".into()),
    )
    .await;
    let path = server.state.database_path.with_file_name("sync-jobs.json");
    fs::remove_file(&path).await.unwrap();
    fs::create_dir(&path).await.unwrap();
    let response = server
        .send_json(
            "DELETE",
            &format!("/api/sync-jobs/{id}"),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(server.state.jobs.read().await[&id].status, "failed");
    assert_eq!(
        server.state.jobs.read().await[&id].error.as_deref(),
        Some("still failed")
    );
}

#[tokio::test]
async fn sync_queue_controls_require_admin_and_roll_back_failed_saves() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;
    let (id, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    for method in ["PATCH", "DELETE"] {
        let response = server
            .send_json(
                method,
                &format!("/api/sync-jobs/{id}"),
                &reader,
                serde_json::json!({"action":"pause"}),
            )
            .await;
        assert_eq!(response.status, StatusCode::FORBIDDEN);
    }
    let path = server.state.database_path.with_file_name("sync-jobs.json");
    fs::create_dir(&path).await.unwrap();
    for (method, action) in [("PATCH", "pause"), ("DELETE", "")] {
        let response = server
            .send_json(
                method,
                &format!("/api/sync-jobs/{id}"),
                &owner,
                serde_json::json!({"action":action}),
            )
            .await;
        assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(server.state.jobs.read().await[&id].status, "queued");
        assert!(!server.state.jobs.read().await[&id].pause_requested);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn manual_sync_pause_stops_alignment_and_releases_addon_update_lock() {
    use std::os::unix::fs::PermissionsExt;
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    server
        .add_companions_to_first_book(&owner, &[("Book 00.epub", alignment::build_test_epub())])
        .await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    // A single track with no chapter metadata must still pause promptly.
    server.state.library.write().await.books[0]
        .tracks
        .truncate(1);
    let cli = server._root.path().join("sync-cli");
    fs::write(
        &cli,
        r#"#!/bin/sh
: > "$0.started"
exec sleep 60
"#,
    )
    .await
    .unwrap();
    fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755))
        .await
        .unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli.clone());
    let Json(created) = crate::sync::enqueue_sync_map(server.state.clone(), book_id)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !fs::try_exists(cli.with_extension("started")).await.unwrap() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(
        server
            .state
            .update_manager
            .sync_lifecycle
            .try_write()
            .is_err()
    );
    let response = server
        .send_json(
            "PATCH",
            &format!("/api/sync-jobs/{}", created.job_id),
            &owner,
            serde_json::json!({"action": "pause"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if server.state.jobs.read().await[&created.job_id].status == "paused"
                && server
                    .state
                    .update_manager
                    .sync_lifecycle
                    .try_write()
                    .is_ok()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("manual pause must release add-on update exclusion");
    let persisted: Vec<JobStatus> = serde_json::from_slice(
        &fs::read(server.state.database_path.with_file_name("sync-jobs.json"))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(persisted[0].status, "paused");
    assert!(persisted[0].pause_requested);
    assert!(persisted[0].error.is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn server_update_interrupts_sync_and_recovers_checkpoint_without_unpausing_manual_jobs() {
    use std::os::unix::fs::PermissionsExt;
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    server
        .add_companions_to_first_book(&owner, &[("Book 00.epub", alignment::build_test_epub())])
        .await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    {
        let mut library = server.state.library.write().await;
        let book = &mut library.books[0];
        for (index, track) in book.tracks.iter_mut().enumerate() {
            track.duration_seconds = Some(3600.0);
            track.title = if index == 0 {
                "Chapter 1: The Meadow"
            } else {
                "Chapter 2: The River"
            }
            .into();
        }
    }
    let cli = server._root.path().join("sync-cli");
    fs::write(
        &cli,
        r#"#!/bin/sh
[ "$1" = "align" ] || exit 2
case "${2##*/}" in
  2.*)
    if [ ! -f "$0.interrupted" ]; then
      : > "$0.interrupted"
      exec sleep 60
    fi
    text='The river ran fast & cold.';;
  *) text='The meadow was quiet.';;
esac
printf '%s\n' "$2" >> "$0.calls"
printf '[{"type":"sentence","text":"%s","startTime":1,"endTime":3}]' "$text" > "$4"
"#,
    )
    .await
    .unwrap();
    fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755))
        .await
        .unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli.clone());
    let Json(created) = crate::sync::enqueue_sync_map(server.state.clone(), book_id.clone())
        .await
        .unwrap();
    let (manual, _) = create_queued_job(
        &server.state,
        "sync-generate",
        Some("manually-paused".into()),
    )
    .await;
    {
        let mut jobs = server.state.jobs.write().await;
        let job = jobs.get_mut(&manual).unwrap();
        job.status = "paused".into();
        job.pause_requested = true;
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while !fs::try_exists(cli.with_extension("interrupted"))
            .await
            .unwrap()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let pause = tokio::time::timeout(
        Duration::from_secs(5),
        crate::sync::pause_for_update(&server.state),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        server.state.jobs.read().await[&created.job_id].status,
        "queued"
    );
    assert_eq!(server.state.jobs.read().await[&manual].status, "paused");
    assert!(
        crate::sync::enqueue_sync_map(server.state.clone(), book_id.clone())
            .await
            .is_err()
    );
    crate::sync::resume_queue(&server.state).await;
    assert_eq!(
        fs::read_to_string(cli.with_extension("calls"))
            .await
            .unwrap()
            .lines()
            .count(),
        1
    );
    pause.keep();
    // A fresh update manager models the new process: no pause signal survives,
    // but the saved queue and checkpoints do, with the same job IDs.
    server.state.update_manager = updates::UpdateManager::new(
        server.state.database_path.parent().unwrap().to_path_buf(),
        None,
        4000,
    )
    .unwrap();
    server.state.jobs.write().await.clear();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await[&manual].status, "paused");
    crate::sync::resume_queue(&server.state).await;
    assert!(await_job_outcome_within(&server.state, &created.job_id, Duration::from_secs(5)).await);
    assert_eq!(
        fs::read_to_string(cli.with_extension("calls"))
            .await
            .unwrap()
            .lines()
            .count(),
        2,
        "the first track must stay saved through the update"
    );
    let map: alignment::SyncMap = serde_json::from_slice(
        &fs::read(
            server
                .state
                .sync_dir
                .join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}")),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(map.fragments.len(), 2);
    assert_eq!(map.fragments[1].start_seconds, 3601.0);
}

#[tokio::test]
async fn cancelled_update_preparation_releases_syncs_after_workers_stop() {
    let server = TestServer::start(0).await;
    let (id, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    update_job_running(&server.state, &id).await;
    let worker = server
        .state
        .update_manager
        .sync_lifecycle
        .clone()
        .read_owned()
        .await;
    let mut signal = server.state.update_manager.sync_update_pause.subscribe();
    let state = server.state.clone();
    let task = tokio::spawn(async move { crate::sync::pause_for_update(&state).await });
    signal.wait_for(|token| *token != 0).await.unwrap();
    task.abort();
    assert!(task.await.is_err_and(|error| error.is_cancelled()));
    assert_ne!(
        *signal.borrow(),
        0,
        "rollback must wait for the interrupted worker"
    );
    drop(worker);
    tokio::time::timeout(Duration::from_secs(5), signal.wait_for(|token| *token == 0))
        .await
        .unwrap()
        .unwrap();
    let job = server.state.jobs.read().await[&id].clone();
    assert_eq!(job.status, "queued");
    assert!(job.resume_pending);
    let persisted: Vec<JobStatus> = serde_json::from_slice(
        &fs::read(server.state.database_path.with_file_name("sync-jobs.json"))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(persisted[0].status, "queued");
    assert!(
        server
            .state
            .update_manager
            .sync_lifecycle
            .try_write()
            .is_ok()
    );
}

#[tokio::test]
async fn unsuccessful_update_handoff_restores_the_queue_and_manual_pauses() {
    let server = TestServer::start(0).await;
    let (id, _) = create_queued_job(&server.state, "sync-generate", Some("book".into())).await;
    let (manual, _) =
        create_queued_job(&server.state, "sync-generate", Some("manual".into())).await;
    {
        let mut jobs = server.state.jobs.write().await;
        jobs.get_mut(&manual).unwrap().status = "paused".into();
        jobs.get_mut(&manual).unwrap().pause_requested = true;
    }
    let mut signal = server.state.update_manager.sync_update_pause.subscribe();
    let pause = crate::sync::pause_for_update(&server.state).await.unwrap();
    drop(pause); // The updater could not launch.
    tokio::time::timeout(Duration::from_secs(5), signal.wait_for(|token| *token == 0))
        .await
        .unwrap()
        .unwrap();
    assert!(server.state.jobs.read().await[&id].resume_pending);
    assert_eq!(server.state.jobs.read().await[&manual].status, "paused");
    let queue_path = server.state.database_path.with_file_name("sync-jobs.json");
    fs::remove_file(&queue_path).await.unwrap();
    fs::create_dir(&queue_path).await.unwrap();
    assert!(crate::sync::pause_for_update(&server.state).await.is_err());
    tokio::time::timeout(Duration::from_secs(5), signal.wait_for(|token| *token == 0))
        .await
        .unwrap()
        .unwrap();
    assert!(server.state.jobs.read().await[&id].resume_pending);
    assert!(
        server
            .state
            .update_manager
            .sync_lifecycle
            .try_write()
            .is_ok()
    );
}

#[tokio::test]
async fn a_cancelled_handoff_cannot_release_a_newer_update_pause() {
    let server = TestServer::start(0).await;
    let worker = server
        .state
        .update_manager
        .sync_lifecycle
        .clone()
        .read_owned()
        .await;
    let mut signal = server.state.update_manager.sync_update_pause.subscribe();
    let state = server.state.clone();
    let first = tokio::spawn(async move { crate::sync::pause_for_update(&state).await });
    let first_token = *signal.wait_for(|token| *token != 0).await.unwrap();
    first.abort();
    assert!(first.await.is_err_and(|error| error.is_cancelled()));
    let state = server.state.clone();
    let second = tokio::spawn(async move { crate::sync::pause_for_update(&state).await });
    let second_token = *signal
        .wait_for(|token| *token != 0 && *token != first_token)
        .await
        .unwrap();
    drop(worker);
    let pause = tokio::time::timeout(Duration::from_secs(5), second)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    pause.keep();
    assert_eq!(*signal.borrow(), second_token);
    assert!(
        server
            .state
            .update_manager
            .sync_lifecycle
            .try_write()
            .is_ok()
    );
}

#[tokio::test]
async fn libation_status_route_exposes_pending_sign_in_without_waiting_for_the_cli_lock() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (response_sender, _response_receiver) = std::sync::mpsc::channel::<String>();
    let (_completion_sender, completion) =
        tokio::sync::oneshot::channel::<Result<String, String>>();
    let job_guard = server.state.libation_job_lock.clone().lock_owned().await;
    server.state.libation_login_sessions.lock().await.insert(
        "pending-sign-in".to_string(),
        PendingLibationLogin {
            profile_id: "test-profile".to_string(),
            started_by: "admin".to_string(),
            created_account: false,
            login_url: "https://www.amazon.com/ap/signin?session=test".to_string(),
            expires_at: unix_now_seconds().saturating_add(60),
            response_sender,
            completion,
            _job_guard: Arc::new(job_guard),
        },
    );
    let response = tokio::time::timeout(
        Duration::from_secs(2),
        server.get("/api/libation/status", &owner),
    )
    .await
    .expect("status must not wait for sign-in");
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(
        response.json()["pendingLogin"]["sessionId"],
        "pending-sign-in"
    );
    assert!(
        server.state.libation_job_lock.try_lock().is_err(),
        "status must preserve the sign-in lock"
    );
    server.state.libation_login_sessions.lock().await.clear();
}

#[tokio::test]
async fn scans_fill_missing_tag_fields_from_the_first_vendor_object() {
    use lofty::tag::{TagExt, TagItem, TagType};
    use serde_json::json;

    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let mut tag = Tag::new(TagType::Id3v2);
    tag.insert_text(ItemKey::AlbumTitle, "Tagged album".into());
    tag.insert_text(ItemKey::Genre, "Fantasy".into());
    let vendor = |series: &str, reader: &str, asin: &str| {
        json!({
            "title": "Vendor album", "series": series, "genre": "fantasy",
            "narrated_by": reader, "narrator": "Other reader", "audible_product_id": asin,
        })
    };
    // One multi-valued frame keeps the candidates in order on disk.
    for value in [
        json!(["x".repeat(100)]),
        vendor("First", "First reader", " b012345678 "),
        vendor("Second", "Second reader", "B087654321"),
    ] {
        tag.push(TagItem::new(
            ItemKey::ContentGroup,
            ItemValue::Text(general_purpose::STANDARD.encode(value.to_string())),
        ));
    }
    let file = server.library_root.join("Book 00/01 Track.wav");
    tag.save_to_path(file, lofty::config::WriteOptions::default())
        .unwrap();

    let response = server
        .send_json("POST", "/api/library/rescan", &owner, json!({}))
        .await;
    assert_eq!(response.status, StatusCode::OK);
    let book = &response.json()[0];
    assert_eq!(book["metadata"]["album"], "Tagged album");
    assert_eq!(book["metadata"]["series"], "First");
    assert_eq!(book["genres"], json!(["Fantasy"]));
    assert_eq!(book["narrator"], "First reader");
    assert_eq!(book["asin"], "B012345678");
}

#[cfg(unix)]
#[tokio::test]
async fn automatic_scans_reuse_parsed_tags_and_the_rescan_button_reads_every_file() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let saved = server
        .state
        .library_identities_file
        .with_file_name("parsed-tracks.cache");
    let duration = async || {
        let books = server.get("/api/books", &owner).await.json();
        books[0]["tracks"][0]["durationSeconds"].as_f64().unwrap()
    };
    let before = server.get("/api/books", &owner).await.json();
    let real = duration().await;
    let field = |seconds: f64| {
        format!(
            "\"duration_seconds\":{}",
            serde_json::to_string(&seconds).unwrap()
        )
    };

    // A planted answer shows which scans went by the saved result.
    plant_parsed_tracks(&saved, &field(real), &field(real + 1.0));
    *server.state.library.write().await = LibraryState::default();
    rescan_library(&server.state).await.unwrap();
    assert_eq!(duration().await, real + 1.0);

    // A CUE sheet still applies to a file that was not parsed, and goes away
    // with the sheet.
    let sheet = server.library_root.join("Book 00/Track.cue");
    std::fs::write(
        &sheet,
        "FILE \"01 Track.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"Marker\"\n    INDEX 01 00:00:00\n",
    )
    .unwrap();
    rescan_library(&server.state).await.unwrap();
    let marked = server.get("/api/books", &owner).await.json();
    assert_eq!(marked[0]["chapters"][0]["title"], "Marker");
    std::fs::remove_file(&sheet).unwrap();
    rescan_library(&server.state).await.unwrap();
    let unmarked = server.get("/api/books", &owner).await.json();
    assert_eq!(unmarked[0]["chapters"][0]["source"], "track-boundary");
    assert_eq!(duration().await, real + 1.0);

    let rescanned = server
        .send_json("POST", "/api/library/rescan", &owner, serde_json::json!({}))
        .await;
    assert_eq!(rescanned.status, StatusCode::OK);
    assert_eq!(rescanned.json(), before);
    rescan_library(&server.state).await.unwrap();
    assert_eq!(server.get("/api/books", &owner).await.json(), before);
}

/// The body the editor sends: every field, edited or not.
fn editor_payload(book: &serde_json::Value) -> serde_json::Value {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_string();
    serde_json::json!({
        "title": book["title"],
        "author": text(&book["author"]),
        "narrator": text(&book["narrator"]),
        "description": text(&book["description"]),
        "genres": book["genres"],
        "publishedDate": text(&book["publishedDate"]),
        "publisher": text(&book["metadata"]["publisher"]),
        "series": text(&book["metadata"]["series"]),
        "seriesPosition": text(&book["metadata"]["seriesPosition"]),
        "tags": book["tags"],
        "asin": text(&book["asin"]),
    })
}

fn write_sidecar(server: &TestServer, description: &str) {
    std::fs::write(
        server.library_root.join("Book 00/book.metadata.json"),
        serde_json::json!({
            "title": "Sidecar title",
            "asin": "B000000001",
            "publisher_name": "Sidecar Press",
            "genres": ["Fantasy"],
            "publisher_summary": description,
        })
        .to_string(),
    )
    .unwrap();
}

#[tokio::test]
async fn saving_book_info_does_not_hide_later_file_changes_to_untouched_fields() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let book_url = format!("/api/books/{id}");
    let metadata_url = format!("{book_url}/metadata");

    let mut edit = editor_payload(&server.get(&book_url, &owner).await.json());
    edit["narrator"] = "Chosen Narrator".into();
    let saved = server.send_json("PUT", &metadata_url, &owner, edit).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    let listing = server.get("/api/books", &owner).await;
    write_sidecar(&server, "First paragraph.\n\nSecond paragraph.");
    let rescanned = server
        .send_json("POST", "/api/library/rescan", &owner, serde_json::json!({}))
        .await;
    assert_eq!(rescanned.status, StatusCode::OK, "{}", rescanned.text());
    let refreshed = server
        .send(
            Request::builder()
                .uri("/api/books")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::IF_NONE_MATCH, listing.header(header::ETAG))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(refreshed.status, StatusCode::OK);
    let book = refreshed.json()[0].clone();
    assert_eq!(book["title"], "Sidecar title");
    assert_eq!(book["description"], "First paragraph. Second paragraph.");
    assert_eq!(book["asin"], "B000000001");
    assert_eq!(book["metadata"]["publisher"], "Sidecar Press");
    assert_eq!(book["genres"], serde_json::json!(["Fantasy"]));
    assert_eq!(book["narrator"], "Chosen Narrator");

    // A second save keeps the earlier edit, and clearing a field is an edit.
    let mut edit = editor_payload(&book);
    edit["publisher"] = "".into();
    let saved = server.send_json("PUT", &metadata_url, &owner, edit).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    write_sidecar(&server, "Replaced.");
    rescan_library(&server.state).await.unwrap();
    let book = server.get(&book_url, &owner).await.json();
    assert_eq!(book["description"], "Replaced.");
    assert_eq!(book["narrator"], "Chosen Narrator");
    assert!(book["metadata"]["publisher"].is_null());
}

#[tokio::test]
async fn a_stored_chapter_name_does_not_hide_the_real_description() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (id, _) = server.first_book_and_track(&owner).await;
    let book_url = format!("/api/books/{id}");
    let chapter = server.get(&book_url, &owner).await.json()["tracks"][0]["title"]
        .as_str()
        .unwrap()
        .to_string();
    write_sidecar(&server, "The real description.");
    for (stored, shown) in [
        (chapter.as_str(), "The real description."),
        ("An edited description.", "An edited description."),
    ] {
        server
            .state
            .metadata_overrides
            .mutate(|overrides| {
                overrides.books.entry(id.clone()).or_default().description =
                    Some(stored.to_string());
                Ok(())
            })
            .await
            .unwrap();
        rescan_library(&server.state).await.unwrap();
        let book = server.get(&book_url, &owner).await.json();
        assert_eq!(book["description"], shown);
        assert_eq!(book["metadata"]["description"], shown);
    }
}

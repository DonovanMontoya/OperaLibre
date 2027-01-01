use super::*;

#[tokio::test]
async fn invalid_library_identities_are_rejected_before_restore_begins() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let backup = server.get("/api/admin/backup", &owner).await.json();
    let books = &backup["libraryIdentities"]["books"];
    assert_eq!(books.as_array().unwrap().len(), 2);
    let reader = server
        .add_reader(&owner, "keep-after-invalid-restore")
        .await;
    let identities = &server.state.library_identities_file;
    let before = std::fs::read(identities).unwrap();
    let safety = server.state.database_path.with_file_name("restore-backups");
    let mut invalid = Vec::new();
    for id in ["", "a/b", "a\\b", "..", "/root", "C:\\book", "a%2fb"] {
        let mut bad = backup.clone();
        bad["libraryIdentities"]["books"][0]["bookId"] = id.into();
        invalid.push(bad);
        let mut bad = backup.clone();
        bad["libraryIdentities"]["books"][0]["tracks"][0]["trackId"] = id.into();
        invalid.push(bad);
    }
    let mut duplicate = backup.clone();
    duplicate["libraryIdentities"]["books"][1]["bookId"] = books[0]["bookId"].clone();
    invalid.push(duplicate);
    let mut duplicate = backup.clone();
    duplicate["libraryIdentities"]["books"][0]["bookId"] = "BookA".into();
    duplicate["libraryIdentities"]["books"][1]["bookId"] = "booka".into();
    invalid.push(duplicate);
    let mut duplicate = backup.clone();
    duplicate["libraryIdentities"]["books"][1]["tracks"][0]["trackId"] =
        books[0]["tracks"][0]["trackId"].clone();
    invalid.push(duplicate);
    for bad in invalid {
        let response = server
            .send_json("POST", "/api/admin/backup", &owner, bad)
            .await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{}",
            response.text()
        );
    }
    assert!(!safety.exists());
    assert_eq!(std::fs::read(identities).unwrap(), before);
    assert_eq!(
        server.get("/api/auth/me", &reader).await.status,
        StatusCode::OK
    );
    let restored = server
        .send_json("POST", "/api/admin/backup", &owner, backup)
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
}

#[tokio::test]
async fn disconnecting_during_restore_cannot_leave_database_and_account_cache_disagreeing() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let backup = server.get("/api/admin/backup", &owner).await;
    assert_eq!(backup.status, StatusCode::OK);
    let removed_reader = server.add_reader(&owner, "created-after-backup").await;

    // Hold cache adoption after the database commit, using a real cache lock
    // rather than timing the disconnect against disk speed.
    let cache_reader = server.state.users.read().await;
    assert_eq!(cache_reader.users.len(), 2);
    let mut request = Request::builder()
        .method("POST")
        .uri("/api/admin/backup")
        .header(header::AUTHORIZATION, format!("Bearer {owner}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(backup.body))
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 51234))));
    let restore = tokio::spawn(server.router.clone().oneshot(request));
    let database = rusqlite::Connection::open_with_flags(
        &server.state.database_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let users: i64 = database
                .query_row("SELECT count(*) FROM users", [], |row| row.get(0))
                .unwrap();
            if users == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("restore reaches its database commit");
    restore.abort();
    assert!(restore.await.unwrap_err().is_cancelled());
    drop(cache_reader);

    // Wait for the restore's state gate to reopen. The disconnected caller
    // must not abandon the remaining cache adoption work.
    let restored = tokio::time::timeout(
        Duration::from_secs(5),
        server.state.database.quiesce_state(),
    )
    .await
    .expect("restore completes after its caller disconnects");
    drop(restored);
    let users = server.get("/api/users", &owner).await;
    assert_eq!(users.status, StatusCode::OK);
    assert_eq!(users.json().as_array().unwrap().len(), 1);
    assert_eq!(
        server.get("/api/auth/me", &removed_reader).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn update_handoff_rejects_backups_and_restores_without_changing_accounts() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let backup = server.get("/api/admin/backup", &owner).await.json();
    server.add_reader(&owner, "keep-after-update-handoff").await;
    let guard = server.state.backup_lock.lock().await;
    let update = server
        .send_json("POST", "/api/update/install", &owner, serde_json::json!({}))
        .await;
    assert_eq!(update.status, StatusCode::CONFLICT, "{}", update.text());
    drop(guard);

    server.state.backup_lock.lock().await.update_started = true;
    for response in [
        server.get("/api/admin/backup", &owner).await,
        server
            .send_json("POST", "/api/admin/backup", &owner, backup)
            .await,
    ] {
        assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text());
        assert!(response.text().contains("restarting for an update"));
    }
    assert_eq!(
        server
            .get("/api/users", &owner)
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn paged_books_keep_progress_gains_and_sharing_and_ignore_inaccessible_cursors() {
    let server = TestServer::start(4).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "paged-progress").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let books = server.get("/api/books", &owner).await.json();
    let selected = books[1]["id"].as_str().unwrap();
    let later = books[3]["id"].as_str().unwrap();
    let hidden = books[2]["id"].as_str().unwrap();
    let track = books[1]["tracks"][0]["id"].as_str().unwrap();
    assert_eq!(
        server
            .send_json(
                "PUT",
                &format!("/api/users/{reader_id}/book-access"),
                &owner,
                serde_json::json!({"allowedBookIds": [selected, later]})
            )
            .await
            .status,
        StatusCode::OK
    );
    save_position(&server, &owner, selected, track, 1.0, serde_json::json!({})).await;
    save_position(
        &server,
        &reader,
        selected,
        track,
        2.0,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(
        server
            .send_json(
                "PUT",
                &format!("/api/books/{selected}/volume"),
                &reader,
                serde_json::json!({"volumeGain": 2.5})
            )
            .await
            .status,
        StatusCode::OK
    );

    let full = server.get("/api/books", &reader).await.json();
    assert_eq!(full[0]["progress"]["bookPositionSeconds"], 2.0);
    assert_eq!(full[0]["volumeGain"], 2.5);
    assert_eq!(full[0]["sharedProgress"].as_array().unwrap().len(), 1);
    for uri in [
        "/api/books?limit=1".to_string(),
        format!("/api/books?limit=1&cursor={hidden}"),
    ] {
        let page = server.get(&uri, &reader).await;
        assert_eq!(page.status, StatusCode::OK);
        assert_eq!(page.json(), serde_json::json!([full[0]]));
        assert_eq!(
            page.header(axum::http::HeaderName::from_static("x-next-cursor")),
            selected
        );
    }
    let last = server
        .get(&format!("/api/books?limit=1&cursor={selected}"), &reader)
        .await;
    assert_eq!(last.json(), serde_json::json!([full[1]]));
    assert!(
        last.header(axum::http::HeaderName::from_static("x-next-cursor"))
            .is_empty()
    );
}

#[tokio::test]
async fn path_runtime_owner_toggle_gates_jobs_schedules_and_sentence_following() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "path-reader").await;
    let admin = server.add_reader(&owner, "path-admin").await;
    let admin_user = server.get("/api/auth/me", &admin).await.json();
    let role = server
        .send_json(
            "PUT",
            &format!("/api/users/{}/role", admin_user["id"].as_str().unwrap()),
            &owner,
            serde_json::json!({"isAdmin":true,"isOwner":false}),
        )
        .await;
    assert_eq!(role.status, StatusCode::OK, "{}", role.text());
    let (book_id, track_id) = server.first_book_and_track(&owner).await;
    save_position(
        &server,
        &reader,
        &book_id,
        &track_id,
        42.0,
        serde_json::json!({}),
    )
    .await;
    {
        let mut library = server.state.library.write().await;
        library.books[0].reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
    }
    fs::create_dir_all(&server.state.sync_dir).await.unwrap();
    let map = server.state.sync_dir.join(format!("{book_id}.sync.json"));
    fs::write(&map, b"existing sentence timings").await.unwrap();
    let before = server.get("/api/books", &reader).await.json();
    let cli = server._root.path().join("echogarden");
    fs::write(&cli, b"fixture").await.unwrap();
    server.state.alignment_config = AlignmentConfig::Path(cli);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let status_uri = "/api/experimental-features/readalong-sync";
    let toggle_uri = "/api/experimental-features/readalong-sync/enabled";
    let schedule_uri = format!("/api/sync-schedules/{book_id}");
    let schedule = serde_json::json!({"runAt": unix_now_millis() + 3_600_000});
    for token in [&reader, &admin] {
        assert_eq!(
            server
                .send_json(
                    "PUT",
                    toggle_uri,
                    token,
                    serde_json::json!({"enabled":false})
                )
                .await
                .status,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(server.get(status_uri, &owner).await.json()["enabled"], true);
    assert_eq!(
        server
            .send_json("PUT", &schedule_uri, &owner, schedule.clone())
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        server
            .send_json(
                "PUT",
                toggle_uri,
                &owner,
                serde_json::json!({"enabled":false})
            )
            .await
            .status,
        StatusCode::OK
    );
    let status = server.get(status_uri, &admin).await.json();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["canToggle"], true);
    assert_eq!(
        server.get("/api/alignment/status", &reader).await.json(),
        serde_json::json!({"enabled":false,"cliPath":null})
    );
    for (method, uri, body) in [
        (
            "POST",
            format!("/api/books/{book_id}/sync/generate"),
            serde_json::json!({}),
        ),
        ("PUT", schedule_uri.clone(), schedule.clone()),
        ("POST", "/api/sync-sweep/run".into(), serde_json::json!({})),
    ] {
        let response = server.send_json(method, &uri, &owner, body).await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{uri}: {}",
            response.text()
        );
    }
    assert!(server.state.jobs.read().await.is_empty());
    assert_eq!(
        server.get("/api/sync-schedules", &owner).await.json()[0]["status"],
        "scheduled"
    );
    assert_eq!(
        server
            .send_json(
                "PUT",
                toggle_uri,
                &owner,
                serde_json::json!({"enabled":true})
            )
            .await
            .json()["enabled"],
        true
    );
    let reader_status = server.get("/api/alignment/status", &reader).await;
    assert_eq!(reader_status.status, StatusCode::OK);
    let reader_status = reader_status.json();
    assert_eq!(reader_status["enabled"], true);
    assert!(reader_status["cliPath"].is_null());
    assert_eq!(
        server
            .send_json("PUT", &schedule_uri, &owner, schedule)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(fs::read(map).await.unwrap(), b"existing sentence timings");
    assert_eq!(server.get("/api/books", &reader).await.json(), before);
}

#[tokio::test]
async fn audiobookshelf_metadata_uses_the_clients_nested_fields() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    {
        let mut library = server.state.library.write().await;
        let book = &mut library.books[0];
        book.author = Some("Test Author".into());
        book.narrator = Some("Test Narrator".into());
        book.metadata.series = Some("Test Series".into());
        book.metadata.series_position = Some("2.5".into());
        book.tags = vec![BookTag {
            name: "Favorite".into(),
            position: None,
        }];
    }
    let items = server
        .get("/abs/api/libraries/operalibre/items", &token)
        .await
        .json();
    let item = &items["results"][0];
    assert_eq!(item["media"]["metadata"]["series"][0]["id"], "Test Series");
    assert_eq!(item["media"]["metadata"]["series"][0]["sequence"], "2.5");
    assert_eq!(
        item["media"]["metadata"]["authors"][0]["name"],
        "Test Author"
    );
    assert_eq!(item["media"]["metadata"]["narrators"][0], "Test Narrator");
    assert_eq!(item["media"]["tags"], serde_json::json!(["Favorite"]));
    let facets = server
        .get("/abs/api/libraries/operalibre/filterdata", &token)
        .await
        .json();
    assert_eq!(
        facets["series"][0]["id"],
        item["media"]["metadata"]["series"][0]["id"]
    );
    assert_eq!(facets["narrators"], serde_json::json!(["Test Narrator"]));
    assert_eq!(facets["authors"][0]["name"], "Test Author");
    assert_eq!(facets["tags"], serde_json::json!(["Favorite"]));
    let filter = general_purpose::STANDARD.encode("Test Series");
    let filtered = server
        .get(
            &format!("/abs/api/libraries/operalibre/items?filter=series.{filter}"),
            &token,
        )
        .await
        .json();
    assert_eq!(filtered["total"], 1);
    let logout = server
        .send_json("POST", "/abs/logout", &token, serde_json::json!({}))
        .await;
    assert_eq!(logout.status, StatusCode::OK);
    assert_eq!(
        server.get("/abs/api/libraries", &token).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn audiobookshelf_author_ids_round_trip_without_path_or_identity_collisions() {
    let names = [
        "AC/DC",
        "AC%2FDC",
        "Test Author",
        "Björk 東京",
        "A?#% &+B",
        "~QUMvREM",
        "AC_DC",
        ".",
        "..",
        "A/B/C",
        "~",
        "",
    ];
    let server = TestServer::start(names.len()).await;
    let owner = server.setup_owner().await;
    {
        let mut library = server.state.library.write().await;
        for (book, name) in library.books.iter_mut().zip(names) {
            book.author = Some(name.into());
        }
    }
    let facets = server
        .get("/abs/api/libraries/operalibre/filterdata", &owner)
        .await
        .json();
    let authors = facets["authors"].as_array().unwrap();
    assert_eq!(authors.len(), names.len());
    let slash_id = authors
        .iter()
        .find(|author| author["name"] == "AC/DC")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = server.router.clone();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let response = http_client_builder()
        .build()
        .unwrap()
        .get(format!(
            "http://{address}/abs/api/authors/{slash_id}?include=items"
        ))
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let detail: serde_json::Value = response.json().await.unwrap();
    serving.abort();
    assert_eq!(
        status.as_u16(),
        200,
        "BookPlayer appends the advertised ID as a path component"
    );
    assert_eq!(detail["name"], "AC/DC");
    let mut ids = std::collections::HashSet::new();
    for author in authors {
        let id = author["id"].as_str().unwrap();
        let name = author["name"].as_str().unwrap();
        assert!(ids.insert(id), "duplicate author ID: {id}");
        assert!(
            !id.contains('/'),
            "author ID must be one path component: {id}"
        );
        assert!(!matches!(id, "" | "." | ".."));
        let path_id: String = id
            .as_bytes()
            .iter()
            .map(|byte| format!("%{byte:02X}"))
            .collect();
        let uri = format!("/abs/api/authors/{path_id}?include=items");
        let response = server.get(&uri, &owner).await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "{name}: {}",
            response.text()
        );
        let detail = response.json();
        assert_eq!(detail["id"], id);
        assert_eq!(detail["name"], name);
        assert_eq!(detail["libraryItems"].as_array().unwrap().len(), 1);
        let item = &detail["libraryItems"][0];
        assert_eq!(item["media"]["metadata"]["authors"][0], *author);
        let encoded = general_purpose::STANDARD.encode(id);
        let encoded: String = encoded
            .as_bytes()
            .iter()
            .map(|byte| format!("%{byte:02X}"))
            .collect();
        let filtered = server
            .get(
                &format!("/abs/api/libraries/operalibre/items?filter=authors.{encoded}"),
                &owner,
            )
            .await
            .json();
        assert_eq!(filtered["total"], 1, "{name}");
        assert_eq!(filtered["results"][0]["id"], item["id"]);
        assert_eq!(
            server.get(&uri, "invalid-token").await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    // Old properly escaped names still work, with exactly one URL decode.
    for (path, name) in [
        ("AC%2FDC", "AC/DC"),
        ("AC%252FDC", "AC%2FDC"),
        ("Test%20Author", "Test Author"),
    ] {
        let result = server
            .get(&format!("/abs/api/authors/{path}"), &owner)
            .await;
        assert_eq!(result.status, StatusCode::OK);
        assert_eq!(result.json()["name"], name);
    }
    let reader = server.add_reader(&owner, "restricted-author-reader").await;
    let me = server.get("/api/auth/me", &reader).await.json();
    assert_eq!(
        server
            .send_json(
                "PUT",
                &format!("/api/users/{}/book-access", me["id"].as_str().unwrap()),
                &owner,
                serde_json::json!({"allowedBookIds": []})
            )
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        server
            .get("/abs/api/authors/~QUMvREM", &reader)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server.get("/abs/api/authors/AC%2FDC", &reader).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .get("/abs/api/libraries/operalibre/filterdata", &reader)
            .await
            .json()["authors"],
        serde_json::json!([])
    );
    for path in ["AC/DC", "~invalid!", "~QUMvREM/image", "unknown"] {
        assert_eq!(
            server
                .get(&format!("/abs/api/authors/{path}"), &owner)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
}

/// Run on macOS with a checkout of BookPlayer. The external harness compiles
/// its upstream decoders, then talks to this real, isolated HTTP listener.
#[tokio::test]
#[ignore = "requires Swift and BOOKPLAYER_CHECKOUT; see script/test-bookplayer-compat.py"]
async fn bookplayer_live_contract() {
    let checkout = std::env::var("BOOKPLAYER_CHECKOUT").expect("set BOOKPLAYER_CHECKOUT");
    let server = TestServer::start(2).await;
    server.setup_owner().await;
    {
        let mut library = server.state.library.write().await;
        for (book, author) in library.books.iter_mut().zip(["AC/DC", "~QUMvREM"]) {
            book.author = Some(author.into());
            book.metadata.series = Some("Test Series".into());
            book.metadata.series_position = Some("2.5".into());
            book.tags = vec![BookTag {
                name: "Favorite".into(),
                position: None,
            }];
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = server.router.clone();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let result = tokio::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../script/test-bookplayer-compat.py"
        ))
        .arg(checkout)
        .arg(format!("http://{address}/abs"))
        .output()
        .await
        .unwrap();
    serving.abort();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    println!("{}", String::from_utf8_lossy(&result.stdout));
}

#[tokio::test]
async fn sync_schedules_persist_replace_cancel_and_validate() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let uri = format!("/api/sync-schedules/{book_id}");
    let future = unix_now_millis() + 3_600_000;
    let request = serde_json::json!({"runAt": future});
    // Audio without a companion cannot be scheduled.
    assert_eq!(
        server
            .send_json("PUT", &uri, &owner, request.clone())
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    {
        let mut library = server.state.library.write().await;
        library.books[0].reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
    }
    // A configured file is sufficient to make the runtime available; it is
    // never executed because all requests below target future times.
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let saved = server.send_json("PUT", &uri, &owner, request).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    assert_eq!(saved.json()["status"], "scheduled");
    // Rebuilding the router and schedule lock simulates a fresh process;
    // the schedule is read from its durable file, not a task-local cache.
    server.state.sync_schedule_lock = Arc::new(Mutex::new(()));
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let listed = server.get("/api/sync-schedules", &owner).await.json();
    assert_eq!(listed[0]["runAt"], future);
    let replacement = future + 60_000;
    assert_eq!(
        server
            .send_json(
                "PUT",
                &uri,
                &owner,
                serde_json::json!({"runAt": replacement})
            )
            .await
            .status,
        StatusCode::OK
    );
    let listed = server.get("/api/sync-schedules", &owner).await.json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["runAt"], replacement);
    assert_eq!(
        server
            .send_json("PUT", &uri, &owner, serde_json::json!({"runAt": 1}))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        server
            .send_json("DELETE", &uri, &owner, serde_json::json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.get("/api/sync-schedules", &owner).await.json(),
        serde_json::json!([])
    );
}

#[tokio::test]
async fn sync_schedules_skip_missed_starts_and_recover_interrupted_dispatch() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let now = unix_now_millis();
    let entry = |id: &str, run_at: u64, status: &str| {
        serde_json::json!({
            "bookId": id, "runAt": run_at, "status": status, "jobId": null, "error": null,
        })
    };
    let path = server
        .state
        .database_path
        .with_file_name("sync-schedules.json");
    write_json_atomic(
        &path,
        &serde_json::json!([
            entry("future", now + 60_000, "scheduled"),
            entry("late", now - 16 * 60_000, "scheduled"),
            entry("interrupted", now, "dispatching"),
            entry("disabled", now, "scheduled"),
            entry("lost-queue", now, "submitted"),
        ]),
    )
    .await
    .unwrap();
    sync_schedule::tick(&server.state).await.unwrap();
    let listed = server.get("/api/sync-schedules", &owner).await.json();
    assert_eq!(listed[0]["status"], "scheduled");
    assert_eq!(listed[1]["status"], "missed");
    assert_eq!(listed[2]["status"], "dispatching");
    assert_eq!(listed[3]["status"], "failed");
    assert_eq!(listed[4]["status"], "failed");
    assert!(server.state.jobs.read().await.is_empty());
    sync_schedule::tick(&server.state).await.unwrap();
    assert_eq!(
        server.get("/api/sync-schedules", &owner).await.json(),
        listed
    );
}

#[tokio::test]
async fn due_sync_schedule_joins_existing_job_once_and_records_completion() {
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
        library
            .reading_paths
            .insert("epub".into(), server._root.path().join("book.epub"));
    }
    let (job_id, _) =
        create_queued_job(&server.state, "sync-generate", Some(book_id.clone())).await;
    let path = server
        .state
        .database_path
        .with_file_name("sync-schedules.json");
    write_json_atomic(&path, &serde_json::json!([{
        "bookId": book_id, "runAt": unix_now_millis(), "status": "scheduled", "jobId": null, "error": null,
    }])).await.unwrap();
    sync_schedule::tick(&server.state).await.unwrap();
    let first = server.get("/api/sync-schedules", &owner).await.json();
    assert_eq!(first[0]["status"], "submitted");
    assert_eq!(first[0]["jobId"], job_id);
    sync_schedule::tick(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await.len(), 1);
    assert_eq!(
        server
            .send_json(
                "DELETE",
                &format!("/api/sync-schedules/{book_id}"),
                &owner,
                serde_json::json!({})
            )
            .await
            .status,
        StatusCode::CONFLICT
    );
    update_job_finished(&server.state, &job_id, "completed", Some(0), None).await;
    sync_schedule::tick(&server.state).await.unwrap();
    assert_eq!(
        server.get("/api/sync-schedules", &owner).await.json()[0]["status"],
        "completed"
    );
}

#[tokio::test]
async fn the_nightly_sweep_counts_only_books_that_still_need_alignment() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    // Audio alone is not eligible: the sweep needs an EPUB companion.
    let status = server.get("/api/sync-sweep", &owner).await.json();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["eligibleCount"], 0);
    assert_eq!(status["pendingCount"], 0);
    {
        let mut library = server.state.library.write().await;
        library.books[0].reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
    }
    let status = server.get("/api/sync-sweep", &owner).await.json();
    assert_eq!(status["eligibleCount"], 1);
    assert_eq!(status["pendingCount"], 1);
    // An interpolated map is not alignment, so the book still needs a sync.
    for (source, pending) in [("estimated", 1), ("sidecar", 0), ("generated", 0)] {
        server.state.library.write().await.books[0].sync_file = Some(SyncFile {
            readalong_export_url: "/export".into(),
            outdated: false,
            file_name: "book.json".into(),
            source: source.into(),
            url: "/sync".into(),
            quality: None,
            report_current: false,
        });
        let status = server.get("/api/sync-sweep", &owner).await.json();
        assert_eq!(status["pendingCount"], pending, "source {source}");
        assert_eq!(status["eligibleCount"], 1);
    }
    // Running without the add-on enabled is refused rather than queueing.
    let refused = server
        .send_json("POST", "/api/sync-sweep/run", &owner, serde_json::json!({}))
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert!(!book_id.is_empty());
}

#[tokio::test]
async fn a_sweep_skips_invalid_legacy_ids_and_still_queues_the_other_books() {
    let mut server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    {
        let mut library = server.state.library.write().await;
        library.books[0].id = "old/id".into();
        for book in library.books.iter_mut() {
            book.reading_file = Some(ReadingFile {
                id: "epub".into(),
                file_name: "book.epub".into(),
                extension: "epub".into(),
                content_type: "application/epub+zip".into(),
                url: "/readalong".into(),
            });
        }
    }
    let run = server
        .send_json("POST", "/api/sync-sweep/run", &owner, serde_json::json!({}))
        .await;
    assert_eq!(run.status, StatusCode::OK, "{}", run.text());
    assert_eq!(run.json()["queued"], 1);
    assert_eq!(run.json()["skipped"], 1);
    assert!(
        run.json()["error"]
            .as_str()
            .unwrap()
            .contains("invalid book ID")
    );
}

#[tokio::test]
async fn the_sweep_rule_persists_and_rejects_impossible_start_times() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    for request in [
        serde_json::json!({"enabled": true, "localTime": "25:00", "timeZone": "America/New_York"}),
        serde_json::json!({"enabled": true, "localTime": "01:00", "timeZone": "Not/A_Zone"}),
    ] {
        assert_eq!(
            server
                .send_json("PUT", "/api/sync-sweep", &owner, request)
                .await
                .status,
            StatusCode::BAD_REQUEST
        );
    }
    let saved = server
        .send_json(
            "PUT",
            "/api/sync-sweep",
            &owner,
            serde_json::json!({
                "enabled": true,
                "localTime": "01:00",
                "timeZone": "America/New_York"
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let saved = saved.json();
    assert_eq!(saved["localTime"], "01:00");
    assert_eq!(saved["timeZone"], "America/New_York");
    assert!(saved["nextRunAt"].as_u64().unwrap() > unix_now_millis());
    // A fresh process reads the rule back from its durable file.
    server.state.sync_schedule_lock = Arc::new(Mutex::new(()));
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let reloaded = server.get("/api/sync-sweep", &owner).await.json();
    assert_eq!(reloaded["enabled"], true);
    assert_eq!(reloaded["nextRunAt"], saved["nextRunAt"]);
    // Turning the sweep off keeps the time, so switching it back on can reuse it.
    server
        .send_json(
            "PUT",
            "/api/sync-sweep",
            &owner,
            serde_json::json!({
                "enabled": false,
                "localTime": "01:00",
                "timeZone": "America/New_York"
            }),
        )
        .await;
    let disabled = server.get("/api/sync-sweep", &owner).await.json();
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["nextRunAt"], saved["nextRunAt"]);
}

#[tokio::test]
async fn a_missed_nightly_sweep_records_the_skip_and_schedules_only_the_next_night() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let path = server.state.database_path.with_file_name("sync-sweep.json");
    let old_run = unix_now_millis() - 3 * 24 * 60 * 60 * 1000;
    write_json_atomic(
        &path,
        &serde_json::json!({
            "enabled": true,
            "localTime": "01:00",
            "timeZone": "America/New_York",
            "nextRunAt": old_run,
            "lastRunAt": null,
            "lastQueued": null,
            "lastError": null
        }),
    )
    .await
    .unwrap();

    sync_schedule::tick(&server.state).await.unwrap();

    let status = server.get("/api/sync-sweep", &owner).await.json();
    assert!(status["nextRunAt"].as_u64().unwrap() > unix_now_millis());
    assert!(status["lastRunAt"].is_null());
    assert!(
        status["lastError"]
            .as_str()
            .unwrap()
            .contains("missed a nightly sweep")
    );
    assert!(server.state.jobs.read().await.is_empty());
}

#[tokio::test]
async fn epub_entries_load_independently_with_media_auth_and_revalidation() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let epub = alignment::build_test_epub_with_text(&long_chapter_text(), "<p>Later chapter</p>");
    server
        .add_companions_to_first_book(&token, &[("Book 00.epub", epub.clone())])
        .await;
    let books = server.get("/api/books", &token).await.json();
    let book = &books[0];
    let id = book["id"].as_str().unwrap();
    let companion = book["companions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["extension"] == "epub")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let base = format!("/api/books/{id}/companions/{companion}/entries");
    let path = format!("{base}/OEBPS/text/ch1.xhtml");
    let media = media_token_for_session(&token);
    let response = server.get(&format!("{path}?token={media}"), "").await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert!(response.text().contains("meadow"));
    assert!(!response.text().contains("Later chapter"));
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(epub)).unwrap();
    let mut expected = Vec::new();
    std::io::Read::read_to_end(
        &mut archive.by_name("OEBPS/text/ch1.xhtml").unwrap(),
        &mut expected,
    )
    .unwrap();
    assert_eq!(response.body, expected);
    assert_eq!(
        response.header(header::CONTENT_TYPE),
        "application/xhtml+xml"
    );
    assert_eq!(
        response.header(header::CACHE_CONTROL),
        COMPANION_CACHE_CONTROL
    );
    assert!(
        response
            .header(header::CONTENT_SECURITY_POLICY)
            .contains("sandbox")
    );
    let cached = server
        .send(
            Request::builder()
                .uri(&path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, response.header(header::ETAG))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(cached.status, StatusCode::NOT_MODIFIED);
    assert!(cached.body.is_empty());
    let compressed = server
        .send(
            Request::builder()
                .uri(&path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(compressed.header(header::CONTENT_ENCODING), "gzip");
    assert!(compressed.body.len() < response.body.len());
    assert_eq!(server.get(&path, "").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        server
            .get(&format!("{base}/missing.xhtml"), &token)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .get(&format!("{base}/%2e%2e/secret"), &token)
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let reader = server.add_reader(&token, "no-epub-access").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &token,
            serde_json::json!({ "allowedBookIds": [] }),
        )
        .await;
    assert_eq!(
        server.get(&path, &reader).await.status,
        StatusCode::NOT_FOUND
    );
}

/// A server holding `epub` as the first book's companion. Returns the owner's
/// session token and the book and companion ids.
async fn server_with_epub(epub: Vec<u8>) -> (TestServer, String, String, String) {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    server
        .add_companions_to_first_book(&token, &[("Book 00.epub", epub)])
        .await;
    let books = server.get("/api/books", &token).await.json();
    let book = &books[0];
    let companion = book["companions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["extension"] == "epub")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let book_id = book["id"].as_str().unwrap().to_string();
    (server, token, book_id, companion)
}

/// A server holding an EPUB whose first chapter is far larger than what is
/// decompressed ahead of the client. Returns the book and companion ids and
/// the archive as it was written.
async fn server_with_large_epub_chapter() -> (TestServer, String, String, Vec<u8>) {
    let chapter = "<p>The meadow was quiet in the early morning light.</p>".repeat(20_000);
    let epub = alignment::build_test_epub_with_text(&chapter, "<p>Later chapter</p>");
    let (server, _, book_id, companion) = server_with_epub(epub.clone()).await;
    (server, book_id, companion, epub)
}

const LARGE_EPUB_CHAPTER: &str = "OEBPS/text/ch1.xhtml";

/// Any number of readers may ask for chapters and pictures at once, but only
/// a fixed few are ever open, and a reader who stops listening gives the slot
/// back whether they were still queued or already receiving.
#[tokio::test]
async fn epub_entries_wait_for_a_slot_and_return_it_when_the_reader_leaves() {
    let (server, book_id, companion, epub) = server_with_large_epub_chapter().await;
    let owner = AuthUser::from(&server.state.users.read().await.users[0]);
    let request = || {
        get_epub_entry(
            State(server.state.clone()),
            Extension(owner.clone()),
            Path((
                book_id.clone(),
                companion.clone(),
                LARGE_EPUB_CHAPTER.to_string(),
            )),
            HeaderMap::new(),
        )
    };
    let slots = server.state.epub_entry_slots.clone();
    let every_slot = EPUB_ENTRY_CONCURRENCY as u32;
    let all_returned = || async {
        drop(
            tokio::time::timeout(Duration::from_secs(10), slots.acquire_many(every_slot))
                .await
                .expect("every slot is returned")
                .unwrap(),
        );
    };

    let busy = slots.clone().acquire_many_owned(every_slot).await.unwrap();
    let mut queued = std::pin::pin!(request());
    let mut abandoned = Box::pin(request());
    tokio::select! {
        biased;
        _ = &mut queued => panic!("an entry was read without a slot"),
        _ = &mut abandoned => panic!("an entry was read without a slot"),
        () = std::future::ready(()) => {}
    }
    drop(abandoned);
    drop(busy);

    let response = queued.await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    // The chapter cannot be decompressed ahead of its reader, so the slot
    // stays taken for as long as the body is outstanding.
    assert_eq!(slots.available_permits(), EPUB_ENTRY_CONCURRENCY - 1);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(epub)).unwrap();
    let mut expected = Vec::new();
    std::io::Read::read_to_end(
        &mut archive.by_name(LARGE_EPUB_CHAPTER).unwrap(),
        &mut expected,
    )
    .unwrap();
    assert!(body == expected, "the chapter arrives whole and in order");
    all_returned().await;

    let unread = request().await.unwrap();
    assert_eq!(slots.available_permits(), EPUB_ENTRY_CONCURRENCY - 1);
    drop(unread);
    all_returned().await;
}

/// A reader may keep a slot for as long as they go on taking a chapter, so
/// one account is only ever given some of them: its further requests wait on
/// its own, and another reader's chapter is not kept behind them.
#[tokio::test]
async fn one_account_cannot_hold_every_epub_entry_slot() {
    let chapter = "<p>The meadow was quiet in the early morning light.</p>".repeat(20_000);
    let epub = alignment::build_test_epub_with_text(&chapter, "<p>Later chapter</p>");
    let (server, token, book_id, companion) = server_with_epub(epub).await;
    server.add_reader(&token, "second-reader").await;
    let (owner, reader) = {
        let users = server.state.users.read().await;
        let account = |name: &str| {
            AuthUser::from(
                users
                    .users
                    .iter()
                    .find(|user| user.username == name)
                    .unwrap(),
            )
        };
        (account("owner"), account("second-reader"))
    };
    let request = |account: &AuthUser| {
        get_epub_entry(
            State(server.state.clone()),
            Extension(account.clone()),
            Path((
                book_id.clone(),
                companion.clone(),
                LARGE_EPUB_CHAPTER.to_string(),
            )),
            HeaderMap::new(),
        )
    };
    let slots = server.state.epub_entry_slots.clone();
    let left_for_others = EPUB_ENTRY_CONCURRENCY - EPUB_ENTRY_ACCOUNT_CONCURRENCY;

    let mut unread = Vec::new();
    for _ in 0..EPUB_ENTRY_ACCOUNT_CONCURRENCY {
        unread.push(request(&owner).await.unwrap());
    }
    assert_eq!(slots.available_permits(), left_for_others);

    let mut waiting = std::pin::pin!(request(&owner));
    tokio::select! {
        biased;
        _ = &mut waiting => panic!("an account was given more than its share of the slots"),
        () = std::future::ready(()) => {}
    }
    assert_eq!(slots.available_permits(), left_for_others);

    let response = request(&reader).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();

    unread.pop();
    assert_eq!(waiting.await.unwrap().status(), StatusCode::OK);
}

/// A member that no longer matches its checksum must fail the transfer; a
/// response that simply ended would be shown to the reader as the chapter.
#[tokio::test]
async fn a_damaged_epub_entry_fails_rather_than_ending_short() {
    let (server, book_id, companion, mut epub) = server_with_large_epub_chapter().await;
    let damaged_at = {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&epub)).unwrap();
        let entry = archive.by_name(LARGE_EPUB_CHAPTER).unwrap();
        entry.data_start().unwrap() + entry.compressed_size() / 2
    };
    epub[damaged_at as usize] ^= 0xff;
    std::fs::write(server.library_root.join("Book 00/Book 00.epub"), epub).unwrap();

    let owner = AuthUser::from(&server.state.users.read().await.users[0]);
    let response = get_epub_entry(
        State(server.state.clone()),
        Extension(owner),
        Path((book_id, companion, LARGE_EPUB_CHAPTER.to_string())),
        HeaderMap::new(),
    )
    .await
    .unwrap();

    assert!(
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .is_err()
    );
}

/// A picture that fills its last chunk exactly reaches its end, and with it
/// its checksum, only on the read after. Over a real connection the response
/// is complete the moment its declared length has gone out, and nothing found
/// afterwards can take it back.
#[tokio::test]
async fn a_damaged_epub_entry_that_fills_its_last_chunk_is_not_sent_as_complete() {
    use std::io::Write;
    const PICTURE: &str = "OEBPS/images/plate.png";
    let picture: Vec<u8> = (0..2 * EPUB_ENTRY_CHUNK_BYTES)
        .map(|index| (index % 251) as u8)
        .collect();
    let mut writer = zip::ZipWriter::new_append(std::io::Cursor::new(
        alignment::build_test_epub_with_text("<p>Chapter</p>", "<p>Later chapter</p>"),
    ))
    .unwrap();
    // Stored, so that only the checksum can tell the damage.
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file(PICTURE, stored).unwrap();
    writer.write_all(&picture).unwrap();
    let mut epub = writer.finish().unwrap().into_inner();
    let (server, token, book_id, companion) = server_with_epub(epub.clone()).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = server.router.clone();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let client = http_client_builder().build().unwrap();
    let fetch = || async {
        client
            .get(format!(
                "http://{address}/api/books/{book_id}/companions/{companion}/entries/{PICTURE}"
            ))
            .bearer_auth(&token)
            .send()
            .await
    };

    let intact = fetch().await.unwrap();
    assert_eq!(intact.status().as_u16(), 200);
    assert!(intact.bytes().await.unwrap() == picture);

    let last_byte = {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&epub)).unwrap();
        let entry = archive.by_name(PICTURE).unwrap();
        entry.data_start().unwrap() + entry.size() - 1
    };
    epub[last_byte as usize] ^= 0xff;
    std::fs::write(server.library_root.join("Book 00/Book 00.epub"), epub).unwrap();
    // The corrupt body can close the connection before headers are flushed.
    // Either phase must fail, rather than delivering the complete picture.
    let received = match fetch().await {
        Ok(damaged) => {
            assert_eq!(damaged.status().as_u16(), 200);
            damaged.bytes().await
        }
        Err(error) => Err(error),
    };
    serving.abort();
    assert!(
        received.is_err(),
        "a damaged picture arrived as a whole one"
    );
}

/// Text that compression cannot fold away, so a compressed response is taken
/// at about the pace its member is read.
fn incompressible_text(length: usize) -> String {
    use std::fmt::Write;
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut text = String::with_capacity(length + 16);
    while text.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        write!(text, "{state:016x}").unwrap();
    }
    text
}

/// A reader who stops taking a chapter loses the slot, and on coming back
/// must not be told that what they hold is the whole of it. Compressed, a
/// chapter cut off there would otherwise end as cleanly as a complete one.
#[tokio::test]
async fn a_stalled_epub_entry_gives_up_its_slot_and_fails_when_the_reader_returns() {
    use axum::body::HttpBody;
    let chapter = incompressible_text(4 * 1024 * 1024);
    let epub = alignment::build_test_epub_with_text(&chapter, "<p>Later chapter</p>");
    let (server, token, book_id, companion) = server_with_epub(epub).await;
    let mut request = Request::builder()
        .uri(format!(
            "/api/books/{book_id}/companions/{companion}/entries/{LARGE_EPUB_CHAPTER}"
        ))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::ACCEPT_ENCODING, "gzip")
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            51234,
        ))));
    let response = server.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
    let mut body = response.into_body();
    std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context))
        .await
        .expect("the chapter has begun")
        .unwrap();

    // Nothing more is taken. The worker fills what little room there is and
    // waits; only the clock can release it.
    let slots = server.state.epub_entry_slots.clone();
    assert_eq!(slots.available_permits(), EPUB_ENTRY_CONCURRENCY - 1);
    tokio::time::pause();
    while slots.available_permits() < EPUB_ENTRY_CONCURRENCY {
        tokio::time::advance(EPUB_ENTRY_STALL).await;
    }
    tokio::time::resume();

    assert!(
        axum::body::to_bytes(body, usize::MAX).await.is_err(),
        "a chapter cut short arrived as a whole one"
    );
}

/// Signing in to an account one holds must not reset the per-address counter,
/// or guesses at other accounts could be interleaved with a real sign-in to
/// stay under the address limit forever.
#[tokio::test]
async fn successful_login_keeps_the_address_throttle() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;

    let address = std::net::IpAddr::from([127, 0, 0, 1]);
    // One short of the address limit, counting mallory's own mistyped attempt
    // below, so the real sign-in is still allowed.
    let guesses = super::LOGIN_IP_MAX_FAILURES - 2;
    for index in 0..guesses {
        let keys = super::LoginThrottleKeys::new(address, &format!("victim-{index}"));
        super::record_login_failures(&server.state, keys.all()).await;
    }
    let mallory = super::LoginThrottleKeys::new(address, "mallory");
    super::record_login_failures(&server.state, mallory.all()).await;

    server.add_reader(&owner, "mallory").await;

    let attempts = server.state.login_attempts.lock().await;
    assert_eq!(
        attempts.get(&mallory.ip).map(|throttle| throttle.failures),
        Some(guesses + 1),
        "the address counter survives the sign-in"
    );
    assert!(!attempts.contains_key(&mallory.account));
    // Clearing the username counter would hand everyone guessing at the name
    // a fresh allowance whenever its owner signs in.
    assert!(attempts.contains_key(&mallory.username));
}

async fn user_id(server: &TestServer, username: &str) -> String {
    server
        .state
        .users
        .read()
        .await
        .users
        .iter()
        .find(|user| user.username == username)
        .unwrap()
        .id
        .clone()
}

/// A held session must not buy more guesses at its account's password than
/// the sign-in form gives: wrong current passwords share sign-in's counters.
#[tokio::test]
async fn wrong_current_passwords_count_against_the_sign_in_throttle() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "mallory").await;
    let path = format!("/api/users/{}/password", user_id(&server, "mallory").await);
    let change = |current: &str| {
        server.send_json(
            "POST",
            &path,
            &reader,
            serde_json::json!({
                "currentPassword": current,
                "newPassword": "a-brand-new-password",
            }),
        )
    };

    for attempt in 0..super::LOGIN_MAX_FAILURES {
        let wrong = change(&format!("wrong-guess-{attempt}")).await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "{}", wrong.text());
    }
    let locked = change("reader-password-1234").await;
    assert_eq!(
        locked.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        locked.text()
    );
    let sign_in = sign_in_from(
        &server,
        std::net::IpAddr::from([127, 0, 0, 1]),
        "mallory",
        &super::mint_identity_id(),
    )
    .await
    .unwrap_err();
    // Unlocked, a wrong password is 401: 429 means sign-in is locked too.
    assert_eq!(sign_in.status, StatusCode::TOO_MANY_REQUESTS);
}

/// A correct current password settles like a sign-in: this address's account
/// counter clears and the address and username counters get their charge back.
#[tokio::test]
async fn a_correct_current_password_settles_its_charge_like_a_sign_in() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "mallory").await;
    let keys = super::LoginThrottleKeys::new(std::net::IpAddr::from([127, 0, 0, 1]), "mallory");
    assert!(super::record_login_failures(&server.state, keys.all()).await);

    let changed = server
        .send_json(
            "POST",
            &format!("/api/users/{}/password", user_id(&server, "mallory").await),
            &reader,
            serde_json::json!({
                "currentPassword": "reader-password-1234",
                "newPassword": "a-brand-new-password",
            }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text());

    let attempts = server.state.login_attempts.lock().await;
    assert!(!attempts.contains_key(&keys.account));
    for key in [&keys.ip, &keys.username] {
        assert_eq!(
            attempts.get(key).map(|throttle| throttle.failures),
            Some(1),
            "only the earlier failure remains"
        );
    }
}

/// An administrator setting someone else's password types no password of
/// their own, so their own sign-in counters do not apply.
#[tokio::test]
async fn an_admin_reset_ignores_the_admins_own_throttle() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    server.add_reader(&owner, "mallory").await;
    let keys = super::LoginThrottleKeys::new(std::net::IpAddr::from([127, 0, 0, 1]), "owner");
    for _ in 0..super::LOGIN_MAX_FAILURES {
        assert!(super::record_login_failures(&server.state, keys.all()).await);
    }

    let reset = server
        .send_json(
            "POST",
            &format!("/api/users/{}/password", user_id(&server, "mallory").await),
            &owner,
            serde_json::json!({ "newPassword": "a-brand-new-password" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text());
}

async fn sign_in_from(
    server: &TestServer,
    address: std::net::IpAddr,
    username: &str,
    password: &str,
) -> Result<(super::User, String), super::ApiError> {
    super::authenticate_and_open_session(
        &server.state,
        SocketAddr::new(address, 40_000),
        &HeaderMap::new(),
        super::LoginRequest {
            username: username.to_string(),
            password: password.to_string(),
        },
    )
    .await
}

/// An oversized password is only timed against the dummy hash. Its first
/// characters must not sign in, even when they are the account's password.
#[tokio::test]
async fn an_oversized_password_is_refused_even_when_its_prefix_is_correct() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let password = "p".repeat(super::MAX_PASSWORD_CHARS);
    let created = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({"username": "longpass", "password": password, "isAdmin": false}),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let address = std::net::IpAddr::from([127, 0, 0, 1]);

    let error = sign_in_from(&server, address, "longpass", &format!("{password}x"))
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::UNAUTHORIZED);
    let (user, _) = sign_in_from(&server, address, "longpass", &password)
        .await
        .unwrap();
    assert_eq!(user.username, "longpass");
}

async fn reader_with_generated_password(server: &TestServer, username: &str) -> String {
    let owner = server.setup_owner().await;
    let password = format!("test-{}", super::mint_identity_id());
    let created = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({"username": username, "password": password, "isAdmin": false}),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    password
}

/// Guessing spread across many addresses holds each of them to one guess a
/// window, but cannot keep the account's owner out: a device that has not
/// failed against the name signs in with the right password.
#[tokio::test]
async fn spread_guessing_cannot_lock_the_owner_out() {
    let server = TestServer::start(0).await;
    let password = reader_with_generated_password(&server, "target").await;
    let attacker = |host: u32| {
        std::net::IpAddr::V4(std::net::Ipv4Addr::from(
            u32::from(std::net::Ipv4Addr::new(10, 0, 0, 0)) + host,
        ))
    };
    // Charged the way sign-in admission charges a wrong guess. Fifty real
    // password checks can outlast the lockout window in a debug build.
    for host in 1..=super::LOGIN_ACCOUNT_MAX_FAILURES {
        let keys = super::LoginThrottleKeys::new(attacker(host), "target");
        assert!(super::record_login_failures(&server.state, keys.all()).await);
    }

    // An address that has guessed is refused before its password is checked,
    // even when this guess would have been right.
    let error = sign_in_from(&server, attacker(1), "target", &password)
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS);

    let owner_device = std::net::IpAddr::from([192, 0, 2, 44]);
    let (user, _) = sign_in_from(&server, owner_device, "target", &password)
        .await
        .expect("the owner signs in from a device that has not failed");
    assert_eq!(user.username, "target");

    // The owner signing in does not reopen the name to the guessers.
    let error = sign_in_from(&server, attacker(2), "target", &super::mint_identity_id())
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS);
}

/// Signing in often must not count toward the limit that marks a name as
/// under attack, or an owner's own successes would slow their next typo.
#[tokio::test]
async fn successful_sign_ins_do_not_count_against_the_name() {
    let server = TestServer::start(0).await;
    let password = reader_with_generated_password(&server, "target").await;
    let device = std::net::IpAddr::from([192, 0, 2, 44]);
    for _ in 0..3 {
        sign_in_from(&server, device, "target", &password)
            .await
            .expect("the owner signs in");
    }
    let attempts = server.state.login_attempts.lock().await;
    let failures = |key: &String| attempts.get(key).map_or(0, |throttle| throttle.failures);
    let keys = super::LoginThrottleKeys::new(device, "target");
    assert_eq!(failures(&keys.username), 0);
    assert_eq!(failures(&keys.ip), 0);
}

/// A flood of made-up names that fills the throttle map must not turn into a
/// lockout for everyone else.
#[tokio::test]
async fn a_full_login_throttle_map_still_admits_a_correct_password() {
    let server = TestServer::start(0).await;
    let password = reader_with_generated_password(&server, "target").await;
    let now = super::unix_now_seconds();
    {
        let mut attempts = server.state.login_attempts.lock().await;
        for index in 0..super::LOGIN_THROTTLE_MAX_ENTRIES {
            attempts.insert(
                format!("user:flood-{index}"),
                super::LoginThrottle {
                    failures: 1,
                    last_failure: now,
                    run: 0,
                },
            );
        }
    }

    let address = std::net::IpAddr::from([192, 0, 2, 44]);
    let error = sign_in_from(&server, address, "target", &super::mint_identity_id())
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::UNAUTHORIZED);
    let other = std::net::IpAddr::from([192, 0, 2, 45]);
    sign_in_from(&server, other, "target", &password)
        .await
        .expect("a full map makes room for a new sign-in");
    assert!(server.state.login_attempts.lock().await.len() <= super::LOGIN_THROTTLE_MAX_ENTRIES);
}

/// Under a username attack, one failure is enough to hold an address off, so
/// that single-failure entry must survive a full map. Otherwise newer one-off
/// guesses would push it out and hand the guesser a fresh try.
#[tokio::test]
async fn a_full_login_throttle_map_keeps_holding_guessers_off_an_attacked_name() {
    let server = TestServer::start(0).await;
    let password = reader_with_generated_password(&server, "target").await;
    let attacker = |host: u32| {
        std::net::IpAddr::V4(std::net::Ipv4Addr::from(
            u32::from(std::net::Ipv4Addr::new(10, 0, 0, 0)) + host,
        ))
    };
    // Charged the way sign-in admission charges a wrong guess. Fifty real
    // password checks can outlast the lockout window in a debug build.
    for host in 1..=super::LOGIN_ACCOUNT_MAX_FAILURES {
        let keys = super::LoginThrottleKeys::new(attacker(host), "target");
        assert!(super::record_login_failures(&server.state, keys.all()).await);
    }

    // Make the guessers' entries the oldest single failures, then fill the
    // map with newer ones.
    let now = super::unix_now_seconds();
    {
        let mut attempts = server.state.login_attempts.lock().await;
        for throttle in attempts.values_mut() {
            throttle.last_failure = now - 1;
        }
        for index in attempts.len()..super::LOGIN_THROTTLE_MAX_ENTRIES {
            attempts.insert(
                format!("user:flood-{index}"),
                super::LoginThrottle {
                    failures: 1,
                    last_failure: now,
                    run: 0,
                },
            );
        }
    }

    // Enough new addresses to evict every guesser entry if any could go.
    for host in 1..=40u8 {
        let newcomer = std::net::IpAddr::from([192, 0, 2, host]);
        let keys = super::LoginThrottleKeys::new(newcomer, &format!("someone-{host}"));
        assert!(super::record_login_failures(&server.state, keys.all()).await);
    }

    let attempts = server.state.login_attempts.lock().await;
    assert!(attempts.len() <= super::LOGIN_THROTTLE_MAX_ENTRIES);
    for host in 1..=super::LOGIN_ACCOUNT_MAX_FAILURES {
        let keys = super::LoginThrottleKeys::new(attacker(host), "target");
        assert!(
            keys.is_locked(&attempts, now),
            "address {host} may guess again"
        );
    }
    drop(attempts);
    let error = sign_in_from(&server, attacker(1), "target", &password)
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS);
}

/// Devices that share an address prefix are still separate devices: one
/// mistyping its way into a lock does not keep another out. On a public IPv6
/// network the per-address counter covers the /64, so a host rotating through
/// its own addresses still meets it.
#[tokio::test]
async fn devices_sharing_a_prefix_do_not_share_a_sign_in_lock() {
    let server = TestServer::start(0).await;
    let password = reader_with_generated_password(&server, "target").await;
    let ipv6 = |text: &str| text.parse::<std::net::IpAddr>().unwrap();
    for (guesser, device) in [
        ("fe80::1", "fe80::2"),
        // Tailscale hands out unique local addresses under fd7a:115c:a1e0::/48.
        ("fd7a:115c:a1e0::1", "fd7a:115c:a1e0::2"),
        ("2001:db8:1:2::1", "2001:db8:1:2::2"),
    ] {
        for _ in 0..super::LOGIN_MAX_FAILURES {
            let error = sign_in_from(&server, ipv6(guesser), "target", &super::mint_identity_id())
                .await
                .unwrap_err();
            assert_eq!(error.status, StatusCode::UNAUTHORIZED);
        }
        let error = sign_in_from(&server, ipv6(guesser), "target", &password)
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS, "{guesser}");
        sign_in_from(&server, ipv6(device), "target", &password)
            .await
            .unwrap_or_else(|_| panic!("{device} is refused after {guesser} locked itself"));
    }

    // One wrong guess from each of many addresses in one public /64 locks
    // that /64, and only that /64.
    for host in 1..=super::LOGIN_IP_MAX_FAILURES {
        let address = ipv6(&format!("2001:db8:9:9::{host:x}"));
        let error = sign_in_from(&server, address, "target", &super::mint_identity_id())
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::UNAUTHORIZED);
    }
    let error = sign_in_from(&server, ipv6("2001:db8:9:9::ffff"), "target", &password)
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS);
    sign_in_from(&server, ipv6("2001:db8:9:a::1"), "target", &password)
        .await
        .expect("a neighbouring /64 is unaffected");
}

#[tokio::test]
async fn update_channel_is_persistent_and_invalid_channels_are_rejected() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    assert_eq!(
        server.get("/api/update/channel", &owner).await.json()["channel"],
        "stable"
    );
    let changed = server
        .send_json(
            "PUT",
            "/api/update/channel",
            &owner,
            serde_json::json!({"channel": "nightly"}),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text());
    let reloaded = updates::UpdateManager::new(
        server.state.database_path.parent().unwrap().to_path_buf(),
        None,
        4000,
    )
    .unwrap();
    assert_eq!(
        reloaded.channel().await.unwrap(),
        update_channel::UpdateChannel::Nightly
    );
    let invalid = server
        .send_json(
            "PUT",
            "/api/update/channel",
            &owner,
            serde_json::json!({"channel": "preview"}),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        server.get("/api/update/channel", &owner).await.json()["channel"],
        "nightly"
    );
    let reverted = server
        .send_json(
            "PUT",
            "/api/update/channel",
            &owner,
            serde_json::json!({"channel": "stable"}),
        )
        .await;
    assert_eq!(reverted.status, StatusCode::OK);
}

#[tokio::test]
async fn sync_queue_restores_ids_order_and_results_and_retries_interrupted_books() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let (first, _) = create_queued_job(&server.state, "sync-generate", Some(book_id.clone())).await;
    let (second, _) =
        create_queued_job(&server.state, "sync-generate", Some("removed-book".into())).await;
    let (invalid, _) =
        create_queued_job(&server.state, "sync-generate", Some("old/id".into())).await;
    let (finished, _) =
        create_queued_job(&server.state, "sync-generate", Some("finished-book".into())).await;
    update_job_running(&server.state, &first).await;
    update_job_finished(&server.state, &finished, "completed", Some(0), None).await;
    let original_time = server.state.jobs.read().await[&first].started_at.clone();
    server.state.jobs = Arc::new(RwLock::new(HashMap::new()));
    crate::sync::restore_queue(&server.state).await.unwrap();
    {
        let jobs = server.state.jobs.read().await;
        assert_eq!(jobs.len(), 4);
        assert_eq!(jobs[&first].started_at, original_time);
        assert!(job_started_timestamp(&jobs[&first]) < job_started_timestamp(&jobs[&second]));
        assert_eq!(jobs[&first].status, "queued");
        assert!(jobs[&first].running_at.is_none());
        assert!(jobs[&first].resume_pending);
        assert!(jobs[&second].resume_pending);
        assert_eq!(jobs[&finished].status, "completed");
        assert!(!jobs[&finished].resume_pending);
    }
    // A disabled runtime keeps the recovered queue visible until enabled.
    crate::sync::resume_queue(&server.state).await;
    assert!(server.state.jobs.read().await[&first].resume_pending);
    let cli = server._root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    server.state.alignment_config = AlignmentConfig::Manual(cli);
    // Recovery revalidates inputs: neither a removed book nor a missing EPUB
    // disappears silently, and failures retain their original job IDs.
    crate::sync::resume_queue(&server.state).await;
    assert_eq!(server.state.jobs.read().await[&first].status, "failed");
    assert_eq!(server.state.jobs.read().await[&second].status, "failed");
    assert_eq!(server.state.jobs.read().await.len(), 4);
    let invalid_job = server.state.jobs.read().await[&invalid].clone();
    assert_eq!(invalid_job.status, "failed");
    assert_eq!(
        invalid_job.error.as_deref(),
        Some("Invalid book ID for sync generation.")
    );
    server.state.jobs = Arc::new(RwLock::new(HashMap::new()));
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert_eq!(server.state.jobs.read().await[&first].status, "failed");
    assert!(!server.state.jobs.read().await[&first].resume_pending);
}

#[tokio::test]
async fn recovery_retries_when_the_runtime_is_disabled_after_its_availability_check() {
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book_id, _) = server.first_book_and_track(&owner).await;
    let cli = server._root.path().join("echogarden");
    fs::write(&cli, b"fixture").await.unwrap();
    server.state.alignment_config = AlignmentConfig::Path(cli);
    {
        let mut library = server.state.library.write().await;
        library.books[0].reading_file = Some(ReadingFile {
            id: "epub".into(),
            file_name: "book.epub".into(),
            extension: "epub".into(),
            content_type: "application/epub+zip".into(),
            url: "/readalong".into(),
        });
        library
            .reading_paths
            .insert("epub".into(), server._root.path().join("missing.epub"));
    }
    let (id, _) = create_queued_job(&server.state, "sync-generate", Some(book_id)).await;
    let (paused, _) =
        create_queued_job(&server.state, "sync-generate", Some("paused-book".into())).await;
    let (invalid, _) =
        create_queued_job(&server.state, "sync-generate", Some("removed-book".into())).await;
    {
        let mut jobs = server.state.jobs.write().await;
        jobs.get_mut(&paused).unwrap().status = "paused".into();
        jobs.get_mut(&paused).unwrap().pause_requested = true;
    }
    crate::sync::save_queue(&server.state, &*server.state.jobs.read().await)
        .await
        .unwrap();
    server.state.jobs = Arc::default();
    crate::sync::restore_queue(&server.state).await.unwrap();

    // Stop at recovery's availability/dispatch boundary, then complete the
    // owner's disable before dispatch takes its lifecycle read lock.
    let pending = server
        .state
        .jobs
        .read()
        .await
        .values()
        .filter(|job| job.resume_pending)
        .cloned()
        .collect();
    assert!(
        server
            .state
            .update_manager
            .sync_addon_runtime(&server.state.alignment_config)
            .await
            .is_some()
    );
    server
        .state
        .update_manager
        .set_sync_addon_enabled(false, &server.state.alignment_config)
        .await
        .unwrap();
    crate::sync::resume_pending_jobs(&server.state, pending).await;
    {
        let jobs = server.state.jobs.read().await;
        assert_eq!(jobs[&id].status, "queued");
        assert!(jobs[&id].resume_pending);
        assert!(jobs[&invalid].resume_pending);
        assert_eq!(jobs[&paused].status, "paused");
        assert!(!jobs[&paused].resume_pending);
    }
    server.state.jobs = Arc::default();
    crate::sync::restore_queue(&server.state).await.unwrap();
    assert!(server.state.jobs.read().await[&id].resume_pending);
    server
        .state
        .update_manager
        .set_sync_addon_enabled(true, &server.state.alignment_config)
        .await
        .unwrap();
    let slot = server
        .state
        .update_manager
        .sync_slots
        .acquire()
        .await
        .unwrap();
    crate::sync::resume_queue(&server.state).await;
    {
        let jobs = server.state.jobs.read().await;
        assert_eq!(jobs.len(), 3);
        assert_eq!(jobs[&id].status, "queued");
        assert!(!jobs[&id].resume_pending);
        assert_eq!(jobs[&invalid].status, "failed");
        assert!(!jobs[&invalid].resume_pending);
        assert_eq!(jobs[&paused].status, "paused");
        assert!(!jobs[&paused].resume_pending);
    }
    let finished = server.state.update_manager.sync_queue_changed.notified();
    tokio::pin!(finished);
    finished.as_mut().enable();
    drop(slot);
    // Missing input files still produce a real failure once work resumes.
    tokio::time::timeout(Duration::from_secs(5), finished)
        .await
        .unwrap();
    let jobs = server.state.jobs.read().await;
    assert_eq!(jobs[&id].status, "failed");
    assert!(jobs[&id].running_at.is_some());
}

#[tokio::test]
async fn a_session_flush_writes_only_the_changed_end_of_the_reading_history() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let session = |id: String| ReadingSession {
        id,
        user_id: "listener".into(),
        book_id: "book".into(),
        work_id: None,
        started_at_ms: 1_772_438_400_000,
        ended_at_ms: 1_772_443_800_000,
        listened_seconds: 5_400.0,
        start_position_seconds: 0.0,
        end_position_seconds: 5_400.0,
        speed: Some(1.25),
        client: Some("web".into()),
        tz_offset_minutes: 0,
        started_on: "2026-03-02".into(),
    };
    let history = &server.state.reading_history;
    history
        .mutate(|history| {
            history.sessions = (0..2_000).map(|n| session(format!("past-{n}"))).collect();
            history.completions = (0..200)
                .map(|n| CompletionEvent {
                    id: format!("finish-{n}"),
                    user_id: "listener".into(),
                    book_id: "book".into(),
                    work_id: None,
                    finished_at_ms: 1_772_443_800_000,
                    source: CompletionSource::Reached,
                    tz_offset_minutes: 0,
                    finished_on: "2026-03-02".into(),
                    snapshot: EditionSnapshot::default(),
                })
                .collect::<Vec<_>>()
                .into();
            Ok(())
        })
        .await
        .unwrap();

    let database = &server.state.database;
    let stored = || async {
        database
            .read(|connection| read_document(connection, READING_HISTORY_DOCUMENT))
            .await
            .unwrap()
            .unwrap()
    };
    let checkpoint = |mode: &'static str| async move {
        let (busy, frames, copied): (i64, usize, usize) = database
            .call(move |connection| {
                connection.query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
            })
            .await
            .unwrap();
        assert_eq!((busy, copied), (0, frames), "{mode} checkpoint");
        frames
    };
    let page_size: usize = database
        .read(|connection| connection.query_row("PRAGMA page_size", [], |row| row.get(0)))
        .await
        .unwrap();
    let pages = stored().await.len() / page_size;
    assert!(pages > 100, "too small to tell a full rewrite apart");

    // Three listeners take turns, so the changed session is not always the
    // last one, and the numbers change how many digits they need.
    let mut open: Vec<_> = (0..3).map(|n| session(format!("open-{n}"))).collect();
    let mut full_rewrites = 0;
    for flush in 0..60_u32 {
        let row = &mut open[flush as usize % 3];
        row.ended_at_ms += 300_000;
        row.listened_seconds += f64::from(flush) / 7.0;
        row.end_position_seconds += 375.5;
        assert_eq!(checkpoint("TRUNCATE").await, 0);
        persist_sessions(&server.state, vec![row.clone()]).await;
        let frames = checkpoint("PASSIVE").await;
        assert!(frames > 0, "flush {flush} wrote nothing");
        if frames > pages / 2 {
            full_rewrites += 1;
        } else {
            assert!(frames <= 6, "flush {flush} wrote {frames} pages");
        }
    }
    // One when the padding fills up; two if the length wavers around it.
    assert!(full_rewrites <= 2, "{full_rewrites} full rewrites");

    let on_disk: serde_json::Value = serde_json::from_str(&stored().await).unwrap();
    let sessions = on_disk["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2_003);
    assert_eq!(
        sessions[2_000..],
        *serde_json::to_value(&open).unwrap().as_array().unwrap()
    );
    let kept = serde_json::to_value(&*history.read().await).unwrap();
    assert_eq!(on_disk, kept);
    let backup = server.get("/api/admin/backup", &owner).await.json();
    assert_eq!(backup["data"]["documents"][READING_HISTORY_DOCUMENT], kept);
}

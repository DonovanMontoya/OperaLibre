use super::*;

#[tokio::test]
async fn libro_status_only_needs_the_library_when_an_account_has_books() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let me = server.get("/api/auth/me", &owner).await.json();
    let id = me["id"].as_str().unwrap();
    let path = account_path(&server.state, id);
    let (job_id, _) = create_queued_job(
        &server.state,
        "libro-refresh",
        Some(format!("libro:{id}:refresh")),
    )
    .await;
    let empty = serde_json::json!({
        "email": "empty@example.test", "token": "fixture", "books": [],
        "nickname": "First", "synced_at": "123"
    });

    let mut writer = server.state.library.write().await;
    for connected in [false, true] {
        if connected {
            write_json_atomic(&path, &empty).await.unwrap();
        }
        let status =
            tokio::time::timeout(Duration::from_secs(5), server.get("/api/me/libro", &owner))
                .await
                .expect("an empty purchase list waited for the library")
                .json();
        assert_eq!(status["connected"], connected);
        assert_eq!(status["books"], serde_json::json!([]));
        assert_eq!(status["jobs"][0]["id"], job_id);
        if connected {
            assert_eq!(status["accounts"][0]["nickname"], "First");
            assert_eq!(status["syncedAt"], "123");
        }
    }

    // A later account can still have a purchase matching a local book.
    let local_id = writer.books[0].id.clone();
    writer.book_paths.insert(
        local_id.clone(),
        server.library_root.join("Libro.fm [9780000000001]"),
    );
    drop(writer);
    let other = serde_json::json!({
        "email": "second@example.test", "token": "fixture",
        "books": [{"isbn":"9780000000001","title":"Fixture"}]
    });
    write_json_atomic(&path, &serde_json::json!([empty, other]))
        .await
        .unwrap();
    let status = server.get("/api/me/libro", &owner).await.json();
    assert_eq!(status["books"][0]["localBookId"], local_id);
}

#[tokio::test]
async fn libro_nicknames_are_private_persistent_and_do_not_change_purchase_identity() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "nickname-reader").await;
    let user = server.get("/api/auth/me", &reader).await.json();
    let path = account_path(&server.state, user["id"].as_str().unwrap());
    let legacy = serde_json::json!({"email":"reader@example.test","token":"private-token", "books":[{"isbn":"9780000000001","title":"Fixture"}],"synced_at":"123"});
    write_json_atomic(&path, &legacy).await.unwrap();
    let update = serde_json::json!({"email":"READER@example.test","nickname":"  Personal  "});
    assert_eq!(
        server
            .send_json("PATCH", "/api/me/libro", &owner, update.clone())
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .send_json("PATCH", "/api/me/libro", &reader, update)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let status = server.get("/api/me/libro", &reader).await;
    assert_eq!(status.json()["accounts"][0]["nickname"], "Personal");
    assert_eq!(
        status.json()["books"][0]["accountEmail"],
        "reader@example.test"
    );
    assert!(!status.text().contains("private-token"));
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).await.unwrap()).unwrap();
    assert_eq!(stored[0]["token"], legacy["token"]);
    assert_eq!(stored[0]["synced_at"], "123");
    assert_eq!(stored[0]["books"][0]["isbn"], "9780000000001");
    for nickname in ["x".repeat(81), "bad\nname".into()] {
        assert_eq!(
            server
                .send_json(
                    "PATCH",
                    "/api/me/libro",
                    &reader,
                    serde_json::json!({"email":"reader@example.test","nickname":nickname})
                )
                .await
                .status,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        server.get("/api/me/libro", &reader).await.json()["accounts"][0]["nickname"],
        "Personal"
    );
    assert_eq!(
        server
            .send_json(
                "PATCH",
                "/api/me/libro",
                &reader,
                serde_json::json!({"email":"reader@example.test","nickname":""})
            )
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.get("/api/me/libro", &reader).await.json()["accounts"][0]["nickname"],
        ""
    );
}

#[tokio::test]
async fn libro_owned_import_reuses_existing_audio_and_grants_restricted_reader_access() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "purchaser").await;
    let me = server.get("/api/auth/me", &reader).await.json();
    let user_id = me["id"].as_str().unwrap();
    let restricted = server
        .send_json(
            "PUT",
            &format!("/api/users/{user_id}/book-access"),
            &owner,
            serde_json::json!({"allowedBookIds":[]}),
        )
        .await;
    assert_eq!(restricted.status, StatusCode::OK, "{}", restricted.text());
    let book = serde_json::json!({"isbn":"9780000000001","title":"Purchased book","authors":["Libro Author"],"publisher":"Libro Publisher","audiobook_info":{"narrators":["Libro Narrator"],"duration":20}});
    let folder = server.library_root.join("Libro.fm [9780000000001]");
    std::fs::rename(server.library_root.join("Book 00"), &folder).unwrap();
    std::fs::write(folder.join(".libro-book.json"), book.to_string()).unwrap();
    let key: String = Sha256::digest(user_id.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let account_path = server
        ._root
        .path()
        .join("data/libro-accounts")
        .join(format!("{key}.json"));
    write_json_atomic(&account_path, &serde_json::json!({"email":"purchaser@example.test","token":"fixture-token-never-sent","books":[book],"synced_at":null})).await.unwrap();
    assert_eq!(
        server
            .get("/api/books", &reader)
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let catalog = server.get("/api/me/libro", &reader).await;
    assert_eq!(catalog.status, StatusCode::OK);
    assert!(!catalog.text().contains("fixture-token-never-sent"));
    assert!(
        !server.get("/api/me/libro", &owner).await.json()["connected"]
            .as_bool()
            .unwrap()
    );
    let created = server
        .send_json(
            "POST",
            "/api/me/libro/books/9780000000001/import",
            &reader,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let job_id = created.json()["jobId"].as_str().unwrap().to_owned();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let job = server
            .get(&format!("/api/jobs/{job_id}"), &reader)
            .await
            .json();
        if job["status"] == "completed" {
            break;
        }
        assert_ne!(job["status"], "failed", "{job}");
        assert!(tokio::time::Instant::now() < deadline, "import timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let books = server.get("/api/books", &reader).await.json();
    assert_eq!(books.as_array().unwrap().len(), 1);
    assert_eq!(books[0]["title"], "Purchased book");
    assert_eq!(books[0]["author"], "Libro Author");
    assert_eq!(books[0]["metadata"]["publisher"], "Libro Publisher");
    let removed = server
        .send_json("DELETE", "/api/me/libro", &reader, serde_json::json!({}))
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    assert!(!account_path.exists());
    assert!(folder.join("01 Track.wav").exists());
}

#[tokio::test]
async fn libro_import_settings_require_owner_and_readers_cannot_inspect_server_folders() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "libro-reader").await;
    for (method, uri) in [
        ("GET", "/api/libro"),
        ("PUT", "/api/libro"),
        ("POST", "/api/libro/scan"),
    ] {
        let response = server
            .send(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {reader}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"folder":null}"#))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "{method} {uri}: {}",
            response.text()
        );
    }
    let downloads = server._root.path().join("downloads");
    std::fs::create_dir(&downloads).unwrap();
    for folder in [
        "relative/path".to_string(),
        server.library_root.to_string_lossy().into_owned(),
        downloads.to_string_lossy().into_owned(),
    ] {
        let valid = folder == downloads.to_string_lossy();
        let response = server
            .send(
                Request::builder()
                    .method("PUT")
                    .uri("/api/libro")
                    .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({ "folder": folder }).to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            response.status,
            if valid {
                StatusCode::OK
            } else {
                StatusCode::BAD_REQUEST
            },
            "{}",
            response.text()
        );
    }
    let response = server
        .send(
            Request::builder()
                .uri("/api/libro")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.json()["folder"],
        std::fs::canonicalize(&downloads)
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );
    let response = server
        .send(
            Request::builder()
                .method("PUT")
                .uri("/api/libro")
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"folder":null}"#))
                .unwrap(),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.json()["folder"].is_null());
    assert!(downloads.exists());
    let created = server.send_json("POST", "/api/users", &owner,
        serde_json::json!({ "username": "deputy", "password": "deputy-password-1234", "isAdmin": true })).await;
    assert_eq!(created.status, StatusCode::OK);
    let admin = server.add_reader_login("deputy").await;
    assert_eq!(
        server.get("/api/libro", &admin).await.status,
        StatusCode::OK
    );
    assert_eq!(
        server
            .send_json(
                "PUT",
                "/api/libro",
                &admin,
                serde_json::json!({"folder":null})
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn deleting_user_removes_libro_credentials_under_the_account_guard() {
    let server = Arc::new(TestServer::start(1).await);
    let owner = server.setup_owner().await;
    let response = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username":"libro-reader", "password":"reader-password-1234", "isAdmin":false
            }),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    let id = server
        .state
        .users
        .read()
        .await
        .users
        .iter()
        .find(|user| user.username == "libro-reader")
        .unwrap()
        .id
        .clone();
    let credential = libro_account::account_path(&server.state, &id);
    std::fs::create_dir_all(credential.parent().unwrap()).unwrap();
    std::fs::write(
        &credential,
        br#"{"email":"fixture@example.test","token":"fixture-token","books":[],"synced_at":null}"#,
    )
    .unwrap();
    let guard = libro_account::account_guard(&server.state, &id).await;
    let worker = server.clone();
    let deleted_id = id.clone();
    let deletion = tokio::spawn(async move {
        worker
            .send_json(
                "DELETE",
                &format!("/api/users/{deleted_id}"),
                &owner,
                serde_json::json!({}),
            )
            .await
    });
    tokio::task::yield_now().await;
    assert!(!deletion.is_finished());
    assert!(credential.exists());
    drop(guard);
    assert_eq!(deletion.await.unwrap().status, StatusCode::OK);
    assert!(!credential.exists());
    assert!(
        !server
            .state
            .users
            .read()
            .await
            .users
            .iter()
            .any(|user| user.id == id)
    );
}

#[tokio::test]
async fn deleted_user_activity_is_removed_from_cache_database_and_backup() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let deleted = server.add_reader(&owner, "deleted-reader").await;
    let survivor = server.add_reader(&owner, "surviving-reader").await;
    let deleted_auth = resolve_session(&server.state, &deleted).await.unwrap();
    let survivor_auth = resolve_session(&server.state, &survivor).await.unwrap();
    record_activity(&server.state, &deleted_auth.id, 7200.0, 0).await;
    record_activity(&server.state, &survivor_auth.id, 3600.0, 0).await;
    let before = server.get("/api/profile/stats", &survivor).await;
    assert_eq!(before.status, StatusCode::OK);
    assert_eq!(before.json()["totalHoursRead"], 1.0);
    let survivor_days = server.state.activity.read().await.by_user[&survivor_auth.id].clone();

    let deletion = server
        .send_json(
            "DELETE",
            &format!("/api/users/{}", deleted_auth.id),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(deletion.status, StatusCode::OK, "{}", deletion.text());
    assert_eq!(
        server.get("/api/profile/stats", &deleted).await.status,
        StatusCode::UNAUTHORIZED
    );
    let cached = server.state.activity.read().await.clone();
    assert!(!cached.by_user.contains_key(&deleted_auth.id));
    assert_eq!(cached.by_user[&survivor_auth.id], survivor_days);
    let stored = server
        .state
        .database
        .call(|connection| {
            read_activity_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    assert!(!stored.by_user.contains_key(&deleted_auth.id));
    assert_eq!(stored.by_user[&survivor_auth.id], survivor_days);
    let backup = server.get("/api/admin/backup", &owner).await;
    assert_eq!(backup.status, StatusCode::OK, "{}", backup.text());
    let activity = &backup.json()["data"]["activity"];
    assert!(activity.get(&deleted_auth.id).is_none());
    assert_eq!(
        activity[&survivor_auth.id],
        serde_json::json!(survivor_days)
    );
    let after = server.get("/api/profile/stats", &survivor).await;
    assert_eq!(after.status, StatusCode::OK);
    assert_eq!(after.json(), before.json());
}

#[tokio::test]
async fn deleted_user_activity_stays_absent_after_late_progress_bookkeeping() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "late-reader").await;
    // Middleware gives an admitted request this owned snapshot, which can
    // outlive the account while the request waits to record its checkpoint.
    let auth = resolve_session(&server.state, &reader).await.unwrap();
    let book = server.state.library.read().await.books[0].clone();
    let previous = fresh_progress(&book, &book.tracks[0], None, unix_now_millis() - 1000);
    let mut saved = previous.clone();
    saved.position_seconds = 1.0;
    saved.book_position_seconds = 1.0;
    saved.updated_at = unix_now_millis().to_string();
    assert_eq!(
        plausible_listened_delta(Some(&previous), &saved, false),
        1.0
    );

    let deletion = server
        .send_json(
            "DELETE",
            &format!("/api/users/{}", auth.id),
            &owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(deletion.status, StatusCode::OK, "{}", deletion.text());
    record_progress_bookkeeping(
        &server.state,
        &auth,
        &book,
        &saved,
        Some(&previous),
        ProgressBookkeeping {
            intentional_seek: false,
            tz_offset_minutes: Some(0),
            speed: None,
            client: None,
            completion_source: None,
        },
    )
    .await;
    assert!(
        !server
            .state
            .activity
            .read()
            .await
            .by_user
            .contains_key(&auth.id)
    );
    let stored = server
        .state
        .database
        .call(|connection| {
            read_activity_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    assert!(!stored.by_user.contains_key(&auth.id));
    let backup = server.get("/api/admin/backup", &owner).await;
    assert_eq!(backup.status, StatusCode::OK, "{}", backup.text());
    assert!(backup.json()["data"]["activity"].get(&auth.id).is_none());
}

/// A server whose Libation is the fake CLI from the unit tests, which lists
/// whatever `libation-export.json` in the returned directory holds.
#[cfg(unix)]
fn fake_libation_server() -> (TestServer, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let export = root.path().join("libation-export.json");
    let library_root = state.library_root.clone();
    let server = TestServer {
        router: build_router(state.clone(), None, &[]).unwrap(),
        state,
        library_root,
        _root: root,
    };
    (server, export)
}

#[cfg(unix)]
async fn approval_reader_with_no_books(server: &TestServer, owner: &str) -> String {
    let reader = server.add_reader(owner, "approval-reader").await;
    let me = server.get("/api/auth/me", &reader).await.json();
    assert_eq!(me["libationAccess"], "approval");
    let restricted = server
        .send_json(
            "PUT",
            &format!("/api/users/{}/book-access", me["id"].as_str().unwrap()),
            owner,
            serde_json::json!({ "allowedBookIds": [] }),
        )
        .await;
    assert_eq!(restricted.status, StatusCode::OK, "{}", restricted.text());
    reader
}

#[cfg(unix)]
#[tokio::test]
async fn approvers_see_the_audible_title_not_the_one_a_requester_sends() {
    let (server, export) = fake_libation_server();
    std::fs::write(
        &export,
        r#"[{"Audible Product Id":"B000HIDE01","Title":"The Hidden Book"}]"#,
    )
    .unwrap();
    let owner = server.setup_owner().await;
    let reader = approval_reader_with_no_books(&server, &owner).await;

    let created = server
        .send_json(
            "POST",
            "/api/libation/requests/B000HIDE01",
            &reader,
            serde_json::json!({ "title": "A Harmless Picture Book" }),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    assert_eq!(created.json()["title"], "The Hidden Book");
    assert_eq!(created.json()["status"], "pending");

    for token in [&reader, &owner] {
        let listed = server.get("/api/libation/requests", token).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
        let titles = listed
            .json()
            .as_array()
            .unwrap()
            .iter()
            .map(|request| request["title"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(titles, vec!["The Hidden Book".to_string()]);
    }
    let stored = server.state.libation_requests.read().await;
    assert_eq!(stored.requests.len(), 1);
    assert_eq!(stored.requests[0].title, "The Hidden Book");
}

#[cfg(unix)]
#[tokio::test]
async fn a_request_for_a_title_outside_the_audible_library_is_refused() {
    let (server, export) = fake_libation_server();
    std::fs::write(
        &export,
        r#"[{"Audible Product Id":"B000HIDE01","Title":"The Hidden Book"}]"#,
    )
    .unwrap();
    let owner = server.setup_owner().await;
    let reader = approval_reader_with_no_books(&server, &owner).await;

    let refused = server
        .send_json(
            "POST",
            "/api/libation/requests/B000ELSE01",
            &reader,
            serde_json::json!({ "title": "The Hidden Book" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
    assert!(
        server
            .state
            .libation_requests
            .read()
            .await
            .requests
            .is_empty()
    );
}

use super::*;

// ---------------------------------------------------------------------------
// Progress, through the real route
// ---------------------------------------------------------------------------

#[tokio::test]
async fn linked_redownload_shows_finished_without_reusing_the_old_playback_position() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "other-reader").await;
    let books = server.get("/api/books", &owner).await.json();
    let first = books[0]["id"].as_str().unwrap();
    let replacement = books[1]["id"].as_str().unwrap();
    let work_store = server.get("/api/works", &owner).await.json();
    let work_id = work_store["works"]
        .as_array()
        .unwrap()
        .iter()
        .find(|work| {
            work["bookIds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == first)
        })
        .unwrap()["id"]
        .as_str()
        .unwrap();

    for (path, body) in [
        ("completion", serde_json::json!({"finished": true})),
        ("rating", serde_json::json!({"rating": "liked"})),
    ] {
        let response = server
            .send_json("PUT", &format!("/api/books/{first}/{path}"), &owner, body)
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    }
    let linked = server
        .send_json(
            "POST",
            "/api/works/link",
            &owner,
            serde_json::json!({"bookId": replacement, "workId": work_id}),
        )
        .await;
    assert_eq!(linked.status, StatusCode::OK, "{}", linked.text());

    let listed = server.get("/api/books", &owner).await.json();
    let replacement_row = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|book| book["id"] == replacement)
        .unwrap();
    assert_eq!(replacement_row["progress"]["status"], "finished");
    assert_eq!(replacement_row["progress"]["bookPositionSeconds"], 0.0);
    assert_eq!(
        server
            .get(&format!("/api/books/{replacement}"), &owner)
            .await
            .json()["progress"]["status"],
        "finished"
    );
    assert!(
        server
            .get(&format!("/api/books/{replacement}/progress"), &owner)
            .await
            .json()
            .is_null()
    );

    let other_view = server
        .get(&format!("/api/books/{replacement}"), &reader)
        .await
        .json();
    assert!(other_view["progress"].is_null());
    assert_eq!(other_view["sharedProgress"][0]["status"], "finished");
    assert_eq!(other_view["sharedProgress"][0]["rating"], "liked");
    let page = server
        .get(&format!("/api/books?limit=1&cursor={first}"), &reader)
        .await
        .json();
    assert_eq!(page[0]["id"], replacement);
    assert_eq!(page[0]["sharedProgress"], other_view["sharedProgress"]);

    // The original edition is outside this Audiobookshelf page. Its finish
    // still belongs to the owner and must not become the other reader's.
    let page = server
        .get("/abs/api/libraries/operalibre/items?limit=1&page=1", &owner)
        .await
        .json();
    let detail = format!("/abs/api/items/{replacement}");
    let item = server.get(&detail, &owner).await.json();
    for edition in [&page["results"][0], &item] {
        assert_eq!(edition["id"], replacement);
        assert_eq!(edition["isFinished"], true);
        assert_eq!(edition["userMediaProgress"]["currentTime"], 0.0);
    }
    let other_item = server.get(&detail, &reader).await.json();
    assert_eq!(other_item["id"], replacement);
    assert!(other_item["userMediaProgress"].is_null());

    for (listener, status) in [(&owner, "finished"), (&reader, "notStarted")] {
        let agent = create_agent(&server, listener, &["library", "progress"]).await;
        let (failed, detail) = call_agent_tool(
            &server,
            &agent,
            "get_book",
            serde_json::json!({"bookId": replacement}),
        )
        .await;
        assert!(!failed, "{detail}");
        assert_eq!(detail["status"], status);
    }

    let unmarked = server
        .send_json(
            "PUT",
            &format!("/api/books/{replacement}/completion"),
            &owner,
            serde_json::json!({"finished": false}),
        )
        .await;
    assert_eq!(unmarked.status, StatusCode::OK, "{}", unmarked.text());
    assert_eq!(
        server
            .get(&format!("/api/books/{replacement}"), &owner)
            .await
            .json()["progress"]["status"],
        "notStarted"
    );
    assert_eq!(
        server.get(&detail, &owner).await.json()["isFinished"],
        false
    );
}

#[tokio::test]
async fn a_single_book_read_rechecks_edition_links_after_a_restore() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let state = &server.state;
    let auth = AuthUser::from(&state.users.read().await.users[0]);
    let mut restored = state.works.read().await.clone();
    let requested = restored.works[0].book_ids[0].clone();
    let original = &restored.works[1].book_ids[0];
    let marked = server
        .send_json(
            "PUT",
            &format!("/api/books/{original}/completion"),
            &owner,
            serde_json::json!({"finished": true}),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK);
    let book = state.library.read().await.book(&requested).unwrap().clone();
    let selected = [&book];
    let load = || ReaderProgress::load(state, &auth, &selected);
    assert!(load().await.unwrap().for_book(&book).is_none());

    // Pause a lookup at the database gate, then publish a second matching
    // work without removing the first mapping, as can happen on restore.
    let gate = state.database.quiesce_state().await;
    let pending = load();
    tokio::pin!(pending);
    tokio::select! {
        biased;
        _ = &mut pending => panic!("lookup passed the restore gate"),
        _ = std::future::ready(()) => {}
    }
    restored.works[1].book_ids.push(requested);
    tokio::time::timeout(Duration::from_secs(5), state.works.adopt_restored(restored))
        .await
        .expect("the pending read must have released the works lock");
    drop(gate);

    // Both the interrupted read and a fresh lookup see the other finish.
    for result in [pending.await, load().await] {
        let progress = result.unwrap().for_book(&book).unwrap();
        assert_eq!(progress.status, BookProgressStatus::Finished);
        assert_eq!(progress.book_position_seconds, 0.0);
    }
}

#[tokio::test]
async fn marking_finished_changes_status_without_inventing_a_read_date() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    // Keep the fixture above the server's 30-second natural-finish window so
    // position zero is unambiguously not finished.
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
    let library = server.get("/api/books", &token).await.json();
    let book = &library.as_array().unwrap()[0];
    let book_id = book["id"].as_str().unwrap();
    let final_track = book["tracks"].as_array().unwrap().last().unwrap();
    let final_track_id = final_track["id"].as_str().unwrap();
    let final_track_duration = final_track["durationSeconds"].as_f64().unwrap();
    let book_duration = book["durationSeconds"].as_f64().unwrap();

    let marked = server
        .send_json(
            "PUT",
            &format!("/api/books/{book_id}/completion"),
            &token,
            serde_json::json!({ "finished": true, "tzOffsetMinutes": -240 }),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{}", marked.text());
    assert_eq!(marked.json()["status"], "finished");
    assert_eq!(
        server
            .get("/api/profile/completions", &token)
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        0,
        "a status-only change was presented as a completion today"
    );
    assert_eq!(
        server.get("/api/profile/stats", &token).await.json()["booksFinished"],
        1,
        "the library status itself should still change"
    );

    // Reaching the end later must record the real completion even though the
    // prior status-only override still says finished.
    let reached = server
        .send_json(
            "PUT",
            &format!("/api/books/{book_id}/completion"),
            &token,
            serde_json::json!({
                "finished": true,
                "trackId": final_track_id,
                "positionSeconds": final_track_duration,
                "bookPositionSeconds": book_duration,
                "durationSeconds": final_track_duration,
                "tzOffsetMinutes": -240
            }),
        )
        .await;
    assert_eq!(reached.status, StatusCode::OK, "{}", reached.text());
    let completions = server.get("/api/profile/completions", &token).await.json();
    assert_eq!(completions.as_array().unwrap().len(), 1);
    assert_eq!(completions[0]["source"], "reached");
}

#[tokio::test]
async fn solo_finish_feed_does_not_wait_for_reading_history() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let me = server.get("/api/auth/me", &owner).await.json();
    assert_eq!(me["shareProgress"], true);
    assert_eq!(me["notifyFinishes"], true);

    // Queue a writer behind an existing reader. Tokio makes new readers
    // wait for that writer, so the feed can only finish if it skips history.
    let history = &server.state.reading_history;
    let snapshot = history.read().await;
    let get = server.get("/api/activity/finishes", &owner);
    let response = tokio::select! {
        biased;
        () = history.adopt_restored(snapshot.clone()) => panic!("writer passed a held read lock"),
        result = tokio::time::timeout(Duration::from_secs(5), get) => {
            result.expect("the only listener cannot receive anyone else's finishes")
        }
    };
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.json(),
        serde_json::json!({"entries": [], "unseenCount": 0, "latestId": null})
    );
}

#[tokio::test]
async fn finish_feed_only_writes_history_when_the_seen_marker_advances() {
    let server = TestServer::start(3).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "feed-reader").await;
    let me = server.get("/api/auth/me", &owner).await.json();
    let owner_id = me["id"].as_str().unwrap();
    let books = server.state.library.read().await.books.clone();
    for book in &books {
        record_completion(&server.state, owner_id, book, CompletionSource::Reached, 0).await;
    }

    let feed = server.get("/api/activity/finishes", &reader).await.json();
    assert_eq!(feed["unseenCount"], 3);
    let entries = &feed["entries"];
    let newest = entries[0]["id"].as_str().unwrap();
    let middle = entries[1]["id"].as_str().unwrap();
    let oldest = entries[2]["id"].as_str().unwrap();
    for (id, unseen, changed) in [
        ("unknown", 3, false),
        (oldest, 2, true),
        (middle, 1, true),
        (middle, 1, false),
        (oldest, 1, false),
        ("unknown", 1, false),
        (newest, 0, true),
    ] {
        let before = server.state.reading_history.stamp();
        let response = server
            .send_json(
                "POST",
                "/api/activity/finishes/seen",
                &reader,
                serde_json::json!({"eventId": id}),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
        assert_eq!(response.json()["unseenCount"], unseen);
        assert_eq!(server.state.reading_history.stamp() != before, changed);
    }
}

#[tokio::test]
async fn progress_route_enforces_forward_stale_regression_seek_and_clock_skew_rules() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;

    // Forward progress is saved and reflected in the listing.
    save_position(&server, &token, &book, &track, 2.0, serde_json::json!({})).await;
    let saved = save_position(&server, &token, &book, &track, 6.0, serde_json::json!({})).await;
    assert!((saved["bookPositionSeconds"].as_f64().unwrap() - 6.0).abs() < 0.001);
    let books = server.get("/api/books", &token).await.json();
    let progress = &books.as_array().unwrap()[0]["progress"];
    assert!((progress["bookPositionSeconds"].as_f64().unwrap() - 6.0).abs() < 0.001);

    // An offline queue flushing an hour-old checkpoint cannot roll back.
    let stale = save_position(
        &server,
        &token,
        &book,
        &track,
        1.0,
        serde_json::json!({ "updatedAtMs": unix_now_millis() - 3_600_000 }),
    )
    .await;
    assert!(
        (stale["bookPositionSeconds"].as_f64().unwrap() - 6.0).abs() < 0.001,
        "a stale checkpoint overwrote a newer position"
    );

    // An unflagged backwards jump is refused, while a deliberate seek is honored.
    let drifted = save_position(&server, &token, &book, &track, 0.5, serde_json::json!({})).await;
    assert!(
        (drifted["bookPositionSeconds"].as_f64().unwrap() - 6.0).abs() < 0.001,
        "an unflagged backwards jump was accepted"
    );
    let sought = save_position(
        &server,
        &token,
        &book,
        &track,
        0.5,
        serde_json::json!({ "intentionalSeek": true }),
    )
    .await;
    assert!(
        (sought["bookPositionSeconds"].as_f64().unwrap() - 0.5).abs() < 0.001,
        "a deliberate seek backwards was refused"
    );

    // A device a year in the future cannot lock out a healthy device.
    save_position(
        &server,
        &token,
        &book,
        &track,
        2.0,
        serde_json::json!({ "updatedAtMs": unix_now_millis() + 31_536_000_000 }),
    )
    .await;
    let later = save_position(&server, &token, &book, &track, 6.5, serde_json::json!({})).await;
    assert!(
        (later["bookPositionSeconds"].as_f64().unwrap() - 6.5).abs() < 0.001,
        "a future-skewed clock locked out a healthy device"
    );
}

async fn mark_finished(server: &TestServer, token: &str, book: &str, finished: bool) -> i64 {
    let marked = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/completion"),
            token,
            serde_json::json!({ "finished": finished }),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{}", marked.text());
    let listed = server.get("/api/books", token).await.json();
    let mark = &marked.json()["finishedMarkedAt"];
    assert_eq!(&listed[0]["progress"]["finishedMarkedAt"], mark);
    mark.as_i64().unwrap_or(0)
}

#[tokio::test]
async fn a_restart_sent_late_does_not_undo_a_finish_it_had_not_seen() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let place = save_position(&server, &token, &book, &track, 6.0, serde_json::json!({})).await;
    let first = mark_finished(&server, &token, &book, true).await;
    let restart = |seen: i64, base: &serde_json::Value| {
        serde_json::json!({
            "baseUpdatedAt": base,
            "updatedAtMs": unix_now_millis(),
            "sentAtMs": unix_now_millis(),
            "intentionalSeek": true,
            "intentionalRegression": true,
            "seenFinishedMark": seen
        })
    };
    assert_eq!(mark_finished(&server, &token, &book, false).await, 0);
    tokio::time::sleep(Duration::from_millis(5)).await;
    let second = mark_finished(&server, &token, &book, true).await;
    assert_ne!(first, second);

    // The listener started over under the first mark, and listened on.
    let late = restart(first, &place["updatedAt"]);
    let rewound = save_position(&server, &token, &book, &track, 1.0, late).await;
    assert_eq!(rewound["accepted"], true);
    assert_eq!(rewound["positionSeconds"], 1.0);
    assert_eq!(rewound["finishedOverride"], true);
    assert_eq!(rewound["finishedMarkedAt"], second);

    let restarted = restart(second, &rewound["updatedAt"]);
    let restarted = save_position(&server, &token, &book, &track, 0.0, restarted).await;
    assert!(
        restarted.get("finishedOverride").is_none(),
        "starting over under the mark in place still begins a new reading"
    );
}

#[tokio::test]
async fn a_finish_from_another_device_does_not_strand_a_save_whose_reply_was_lost() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let start = save_position(&server, &token, &book, &track, 1.0, serde_json::json!({})).await;
    let recorded = |sequence: u64| {
        serde_json::json!({
            "baseUpdatedAt": start["updatedAt"],
            "recording": {"id": "a".repeat(32), "sequence": sequence}
        })
    };
    // The device never hears that this one arrived, so its next save still
    // follows the first revision.
    save_position(&server, &token, &book, &track, 3.0, recorded(1)).await;
    let marked = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/completion"),
            &token,
            serde_json::json!({ "finished": true }),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{}", marked.text());
    let paused = save_position(&server, &token, &book, &track, 6.0, recorded(2)).await;
    assert_eq!(paused["accepted"], true);
    assert_eq!(paused["positionSeconds"], 6.0);
    assert_eq!(paused["finishedOverride"], true);
}

#[tokio::test]
async fn read_saved_progress_only_needs_the_catalogue_for_track_offsets() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let user_id = server.state.users.read().await.users[0].id.clone();
    let book = server.state.library.read().await.books[0].clone();
    let uri = format!("/api/books/{}/progress", book.id);
    let mut expected = save_position(
        &server,
        &token,
        &book.id,
        &book.tracks[1].id,
        3.0,
        serde_json::json!({
            "bookPositionSeconds": 13.0,
            "recording": {"id": "a".repeat(32), "sequence": 1}
        }),
    )
    .await;
    expected.as_object_mut().unwrap().remove("accepted");
    let guard = server.state.library.write().await;
    let response = tokio::time::timeout(Duration::from_secs(5), server.get(&uri, &token))
        .await
        .expect("a saved position must not wait for a catalogue writer");
    drop(guard);
    assert_eq!(response.json(), expected);

    // A legacy checkpoint needs the first track's ten seconds added back.
    let mut legacy: Progress = serde_json::from_value(expected.clone()).unwrap();
    legacy.book_position_seconds = 0.0;
    server
        .state
        .progress
        .set(&user_id, &book.id, legacy)
        .await
        .unwrap();
    assert_eq!(server.get(&uri, &token).await.json(), expected);
}

#[tokio::test]
async fn progress_is_private_to_each_user() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "listener").await;
    let (book, track) = server.first_book_and_track(&owner).await;

    save_position(&server, &owner, &book, &track, 6.2, serde_json::json!({})).await;

    let reader_books = server.get("/api/books", &reader).await.json();
    assert!(
        reader_books.as_array().unwrap()[0]["progress"].is_null(),
        "one user's position leaked into another user's library"
    );
}

// ---------------------------------------------------------------------------
// Authorization, enforced by the typed extractors
// ---------------------------------------------------------------------------

/// Owner-only routes, as `(method, path)`.
const OWNER_ONLY_ROUTES: &[(&str, &str)] = &[
    ("POST", "/api/library/migration/validate"),
    ("GET", "/api/library/migration"),
    ("POST", "/api/library/migration"),
    ("POST", "/api/update/install"),
    ("PUT", "/api/update/channel"),
    ("POST", "/api/frontend-update/install"),
    ("POST", "/api/experimental-features/readalong-sync/install"),
    ("PUT", "/api/experimental-features/readalong-sync/enabled"),
    ("DELETE", "/api/experimental-features/readalong-sync"),
    ("PUT", "/api/users/someone/role"),
    ("PUT", "/api/users/someone/libation-approval"),
];

/// Admin-only routes that a plain reader must never reach.
///
/// A wrong path here cannot silently pass: an unmatched route answers 404 from
/// the API catch-all, which fails the 403 assertion.
const ADMIN_ONLY_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/update/channel"),
    ("GET", "/api/sync-schedules"),
    ("GET", "/api/sync-sweep"),
    ("PUT", "/api/sync-sweep"),
    ("POST", "/api/sync-sweep/run"),
    ("PUT", "/api/sync-schedules/book"),
    ("DELETE", "/api/sync-schedules/book"),
    ("GET", "/api/users"),
    ("POST", "/api/users"),
    ("POST", "/api/library/rescan"),
    ("GET", "/api/jobs"),
    ("GET", "/api/libation/status"),
    ("GET", "/api/libation/setup"),
    ("PUT", "/api/libation/accounts/someone/auto-import"),
    ("GET", "/api/library/faststart"),
    ("GET", "/api/experimental-features/readalong-sync"),
    ("PUT", "/api/users/someone/book-access"),
    ("PUT", "/api/users/someone/libation-access"),
];

#[tokio::test]
async fn owner_only_routes_refuse_a_plain_administrator() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;

    // A second administrator who is not the owner.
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

    for (method, path) in OWNER_ONLY_ROUTES {
        let response = server
            .send_json(method, path, &admin, serde_json::json!({}))
            .await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "{method} {path} was reachable by a non-owner administrator"
        );
    }
}

/// A non-owner administrator cannot mint an approver at creation time: the
/// flag is only persisted when an owner asked for it. Clients that send the
/// field regardless of role keep working, and creating administrators stays
/// owner-only.
#[tokio::test]
async fn a_non_owner_administrator_cannot_mint_a_libation_approver() {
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

    let promoted = server
        .send_json(
            "POST",
            "/api/users",
            &admin,
            serde_json::json!({
                "username": "understudy",
                "password": "understudy-password-1234",
                "isAdmin": true
            }),
        )
        .await;
    assert_eq!(
        promoted.status,
        StatusCode::FORBIDDEN,
        "{}",
        promoted.text()
    );

    let seeded = server
        .send_json(
            "POST",
            "/api/users",
            &admin,
            serde_json::json!({
                "username": "sleeper",
                "password": "sleeper-password-1234",
                "canApproveLibationRequests": true
            }),
        )
        .await;
    assert_eq!(seeded.status, StatusCode::OK, "{}", seeded.text());
    assert_eq!(
        seeded.json()["canApproveLibationRequests"],
        false,
        "a non-owner administrator minted an approver"
    );

    // An owner granting the flag alongside an administrator account still
    // works: that is the supported path.
    let granted = server
        .send_json(
            "POST",
            "/api/users",
            &owner,
            serde_json::json!({
                "username": "approver",
                "password": "approver-password-1234",
                "isAdmin": true,
                "canApproveLibationRequests": true
            }),
        )
        .await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.text());
    assert_eq!(
        granted.json()["canApproveLibationRequests"],
        true,
        "the owner's explicit grant was dropped"
    );
}

#[tokio::test]
async fn every_privileged_route_is_refused_before_its_body_is_read() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "prober").await;

    // A body that would fail validation if it were ever deserialized. The
    // guard runs first, so the answer must be 403 rather than 400 or 422.
    for (method, path) in ADMIN_ONLY_ROUTES.iter().chain(OWNER_ONLY_ROUTES) {
        let response = server
            .send_json(
                method,
                path,
                &reader,
                serde_json::json!({ "nonsense": [1, 2, 3] }),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "{method} {path} looked at an unauthorized caller's body"
        );
    }
}

#[tokio::test]
async fn a_misspelled_book_access_field_is_refused_rather_than_granting_everything() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "limited").await;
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

    // `bookIds` is not a field on this payload. Before `deny_unknown_fields`
    // this deserialized to `None`, which means "clear all restrictions", so a
    // typo silently handed the reader the entire library.
    let typo = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "bookIds": [] }),
        )
        .await;
    assert_ne!(
        typo.status,
        StatusCode::OK,
        "a misspelled field was accepted as a permission change"
    );

    let visible = server.get("/api/books", &reader).await.json();
    assert_eq!(
        visible.as_array().unwrap().len(),
        1,
        "a misspelled field widened the reader's access"
    );
}

#[tokio::test]
async fn one_listeners_gain_does_not_follow_another_listener() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "second-ear").await;
    let (book, _) = server.first_book_and_track(&owner).await;

    let set = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/volume"),
            &owner,
            serde_json::json!({ "volumeGain": 2.5 }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text());

    let owner_view = server.get("/api/books", &owner).await.json();
    assert!(
        (owner_view.as_array().unwrap()[0]["volumeGain"]
            .as_f64()
            .unwrap()
            - 2.5)
            .abs()
            < 1e-9
    );

    let reader_view = server.get("/api/books", &reader).await.json();
    assert!(
        (reader_view.as_array().unwrap()[0]["volumeGain"]
            .as_f64()
            .unwrap()
            - 1.0)
            .abs()
            < 1e-9,
        "a gain set by one listener leaked to another"
    );
}

/// Seeds a measured analysis for a book's current audio, as the background
/// pass would have stored it.
async fn seed_quiet_analysis(server: &TestServer, book_id: &str) {
    let fingerprint = server
        .state
        .library
        .read()
        .await
        .book(book_id)
        .unwrap()
        .audio_fingerprint
        .clone();
    server
        .state
        .audio_analysis
        .record(
            book_id,
            StoredAnalysis {
                fingerprint,
                analyzer_version: ANALYZER_VERSION,
                measurements: Some(Measurements {
                    integrated_lufs: -30.0,
                    true_peak_dbtp: -20.0,
                    track_spread_lu: Some(1.0),
                    channel_balance_db: Some(0.0),
                }),
            },
            60.0,
        )
        .await
        .unwrap();
}

fn gain_of(book: &serde_json::Value) -> f64 {
    book["volumeGain"].as_f64().unwrap()
}

#[tokio::test]
async fn a_quiet_book_plays_at_its_suggested_gain_until_the_listener_says_otherwise() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "other-ear").await;
    let (book, _) = server.first_book_and_track(&owner).await;
    seed_quiet_analysis(&server, &book).await;
    let suggested = 10f64.powf(12.0 / 20.0);

    let view = server
        .get(&format!("/api/books/{book}"), &owner)
        .await
        .json();
    assert!((gain_of(&view) - suggested).abs() < 1e-9, "{view}");
    assert_eq!(view["volumeGainSource"], "auto");
    assert_eq!(view["autoVolume"], true);
    assert_eq!(view["audioAnalysis"]["flags"], serde_json::json!(["quiet"]));
    assert_eq!(view["audioAnalysis"]["integratedLufs"], -30.0);

    // "Original" chosen by hand wins over the suggestion.
    let manual = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/volume"),
            &owner,
            serde_json::json!({ "volumeGain": 1.0 }),
        )
        .await
        .json();
    assert_eq!(gain_of(&manual), 1.0);
    assert_eq!(manual["volumeGainSource"], "manual");
    let listed = server.get("/api/books", &owner).await.json();
    assert_eq!(listed[0]["volumeGainSource"], "manual");

    // Switching automatic back on clears the listener's own level.
    let auto = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/auto-volume"),
            &owner,
            serde_json::json!({ "enabled": true }),
        )
        .await
        .json();
    assert!((gain_of(&auto) - suggested).abs() < 1e-9);
    assert_eq!(auto["volumeGainSource"], "auto");

    // The off switch plays the file's own level and survives a reload.
    let off = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/auto-volume"),
            &owner,
            serde_json::json!({ "enabled": false }),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    let listed = server.get("/api/books", &owner).await.json();
    assert_eq!(gain_of(&listed[0]), 1.0);
    assert_eq!(listed[0]["volumeGainSource"], "default");
    assert_eq!(listed[0]["autoVolume"], false);
    // The analysis is still reported, so the switch can be turned back on.
    assert_eq!(
        listed[0]["audioAnalysis"]["flags"],
        serde_json::json!(["quiet"])
    );

    // A level set while the switch is off still applies, and keeps the switch off.
    server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/volume"),
            &owner,
            serde_json::json!({ "volumeGain": 2.0 }),
        )
        .await;
    let view = server
        .get(&format!("/api/books/{book}"), &owner)
        .await
        .json();
    assert_eq!(gain_of(&view), 2.0);
    assert_eq!(view["autoVolume"], false);

    // None of this followed the owner to another listener.
    let theirs = server
        .get(&format!("/api/books/{book}"), &reader)
        .await
        .json();
    assert!((gain_of(&theirs) - suggested).abs() < 1e-9);
    assert_eq!(theirs["volumeGainSource"], "auto");
}

#[tokio::test]
async fn an_analysis_of_audio_that_has_since_changed_is_not_applied() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    seed_quiet_analysis(&server, &book).await;
    server
        .state
        .library
        .write()
        .await
        .books
        .iter_mut()
        .find(|candidate| candidate.id == book)
        .unwrap()
        .audio_fingerprint = "replaced-audio".into();

    let view = server
        .get(&format!("/api/books/{book}"), &owner)
        .await
        .json();
    assert_eq!(gain_of(&view), 1.0);
    assert_eq!(view["volumeGainSource"], "default");
    assert!(view.get("audioAnalysis").is_none(), "{view}");
}

/// Without ffmpeg there is no analysis: a scan and a pass both finish without
/// errors, and every book plays at the level it always did.
#[tokio::test]
async fn without_ffmpeg_the_analysis_is_skipped_and_books_are_untouched() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    assert!(server.state.faststart_tools.is_none());
    rescan_library(&server.state).await.unwrap();
    run_pass(&server.state).await;

    let stored: i64 = server
        .state
        .database
        .call(|connection| {
            connection.query_row("SELECT COUNT(*) FROM audio_analysis", [], |row| row.get(0))
        })
        .await
        .unwrap();
    assert_eq!(stored, 0);
    let books = server.get("/api/books", &owner).await.json();
    for book in books.as_array().unwrap() {
        assert_eq!(gain_of(book), 1.0);
        assert_eq!(book["volumeGainSource"], "default");
        assert!(book.get("audioAnalysis").is_none());
    }
}

#[tokio::test]
async fn deleting_a_listener_forgets_their_position_and_settings() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "departing").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (book, track) = server.first_book_and_track(&reader).await;

    save_position(&server, &reader, &book, &track, 4.0, serde_json::json!({})).await;
    server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/volume"),
            &reader,
            serde_json::json!({ "volumeGain": 3.0 }),
        )
        .await;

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

    // Recreating the same username must not inherit the old account's state.
    let reborn = server.add_reader(&owner, "departing").await;
    let books = server.get("/api/books", &reborn).await.json();
    let book_view = &books.as_array().unwrap()[0];
    assert!(
        book_view["progress"].is_null(),
        "a deleted listener's position came back"
    );
    assert!(
        (book_view["volumeGain"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "a deleted listener's gain came back"
    );
}

#[tokio::test]
async fn automatic_clock_drift_cannot_accumulate() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    std::fs::write(
        server.library_root.join("Book 00/01 Track.wav"),
        silent_wav(601),
    )
    .unwrap();
    let scan = server
        .send_json("POST", "/api/library/rescan", &token, serde_json::json!({}))
        .await;
    assert_eq!(scan.status, StatusCode::OK);
    let (book, track) = server.first_book_and_track(&token).await;
    let mut base = String::new();
    for (sequence, seconds) in [600, 598, 596, 594].into_iter().enumerate() {
        let checkpoint = serde_json::json!({
            "baseUpdatedAt": base,
            "recording": {"id": "0123456789abcdef0123456789abcdef", "sequence": sequence + 1}
        });
        let saved = save_position(
            &server,
            &token,
            &book,
            &track,
            f64::from(seconds),
            checkpoint.clone(),
        )
        .await;
        assert_eq!(saved["accepted"], seconds >= 598);
        assert_eq!(saved["bookPositionSeconds"].as_f64(), Some(600.0));
        base = saved["updatedAt"].as_str().unwrap().to_owned();
        if seconds == 598 {
            let retry = save_position(&server, &token, &book, &track, 598.0, checkpoint).await;
            assert_eq!(retry["accepted"], true);
            assert_eq!(retry["updatedAt"], base);
            assert_eq!(retry["positionSeconds"], 600.0);
        }
    }
    let last = server
        .get(&format!("/api/books/{book}/progress"), &token)
        .await
        .json();
    assert_eq!(last["bookPositionSeconds"].as_f64(), Some(600.0));
    let rewind = save_position(
        &server,
        &token,
        &book,
        &track,
        70.0,
        serde_json::json!({"baseUpdatedAt": base, "intentionalRegression": true}),
    )
    .await;
    assert_eq!(rewind["bookPositionSeconds"].as_f64(), Some(70.0));
}

#[tokio::test]
async fn two_windows_forking_one_checkpoint_keep_the_furthest_automatic_edit() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    std::fs::write(
        server.library_root.join("Book 00/01 Track.wav"),
        silent_wav(12),
    )
    .unwrap();
    rescan_library(&server.state).await.unwrap();
    let (book, track) = server.first_book_and_track(&token).await;
    let id = "a".repeat(32);
    let edit = |sequence, parent: &str, child: &str, base: &str, seek: bool| {
        serde_json::json!({
            "recording": {"id": id, "sequence": sequence, "parentEditId": parent, "editId": child, "branchId": child},
            "baseUpdatedAt": base, "intentionalSeek": seek
        })
    };
    let seed = save_position(
        &server,
        &token,
        &book,
        &track,
        2.0,
        edit(1, &id, &id, "", false),
    )
    .await;
    let base = seed["updatedAt"].as_str().unwrap();
    let a = edit(2, &id, &"b".repeat(32), base, false);
    let b = edit(2, &id, &"c".repeat(32), base, false);
    for (offset, request, expected) in [
        (4.0, a.clone(), true),
        (6.0, b.clone(), true),
        (4.0, a, false),
        (6.0, b, true),
    ] {
        let reply = save_position(&server, &token, &book, &track, offset, request).await;
        assert_eq!(reply["accepted"], expected);
        assert_eq!(
            reply["bookPositionSeconds"],
            if expected { offset } else { 6.0 }
        );
    }
    let rewind = edit(3, &"c".repeat(32), &"d".repeat(32), base, true);
    assert_eq!(
        save_position(&server, &token, &book, &track, 1.0, rewind).await["accepted"],
        true
    );
    let delayed = edit(3, &"c".repeat(32), &"e".repeat(32), base, false);
    let reply = save_position(&server, &token, &book, &track, 9.0, delayed).await;
    assert_eq!(reply["accepted"], false);
    assert_eq!(reply["bookPositionSeconds"], 1.0);
    for seq in [4, 17] {
        let mut stale = edit(seq, &"e".repeat(32), &"f".repeat(32), base, false);
        stale["recording"]["priorBranches"] = serde_json::json!({("c".repeat(32)): 2});
        let reply = save_position(&server, &token, &book, &track, 10.0, stale).await;
        assert_eq!(reply["accepted"], false);
        assert_eq!(reply["bookPositionSeconds"], 1.0);
    }
    let mut descendant = edit(18, &"7".repeat(32), &"8".repeat(32), base, false);
    descendant["recording"]["priorBranches"] = serde_json::json!({("d".repeat(32)): 3});
    assert_eq!(
        save_position(&server, &token, &book, &track, 10.0, descendant).await["accepted"],
        true
    );
    // The rewind still protects later automatic listening. A stale branch
    // cannot use a larger sequence, a further position or its own claimed floor.
    let mut stale = edit(19, &"6".repeat(32), &"9".repeat(32), base, false);
    stale["recording"]["forkBase"] = serde_json::json!({"revision": ""});
    let reply = save_position(&server, &token, &book, &track, 11.0, stale).await;
    assert_eq!(reply["accepted"], false);
    assert_eq!(reply["bookPositionSeconds"], 10.0);
}

#[tokio::test]
async fn coalesced_automatic_forks_keep_the_furthest_position_in_either_order() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    std::fs::write(
        server.library_root.join("Book 00/01 Track.wav"),
        silent_wav(12),
    )
    .unwrap();
    rescan_library(&server.state).await.unwrap();
    let (book, track) = server.first_book_and_track(&token).await;
    let mut base = String::new();
    for (case, (a_position, b_position, b_first)) in [
        (4.0, 8.0, false),
        (4.0, 8.0, true),
        (8.0, 4.0, false),
        (8.0, 4.0, true),
    ]
    .into_iter()
    .cycle()
    .take(8)
    .enumerate()
    {
        let id = format!("{case:032x}");
        let seed = serde_json::json!({"recording": {"id": id, "sequence": 1,
            "editId": id, "branchId": id}, "baseUpdatedAt": base, "intentionalSeek": true});
        let saved = save_position(&server, &token, &book, &track, 2.0, seed).await;
        assert_eq!(saved["accepted"], true);
        // In the second pass B restored the pending seek before its reply
        // arrived. Its branch receipt proves adoption despite its old base.
        let start = &saved["updatedAt"];
        let b_base = if case < 4 {
            start.as_str().unwrap()
        } else {
            &base
        };
        let a = serde_json::json!({"baseUpdatedAt": start, "recording": {"id": id, "sequence": 2,
            "editId": "a".repeat(32), "parentEditId": id, "branchId": id}});
        // B2 was queued locally. Only its descendant B3 is sent.
        let b = serde_json::json!({"baseUpdatedAt": b_base, "recording": {"id": id, "sequence": 3,
            "editId": "c".repeat(32), "parentEditId": "b".repeat(32), "branchId": "b".repeat(32),
            "priorBranches": {(&id): 1}}});
        let mut deliveries = [(a_position, a), (b_position, b)];
        if b_first {
            deliveries.reverse();
        }
        let mut furthest = 2.0_f64;
        for (position, request) in deliveries {
            let reply =
                save_position(&server, &token, &book, &track, position, request.clone()).await;
            assert_eq!(reply["accepted"], position > furthest, "case {case}");
            furthest = furthest.max(position);
            assert_eq!(reply["bookPositionSeconds"], furthest, "case {case}");
            let retry = save_position(&server, &token, &book, &track, position, request).await;
            assert_eq!(retry["updatedAt"], reply["updatedAt"]);
            base = reply["updatedAt"].as_str().unwrap().to_owned();
        }
    }
}

#[tokio::test]
async fn unavailable_root_restarts_shrink_confirmation() {
    let server = TestServer::start(4).await;
    let root = &server.library_root;
    let parked = server._root.path().join("parked");
    std::fs::create_dir(&parked).unwrap();
    for i in 1..4 {
        let name = format!("Book {i:02}");
        std::fs::rename(root.join(&name), parked.join(name)).unwrap();
    }
    for _ in 0..2 {
        rescan_library(&server.state).await.unwrap();
        assert_eq!(server.state.library.read().await.books.len(), 4);
    }
    let unavailable = server._root.path().join("offline");
    std::fs::rename(root, &unavailable).unwrap();
    assert!(rescan_library(&server.state).await.is_err());
    std::fs::rename(&unavailable, root).unwrap();
    for expected in [4, 4, 1] {
        rescan_library(&server.state).await.unwrap();
        assert_eq!(server.state.library.read().await.books.len(), expected);
    }
}

#[tokio::test]
async fn wrapped_shows_only_the_signed_in_readers_year() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "wrapped-reader").await;
    let books = server.get("/api/books", &owner).await.json();
    let book_id = books[0]["id"].as_str().unwrap().to_string();
    let owner_id = server
        .state
        .users
        .read()
        .await
        .users
        .iter()
        .find(|user| user.username == "owner")
        .unwrap()
        .id
        .clone();

    server
        .state
        .activity
        .add_seconds(&owner_id, "2026-03-02", 5_400.0)
        .await
        .unwrap();
    let session = ReadingSession {
        id: "owner-sitting".into(),
        user_id: owner_id.clone(),
        book_id: book_id.clone(),
        work_id: None,
        started_at_ms: 1_772_438_400_000,
        ended_at_ms: 1_772_443_800_000,
        listened_seconds: 5_400.0,
        start_position_seconds: 0.0,
        end_position_seconds: 5_400.0,
        speed: Some(1.5),
        client: None,
        tz_offset_minutes: 0,
        started_on: "2026-03-02".into(),
    };
    server
        .state
        .reading_history
        .mutate(|history| {
            // A re-flushed revision of the same sitting must not count twice.
            let mut earlier = session.clone();
            earlier.ended_at_ms -= 60_000;
            earlier.listened_seconds = 5_000.0;
            history.sessions.push(earlier);
            history.sessions.push(session.clone());
            Ok(())
        })
        .await
        .unwrap();

    // One sitting cannot produce a pull ranking. The rest of the story
    // should be available even while the database readers are busy.
    let guard = server.state.database.quiesce_state().await;
    let mine = tokio::time::timeout(
        Duration::from_secs(5),
        server.get("/api/profile/wrapped?year=2026&tzOffsetMinutes=0", &owner),
    )
    .await
    .expect("one sitting needs no ratings, clips or requests");
    drop(guard);
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.text());
    let mine = mine.json();
    assert_eq!(mine["totalSeconds"], 5_400.0);
    assert_eq!(mine["sessionCount"], 1);
    assert_eq!(mine["topBooks"][0]["bookId"], book_id.as_str());
    assert_eq!(mine["topBooks"][0]["seconds"], 5_400.0);

    let theirs = server
        .get("/api/profile/wrapped?year=2026&tzOffsetMinutes=0", &reader)
        .await
        .json();
    assert_eq!(theirs["totalSeconds"], 0.0);
    assert_eq!(theirs["sessionCount"], 0);
    assert_eq!(theirs["topBooks"].as_array().unwrap().len(), 0);
    assert_eq!(theirs["availableYears"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn other_listeners_see_a_rating_only_while_reading_is_shared() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "other-reader").await;
    let book = server.get("/api/books", &owner).await.json()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (path, body) in [
        ("completion", serde_json::json!({"finished": true})),
        ("rating", serde_json::json!({"rating": "fine"})),
    ] {
        let response = server
            .send_json("PUT", &format!("/api/books/{book}/{path}"), &owner, body)
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    }

    let shared = server
        .get(&format!("/api/books/{book}"), &reader)
        .await
        .json();
    assert_eq!(shared["sharedProgress"][0]["status"], "finished");
    assert_eq!(shared["sharedProgress"][0]["rating"], "fine");
    // The rater's own view of the book carries no list of themselves.
    let own = server
        .get(&format!("/api/books/{book}"), &owner)
        .await
        .json();
    assert!(own["sharedProgress"].as_array().is_none_or(Vec::is_empty));

    let off = server
        .send_json(
            "PUT",
            "/api/me/progress-sharing",
            &owner,
            serde_json::json!({"shareProgress": false}),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    let hidden = server
        .get(&format!("/api/books/{book}"), &reader)
        .await
        .json();
    assert!(
        hidden["sharedProgress"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
}

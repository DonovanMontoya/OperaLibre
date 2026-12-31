use super::*;

// ---------------------------------------------------------------------------
// Agent access
// ---------------------------------------------------------------------------

/// Create an agent for the signed-in listener and return its secret.
/// Connect an agent for whoever `token` signs in, with assistants turned on
/// as an owner would under Experiments.
pub(super) async fn create_agent(server: &TestServer, token: &str, scopes: &[&str]) -> String {
    server
        .state
        .agent_tokens
        .mutate(|store| {
            store.enabled = true;
            Ok(())
        })
        .await
        .unwrap();
    let created = server
        .send_json(
            "POST",
            "/api/me/agent-tokens",
            token,
            serde_json::json!({ "name": "Test assistant", "scopes": scopes }),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    created.json()["token"].as_str().unwrap().to_string()
}

async fn mcp_request(
    server: &TestServer,
    secret: &str,
    method: &str,
    params: serde_json::Value,
) -> TestResponse {
    server
        .send_json(
            "POST",
            "/api/agent/mcp",
            secret,
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
        )
        .await
}

/// Call a tool and return whether it failed and what it said, parsed as JSON
/// when it answered with JSON.
pub(super) async fn call_agent_tool(
    server: &TestServer,
    secret: &str,
    name: &str,
    arguments: serde_json::Value,
) -> (bool, serde_json::Value) {
    let response = mcp_request(
        server,
        secret,
        "tools/call",
        serde_json::json!({ "name": name, "arguments": arguments }),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let result = response.json()["result"].clone();
    assert!(!result.is_null(), "{}", response.text());
    let text = result["content"][0]["text"].as_str().unwrap().to_string();
    let failed = result["isError"].as_bool().unwrap();
    let said = serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
    if !failed {
        assert_eq!(result["structuredContent"], said);
    }
    (failed, said)
}

async fn tool_names(server: &TestServer, secret: &str) -> Vec<String> {
    let listed = mcp_request(server, secret, "tools/list", serde_json::json!({})).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    listed.json()["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn an_agent_token_reaches_only_the_agent_endpoint() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let secret = create_agent(&server, &owner, &["library", "progress"]).await;
    let (book, track) = server.first_book_and_track(&owner).await;

    // Not the app's routes, read or write, even for an owner's agent.
    for uri in [
        "/api/books",
        "/api/auth/me",
        "/api/users",
        "/api/admin/backup",
    ] {
        assert_eq!(
            server.get(uri, &secret).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
    }
    let write = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            &secret,
            serde_json::json!({ "trackId": track, "positionSeconds": 0.0, "bookPositionSeconds": 0.0 }),
        )
        .await;
    assert_eq!(write.status, StatusCode::UNAUTHORIZED);
    let mint = server
        .send_json(
            "POST",
            "/api/me/agent-tokens",
            &secret,
            serde_json::json!({ "name": "Escalated", "scopes": ["text"] }),
        )
        .await;
    assert_eq!(mint.status, StatusCode::UNAUTHORIZED);

    // And a session token is not an agent token.
    let session = mcp_request(&server, &owner, "tools/list", serde_json::json!({})).await;
    assert_eq!(session.status, StatusCode::UNAUTHORIZED);

    let initialized = mcp_request(
        &server,
        &secret,
        "initialize",
        serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
    )
    .await;
    assert_eq!(initialized.status, StatusCode::OK, "{}", initialized.text());
    assert_eq!(
        initialized.json()["result"]["protocolVersion"],
        "2025-06-18"
    );
    let notified = server
        .send_json(
            "POST",
            "/api/agent/mcp",
            &secret,
            serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
    assert_eq!(notified.status, StatusCode::ACCEPTED);

    // The secret is shown once and never listed.
    let listed = server.get("/api/me/agent-tokens", &owner).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(
        listed.json()[0]["scopes"],
        serde_json::json!(["library", "progress"])
    );
    assert!(!listed.text().contains(&secret));
    assert!(!listed.text().contains(&secret["olagent_".len()..]));
}

#[tokio::test]
async fn scopes_decide_which_tools_an_agent_has() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let library_only = create_agent(&server, &owner, &["library"]).await;
    assert_eq!(
        tool_names(&server, &library_only).await,
        ["search_library", "get_book", "get_series_progress"]
    );

    let denied = mcp_request(
        &server,
        &library_only,
        "tools/call",
        serde_json::json!({ "name": "get_listening_sessions", "arguments": {} }),
    )
    .await;
    assert_eq!(denied.json()["error"]["code"], -32602);

    // Without progress access a library listing says nothing about listening.
    let (failed, found) = call_agent_tool(
        &server,
        &library_only,
        "search_library",
        serde_json::json!({}),
    )
    .await;
    assert!(!failed, "{found}");
    assert_eq!(found["total"], 1);
    assert!(found["books"][0].get("status").is_none());
    assert!(found["books"][0].get("percentComplete").is_none());
    let (failed, _) = call_agent_tool(
        &server,
        &library_only,
        "search_library",
        serde_json::json!({ "status": "inProgress" }),
    )
    .await;
    assert!(failed);

    let everything =
        create_agent(&server, &owner, &["library", "progress", "history", "text"]).await;
    assert_eq!(tool_names(&server, &everything).await.len(), 10);

    // Getting books is its own grant, and the one tool that acts says so.
    let shopper = create_agent(&server, &owner, &["getBooks"]).await;
    let listed = mcp_request(&server, &shopper, "tools/list", serde_json::json!({})).await;
    let tools = listed.json()["result"]["tools"].clone();
    let read_only = |name: &str| {
        tools
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap()["annotations"]["readOnlyHint"]
            .clone()
    };
    assert_eq!(read_only("find_store_books"), true);
    assert_eq!(read_only("get_book_onto_server"), true);
    assert_eq!(tools.as_array().unwrap().len(), 2);

    let unknown = server
        .send_json(
            "POST",
            "/api/me/agent-tokens",
            &owner,
            serde_json::json!({ "name": "Typo", "scopes": ["libary"] }),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST);
    let none = server
        .send_json(
            "POST",
            "/api/me/agent-tokens",
            &owner,
            serde_json::json!({ "name": "Nothing", "scopes": [] }),
        )
        .await;
    assert_eq!(none.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_agent_sees_what_its_listener_sees_now_and_no_more() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "restricted-agent-owner").await;
    let books = server.get("/api/books", &owner).await.json();
    let allowed = books[0]["id"].as_str().unwrap().to_string();
    let hidden = books[1]["id"].as_str().unwrap().to_string();
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let access_uri = format!("/api/users/{reader_id}/book-access");
    let grant = |ids: serde_json::Value| {
        server.send_json(
            "PUT",
            &access_uri,
            &owner,
            serde_json::json!({ "allowedBookIds": ids }),
        )
    };
    assert_eq!(
        grant(serde_json::json!([allowed])).await.status,
        StatusCode::OK
    );

    let secret = create_agent(&server, &reader, &["library", "progress", "text"]).await;
    let (_, found) =
        call_agent_tool(&server, &secret, "search_library", serde_json::json!({})).await;
    assert_eq!(found["total"], 1);
    assert_eq!(found["books"][0]["id"], allowed.as_str());
    for tool in ["get_book", "get_text_so_far"] {
        let (failed, said) = call_agent_tool(
            &server,
            &secret,
            tool,
            serde_json::json!({ "bookId": hidden }),
        )
        .await;
        assert!(failed, "{tool}: {said}");
        assert_eq!(
            said,
            "No book with that id. Use search_library to find one."
        );
    }

    // Narrowing the listener narrows the agent they already connected.
    assert_eq!(grant(serde_json::json!([])).await.status, StatusCode::OK);
    let (_, found) =
        call_agent_tool(&server, &secret, "search_library", serde_json::json!({})).await;
    assert_eq!(found["total"], 0);

    // Another listener's position in a shared book never reaches the agent.
    assert_eq!(
        grant(serde_json::json!([allowed])).await.status,
        StatusCode::OK
    );
    let (_, track) = server.first_book_and_track(&owner).await;
    save_position(
        &server,
        &owner,
        &allowed,
        &track,
        6.0,
        serde_json::json!({}),
    )
    .await;
    let (_, details) = call_agent_tool(
        &server,
        &secret,
        "get_book",
        serde_json::json!({ "bookId": allowed }),
    )
    .await;
    assert_eq!(details["status"], "notStarted");
    assert!(!details.to_string().contains("owner"), "{details}");
}

/// A map of three-second sentences starting at `starts`, each naming its own
/// index, so the cut-off point is plain to see.
fn numbered_sync_sidecar(starts: &[f64]) -> Vec<u8> {
    let fragments = starts
        .iter()
        .enumerate()
        .map(|(index, start)| {
            serde_json::json!({
                "startSeconds": start,
                "endSeconds": start + 3.0,
                "href": "text/ch1.xhtml",
                "text": format!("Sentence number {index}."),
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({
        "version": alignment::SYNC_MAP_VERSION,
        "generator": "echogarden",
        "precision": "sentence",
        "fragments": fragments,
    }))
    .unwrap()
}

#[tokio::test]
async fn text_so_far_stops_at_the_last_sentence_the_listener_heard() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    // Minute-long tracks, so a position mid-book is not within the last
    // thirty seconds that count as finished.
    for track in ["01 Track.wav", "02 Track.wav"] {
        std::fs::write(
            server.library_root.join("Book 00").join(track),
            silent_wav(60),
        )
        .unwrap();
    }
    server
        .add_companions_to_first_book(
            &owner,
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
                    numbered_sync_sidecar(&[0.0, 3.0, 6.0, 9.0, 60.0, 63.0, 100.0]),
                ),
            ],
        )
        .await;
    let books = server.get("/api/books", &owner).await.json();
    let book = books[0]["id"].as_str().unwrap().to_string();
    let second_track = books[0]["tracks"][1]["id"].as_str().unwrap().to_string();
    let secret = create_agent(&server, &owner, &["text"]).await;

    let (failed, said) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(failed);
    assert_eq!(said, "The listener has not started this book yet.");

    // 64 seconds in: the two tracks are the chapters, and sentence 4
    // (60–63 s) is the last one finished. Sentence 5 is underway.
    let saved = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            &owner,
            serde_json::json!({ "trackId": second_track, "positionSeconds": 4.0, "bookPositionSeconds": 64.0 }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    let (failed, latest) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(!failed, "{latest}");
    assert_eq!(latest["chapter"]["index"], 1);
    assert_eq!(latest["chapter"]["text"], "Sentence number 4.");
    // A text-only agent is not told the exact position.
    assert!(latest["positionMinutes"].is_null());
    assert!(latest["percentComplete"].is_null());
    assert_eq!(latest["chapter"]["heardInFull"], false);
    assert_eq!(latest["chapters"][0]["heardInFull"], true);
    assert!(
        !latest.to_string().contains("Sentence number 5"),
        "{latest}"
    );

    let (_, earlier) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book, "chapter": 0 }),
    )
    .await;
    assert_eq!(
        earlier["chapter"]["text"],
        "Sentence number 0. Sentence number 1. Sentence number 2. Sentence number 3."
    );

    // Nothing ahead of the listener can be asked for by index either.
    let (failed, _) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book, "chapter": 2 }),
    )
    .await;
    assert!(failed);

    // 95 seconds in, the last 25 count as finished, but the sentence at
    // 100 seconds has still not been heard.
    let saved = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            &owner,
            serde_json::json!({ "trackId": second_track, "positionSeconds": 35.0, "bookPositionSeconds": 95.0 }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let (failed, near_end) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(!failed, "{near_end}");
    assert_eq!(near_end["finished"], true);
    assert_eq!(
        near_end["chapter"]["text"],
        "Sentence number 4. Sentence number 5."
    );

    // Marking it finished says they know how it ends.
    let marked = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/completion"),
            &owner,
            serde_json::json!({ "finished": true }),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{}", marked.text());
    let (_, marked_finished) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert_eq!(
        marked_finished["chapter"]["text"],
        "Sentence number 4. Sentence number 5. Sentence number 6."
    );
}

#[tokio::test]
async fn removing_resetting_or_restoring_disconnects_agents() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;

    let first = create_agent(&server, &owner, &["library"]).await;
    let id = server.get("/api/me/agent-tokens", &owner).await.json()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let revoked = server
        .send(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/me/agent-tokens/{id}"))
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let gone = mcp_request(&server, &first, "tools/list", serde_json::json!({})).await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);

    // An administrator setting a reader's password takes their agents too.
    let reader = server.add_reader(&owner, "reset-reader").await;
    let reader_agent = create_agent(&server, &reader, &["library"]).await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let reset = server
        .send_json(
            "POST",
            &format!("/api/users/{reader_id}/password"),
            &owner,
            serde_json::json!({ "newPassword": "a-brand-new-password" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text());
    let gone = mcp_request(&server, &reader_agent, "tools/list", serde_json::json!({})).await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);

    // A restored backup does not bring agents back, including its own.
    let kept = create_agent(&server, &owner, &["library"]).await;
    let exported = server.get("/api/admin/backup", &owner).await;
    assert_eq!(exported.status, StatusCode::OK);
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
    let gone = mcp_request(&server, &kept, "tools/list", serde_json::json!({})).await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);
    // Assistants are still turned on, so the list answers, empty.
    assert_eq!(
        server.get("/api/me/agent-tokens", &owner).await.json(),
        serde_json::json!([])
    );
}

#[tokio::test]
async fn agent_history_does_not_wait_for_edition_links() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let secret = create_agent(&server, &owner, &["history"]).await;
    let state = &server.state;
    let user_id = state.users.read().await.users[0].id.clone();
    let book = state.library.read().await.books[0].clone();
    record_completion(state, &user_id, &book, CompletionSource::Reached, 0).await;
    let session = ReadingSession {
        id: "sitting".into(),
        user_id,
        book_id: book.id.clone(),
        work_id: None,
        started_at_ms: 1_772_438_400_000,
        ended_at_ms: 1_772_438_460_000,
        listened_seconds: 60.0,
        start_position_seconds: 0.0,
        end_position_seconds: 60.0,
        speed: None,
        client: None,
        tz_offset_minutes: 0,
        started_on: "2026-03-02".into(),
    };
    persist_sessions(state, vec![session]).await;

    // Queue a writer behind our read guard so any new works read must wait.
    let works = state.works.read().await;
    let mut updated = works.clone();
    updated.works[0].id = "relinked".into();
    let publish = state.works.adopt_restored(updated);
    tokio::pin!(publish);
    tokio::select! {
        biased;
        _ = &mut publish => panic!("writer passed the read guard"),
        _ = std::future::ready(()) => {}
    }
    for (tool, field) in [
        ("get_listening_sessions", "sessions"),
        ("get_finished_books", "finished"),
    ] {
        let (failed, body) = tokio::time::timeout(
            Duration::from_secs(5),
            call_agent_tool(&server, &secret, tool, serde_json::json!({})),
        )
        .await
        .expect("agent history must not wait for edition links");
        assert!(!failed, "{body}");
        assert_eq!(body[field][0]["bookId"], book.id);
        assert!(body[field][0].get("workId").is_none());
    }
    drop(works);
    publish.await;
    for path in ["/api/profile/sessions", "/api/profile/completions"] {
        let page = server.get(path, &owner).await.json();
        assert_eq!(page[0]["workId"], "relinked");
    }
}

#[tokio::test]
async fn achievements_and_series_follow_what_the_listener_finished() {
    let server = TestServer::start(3).await;
    let owner = server.setup_owner().await;
    let books = server.get("/api/books", &owner).await.json();
    let ids: Vec<String> = books
        .as_array()
        .unwrap()
        .iter()
        .map(|book| book["id"].as_str().unwrap().to_string())
        .collect();
    // Out of order on purpose, and with book three missing from the server.
    for (id, title, position) in [
        (&ids[0], "Caliban's War", "2"),
        (&ids[1], "Leviathan Wakes", "1"),
        (&ids[2], "Cibola Burn", "4"),
    ] {
        let edited = server
            .send_json(
                "PUT",
                &format!("/api/books/{id}/metadata"),
                &owner,
                serde_json::json!({
                    "title": title,
                    "author": "James S. A. Corey",
                    "genres": ["Science Fiction"],
                    "series": "The Expanse",
                    "seriesPosition": position,
                }),
            )
            .await;
        assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    }
    rescan_library(&server.state).await.unwrap();
    let marked = server
        .send_json(
            "PUT",
            &format!("/api/books/{}/completion", ids[1]),
            &owner,
            serde_json::json!({"finished": true}),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{}", marked.text());

    let secret = create_agent(&server, &owner, &["library", "progress"]).await;
    let (failed, found) = call_agent_tool(
        &server,
        &secret,
        "get_series_progress",
        serde_json::json!({}),
    )
    .await;
    assert!(!failed, "{found}");
    let series = &found["series"][0];
    assert_eq!(series["name"], "The Expanse");
    let titles: Vec<&str> = series["books"]
        .as_array()
        .unwrap()
        .iter()
        .map(|book| book["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Leviathan Wakes", "Caliban's War", "Cibola Burn"]);
    assert_eq!(series["missingPositions"], serde_json::json!([3]));
    assert_eq!(series["finished"], 1);
    assert_eq!(series["next"]["title"], "Caliban's War");

    let history_only = create_agent(&server, &owner, &["history"]).await;
    let (failed, found) = call_agent_tool(
        &server,
        &history_only,
        "get_achievements",
        serde_json::json!({}),
    )
    .await;
    assert!(!failed, "{found}");
    let achievement = |id: &str| {
        found["achievements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|achievement| achievement["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(achievement("finished-1")["earned"], true);
    assert_eq!(achievement("finished-10")["current"], 1.0);
    assert_eq!(achievement("finished-10")["earned"], false);
    assert_eq!(achievement("author-loyalty")["current"], 1.0);
    assert_eq!(
        achievement("author-loyalty")["book"]["title"],
        "Leviathan Wakes"
    );
    assert_eq!(found["earned"], 1);

    // Without progress access the series are still listed, but not where the
    // listener is in them.
    let library_only = create_agent(&server, &owner, &["library"]).await;
    let (failed, found) = call_agent_tool(
        &server,
        &library_only,
        "get_series_progress",
        serde_json::json!({}),
    )
    .await;
    assert!(!failed, "{found}");
    assert!(found["series"][0].get("finished").is_none());
    assert!(found["series"][0].get("next").is_none());
    assert!(found["series"][0]["books"][0].get("status").is_none());
}

#[tokio::test]
async fn empty_listening_sessions_do_not_wait_for_the_library() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let secret = create_agent(&server, &owner, &["history"]).await;

    let _writer = server.state.library.write().await;
    let (failed, found) = tokio::time::timeout(
        Duration::from_secs(5),
        call_agent_tool(
            &server,
            &secret,
            "get_listening_sessions",
            serde_json::json!({}),
        ),
    )
    .await
    .expect("empty sessions need no book titles");
    assert!(!failed, "{found}");
    assert_eq!(found, serde_json::json!({ "sessions": [] }));
}

#[tokio::test]
async fn agent_achievements_count_every_second_but_only_consecutive_active_days() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let me = server.get("/api/auth/me", &owner).await.json();
    let user_id = me["id"].as_str().unwrap();
    let secret = create_agent(&server, &owner, &["history"]).await;
    // Exactly 24 hours. The 30-second day breaks the streak but still
    // contributes to the listening milestone, as does the isolated last day.
    for (day, seconds) in [
        ("2025-01-01", 3600.0),
        ("2025-01-02", 30.0),
        ("2025-01-03", 31.0),
        ("2025-01-04", 31.0),
        ("2025-01-11", 82708.0),
    ] {
        server
            .state
            .activity
            .add_seconds(user_id, day, seconds)
            .await
            .unwrap();
    }
    for offset in [-720, 0, 840] {
        let (failed, found) = call_agent_tool(
            &server,
            &secret,
            "get_achievements",
            serde_json::json!({"tzOffsetMinutes": offset}),
        )
        .await;
        assert!(!failed, "{found}");
        let achievement = |id: &str| {
            found["achievements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["id"] == id)
                .unwrap()
        };
        assert_eq!(achievement("streak-7")["current"], 2.0);
        assert_eq!(achievement("listening-24")["current"], 24.0);
        assert_eq!(achievement("listening-24")["earned"], true);
    }
}

#[tokio::test]
async fn agent_import_requires_the_listeners_independent_session() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "agent-purchaser").await;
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
    let book = serde_json::json!({"isbn":"9780000000001","title":"Purchased book","authors":["Libro Author"],"description":"<p>A <b>made-up</b>\n listing.</p>","audiobook_info":{"narrators":["Libro Narrator"],"duration":7200}});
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

    let secret = create_agent(&server, &reader, &["getBooks"]).await;
    let listing = mcp_request(
        &server,
        &secret,
        "tools/call",
        serde_json::json!({ "name": "find_store_books", "arguments": {} }),
    )
    .await;
    // Neither the store's sign-in nor the account's email reaches the agent.
    assert!(!listing.text().contains("fixture-token-never-sent"));
    assert!(!listing.text().contains("purchaser@example.test"));
    let (failed, found) =
        call_agent_tool(&server, &secret, "find_store_books", serde_json::json!({})).await;
    assert!(!failed, "{found}");
    assert_eq!(found["audible"], "notSetUp");
    assert_eq!(found["libroFm"], "add");
    assert_eq!(found["books"][0]["id"], "9780000000001");
    assert_eq!(found["books"][0]["durationHours"], 2.0);
    assert_eq!(found["books"][0]["description"], "A made-up listing.");

    let (failed, said) = call_agent_tool(
        &server,
        &secret,
        "get_book_onto_server",
        serde_json::json!({ "store": "audible", "id": "B000000000" }),
    )
    .await;
    assert!(failed, "{said}");
    let (failed, said) = call_agent_tool(
        &server,
        &secret,
        "get_book_onto_server",
        serde_json::json!({ "store": "libroFm", "id": "9780000000002" }),
    )
    .await;
    assert!(failed, "{said}");

    let (failed, said) = call_agent_tool(
        &server,
        &secret,
        "get_book_onto_server",
        serde_json::json!({ "store": "libroFm", "id": "9780000000001" }),
    )
    .await;
    assert!(!failed, "{said}");
    assert_eq!(said["result"], "requiresUserAction");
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
    // A model cannot bypass the handoff by calling the session-only import route.
    let route = "/api/me/libro/books/9780000000001/import";
    assert_eq!(
        server
            .send_json("POST", route, &secret, serde_json::json!({}))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let confirmed = server
        .send_json("POST", route, &reader, serde_json::json!({}))
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.text());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let book_id = loop {
        let books = server.get("/api/books", &reader).await.json();
        if let Some(book) = books.as_array().unwrap().first() {
            break book["id"].as_str().unwrap().to_string();
        }
        assert!(tokio::time::Instant::now() < deadline, "import timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    // Once it is on the server it drops out of the default listing, and
    // asking again points at the book instead of importing it twice.
    let (_, found) =
        call_agent_tool(&server, &secret, "find_store_books", serde_json::json!({})).await;
    assert_eq!(found["total"], 0);
    let (failed, said) = call_agent_tool(
        &server,
        &secret,
        "get_book_onto_server",
        serde_json::json!({ "store": "libroFm", "id": "9780000000001" }),
    )
    .await;
    assert!(!failed, "{said}");
    assert_eq!(said["result"], "alreadyOnServer");
    assert_eq!(said["bookId"], book_id.as_str());
}

#[tokio::test]
async fn assistants_are_an_experiment_only_the_owner_turns_on() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "experiment-reader").await;
    let status = "/api/experimental-features/agent-access";
    let toggle = "/api/experimental-features/agent-access/enabled";
    let set = |token: String, enabled: bool| {
        let server = &server;
        async move {
            server
                .send_json(
                    "PUT",
                    toggle,
                    &token,
                    serde_json::json!({ "enabled": enabled }),
                )
                .await
        }
    };

    // Off on a new server: no card, and nothing to connect.
    assert_eq!(server.get(status, &owner).await.json()["enabled"], false);
    assert_eq!(
        server.get("/api/me/agent-tokens", &reader).await.status,
        StatusCode::NOT_FOUND
    );
    let refused = server
        .send_json(
            "POST",
            "/api/me/agent-tokens",
            &reader,
            serde_json::json!({ "name": "Early", "scopes": ["library"] }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
    assert_eq!(
        set(reader.clone(), true).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server.get(status, &reader).await.status,
        StatusCode::FORBIDDEN
    );

    let turned_on = set(owner.clone(), true).await;
    assert_eq!(turned_on.status, StatusCode::OK, "{}", turned_on.text());
    let secret = create_agent(&server, &reader, &["library"]).await;
    let counted = server.get(status, &owner).await.json();
    assert_eq!(counted["assistants"], 1);
    assert_eq!(counted["listeners"], 1);

    // Turned off, connected assistants are refused but kept, and turning it
    // back on reconnects them.
    assert_eq!(set(owner.clone(), false).await.status, StatusCode::OK);
    assert_eq!(
        mcp_request(&server, &secret, "tools/list", serde_json::json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server.get("/api/me/agent-tokens", &reader).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(set(owner.clone(), true).await.status, StatusCode::OK);
    assert_eq!(tool_names(&server, &secret).await.len(), 3);
}

#[tokio::test]
async fn catalogue_slots_follow_compressed_body_lifetimes_and_are_fair_between_readers() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "catalogue-reader").await;
    let other = server.add_reader(&owner, "catalogue-other").await;
    let held_request = |token: &str, uri: &str| {
        let mut request = Request::builder()
            .uri(uri)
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
        request
    };
    let held = server
        .router
        .clone()
        .oneshot(held_request(&owner, "/api/books"))
        .await
        .unwrap();
    assert_eq!(held.status(), StatusCode::OK);
    // Refusals below come after a wait, which this skips.
    tokio::time::pause();
    for uri in [
        "/api/opds/books",
        "/abs/api/libraries/operalibre/filterdata",
        "/abs/api/authors/Author%2000",
    ] {
        let blocked = server.get(uri, &owner).await;
        assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
        assert!(blocked.headers.contains_key(header::RETRY_AFTER));
    }
    tokio::time::resume();
    let peer = server
        .router
        .clone()
        .oneshot(held_request(&reader, "/abs/api/libraries/operalibre/items"))
        .await
        .unwrap();
    assert_eq!(peer.status(), StatusCode::OK);
    tokio::time::pause();
    assert_eq!(
        server.get("/api/books", &other).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    tokio::time::resume();
    // Playback/progress are outside the catalogue quota.
    assert_eq!(
        server.get("/api/auth/me", &owner).await.status,
        StatusCode::OK
    );
    drop(held);
    assert_eq!(
        server.get("/api/books", &other).await.status,
        StatusCode::OK
    );
    drop(peer);
    assert_eq!(
        server.get("/api/opds/books", &reader).await.status,
        StatusCode::OK
    );
}

fn catalogue_request(method: &str, uri: &str, token: &str) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            51234,
        ))));
    request
}

#[tokio::test]
async fn listings_asked_for_together_are_all_served() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let mut readers = Vec::new();
    for name in ["together-one", "together-two", "together-three"] {
        readers.push(server.add_reader(&owner, name).await);
    }
    let mut pending = tokio::task::JoinSet::new();
    for (method, uri, token) in [
        ("GET", "/api/books", &owner),
        ("GET", "/api/books", &owner),
        ("GET", "/api/opds/books", &owner),
        ("GET", "/abs/api/libraries/operalibre/items", &owner),
        ("POST", "/api/library/rescan", &owner),
        ("GET", "/api/books", &readers[0]),
        ("GET", "/api/books", &readers[1]),
        ("GET", "/api/books", &readers[2]),
    ] {
        let request = catalogue_request(method, uri, token);
        let router = server.router.clone();
        pending.spawn(async move {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status();
            // The slot is held until the body has been read.
            axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            (uri, status)
        });
    }
    for (uri, status) in pending.join_all().await {
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
}

#[tokio::test]
async fn a_shelf_still_loads_while_its_owner_waits_for_a_rescan() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let scanning = server.state.rescan_lock.lock().await;
    let mut rescan = Box::pin(
        server
            .router
            .clone()
            .oneshot(catalogue_request("POST", "/api/library/rescan", &owner)),
    );
    let early = tokio::time::timeout(Duration::from_millis(500), &mut rescan).await;
    assert!(early.is_err(), "the rescan did not wait for the scan");
    assert_eq!(
        server.get("/api/books", &owner).await.status,
        StatusCode::OK
    );
    drop(scanning);
    assert_eq!(rescan.await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn a_flood_of_listings_holds_two_and_refuses_the_rest() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let mut accounts = vec![owner.clone()];
    for name in ["flood-one", "flood-two", "flood-three", "flood-four"] {
        accounts.push(server.add_reader(&owner, name).await);
    }
    tokio::time::pause();
    // Every response is kept unread, as a stalled client would leave it.
    let mut pending = tokio::task::JoinSet::new();
    for request in 0..50 {
        let token = &accounts[request % accounts.len()];
        let request = catalogue_request("GET", "/api/books", token);
        pending.spawn(server.router.clone().oneshot(request));
    }
    let responses = pending.join_all().await;
    let mut held = 0;
    let mut refused_at_once = 0;
    let mut refused_after_waiting = 0;
    for response in &responses {
        let response = response.as_ref().unwrap();
        if response.status() == StatusCode::OK {
            held += 1;
            continue;
        }
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        match response.headers()[header::RETRY_AFTER].to_str().unwrap() {
            "5" => refused_at_once += 1,
            "2" => refused_after_waiting += 1,
            other => panic!("unexpected Retry-After {other}"),
        }
    }
    assert_eq!((held, refused_after_waiting, refused_at_once), (2, 16, 32));
    drop(responses);
    tokio::time::resume();
    assert_eq!(
        server.get("/api/books", &owner).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn oversized_catalogue_metadata_fails_without_partial_feeds_and_releases_slots() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    server.state.library.write().await.books[0].description = Some("x".repeat(2 * 1024 * 1024 + 1));
    for route in [
        "/api/books",
        "/api/opds/books",
        "/abs/api/libraries/operalibre/items",
        "/abs/api/libraries/operalibre/search?q=",
    ] {
        let refused = server.get(route, &owner).await;
        assert_eq!(
            refused.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{route}: {}",
            refused.text()
        );
        assert!(
            refused.json()["message"]
                .as_str()
                .unwrap()
                .contains("metadata")
        );
        assert!(
            refused.body.len() < 4096,
            "{route} published {} bytes with the 413",
            refused.body.len()
        );
    }
    server.state.library.write().await.books[0].description = Some("A normal description".into());
    let good = server.get("/api/books", &owner).await;
    assert_eq!(good.status, StatusCode::OK);
    assert_eq!(good.json()[0]["description"], "A normal description");
}

#[tokio::test]
async fn password_recovery_refuses_a_previously_verified_hash() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "recovery-reader").await;
    let verified = server
        .state
        .users
        .read()
        .await
        .users
        .iter()
        .find(|user| user.username == "recovery-reader")
        .unwrap()
        .clone();
    let reset = server
        .send_json(
            "POST",
            &format!("/api/users/{}/password", verified.id),
            &owner,
            serde_json::json!({"newPassword":"a-brand-new-password"}),
        )
        .await;
    assert_eq!(reset.status, StatusCode::OK);
    let refused = super::finish_password_login(&server.state, &verified)
        .await
        .unwrap_err();
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        server.get("/api/auth/me", &reader).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(
        !server
            .state
            .sessions
            .read()
            .await
            .values()
            .any(|session| session.user_id == verified.id)
    );
    let fresh = server
        .send_json(
            "POST",
            "/api/auth/login",
            "",
            serde_json::json!({"username":"recovery-reader", "password":"a-brand-new-password"}),
        )
        .await;
    assert_eq!(fresh.status, StatusCode::OK, "{}", fresh.text());
}

#[tokio::test]
async fn password_recovery_refuses_agent_issuance_from_a_delayed_request_body() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "delayed-reader").await;
    let _old_agent = create_agent(&server, &reader, &["library"]).await;
    let id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let auth = server
        .state
        .users
        .read()
        .await
        .users
        .iter()
        .find(|user| user.id == id)
        .map(AuthUser::from)
        .unwrap();
    let session = CurrentSession {
        id: session_id_for_token(&reader),
        media_token: media_token_for_session(&reader),
    };
    let reset = server
        .send_json(
            "POST",
            &format!("/api/users/{id}/password"),
            &owner,
            serde_json::json!({"newPassword":"another-new-password"}),
        )
        .await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text());
    // These extensions were captured by middleware before a delayed body.
    let response = super::create_agent_token(
        State(server.state.clone()),
        Extension(auth),
        Extension(session),
        Json(
            serde_json::from_value(serde_json::json!({"name":"delayed", "scopes":["library"]}))
                .unwrap(),
        ),
    )
    .await;
    assert!(matches!(response, Err(error) if error.status == StatusCode::UNAUTHORIZED));
    assert!(
        !server
            .state
            .agent_tokens
            .read()
            .await
            .tokens
            .iter()
            .any(|token| token.user_id == id)
    );
    create_agent(&server, &owner, &["library"]).await;
}

#[tokio::test]
async fn concurrent_login_admission_is_bounded_even_when_password_queue_is_full() {
    let server = TestServer::start(0).await;
    let _workers = server
        .state
        .password_request_slots
        .clone()
        .acquire_many_owned(super::PASSWORD_REQUEST_CAPACITY as u32)
        .await
        .unwrap();
    let mut pending = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let state = server.state.clone();
        pending.spawn(async move {
            super::authenticate_and_open_session(
                &state,
                SocketAddr::from(([127, 0, 0, 1], 51234)),
                &HeaderMap::new(),
                super::LoginRequest {
                    username: "unknown".into(),
                    password: super::mint_identity_id(),
                },
            )
            .await
        });
    }
    while let Some(result) = pending.join_next().await {
        assert_eq!(
            result.unwrap().unwrap_err().status,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
    let keys = super::LoginThrottleKeys::new(std::net::IpAddr::from([127, 0, 0, 1]), "unknown");
    let attempts = server.state.login_attempts.lock().await;
    assert_eq!(attempts[&keys.account].failures, super::LOGIN_MAX_FAILURES);
    assert_eq!(attempts[&keys.ip].failures, super::LOGIN_MAX_FAILURES);
    assert!(server.state.sessions.read().await.is_empty());
}

#[tokio::test]
async fn a_burst_of_six_legitimate_logins_can_wait_for_password_workers() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let password = format!("test-{}", super::mint_identity_id());
    for index in 0..6 {
        let created = server.send_json("POST", "/api/users", &owner,
            serde_json::json!({"username":format!("burst-reader-{index}"),"password":password,"isAdmin":false})).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    }
    let mut pending = tokio::task::JoinSet::new();
    for index in 0..6 {
        let state = server.state.clone();
        let password = password.clone();
        pending.spawn(async move {
            super::authenticate_and_open_session(
                &state,
                SocketAddr::from(([127, 0, 0, 1], 51234)),
                &HeaderMap::new(),
                super::LoginRequest {
                    username: format!("burst-reader-{index}"),
                    password,
                },
            )
            .await
        });
    }
    while let Some(result) = pending.join_next().await {
        let (_, token) = result
            .unwrap()
            .expect("a bounded legitimate burst can wait");
        assert!(!token.is_empty());
    }
}

#[tokio::test]
#[cfg(unix)]
async fn packet_audio_stream_is_bounded_private_and_pins_the_source() {
    use std::io::Read;
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&owner).await;
    let original = packet_audio::fixture();
    let path = server.state.library_root.join("packet.m4b");
    fs::write(&path, &original).await.unwrap();
    server
        .state
        .library
        .write()
        .await
        .track_paths
        .insert(track.clone(), path.clone());
    let media = media_token_for_session(&owner);
    fn decoded(response: &TestResponse) -> Vec<u8> {
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(response.body.as_slice())
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    }
    let route = format!("/api/books/{book}/tracks/{track}/packet-stream");
    let get = |uri: String| Request::builder().uri(uri).body(Body::empty()).unwrap();
    assert_eq!(
        server
            .send(get(format!("{route}?op=bootstrap")))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let mut revision = String::new();
    let mut expected = Vec::new();
    for prefix in ["/api", "/abs/api"] {
        let response = server
            .send(get(format!(
                "{prefix}/books/{book}/tracks/{track}/packet-stream?op=bootstrap&token={media}"
            )))
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
        assert_eq!(response.header(header::CACHE_CONTROL), "private, no-store");
        assert_eq!(response.header(header::CONTENT_ENCODING), "gzip");
        let json: serde_json::Value = serde_json::from_slice(&decoded(&response)).unwrap();
        revision = json["revision"].as_str().unwrap().into();
        expected = general_purpose::STANDARD
            .decode(json["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(json["length"].as_u64().unwrap(), expected.len() as u64);
    }
    let range = format!("{route}?op=range&offset=3&count=20&revision={revision}&token={media}");
    let response = server.send(get(range.clone())).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(decoded(&response), expected[3..23]);
    for suffix in [
        "count=65537&offset=0",
        "count=1&offset=18446744073709551615",
        "count=0&offset=0",
    ] {
        let response = server
            .send(get(format!(
                "{route}?op=range&{suffix}&revision={revision}&token={media}"
            )))
            .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(
        server
            .send(get(format!(
                "{route}?op=range&offset=0&count=1&revision=old&token={media}"
            )))
            .await
            .status,
        StatusCode::CONFLICT
    );
    let mut replaced = original.clone();
    *replaced.last_mut().unwrap() = b'X';
    fs::write(&path, &replaced).await.unwrap();
    assert_eq!(server.send(get(range)).await.status, StatusCode::CONFLICT);
    assert_eq!(
        server
            .get(&format!("/api/books/{book}/tracks/{track}/stream"), &owner)
            .await
            .body,
        replaced
    );
    fs::write(&path, b"not an MP4").await.unwrap();
    assert_eq!(
        server
            .send(get(format!("{route}?op=bootstrap&token={media}")))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

/// The fixture with a padding box added at the end of `moov`, as tag editors leave it.
fn padded_packet_fixture(padding: u32) -> Vec<u8> {
    let mut bytes = packet_audio::fixture();
    let grown = |bytes: &mut [u8], at: usize| {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) + padding;
        bytes[at..at + 4].copy_from_slice(&size.to_be_bytes());
    };
    let named = |bytes: &[u8], kind: &[u8]| bytes.windows(4).position(|b| b == kind).unwrap();
    let movie = named(&bytes, b"moov") - 4;
    let chunks = named(&bytes, b"stco") + 12;
    grown(&mut bytes, movie);
    grown(&mut bytes, chunks);
    grown(&mut bytes, chunks + 4);
    let end = named(&bytes, b"mdat") - 4;
    let mut free = vec![0; padding as usize];
    free[..4].copy_from_slice(&padding.to_be_bytes());
    free[4..8].copy_from_slice(b"free");
    bytes.splice(end..end, free);
    bytes
}

#[tokio::test]
#[cfg(unix)]
async fn packet_audio_drops_padding_only_where_no_client_can_hold_the_old_layout() {
    use std::io::Read;
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&owner).await;
    let path = server.state.library_root.join("packet.m4b");
    server
        .state
        .library
        .write()
        .await
        .track_paths
        .insert(track.clone(), path.clone());
    let media = media_token_for_session(&owner);
    let track = format!("/api/books/{book}/tracks/{track}");
    let bare = {
        let mut file = tempfile::tempfile().unwrap();
        std::io::Write::write_all(&mut file, &packet_audio::fixture()).unwrap();
        packet_audio::PacketAudio::open(&mut file)
            .unwrap()
            .header
            .len()
    };
    // At the limit the padding stays, as it always has; one byte more was refused.
    let room = (65_536 - bare) as u32;
    for (padding, start) in [(room, 65_536), (room + 1, bare), (700_000, bare)] {
        let stored = padded_packet_fixture(padding);
        fs::write(&path, &stored).await.unwrap();
        let get = async |query: String| {
            let request = Request::builder()
                .uri(format!("{track}/packet-stream?{query}&token={media}"))
                .body(Body::empty())
                .unwrap();
            let response = server.send(request).await;
            assert_eq!(response.status, StatusCode::OK, "{}", response.text());
            let mut bytes = Vec::new();
            flate2::read::GzDecoder::new(response.body.as_slice())
                .read_to_end(&mut bytes)
                .unwrap();
            bytes
        };
        let opening: serde_json::Value =
            serde_json::from_slice(&get("op=bootstrap".into()).await).unwrap();
        assert_eq!(opening["length"], start + 20, "padding of {padding}");
        let revision = opening["revision"].as_str().unwrap();
        assert_eq!(
            get(format!(
                "op=range&offset={start}&count=20&revision={revision}"
            ))
            .await,
            b"ab\0\0\0cde\0\0fghi\0jklmn"
        );

        // The stored file keeps its bytes and its validator.
        let whole = server.get(&format!("{track}/stream"), &owner).await;
        assert_eq!(whole.body, stored);
        for (validator, status) in [
            (whole.header(header::ETAG), StatusCode::PARTIAL_CONTENT),
            ("\"old\"".into(), StatusCode::OK),
        ] {
            let request = Request::builder()
                .uri(format!("{track}/stream"))
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .header(header::RANGE, "bytes=8-15")
                .header(header::IF_RANGE, validator)
                .body(Body::empty())
                .unwrap();
            let resumed = server.send(request).await;
            assert_eq!(resumed.status, status);
            assert_eq!(
                resumed.body,
                if status == StatusCode::OK {
                    &stored[..]
                } else {
                    &stored[8..16]
                }
            );
        }
    }
}

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const STATUS: &str = "/api/experimental-features/chapter-notes";
const PROVIDER: &str = "/api/experimental-features/chapter-notes/provider";

async fn enable(server: &TestServer, owner: &str) {
    let enabled = server
        .send_json(
            "PUT",
            &format!("{STATUS}/enabled"),
            owner,
            serde_json::json!({ "enabled": true }),
        )
        .await;
    assert_eq!(enabled.status, StatusCode::OK, "{}", enabled.text());
}

/// An OpenAI-compatible endpoint that writes a note naming the chapter it
/// was given, and counts how often it was asked.
async fn fake_model_endpoint() -> (String, Arc<AtomicUsize>) {
    model_with_bad_replies(0).await
}

async fn model_with_bad_replies(bad: usize) -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<serde_json::Value>| {
            let counter = counter.clone();
            async move {
                let call = counter.fetch_add(1, Ordering::SeqCst);
                if call < bad {
                    let content = if call == 0 {
                        None
                    } else {
                        Some(r#"{"notes":"wrong format"}"#)
                    };
                    return Json(serde_json::json!({"choices":[{"message":{"content":content}}]}));
                }
                let prompt = body["messages"][1]["content"].as_str().unwrap().to_string();
                let heading = prompt.lines().nth(1).unwrap().to_string();
                let text = prompt
                    .split("<chapter_text>\n")
                    .nth(1)
                    .and_then(|rest| rest.split("\n</chapter_text>").next())
                    .unwrap()
                    .to_string();
                let note = serde_json::json!({
                    "synopsis": format!("Before {heading}"),
                    "summary": format!("All of {heading}: {text}"),
                    "people": ["Ana: the pilot"],
                    "terms": [],
                });
                Json(serde_json::json!({
                    "choices": [{ "message": { "content": note.to_string() } }],
                }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}/v1"), calls)
}

async fn generate_and_wait(server: &TestServer, owner: &str, book: &str) -> serde_json::Value {
    generate_mode(server, owner, book, "").await
}

async fn generate_mode(
    server: &TestServer,
    owner: &str,
    book: &str,
    suffix: &str,
) -> serde_json::Value {
    let notes = generation_result(server, owner, book, suffix).await;
    assert!(notes["generation"].is_null(), "{notes}");
    notes
}

async fn generation_result(
    server: &TestServer,
    owner: &str,
    book: &str,
    suffix: &str,
) -> serde_json::Value {
    let route = format!("/api/books/{book}/chapter-notes");
    let started = server
        .send_json(
            "POST",
            &format!("{route}{suffix}"),
            owner,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text());
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let notes = server.get(&route, owner).await.json();
            match notes["generation"]["state"].as_str() {
                None | Some("failed" | "partial") => return notes,
                Some(_) => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    })
    .await
    .expect("chapter notes generation timed out")
}

#[tokio::test]
async fn unreadable_saved_notes_are_not_treated_as_an_empty_book() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    enable(&server, &owner).await;
    let books = server.get("/api/books", &owner).await.json();
    let book = books[0]["id"].as_str().unwrap();
    let key = format!("chapter-notes:{book}");
    server
        .state
        .database
        .transaction(move |db| write_document(db, &key, "{}"))
        .await
        .unwrap();
    let notes = generation_result(&server, &owner, book, "/missing").await;
    assert_eq!(notes["generation"]["state"], "failed");
    assert_eq!(
        notes["generation"]["error"],
        "Could not read saved chapter notes."
    );
}

/// Two minute-long tracks, which are the book's two chapters.
fn two_chapter_book(server: &TestServer) {
    for track in ["01 Track.wav", "02 Track.wav"] {
        std::fs::write(
            server.library_root.join("Book 00").join(track),
            silent_wav(60),
        )
        .unwrap();
    }
}

async fn set_position(server: &TestServer, owner: &str, book: &str, track: &str, seconds: f64) {
    let saved = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            owner,
            serde_json::json!({ "trackId": track, "positionSeconds": seconds - 60.0, "bookPositionSeconds": seconds }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
}

#[tokio::test]
async fn only_the_owner_sets_up_chapter_notes_and_the_key_never_comes_back() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "notes-reader").await;
    let (book, _) = server.first_book_and_track(&owner).await;

    let off = server
        .get(&format!("/api/books/{book}/chapter-notes"), &owner)
        .await;
    assert_eq!(off.status, StatusCode::NOT_FOUND);
    let refused = server
        .send_json(
            "PUT",
            &format!("{STATUS}/enabled"),
            &reader,
            serde_json::json!({ "enabled": true }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    enable(&server, &owner).await;

    let no_key = server
        .send_json(
            "PUT",
            PROVIDER,
            &owner,
            serde_json::json!({ "kind": "anthropic" }),
        )
        .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text());
    let bad_url = server
        .send_json(
            "PUT",
            PROVIDER,
            &owner,
            serde_json::json!({ "kind": "openAiCompatible", "model": "llama", "baseUrl": "file:///etc" }),
        )
        .await;
    assert_eq!(bad_url.status, StatusCode::BAD_REQUEST);
    let saved = server
        .send_json(
            "PUT",
            PROVIDER,
            &owner,
            serde_json::json!({ "kind": "anthropic", "apiKey": "sk-ant-secret" }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let status = saved.json();
    assert_eq!(
        status["provider"]["model"],
        chapter_notes::DEFAULT_ANTHROPIC_MODEL
    );
    assert_eq!(status["provider"]["hasApiKey"], true);
    assert!(!saved.text().contains("sk-ant-secret"));

    // Changing the model keeps the key that was already saved.
    let renamed = server
        .send_json(
            "PUT",
            PROVIDER,
            &owner,
            serde_json::json!({ "kind": "anthropic", "model": "claude-haiku-5-5" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text());
    assert_eq!(renamed.json()["provider"]["hasApiKey"], true);

    let seen_by_reader = server.get(STATUS, &reader).await;
    assert_eq!(seen_by_reader.json()["enabled"], true);
    assert!(seen_by_reader.json()["provider"].is_null());
    assert_eq!(seen_by_reader.json()["canGenerate"], false);
    let reader_generates = server
        .send_json(
            "POST",
            &format!("/api/books/{book}/chapter-notes"),
            &reader,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(reader_generates.status, StatusCode::FORBIDDEN);
    let reader_sets = server
        .send_json(
            "PUT",
            PROVIDER,
            &reader,
            serde_json::json!({ "kind": "anthropic", "apiKey": "x" }),
        )
        .await;
    assert_eq!(reader_sets.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_saved_key_is_not_carried_to_a_different_endpoint() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    enable(&server, &owner).await;
    let save = |base_url: &'static str, api_key: Option<&'static str>| {
        let mut body = serde_json::json!({ "kind": "openAiCompatible", "model": "llama", "baseUrl": base_url });
        if let Some(key) = api_key {
            body["apiKey"] = key.into();
        }
        server.send_json("PUT", PROVIDER, &owner, body)
    };

    let saved = save("http://127.0.0.1:11434/v1", Some("sk-local")).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    // The same server under another path keeps its key.
    let moved = save("http://127.0.0.1:11434/api/v1", None).await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.text());
    assert_eq!(moved.json()["provider"]["hasApiKey"], true);

    for elsewhere in [
        "http://192.168.1.20:11434/api/v1",
        "http://127.0.0.1:8080/api/v1",
        "https://127.0.0.1:11434/api/v1",
    ] {
        let refused = save(elsewhere, None).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{elsewhere}");
        assert!(
            refused.text().contains("Enter the API key again"),
            "{}",
            refused.text()
        );
    }
    let status = server.get(STATUS, &owner).await.json();
    assert_eq!(
        status["provider"]["baseUrl"],
        "http://127.0.0.1:11434/api/v1"
    );
    assert_eq!(status["provider"]["hasApiKey"], true);

    let rekeyed = save("http://192.168.1.20:11434/v1", Some("sk-lan")).await;
    assert_eq!(rekeyed.status, StatusCode::OK, "{}", rekeyed.text());
    assert_eq!(rekeyed.json()["provider"]["hasApiKey"], true);
    // Without a saved key there is nothing to protect.
    let keyless = save("http://192.168.1.20:11434/v1", Some("")).await;
    assert_eq!(keyless.json()["provider"]["hasApiKey"], false);
    let keyless_moved = save("http://192.168.1.30:11434/v1", None).await;
    assert_eq!(
        keyless_moved.status,
        StatusCode::OK,
        "{}",
        keyless_moved.text()
    );
}

#[tokio::test]
async fn agents_get_notes_only_as_far_as_the_listener_has_heard() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    two_chapter_book(&server);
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
                    serde_json::to_vec(&serde_json::json!({
                        "version": alignment::SYNC_MAP_VERSION,
                        "generator": "echogarden",
                        "precision": "sentence",
                        "fragments": [
                            { "startSeconds": 0.0, "endSeconds": 3.0, "href": "a.xhtml", "text": "Ana took off." },
                            { "startSeconds": 61.0, "endSeconds": 64.0, "href": "b.xhtml", "text": "The engine died." },
                        ],
                    }))
                    .unwrap(),
                ),
            ],
        )
        .await;
    let books = server.get("/api/books", &owner).await.json();
    let book = books[0]["id"].as_str().unwrap().to_string();
    let second_track = books[0]["tracks"][1]["id"].as_str().unwrap().to_string();
    enable(&server, &owner).await;
    let (endpoint, calls) = fake_model_endpoint().await;
    let saved = server
        .send_json(
            "PUT",
            PROVIDER,
            &owner,
            serde_json::json!({ "kind": "openAiCompatible", "model": "local", "baseUrl": endpoint }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    let notes = generate_and_wait(&server, &owner, &book).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(notes["chapters"][1]["source"], "ebook");
    assert_eq!(
        notes["chapters"][1]["summary"],
        format!("All of {}: The engine died.", "Chapter 2 of 2: 02 Track")
    );

    let secret = create_agent(&server, &owner, &["text"]).await;
    let (failed, unstarted) = call_agent_tool(
        &server,
        &secret,
        "get_chapter_notes",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(!failed, "{unstarted}");
    assert_eq!(unstarted["chapters"], serde_json::json!([]));
    assert_eq!(unstarted["chaptersAhead"], 2);

    // Into the second chapter: the first is told in full, the second only
    // by its synopsis.
    set_position(&server, &owner, &book, &second_track, 64.0).await;
    let (_, partway) = call_agent_tool(
        &server,
        &secret,
        "get_chapter_notes",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert_eq!(partway["chapters"][0]["listener"], "heard");
    assert_eq!(
        partway["chapters"][0]["summary"],
        "All of Chapter 1 of 2: 01 Track: Ana took off."
    );
    assert_eq!(partway["chapters"][1]["listener"], "current");
    assert_eq!(
        partway["chapters"][1]["synopsis"],
        "Before Chapter 2 of 2: 02 Track"
    );
    assert!(!partway.to_string().contains("engine died"), "{partway}");

    let (_, spoiled) = call_agent_tool(
        &server,
        &secret,
        "get_chapter_notes",
        serde_json::json!({ "bookId": book, "chapter": 1, "includeSpoilers": true }),
    )
    .await;
    assert_eq!(spoiled["chapters"][0]["spoiler"], true);
    assert!(spoiled.to_string().contains("engine died"));

    // Unchanged text is not sent to the model again.
    generate_and_wait(&server, &owner, &book).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // Simulate an interrupted run, then switch models before filling the gap.
    let key = format!("chapter-notes:{book}");
    let partial = serde_json::json!({"chapters": [notes["chapters"][0]]});
    server
        .state
        .database
        .transaction(move |db| write_document(db, &key, &partial.to_string()))
        .await
        .unwrap();
    let changed = server
        .send_json(
            "PUT",
            PROVIDER,
            &owner,
            serde_json::json!({"kind":"openAiCompatible", "model":"new", "baseUrl":endpoint}),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK);
    let filled = generate_mode(&server, &owner, &book, "/missing").await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(filled["chapters"][0], notes["chapters"][0]);
    assert_eq!(filled["chapters"][1]["model"], "new");
    let replaced = generate_mode(&server, &owner, &book, "/regenerate").await;
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert_eq!(replaced["chapters"][0]["model"], "new");

    let removed = server
        .send(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/books/{book}/chapter-notes"))
                .header(header::AUTHORIZATION, format!("Bearer {owner}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.text());
    let (failed, gone) = call_agent_tool(
        &server,
        &secret,
        "get_chapter_notes",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(failed);
    assert!(
        gone.as_str().unwrap().contains("no chapter notes yet"),
        "{gone}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_book_without_an_ebook_is_transcribed_and_recapped_up_to_the_listener() {
    use std::os::unix::fs::PermissionsExt;
    let mut server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    two_chapter_book(&server);
    let tools = server.library_root.parent().unwrap().join("fake-tools");
    std::fs::create_dir_all(&tools).unwrap();
    // The fake ffmpeg writes where the cut starts in place of audio, and the
    // fake recognizer hears that back as two sentences. Like ffmpeg, it
    // treats an output of `-` (the loudness pass) as stdout, not a file.
    let ffmpeg = tools.join("ffmpeg");
    std::fs::write(
        &ffmpeg,
        "#!/bin/sh\nstart=''\nprevious=''\nfor argument in \"$@\"; do\n  [ \"$previous\" = -ss ] && start=\"$argument\"\n  previous=\"$argument\"\n  last=\"$argument\"\ndone\nif [ \"$last\" = - ]; then printf '%s' \"$start\"; else printf '%s' \"$start\" > \"$last\"; fi\n",
    )
    .unwrap();
    let echogarden = tools.join("echogarden");
    std::fs::write(
        &echogarden,
        "#!/bin/sh\nstart=$(cat \"$2\")\nprintf '[{\"type\":\"segment\",\"text\":\"x\",\"startTime\":0,\"endTime\":50,\"timeline\":[{\"type\":\"sentence\",\"text\":\"Opened at %s.\",\"startTime\":1,\"endTime\":3},{\"type\":\"sentence\",\"text\":\"Much later.\",\"startTime\":40,\"endTime\":50}]}]' \"$start\" > \"$3\"\n",
    )
    .unwrap();
    for script in [&ffmpeg, &echogarden] {
        std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    server.state.alignment_config = AlignmentConfig::Manual(echogarden.clone());
    server.state.faststart_tools = Some(faststart::Tools {
        ffmpeg,
        ffprobe: None,
    });
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    server.add_companions_to_first_book(&owner, &[]).await;
    let books = server.get("/api/books", &owner).await.json();
    let book = books[0]["id"].as_str().unwrap().to_string();
    let second_track = books[0]["tracks"][1]["id"].as_str().unwrap().to_string();
    enable(&server, &owner).await;
    assert_eq!(
        server.get(STATUS, &owner).await.json()["transcriptionAvailable"],
        true
    );

    // With no model set up, generation stops at the transcript.
    let notes = generate_and_wait(&server, &owner, &book).await;
    assert_eq!(notes["chapters"][0]["source"], "transcript");
    assert!(notes["chapters"][0]["summary"].is_null());

    let secret = create_agent(&server, &owner, &["text"]).await;
    set_position(&server, &owner, &book, &second_track, 64.0).await;
    let (failed, so_far) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(!failed, "{so_far}");
    assert_eq!(so_far["chapter"]["index"], 1);
    assert_eq!(so_far["chapter"]["text"], "Opened at 0.000.");
    let (_, first) = call_agent_tool(
        &server,
        &secret,
        "get_text_so_far",
        serde_json::json!({ "bookId": book, "chapter": 0 }),
    )
    .await;
    assert_eq!(first["chapter"]["text"], "Opened at 0.000. Much later.");
    let (_, listed) = call_agent_tool(
        &server,
        &secret,
        "get_chapter_notes",
        serde_json::json!({ "bookId": book }),
    )
    .await;
    assert!(
        listed["note"].as_str().unwrap().contains("get_text_so_far"),
        "{listed}"
    );
}

#[tokio::test]
async fn bad_replies_retry_the_same_chapter_and_leave_only_unresolved_gaps() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    enable(&server, &owner).await;
    let (endpoint, calls) = model_with_bad_replies(3).await;
    let saved = server.send_json(
        "PUT", PROVIDER, &owner,
        serde_json::json!({ "kind": "openAiCompatible", "model": "local", "baseUrl": endpoint }),
    ).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    let map = server._root.path().join("retry.sync.json");
    write_json_atomic(&map, &serde_json::json!({
        "version": alignment::SYNC_MAP_VERSION,
        "precision": "sentence",
        "fragments": [
            { "startSeconds": 0.0, "endSeconds": 3.0, "href": "a.xhtml", "text": "Ana took off." },
            { "startSeconds": 11.0, "endSeconds": 14.0, "href": "b.xhtml", "text": "Ana landed." },
        ],
    })).await.unwrap();
    let book = server.state.library.read().await.books[0].id.clone();
    server
        .state
        .library
        .write()
        .await
        .sync_paths
        .insert(book.clone(), map);
    let partial = generation_result(&server, &owner, &book, "/missing").await;
    assert_eq!(partial["generation"]["state"], "partial");
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(
        partial["generation"]["error"]
            .as_str()
            .unwrap()
            .contains("Chapter 1")
    );
    let chapters = partial["chapters"].as_array().unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0]["index"], 1);
    assert!(
        chapters[0]["summary"]
            .as_str()
            .unwrap()
            .ends_with("Ana landed.")
    );

    let complete = generate_mode(&server, &owner, &book, "/missing").await;
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert!(
        complete["chapters"][0]["summary"]
            .as_str()
            .unwrap()
            .ends_with("Ana took off.")
    );
    assert_eq!(complete["chapters"][1], chapters[0]);
}

/// A model that answers each prompt with what `reply` makes of it: a note and
/// whether it was cut off. Every prompt it was sent is kept.
async fn scripted_model(
    reply: fn(&str) -> (serde_json::Value, bool),
) -> (String, Arc<Mutex<Vec<String>>>) {
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let seen = prompts.clone();
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<serde_json::Value>| {
            let seen = seen.clone();
            async move {
                let prompt = body["messages"][1]["content"].as_str().unwrap().to_string();
                let (note, cut_off) = reply(&prompt);
                seen.lock().await.push(prompt);
                Json(serde_json::json!({ "choices": [{
                    "finish_reason": if cut_off { "length" } else { "stop" },
                    "message": { "content": note.to_string() },
                }] }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}/v1"), prompts)
}

/// The first book with two chapters of text, and `endpoint` to write its notes.
async fn book_with_text(server: &TestServer, owner: &str, endpoint: &str) -> String {
    enable(server, owner).await;
    let saved = server
        .send_json(
            "PUT",
            PROVIDER,
            owner,
            serde_json::json!({ "kind": "openAiCompatible", "model": "local", "baseUrl": endpoint }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let map = server._root.path().join("words.sync.json");
    write_json_atomic(&map, &serde_json::json!({
        "version": alignment::SYNC_MAP_VERSION,
        "precision": "sentence",
        "fragments": [
            { "startSeconds": 0.0, "endSeconds": 3.0, "href": "a.xhtml", "text": "Ana saw Velkarn." },
            { "startSeconds": 11.0, "endSeconds": 14.0, "href": "b.xhtml", "text": "Velkarn was quiet." },
        ],
    }))
    .await
    .unwrap();
    let book = server.state.library.read().await.books[0].id.clone();
    let mut library = server.state.library.write().await;
    library.sync_paths.insert(book.clone(), map);
    book
}

#[tokio::test]
async fn a_cut_off_reply_is_asked_again_without_its_dictionary() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (endpoint, prompts) = scripted_model(|prompt| {
        let note =
            serde_json::json!({ "synopsis": "Before.", "summary": "All of it.", "dictionary": [] });
        (note, !prompt.contains("Skip the dictionary"))
    })
    .await;
    let book = book_with_text(&server, &owner, &endpoint).await;
    let notes = generate_and_wait(&server, &owner, &book).await;
    assert_eq!(notes["chapters"].as_array().unwrap().len(), 2, "{notes}");
    assert_eq!(notes["chapters"][0]["summary"], "All of it.");
    assert_eq!(prompts.lock().await.len(), 4);
}

#[tokio::test]
async fn a_dictionary_is_kept_and_carried_into_later_chapters() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    // The second chapter's first reply is unusable, so it is asked twice.
    let (endpoint, prompts) = scripted_model(|prompt| {
        let first = prompt.contains("Chapter 1 of 2");
        let summary = if first || prompt.contains("Return only one") { "All." } else { "" };
        let known = if first { "A walled harbor." } else { "A walled harbor, now empty." };
        let note = serde_json::json!({
            "synopsis": "Before.", "summary": summary,
            "dictionary": [{ "name": "Velkarn", "person": false, "intro": "A harbor.", "known": known }],
        });
        (note, false)
    })
    .await;
    let book = book_with_text(&server, &owner, &endpoint).await;
    let notes = generate_and_wait(&server, &owner, &book).await;
    let route = format!("/api/books/{book}/chapter-notes");
    assert_eq!(
        server.get(&route, &owner).await.json()["chapters"],
        notes["chapters"]
    );
    assert_eq!(
        notes["chapters"][0]["dictionary"],
        serde_json::json!([{ "name": "Velkarn", "person": false, "intro": "A harbor.", "known": "A walled harbor." }])
    );
    // Made again, the first chapter is still told nothing of the second.
    generate_mode(&server, &owner, &book, "/regenerate").await;
    let prompts = prompts.lock().await;
    assert_eq!(prompts.len(), 6);
    for run in prompts.chunks(3) {
        assert!(!run[0].contains("<earlier_definitions>"), "{}", run[0]);
        for prompt in &run[1..] {
            assert!(
                prompt.contains(
                    "<earlier_definitions>\nVelkarn: A walled harbor.\n</earlier_definitions>"
                ),
                "{prompt}"
            );
        }
    }
}

#[tokio::test]
async fn notes_saved_before_dictionaries_still_open() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    enable(&server, &owner).await;
    let book = server.state.library.read().await.books[0].id.clone();
    let key = format!("chapter-notes:{book}");
    let stored = serde_json::json!({ "updatedAt": "", "chapters": [{
        "index": 0, "title": "One", "startSeconds": 0.0, "endSeconds": 60.0, "source": "ebook",
        "charactersOfText": 4, "summary": "All.", "terms": ["Velkarn: a harbor"], "storedTextHash": "x",
    }] });
    server
        .state
        .database
        .transaction(move |db| write_document(db, &key, &stored.to_string()))
        .await
        .unwrap();
    let notes = server
        .get(&format!("/api/books/{book}/chapter-notes"), &owner)
        .await
        .json();
    assert_eq!(notes["chapters"][0]["terms"][0], "Velkarn: a harbor");
    assert!(notes["chapters"][0].get("dictionary").is_none());
}

#[tokio::test]
async fn daily_schedule_resumes_missing_notes_and_skips_complete_books() {
    const SCHEDULE: &str = "/api/experimental-features/chapter-notes/schedule";
    let server = TestServer::start(4).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "schedule-reader").await;
    enable(&server, &owner).await;
    assert_eq!(server.get(SCHEDULE, &owner).await.json()["timeZone"], "");
    let rule = serde_json::json!({
        "enabled": true, "localTime": "02:00", "timeZone": "America/New_York", "booksPerRun": 1
    });
    assert_eq!(
        server.get(SCHEDULE, &reader).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server
            .send_json("PUT", SCHEDULE, &reader, rule.clone())
            .await
            .status,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(
        server
            .send_json("PUT", SCHEDULE, &owner, rule.clone())
            .await
            .status,
        StatusCode::BAD_REQUEST,
    );

    let (endpoint, calls) = fake_model_endpoint().await;
    let saved = server.send_json(
        "PUT", PROVIDER, &owner,
        serde_json::json!({ "kind": "openAiCompatible", "model": "local", "baseUrl": endpoint }),
    ).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());

    let map = server._root.path().join("schedule.sync.json");
    write_json_atomic(&map, &serde_json::json!({
        "version": alignment::SYNC_MAP_VERSION,
        "precision": "sentence",
        "fragments": [
            { "startSeconds": 0.0, "endSeconds": 3.0, "href": "a.xhtml", "text": "Ana took off." },
            { "startSeconds": 11.0, "endSeconds": 14.0, "href": "b.xhtml", "text": "Ana landed." },
        ],
    })).await.unwrap();
    let ids = {
        let mut library = server.state.library.write().await;
        let mut ids: Vec<_> = library.books.iter().map(|book| book.id.clone()).collect();
        ids.sort_unstable();
        for id in &ids[..3] {
            library.sync_paths.insert(id.clone(), map.clone());
        }
        ids
    };
    generate_and_wait(&server, &owner, &ids[0]).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let partial_map = server._root.path().join("partial.sync.json");
    write_json_atomic(&partial_map, &serde_json::json!({
        "version": alignment::SYNC_MAP_VERSION,
        "precision": "sentence",
        "fragments": [{ "startSeconds": 0.0, "endSeconds": 3.0, "href": "a.xhtml", "text": "Ana took off." }],
    })).await.unwrap();
    server
        .state
        .library
        .write()
        .await
        .sync_paths
        .insert(ids[1].clone(), partial_map);
    let partial = generate_and_wait(&server, &owner, &ids[1]).await;
    assert!(partial["chapters"][0]["summary"].is_string());
    assert_eq!(partial["chapters"].as_array().unwrap().len(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    server
        .state
        .library
        .write()
        .await
        .sync_paths
        .insert(ids[1].clone(), map);

    // A stored transcript entry without a written summary still needs notes.
    let transcript_book = format!("chapter-notes:{}", ids[2]);
    server.state.database.transaction(move |db| write_document(
        db,
        &transcript_book,
        r#"{"chapters":[{"index":0,"title":"01 Track","startSeconds":0,"endSeconds":10,"source":"transcript","charactersOfText":13}]}"#,
    )).await.unwrap();

    // Administration lists the same books the schedule is about to pick from.
    const BOOKS: &str = "/api/experimental-features/chapter-notes/books";
    assert_eq!(
        server.get(BOOKS, &reader).await.status,
        StatusCode::FORBIDDEN
    );
    let overview = server.get(BOOKS, &owner).await.json();
    let listed = |id: &str| {
        let books = overview["books"].as_array().unwrap();
        let book = books.iter().find(|book| book["id"] == id).unwrap();
        serde_json::json!([
            book["total"],
            book["written"],
            book["saved"],
            book["missing"],
            book["canMake"]
        ])
    };
    assert_eq!(listed(&ids[0]), serde_json::json!([2, 2, 2, [], true]));
    assert_eq!(
        listed(&ids[1]),
        serde_json::json!([2, 1, 1, [[1, 1]], true])
    );
    assert_eq!(
        listed(&ids[2]),
        serde_json::json!([2, 0, 1, [[0, 1]], true])
    );
    assert_eq!(
        listed(&ids[3]),
        serde_json::json!([2, 0, 0, [[0, 1]], false])
    );

    let saved = server
        .send_json("PUT", SCHEDULE, &owner, rule.clone())
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let due = saved.json()["nextRunAt"].as_u64().unwrap();
    chapter_notes::schedule::tick(&server.state, due - 1)
        .await
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    chapter_notes::schedule::tick(&server.state, due)
        .await
        .unwrap();

    let wait_for_summary = |id: &str| {
        let route = format!("/api/books/{id}/chapter-notes");
        let server = &server;
        let owner = &owner;
        tokio::time::timeout(Duration::from_secs(5), async move {
            loop {
                let notes = server.get(&route, owner).await.json();
                if notes["chapters"][1]["summary"].is_string() && notes["generation"].is_null() {
                    return;
                }
                assert_ne!(notes["generation"]["state"], "failed", "{notes}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
    };
    wait_for_summary(&ids[1]).await.unwrap();
    let first = server.get(SCHEDULE, &owner).await.json();
    assert_eq!(first["lastQueued"], 1);
    let next_due = first["nextRunAt"].as_u64().unwrap();
    assert!(next_due > due);

    chapter_notes::schedule::tick(&server.state, due)
        .await
        .unwrap();
    assert_eq!(server.get(SCHEDULE, &owner).await.json(), first);
    assert_eq!(calls.load(Ordering::SeqCst), 4);

    chapter_notes::schedule::tick(&server.state, next_due + 16 * 60 * 1000)
        .await
        .unwrap();
    let missed = server.get(SCHEDULE, &owner).await.json();
    assert!(missed["lastError"].as_str().unwrap().contains("missed"));
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    chapter_notes::schedule::tick(&server.state, missed["nextRunAt"].as_u64().unwrap())
        .await
        .unwrap();
    wait_for_summary(&ids[2]).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 6);

    let third = server.get(SCHEDULE, &owner).await.json();
    chapter_notes::schedule::tick(&server.state, third["nextRunAt"].as_u64().unwrap())
        .await
        .unwrap();
    let empty = server.get(SCHEDULE, &owner).await.json();
    assert_eq!(empty["lastQueued"], 0);

    let mut off = rule;
    off["enabled"] = false.into();
    let disabled = server.send_json("PUT", SCHEDULE, &owner, off).await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.text());
    assert!(disabled.json()["nextRunAt"].is_null());
    assert_eq!(disabled.json()["timeZone"], "America/New_York");
    chapter_notes::schedule::tick(&server.state, empty["nextRunAt"].as_u64().unwrap())
        .await
        .unwrap();
    assert_eq!(server.get(SCHEDULE, &owner).await.json(), disabled.json());
}

/// Chapters can be renamed after their notes were written. The book's page no
/// longer shows those notes, so neither the overview nor the schedule counts them.
#[tokio::test]
async fn notes_for_a_renamed_chapter_count_as_missing() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    const BOOKS: &str = "/api/experimental-features/chapter-notes/books";
    assert_eq!(
        server.get(BOOKS, &owner).await.status,
        StatusCode::NOT_FOUND
    );
    enable(&server, &owner).await;
    let (endpoint, _) = fake_model_endpoint().await;
    let book = book_with_text(&server, &owner, &endpoint).await;
    let done = generate_and_wait(&server, &owner, &book).await;
    let total = done["chapters"].as_array().unwrap().len();
    let before = server.get(BOOKS, &owner).await.json();
    assert_eq!(before["books"][0]["written"], total);
    assert_eq!(before["books"][0]["missing"], serde_json::json!([]));

    const SCHEDULE: &str = "/api/experimental-features/chapter-notes/schedule";
    let rule = serde_json::json!({
        "enabled": true, "localTime": "02:00", "timeZone": "America/New_York", "booksPerRun": 1
    });
    let due = server.send_json("PUT", SCHEDULE, &owner, rule).await.json()["nextRunAt"]
        .as_u64()
        .unwrap();
    chapter_notes::schedule::tick(&server.state, due)
        .await
        .unwrap();
    let complete = server.get(SCHEDULE, &owner).await.json();
    assert_eq!(complete["lastQueued"], 0);

    server.state.library.write().await.books[0].chapters[0].title = "Renamed".into();
    let after = server.get(BOOKS, &owner).await.json();
    assert_eq!(after["books"][0]["written"], total - 1);
    assert_eq!(after["books"][0]["missing"], serde_json::json!([[0, 0]]));
    let next = complete["nextRunAt"].as_u64().unwrap();
    chapter_notes::schedule::tick(&server.state, next)
        .await
        .unwrap();
    assert_eq!(server.get(SCHEDULE, &owner).await.json()["lastQueued"], 1);
}

use super::*;

// ---------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------

#[tokio::test]
async fn protected_routes_reject_an_anonymous_caller() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;

    let response = server
        .send(
            Request::builder()
                .uri("/api/books")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_invalid_token_is_rejected() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;

    let response = server.get("/api/books", "not-a-real-token").await;

    assert_eq!(response.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn setup_cannot_run_twice() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;

    let second = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "username": "usurper",
                        "password": "usurper-password-1234"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;

    assert_eq!(second.status, StatusCode::BAD_REQUEST, "{}", second.text());
}

#[tokio::test]
async fn logging_out_invalidates_the_token() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;

    let logout = server
        .send_json("POST", "/api/auth/logout", &token, serde_json::json!({}))
        .await;
    assert_eq!(logout.status, StatusCode::OK, "{}", logout.text());

    let after = server.get("/api/books", &token).await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unknown_api_paths_return_json_not_the_spa_fallback() {
    let server = TestServer::start(1).await;

    let response = server
        .send(
            Request::builder()
                .uri("/api/does-not-exist")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert!(response.header(header::CONTENT_TYPE).contains("json"));
}

// ---------------------------------------------------------------------------
// Authorization
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_listener_chooses_and_clears_their_own_picture() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "reader").await;

    // The key is always sent, so a client can tell this server stores pictures.
    let before = server.get("/api/auth/me", &reader).await.json();
    assert!(before.get("avatar").is_some_and(|value| value.is_null()));

    let chosen = server
        .send_json(
            "PUT",
            "/api/me/avatar",
            &reader,
            serde_json::json!({ "avatar": "owl" }),
        )
        .await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.text());
    assert_eq!(chosen.json()["avatar"], "owl");

    // Anything that is not a plain identifier is refused, and so is a body
    // without the key; neither disturbs the picture already chosen.
    for body in [
        serde_json::json!({ "avatar": "" }),
        serde_json::json!({ "avatar": "Owl" }),
        serde_json::json!({ "avatar": "../owl" }),
        serde_json::json!({ "avatar": "a".repeat(AVATAR_MAX_LENGTH + 1) }),
        serde_json::json!({ "picture": "fox" }),
    ] {
        let refused = server
            .send_json("PUT", "/api/me/avatar", &reader, body.clone())
            .await;
        assert!(
            refused.status.is_client_error(),
            "{body}: {}",
            refused.status
        );
    }
    assert_eq!(
        server.get("/api/auth/me", &reader).await.json()["avatar"],
        "owl"
    );

    // It changes only the caller's account, and administrators see it.
    let listed = server.get("/api/users", &owner).await.json();
    let avatar_of = |name: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|user| user["username"] == name)
            .unwrap()["avatar"]
            .clone()
    };
    assert_eq!(avatar_of("reader"), "owl");
    assert!(avatar_of("owner").is_null());

    let cleared = server
        .send_json(
            "PUT",
            "/api/me/avatar",
            &reader,
            serde_json::json!({ "avatar": null }),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text());
    assert!(server.get("/api/auth/me", &reader).await.json()["avatar"].is_null());
}

#[tokio::test]
async fn book_access_grants_are_enforced_on_every_book_route() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "restricted").await;

    let books = server.get("/api/books", &owner).await.json();
    let books = books.as_array().unwrap();
    let allowed = books[0]["id"].as_str().unwrap().to_string();
    let denied = books[1]["id"].as_str().unwrap().to_string();
    let denied_track = books[1]["tracks"].as_array().unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let grant = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": [allowed] }),
        )
        .await;
    assert_eq!(grant.status, StatusCode::OK, "{}", grant.text());

    // The library listing hides it.
    let visible = server.get("/api/books", &reader).await.json();
    let visible = visible.as_array().unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0]["id"].as_str().unwrap(), allowed);

    // And every direct route refuses it, not just the listing.
    for uri in [
        format!("/api/books/{denied}"),
        format!("/api/books/{denied}/cover"),
        format!("/api/books/{denied}/tracks/{denied_track}/stream"),
        format!("/api/books/{denied}/tracks/{denied_track}/packet-stream?op=bootstrap"),
    ] {
        let response = server.get(&uri, &reader).await;
        assert!(
            response.status == StatusCode::FORBIDDEN || response.status == StatusCode::NOT_FOUND,
            "{uri} leaked to a reader without access: {}",
            response.status
        );
    }
}

// ---------------------------------------------------------------------------
// Media streaming
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_full_track_request_returns_the_whole_file() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;

    let response = server
        .get(&format!("/api/books/{book}/tracks/{track}/stream"), &token)
        .await;

    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header(header::ACCEPT_RANGES), "bytes");
    assert_eq!(response.body.len(), fixture_wav().len());
}

#[tokio::test]
async fn a_mid_file_range_returns_exactly_that_slice() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let whole = fixture_wav();

    let response = server
        .send(
            Request::builder()
                .uri(format!("/api/books/{book}/tracks/{track}/stream"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=100-199")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response.header(header::CONTENT_RANGE),
        format!("bytes 100-199/{}", whole.len())
    );
    assert_eq!(response.body, whole[100..200]);
}

#[tokio::test]
async fn an_open_ended_range_runs_to_the_end_of_the_file() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let whole = fixture_wav();

    let response = server
        .send(
            Request::builder()
                .uri(format!("/api/books/{book}/tracks/{track}/stream"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=200-")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.body, whole[200..]);
}

#[tokio::test]
async fn an_unsatisfiable_range_is_refused_with_the_file_size() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;

    let response = server
        .send(
            Request::builder()
                .uri(format!("/api/books/{book}/tracks/{track}/stream"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=999999999-")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        response.header(header::CONTENT_RANGE),
        format!("bytes */{}", fixture_wav().len())
    );
}

// ---------------------------------------------------------------------------
// Response compression
// ---------------------------------------------------------------------------

#[tokio::test]
async fn json_responses_are_gzipped_for_a_client_that_accepts_it() {
    let server = TestServer::start(3).await;
    let token = server.setup_owner().await;
    let plain = server.get("/api/books", &token).await;

    let response = server
        .send(
            Request::builder()
                .uri("/api/books")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header(header::CONTENT_ENCODING), "gzip");
    assert!(response.body.len() < plain.body.len());
    let mut inflated = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::GzDecoder::new(response.body.as_slice()),
        &mut inflated,
    )
    .unwrap();
    assert_eq!(inflated, plain.body);
}

#[tokio::test]
async fn an_audio_stream_is_never_compressed_even_when_the_client_accepts_it() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let whole = fixture_wav();

    let response = server
        .send(
            Request::builder()
                .uri(format!("/api/books/{book}/tracks/{track}/stream"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ACCEPT_ENCODING, "gzip, br")
                .header(header::RANGE, "bytes=100-199")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(response.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.header(header::CONTENT_ENCODING), "");
    assert_eq!(response.header(header::CONTENT_LENGTH), "100");
    assert_eq!(response.body, whole[100..200]);
}

#[tokio::test]
async fn compact_audio_stream_ranges_use_the_compact_representation() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let original = compact_audio::tests::fixture(true, true);
    let path = server.state.library_root.join("compact.m4b");
    fs::write(&path, &original).await.unwrap();
    server
        .state
        .library
        .write()
        .await
        .track_paths
        .insert(track.clone(), path);
    let route = format!("/api/books/{book}/tracks/{track}/stream");
    assert_eq!(server.get(&route, &token).await.body, original);
    let compact = server.get(&format!("{route}?compact=1"), &token).await;
    assert_eq!(compact.status, StatusCode::OK);
    assert_eq!(compact.body.len(), original.len() - 8);
    assert_eq!(compact.header(header::CACHE_CONTROL), "private");
    assert_eq!(compact.header(header::CONTENT_TYPE), "audio/mp4");
    assert!(compact.body.windows(4).any(|bytes| bytes == b"stz2"));
    assert_eq!(&compact.body[compact.body.len() - 14..], b"abcdefghijklmn");
    let length = compact.body.len();
    for (range, start, end) in [
        ("bytes=0-1".to_string(), 0, 1),
        ("bytes=10-31".to_string(), 10, 31),
        (
            format!("bytes={}-{}", length - 22, length - 5),
            length - 22,
            length - 5,
        ),
        (format!("bytes={}-", length - 7), length - 7, length - 1),
        ("bytes=-3".to_string(), length - 3, length - 1),
    ] {
        let response = server
            .send(
                Request::builder()
                    .uri(format!("{route}?compact=1"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::RANGE, range)
                    .header(header::ACCEPT_ENCODING, "gzip")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(response.status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response.header(header::CONTENT_RANGE),
            format!("bytes {start}-{end}/{length}")
        );
        assert_eq!(
            response.header(header::CONTENT_LENGTH),
            (end - start + 1).to_string()
        );
        assert_eq!(response.header(header::CONTENT_ENCODING), "");
        assert_eq!(response.body, compact.body[start..=end]);
    }
    let response = server
        .send(
            Request::builder()
                .uri(format!("{route}?compact=1"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, format!("bytes={length}-"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(response.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        response.header(header::CONTENT_RANGE),
        format!("bytes */{length}")
    );
    assert_eq!(
        server.get(&format!("{route}?compact=0"), &token).await.body,
        original
    );
    // WAV and malformed MP4 inputs keep the exact existing response bytes.
    fs::write(
        server
            .state
            .library
            .read()
            .await
            .track_paths
            .get(&track)
            .unwrap(),
        fixture_wav(),
    )
    .await
    .unwrap();
    assert_eq!(
        server.get(&format!("{route}?compact=1"), &token).await.body,
        fixture_wav()
    );
}

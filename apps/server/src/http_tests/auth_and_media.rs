use super::*;

// ---------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------

#[tokio::test]
async fn protected_routes_reject_anonymous_and_invalid_tokens_and_setup_is_one_shot() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;

    for uri in ["/api/books", "/api/auth/me", "/api/users"] {
        let anonymous = server
            .send(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "anon {uri}");

        let invalid = server.get(uri, "not-a-real-token").await;
        assert_eq!(invalid.status, StatusCode::UNAUTHORIZED, "invalid {uri}");
    }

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

    let usurper_login = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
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
    assert_eq!(usurper_login.status, StatusCode::UNAUTHORIZED);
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
        format!("/api/books/{denied}/tracks/{denied_track}/stream?fragmented=1"),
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
async fn track_streaming_serves_full_partial_open_unsatisfiable_unsupported_private_uncompressed() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let whole = fixture_wav();
    let uri = format!("/api/books/{book}/tracks/{track}/stream");

    let full = server.get(&uri, &token).await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.header(header::ACCEPT_RANGES), "bytes");
    assert_eq!(full.header(header::CACHE_CONTROL), "private");
    assert_eq!(full.body.len(), whole.len());

    let slice = server
        .send(
            Request::builder()
                .uri(&uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ACCEPT_ENCODING, "gzip, br")
                .header(header::RANGE, "bytes=100-199")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(slice.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(slice.header(header::CONTENT_ENCODING), "");
    assert_eq!(slice.header(header::CONTENT_LENGTH), "100");
    assert_eq!(slice.header(header::CACHE_CONTROL), "private");
    assert_eq!(
        slice.header(header::CONTENT_RANGE),
        format!("bytes 100-199/{}", whole.len())
    );
    assert_eq!(slice.body, whole[100..200]);

    let open = server
        .send(
            Request::builder()
                .uri(&uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=200-")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(open.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(open.body, whole[200..]);

    let unsatisfiable = server
        .send(
            Request::builder()
                .uri(&uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=999999999-")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(unsatisfiable.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        unsatisfiable.header(header::CONTENT_RANGE),
        format!("bytes */{}", whole.len())
    );

    for range in ["bytes=0-1,5-6", "items=0-99"] {
        let unsupported = server
            .send(
                Request::builder()
                    .uri(&uri)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::RANGE, range)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(unsupported.status, StatusCode::OK, "{range}");
        assert_eq!(unsupported.body.len(), whole.len(), "{range}");
        assert!(
            !unsupported.headers.contains_key(header::CONTENT_RANGE),
            "{range}"
        );
    }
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

#[tokio::test]
#[cfg(unix)]
async fn fragmented_audio_stream_is_an_ordinary_byte_range_resource() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let packets: Vec<Vec<u8>> = (0..1500).map(|i| vec![i as u8; 300 + i % 200]).collect();
    let original = packet_audio::fixture_of(&packets, &[(1500, 1024)], &[1024]);
    let path = server.state.library_root.join("fragmented.m4b");
    fs::write(&path, &original).await.unwrap();
    server
        .state
        .library
        .write()
        .await
        .track_paths
        .insert(track.clone(), path.clone());
    let route = format!("/api/books/{book}/tracks/{track}/stream");
    let request = |method: &str, headers: &[(header::HeaderName, String)]| {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("{route}?fragmented=1"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        for (name, value) in headers {
            request = request.header(name, value);
        }
        server.send(request.body(Body::empty()).unwrap())
    };
    let plain = server.get(&route, &token).await;
    assert_eq!(plain.body, original);
    // Off by default: no part of the view is served, even to a player that
    // had it before, and sign-in says nothing about it.
    let owner = async |method: &str, uri: &str, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = server.send(request).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
        serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()
    };
    let switch = "/api/experimental-features/quick-start";
    let reader = server.add_reader(&token, "reader").await;
    for (method, uri) in [
        ("GET", switch.to_string()),
        ("PUT", format!("{switch}/enabled")),
    ] {
        let refused = server
            .send(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {reader}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"enabled":true}"#))
                    .unwrap(),
            )
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
    }
    for enabled in [false, true, false, true] {
        if enabled || server.get(switch, &token).await.text().contains("true") {
            let saved = owner(
                "PUT",
                &format!("{switch}/enabled"),
                serde_json::json!({ "enabled": enabled }),
            )
            .await;
            assert_eq!(saved, serde_json::json!({ "enabled": enabled }));
        }
        let read = owner("GET", switch, serde_json::Value::Null).await;
        assert_eq!(read["enabled"], enabled);
        let status = owner("GET", "/api/auth/status", serde_json::Value::Null).await;
        assert_eq!(
            status.get("quickStart"),
            enabled.then_some(&serde_json::Value::Bool(true))
        );
        let signed_out = server
            .send(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert!(!signed_out.text().contains("quickStart"));
        for range in ["bytes=0-", "bytes=400000-400009"] {
            let expected = if enabled {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::NOT_FOUND
            };
            let part = request("GET", &[(header::RANGE, range.into())]).await;
            assert_eq!(part.status, expected);
        }
        assert_eq!(server.get(&route, &token).await.body, original);
    }
    assert_eq!(
        server
            .get(&format!("{route}?fragmented=0"), &token)
            .await
            .body,
        original
    );

    let whole = request("GET", &[]).await;
    assert_eq!(whole.status, StatusCode::OK);
    assert_eq!(whole.header(header::CACHE_CONTROL), "private");
    assert_eq!(whole.header(header::CONTENT_TYPE), "audio/mp4");
    assert_eq!(whole.header(header::ACCEPT_RANGES), "bytes");
    assert!(whole.body.windows(4).any(|bytes| bytes == b"moof"));
    let length = whole.body.len();
    assert_eq!(whole.header(header::CONTENT_LENGTH), length.to_string());
    let etag = whole.header(header::ETAG).to_string();
    let compact = server.get(&format!("{route}?compact=1"), &token).await;
    assert_ne!(etag, plain.header(header::ETAG));
    assert_ne!(etag, compact.header(header::ETAG));

    let head = request("HEAD", &[]).await;
    assert_eq!(head.status, StatusCode::OK);
    assert_eq!(head.header(header::CONTENT_LENGTH), length.to_string());
    assert_eq!(head.header(header::ETAG), etag);
    assert!(head.body.is_empty());

    for (range, start, end) in [
        ("bytes=0-1".to_string(), 0, 1),
        // Past one body window, through several fragments.
        ("bytes=10-400000".to_string(), 10, 400_000),
        (format!("bytes={}-", length - 7), length - 7, length - 1),
        ("bytes=-3".to_string(), length - 3, length - 1),
    ] {
        for if_range in [None, Some(etag.clone())] {
            let mut headers = vec![
                (header::RANGE, range.clone()),
                (header::ACCEPT_ENCODING, "gzip".into()),
            ];
            headers.extend(if_range.map(|tag| (header::IF_RANGE, tag)));
            let response = request("GET", &headers).await;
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
            assert_eq!(response.body, whole.body[start..=end]);
        }
    }
    let past = request("GET", &[(header::RANGE, format!("bytes={length}-"))]).await;
    assert_eq!(past.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        past.header(header::CONTENT_RANGE),
        format!("bytes */{length}")
    );
    // A resume of the stored file must not be answered with this layout.
    let stale = request(
        "GET",
        &[
            (header::RANGE, "bytes=5-9".into()),
            (header::IF_RANGE, plain.header(header::ETAG).to_string()),
        ],
    )
    .await;
    assert_eq!(stale.status, StatusCode::OK);
    assert_eq!(stale.body, whole.body);

    // Everything the packet reader refuses keeps its stored bytes.
    for unsupported in [fixture_wav(), b"not an MP4".to_vec()] {
        fs::write(&path, &unsupported).await.unwrap();
        assert_eq!(request("GET", &[]).await.body, unsupported);
    }
}

#[tokio::test]
async fn json_responses_support_brotli_and_zstd_when_accepted() {
    let server = TestServer::start(3).await;
    let token = server.setup_owner().await;
    let plain = server.get("/api/books", &token).await;

    for encoding in ["br", "zstd"] {
        let response = server
            .send(
                Request::builder()
                    .uri("/api/books")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::ACCEPT_ENCODING, encoding)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.header(header::CONTENT_ENCODING), encoding);
        assert!(
            response.body.len() < plain.body.len(),
            "{encoding} body ({}) should be smaller than uncompressed ({})",
            response.body.len(),
            plain.body.len()
        );
    }
}

#[tokio::test]
async fn static_web_assets_and_opds_are_compressed_and_hashed_assets_are_immutable() {
    let mut server = TestServer::start(3).await;
    let token = server.setup_owner().await;
    let web = server._root.path().join("web-static-test");
    std::fs::create_dir_all(web.join("assets")).unwrap();
    std::fs::create_dir_all(web.join("fonts")).unwrap();
    let html = format!(
        "<!doctype html><html><body>{}</body></html>",
        "operalibre-shell ".repeat(64)
    );
    let js = format!(
        "export const x = \"{}\";\n",
        "audiobook-bundle ".repeat(128)
    );
    let css = format!(".shelf {{ content: \"{}\"; }}\n", "warm-linen ".repeat(128));
    let font_bytes = vec![0x77, 0x4f, 0x46, 0x32, 0, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
    std::fs::write(web.join("index.html"), &html).unwrap();
    std::fs::write(web.join("assets/app-abc123.js"), &js).unwrap();
    std::fs::write(web.join("assets/app-abc123.css"), &css).unwrap();
    std::fs::write(web.join("fonts/fraunces.woff2"), &font_bytes).unwrap();
    std::fs::write(web.join("appearance-boot.js"), "document.documentElement;").unwrap();
    std::fs::write(web.join("manifest.webmanifest"), "{}").unwrap();
    server.router = build_router(server.state.clone(), Some(&web), &[]).unwrap();

    let js_response = server
        .send(
            Request::builder()
                .uri("/assets/app-abc123.js")
                .header(header::ACCEPT_ENCODING, "br, gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(js_response.status, StatusCode::OK);
    assert_eq!(js_response.header(header::CONTENT_ENCODING), "br");
    assert!(js_response.body.len() < js.len());
    assert_eq!(
        js_response.header(header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );

    let css_response = server
        .send(
            Request::builder()
                .uri("/assets/app-abc123.css")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(css_response.status, StatusCode::OK);
    assert_eq!(css_response.header(header::CONTENT_ENCODING), "gzip");
    assert!(css_response.body.len() < css.len());
    assert_eq!(
        css_response.header(header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );

    let font_response = server
        .send(
            Request::builder()
                .uri("/fonts/fraunces.woff2")
                .header(header::ACCEPT_ENCODING, "br, gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(font_response.status, StatusCode::OK);
    assert_eq!(font_response.header(header::CONTENT_ENCODING), "");
    // Font files keep fixed names, so they must not be cached as immutable.
    assert_eq!(
        font_response.header(header::CACHE_CONTROL),
        "public, max-age=604800"
    );

    // A chunk missing after a frontend update must fail as a chunk, not come
    // back as the app shell, and the miss must not be remembered.
    let missing_chunk = server
        .send(
            Request::builder()
                .uri("/assets/does-not-exist.js")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(missing_chunk.status, StatusCode::NOT_FOUND);
    assert!(!missing_chunk.text().contains("operalibre-shell"));
    assert_eq!(missing_chunk.header(header::CACHE_CONTROL), "no-store");

    // Client-side routes still get the app shell, revalidated on every load.
    let fallback_response = server
        .send(
            Request::builder()
                .uri("/books/some-book")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(fallback_response.status, StatusCode::OK);
    assert_eq!(fallback_response.header(header::CONTENT_ENCODING), "gzip");
    assert_eq!(fallback_response.header(header::CACHE_CONTROL), "no-cache");

    // Unhashed root files keep their names across updates, so they revalidate.
    for name in ["appearance-boot.js", "manifest.webmanifest"] {
        let response = server
            .send(
                Request::builder()
                    .uri(format!("/{name}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{name}");
        assert_eq!(response.header(header::CACHE_CONTROL), "no-cache", "{name}");
        assert!(!response.header(header::LAST_MODIFIED).is_empty(), "{name}");
    }

    // OPDS XML feeds are compressible text/XML and should now be compressed.
    let opds_plain = server.get("/api/opds/books", &token).await;
    let opds_br = server
        .send(
            Request::builder()
                .uri("/api/opds/books")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::ACCEPT_ENCODING, "br")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(opds_br.status, StatusCode::OK);
    assert_eq!(opds_br.header(header::CONTENT_ENCODING), "br");
    assert!(opds_br.body.len() < opds_plain.body.len());
}

#[tokio::test]
async fn static_files_use_precompressed_siblings_and_fall_back_to_on_the_fly_compression() {
    let mut server = TestServer::start(1).await;
    let web = server._root.path().join("web-precompressed-test");
    std::fs::create_dir_all(web.join("assets")).unwrap();
    let js = format!(
        "export const x = \"{}\";\n",
        "audiobook-bundle ".repeat(128)
    );
    // Not real Brotli or gzip: if the server re-encoded either, or served
    // the plain file instead, the bytes would not match.
    let fake_br = b"precompressed-brotli-bytes".to_vec();
    let fake_gz = b"precompressed-gzip-bytes".to_vec();
    let html = format!(
        "<!doctype html><body>{}</body>",
        "operalibre-shell ".repeat(64)
    );
    std::fs::write(web.join("index.html"), &html).unwrap();
    std::fs::write(web.join("index.html.br"), b"precompressed-shell").unwrap();
    std::fs::write(web.join("assets/app-abc123.js"), &js).unwrap();
    std::fs::write(web.join("assets/app-abc123.js.br"), &fake_br).unwrap();
    std::fs::write(web.join("assets/app-abc123.js.gz"), &fake_gz).unwrap();
    std::fs::write(web.join("assets/only-br-abc123.js"), &js).unwrap();
    std::fs::write(web.join("assets/only-br-abc123.js.br"), &fake_br).unwrap();
    std::fs::write(web.join("appearance-boot.js"), &js).unwrap();
    std::fs::write(web.join("appearance-boot.js.br"), &fake_br).unwrap();
    server.router = build_router(server.state.clone(), Some(&web), &[]).unwrap();

    let fetch = |uri: &str, encoding: Option<&str>| {
        let mut request = Request::builder().uri(uri);
        if let Some(encoding) = encoding {
            request = request.header(header::ACCEPT_ENCODING, encoding);
        }
        request.body(Body::empty()).unwrap()
    };
    let vary_names_encoding = |response: &TestResponse| {
        response.headers.get_all(header::VARY).iter().any(|value| {
            value
                .to_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("accept-encoding")
        })
    };

    for uri in ["/assets/app-abc123.js", "/appearance-boot.js"] {
        let br = server.send(fetch(uri, Some("br, gzip"))).await;
        assert_eq!(br.status, StatusCode::OK, "{uri}");
        assert_eq!(br.header(header::CONTENT_ENCODING), "br", "{uri}");
        assert_eq!(br.body, fake_br, "{uri}");
        assert!(
            br.header(header::CONTENT_TYPE).contains("javascript"),
            "{uri}: {}",
            br.header(header::CONTENT_TYPE)
        );
        assert!(vary_names_encoding(&br), "{uri}");
    }
    let br = server
        .send(fetch("/assets/app-abc123.js", Some("br")))
        .await;
    assert_eq!(
        br.header(header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );

    let gz = server
        .send(fetch("/assets/app-abc123.js", Some("gzip")))
        .await;
    assert_eq!(gz.header(header::CONTENT_ENCODING), "gzip");
    assert_eq!(gz.body, fake_gz);

    let plain = server.send(fetch("/assets/app-abc123.js", None)).await;
    assert_eq!(plain.status, StatusCode::OK);
    assert_eq!(plain.header(header::CONTENT_ENCODING), "");
    assert_eq!(plain.body, js.as_bytes());
    assert!(
        vary_names_encoding(&plain),
        "a shared cache could hand out the Brotli copy"
    );

    // A gzip client next to a Brotli-only sibling gets real gzip from the
    // compression layer, not the Brotli bytes.
    let only_br = server
        .send(fetch("/assets/only-br-abc123.js", Some("gzip")))
        .await;
    assert_eq!(only_br.status, StatusCode::OK);
    assert_eq!(only_br.header(header::CONTENT_ENCODING), "gzip");
    let mut decoded = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::GzDecoder::new(only_br.body.as_slice()),
        &mut decoded,
    )
    .unwrap();
    assert_eq!(decoded, js);

    // The app shell fallback uses its sibling too, and stays revalidated.
    let shell = server.send(fetch("/books/some-book", Some("br"))).await;
    assert_eq!(shell.status, StatusCode::OK);
    assert_eq!(shell.header(header::CONTENT_ENCODING), "br");
    assert_eq!(shell.body, b"precompressed-shell");
    assert_eq!(shell.header(header::CACHE_CONTROL), "no-cache");

    // Siblings are not addressable on their own, and a missing chunk still
    // fails as a chunk however it is asked for.
    for uri in [
        "/assets/app-abc123.js.br",
        "/assets/app-abc123.js.gz",
        "/assets/app-abc123.js%2Ebr",
        "/assets/app-abc123.js.BR",
        "/index.html.br",
    ] {
        let direct = server.send(fetch(uri, Some("br, gzip"))).await;
        assert_eq!(direct.status, StatusCode::NOT_FOUND, "{uri}");
        assert!(!direct.text().contains("operalibre-shell"), "{uri}");
    }
    let missing = server
        .send(fetch("/assets/does-not-exist.js", Some("br")))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.header(header::CACHE_CONTROL), "no-store");
}

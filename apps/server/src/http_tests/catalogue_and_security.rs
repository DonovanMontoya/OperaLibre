use super::companions_and_sync::build_test_sync_sidecar;
use super::updates_and_covers::cover_fixture;
use super::*;

// ---------------------------------------------------------------------------
// Library listing: conditional requests and paging
// ---------------------------------------------------------------------------

#[tokio::test]
async fn library_listing_etag_returns_304_and_invalidates_on_position_and_gain_changes() {
    let server = TestServer::start(2).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;

    let first = server.get("/api/books", &token).await;
    assert_eq!(first.status, StatusCode::OK);
    let etag = first.header(header::ETAG);
    assert!(!etag.is_empty(), "the listing carried no ETag");

    let conditional = |tag: &str| {
        Request::builder()
            .uri("/api/books")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::IF_NONE_MATCH, tag)
            .body(Body::empty())
            .unwrap()
    };

    let again = server.send(conditional(&etag)).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.body.is_empty());

    save_position(&server, &token, &book, &track, 5.0, serde_json::json!({})).await;
    let after_progress = server.send(conditional(&etag)).await;
    assert_eq!(
        after_progress.status,
        StatusCode::OK,
        "a stale tag was accepted after the position moved"
    );
    let progress_etag = after_progress.header(header::ETAG);
    assert_ne!(progress_etag, etag);

    // A volume gain does not touch any position, so a tag derived only from
    // progress timestamps would answer 304 with the old gain still in it.
    let volume = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/volume"),
            &token,
            serde_json::json!({ "volumeGain": 2.0 }),
        )
        .await;
    assert_eq!(volume.status, StatusCode::OK, "{}", volume.text());

    let after_gain = server.send(conditional(&progress_etag)).await;
    assert_eq!(after_gain.status, StatusCode::OK);
    assert_ne!(after_gain.header(header::ETAG), progress_etag);
    let listing = after_gain.json();
    let updated = listing
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"].as_str() == Some(book.as_str()))
        .unwrap();
    assert_eq!(updated["volumeGain"].as_f64(), Some(2.0));
}

/// Revalidates `uri` with `tag` and returns the status and the tag sent back.
async fn revalidate(
    server: &TestServer,
    token: &str,
    uri: &str,
    tag: &str,
) -> (StatusCode, String) {
    let response = server
        .send(
            Request::builder()
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, tag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    (response.status, response.header(header::ETAG))
}

/// Asserts that `tag` no longer validates `uri` after `what` changed, and
/// returns the replacement, which must validate at once.
async fn assert_listing_moved(
    server: &TestServer,
    token: &str,
    uri: &str,
    tag: &str,
    what: &str,
) -> String {
    let (status, moved) = revalidate(server, token, uri, tag).await;
    assert_eq!(status, StatusCode::OK, "a stale tag survived: {what}");
    assert_ne!(moved, tag, "{what}");
    let (status, _) = revalidate(server, token, uri, &moved).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED, "after {what}");
    moved
}

#[tokio::test]
async fn kept_checkpoints_preserve_the_listing_for_the_listener_and_peers() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "retry-listener").await;
    let (book, track) = server.first_book_and_track(&reader).await;
    let checkpoint = serde_json::json!({
        "baseUpdatedAt": "",
        "recording": {"id": "a".repeat(32), "sequence": 1}
    });
    let first = save_position(&server, &reader, &book, &track, 8.0, checkpoint.clone()).await;
    let own = server.get("/api/books", &reader).await.header(header::ETAG);
    let shared = server.get("/api/books", &owner).await.header(header::ETAG);

    // An accepted replay and a refused automatic rewind both keep the row.
    let retry = save_position(&server, &reader, &book, &track, 8.0, checkpoint).await;
    assert_eq!(retry, first);
    let refused = save_position(&server, &reader, &book, &track, 1.0, serde_json::json!({})).await;
    assert_eq!(refused["accepted"], false);
    assert_eq!(refused["updatedAt"], first["updatedAt"]);
    for (token, tag) in [(&reader, &own), (&owner, &shared)] {
        let (status, _) = revalidate(&server, token, "/api/books", tag).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
    }

    // Saving the same position without the receipt still creates a revision.
    save_position(&server, &reader, &book, &track, 8.0, serde_json::json!({})).await;
    assert_listing_moved(&server, &reader, "/api/books", &own, "a new save").await;
    assert_listing_moved(&server, &owner, "/api/books", &shared, "a shared save").await;
}

#[tokio::test]
async fn library_listing_tag_moves_with_every_input_it_is_built_from() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "listing-reader").await;
    let (book, track) = server.first_book_and_track(&owner).await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let first = server.get("/api/books", &owner).await;
    assert_eq!(first.status, StatusCode::OK);
    let mut tag = first.header(header::ETAG);
    assert!(tag.starts_with("\"books-"), "{tag}");
    // A tag from before this format, a hash of the body, has to miss.
    let (status, _) = revalidate(&server, &owner, "/api/books", &bytes_etag(&first.body)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = revalidate(&server, &owner, "/api/books", &tag).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    // An unchanged repeat must not trade the tag for another one.
    assert_eq!(
        server.get("/api/books", &owner).await.header(header::ETAG),
        tag
    );

    // The page size and cursor pick a different body.
    let paged = server.get("/api/books?limit=1", &owner).await;
    let paged_tag = paged.header(header::ETAG);
    assert_ne!(paged_tag, tag);
    let cursor = paged.header(axum::http::HeaderName::from_static("x-next-cursor"));
    let next = server
        .get(&format!("/api/books?limit=1&cursor={cursor}"), &owner)
        .await
        .header(header::ETAG);
    assert_ne!(next, paged_tag);
    let (status, _) = revalidate(&server, &owner, "/api/books", &paged_tag).await;
    assert_eq!(status, StatusCode::OK, "a page tag validated the full list");

    // Two accounts never share a tag, even over the same books.
    let reader_tag = server.get("/api/books", &reader).await.header(header::ETAG);
    assert_ne!(reader_tag, tag);

    // The catalogue itself.
    server.state.library.write().await.books[0].title = "Renamed".into();
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a catalogue edit").await;

    // The requester's own rows: progress, rating and volume.
    // The fixture's books are short enough that any position is within the
    // last 30 seconds, so the first checkpoint also records a completion.
    // The second one moves the tag through the saved position alone.
    save_position(&server, &owner, &book, &track, 5.0, serde_json::json!({})).await;
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "first checkpoint").await;
    save_position(&server, &owner, &book, &track, 6.0, serde_json::json!({})).await;
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "own progress").await;
    let rated = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/rating"),
            &owner,
            serde_json::json!({ "rating": "loved" }),
        )
        .await;
    assert_eq!(rated.status, StatusCode::OK, "{}", rated.text());
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "own rating").await;

    // The reader sees the owner's progress and rating, but has a separate gain.
    let peer = server.get("/api/books", &reader).await;
    let peer_tag = peer.header(header::ETAG);
    let volume = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/volume"),
            &owner,
            serde_json::json!({ "volumeGain": 2.0 }),
        )
        .await;
    assert_eq!(volume.status, StatusCode::OK, "{}", volume.text());
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "own volume").await;
    let (status, _) = revalidate(&server, &reader, "/api/books", &peer_tag).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(server.get("/api/books", &reader).await.body, peer.body);

    // Someone else's progress stays out of a listing that does not show it.
    // Accounts share by default, so the owner opts out first.
    async fn share(server: &TestServer, token: &str, on: bool) {
        let response = server
            .send_json(
                "PUT",
                "/api/me/progress-sharing",
                token,
                serde_json::json!({ "shareProgress": on }),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    }
    share(&server, &owner, false).await;
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "leaving sharing").await;
    // Written straight to the store: a checkpoint through the route can
    // also record a completion, which moves every listing on its own.
    let reader_position = |seconds: f64| Progress {
        book_id: book.clone(),
        track_id: track.clone(),
        position_seconds: seconds,
        book_position_seconds: seconds,
        duration_seconds: None,
        updated_at: unix_now_millis().to_string(),
        finished_override: None,
        recording: None,
    };
    server
        .state
        .progress
        .set(&reader_id, &book, reader_position(0.5))
        .await
        .unwrap();
    let (status, _) = revalidate(&server, &owner, "/api/books", &tag).await;
    assert_eq!(
        status,
        StatusCode::NOT_MODIFIED,
        "an unshared listener's progress moved the tag"
    );

    // Once both share, the reader's rows are part of the owner's listing.
    share(&server, &owner, true).await;
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a new sharer").await;
    server
        .state
        .progress
        .set(&reader_id, &book, reader_position(0.7))
        .await
        .unwrap();
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a sharer's progress").await;
    // Through the route too. The stored position already counts as finished,
    // so this checkpoint records no completion.
    save_position(&server, &reader, &book, &track, 0.9, serde_json::json!({})).await;
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a sharer's checkpoint").await;
    let rated = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/rating"),
            &reader,
            serde_json::json!({ "rating": "liked" }),
        )
        .await;
    assert_eq!(rated.status, StatusCode::OK, "{}", rated.text());
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a sharer's rating").await;
    server
        .state
        .users
        .mutate(|users| {
            let user = users
                .users
                .iter_mut()
                .find(|user| user.id == reader_id)
                .unwrap();
            user.username = "renamed-reader".into();
            Ok(())
        })
        .await
        .unwrap();
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a sharer's name").await;

    // Works decide which editions share a finish or a rating.
    server.state.works.mutate(|_| Ok(())).await.unwrap();
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "the works index").await;

    // Completion events mark books finished; reading sessions, which are
    // written all through playback, are not shown and must not move the tag.
    server
        .state
        .reading_history
        .mutate(|history| {
            history.sessions.clear();
            Ok(())
        })
        .await
        .unwrap();
    let (status, _) = revalidate(&server, &owner, "/api/books", &tag).await;
    assert_eq!(
        status,
        StatusCode::NOT_MODIFIED,
        "a session flush moved the tag"
    );
    let finished = server
        .state
        .library
        .read()
        .await
        .book(&book)
        .unwrap()
        .clone();
    record_completion(
        &server.state,
        &reader_id,
        &finished,
        CompletionSource::Reached,
        0,
    )
    .await;
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a completion").await;

    // Loudness analysis feeds the volume fields.
    server
        .state
        .audio_analysis
        .record(
            &book,
            StoredAnalysis {
                fingerprint: finished.audio_fingerprint.clone(),
                analyzer_version: ANALYZER_VERSION,
                measurements: Some(Measurements {
                    integrated_lufs: -20.0,
                    true_peak_dbtp: -3.0,
                    track_spread_lu: None,
                    channel_balance_db: None,
                }),
            },
            1.0,
        )
        .await
        .unwrap();
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a loudness analysis").await;

    // A restore rewrites every listener's rows behind the stores.
    server.state.database.listeners.touch_everyone();
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a restore").await;
    let _ = tag;

    // Access rules decide what a reader sees.
    let reader_tag = server.get("/api/books", &reader).await.header(header::ETAG);
    let restricted = server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": [book] }),
        )
        .await;
    assert_eq!(restricted.status, StatusCode::OK, "{}", restricted.text());
    let (status, _) = revalidate(&server, &reader, "/api/books", &reader_tag).await;
    assert_eq!(status, StatusCode::OK, "a tag survived an access change");
}

#[tokio::test]
async fn rescans_move_the_listing_tag_only_when_they_find_a_change() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let folder = server.library_root.join("Book 00");
    let mut tag = server.get("/api/books", &owner).await.header(header::ETAG);

    async fn rescan(server: &TestServer, owner: &str) {
        let scanned = server
            .send_json("POST", "/api/library/rescan", owner, serde_json::json!({}))
            .await;
        assert_eq!(scanned.status, StatusCode::OK, "{}", scanned.text());
        // A new map is graded in the background just after the scan, which
        // moves the tag once more.
        tokio::time::timeout(Duration::from_secs(20), async {
            while server.state.library.read().await.books.iter().any(|book| {
                book.sync_file
                    .as_ref()
                    .is_some_and(|file| !file.report_current)
            }) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the map was never graded");
    }
    /// Scans after a change on disk or in the saved edits, then once more
    /// with nothing new. Returns the tag of the changed listing.
    async fn scan_change(server: &TestServer, owner: &str, tag: &str, what: &str) -> String {
        let before = server.get("/api/books", owner).await.body;
        rescan(server, owner).await;
        let after = server.get("/api/books", owner).await.body;
        assert!(before != after, "{what} is not in the listing");
        let moved = assert_listing_moved(server, owner, "/api/books", tag, what).await;
        rescan(server, owner).await;
        let (status, _) = revalidate(server, owner, "/api/books", &moved).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "a second scan: {what}");
        moved
    }

    rescan(&server, &owner).await;
    let (status, same) = revalidate(&server, &owner, "/api/books", &tag).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED, "nothing had changed");
    assert_eq!(same, tag);

    let write = |name: &str, bytes: Vec<u8>| std::fs::write(folder.join(name), bytes).unwrap();
    let epub = alignment::build_test_epub_with_text(&long_chapter_text(), "<p>End.</p>");
    write("Book 00.epub", epub);
    tag = scan_change(&server, &owner, &tag, "a new ebook").await;
    write(
        "Book 00.sync.json",
        build_test_sync_sidecar(8, alignment::PRECISION_SENTENCE),
    );
    tag = scan_change(&server, &owner, &tag, "a new sync map").await;
    write("Map.png", cover_fixture([200, 10, 10]));
    tag = scan_change(&server, &owner, &tag, "a new picture").await;
    std::fs::remove_file(folder.join("Book 00.sync.json")).unwrap();
    tag = scan_change(&server, &owner, &tag, "a removed sync map").await;
    write("02 Track.wav", silent_wav(3));
    tag = scan_change(&server, &owner, &tag, "a longer track").await;
    let added = server.library_root.join("Book 02");
    std::fs::create_dir(&added).unwrap();
    std::fs::write(added.join("01 Track.wav"), silent_wav(2)).unwrap();
    tag = scan_change(&server, &owner, &tag, "a new book").await;

    // A moved book keeps its ids, so the listing is the same while the paths
    // behind it are not. Files beside it would get new ids from their path,
    // and a book with the same audio as another could not be told apart.
    let listed = server.get("/api/books", &owner).await;
    let books = listed.json();
    let moving = books
        .as_array()
        .unwrap()
        .iter()
        .find(|book| book["trackCount"] == 1)
        .unwrap();
    let stream = format!(
        "/api/books/{}/tracks/{}/stream",
        moving["id"].as_str().unwrap(),
        moving["tracks"][0]["id"].as_str().unwrap()
    );
    let moved = server.library_root.join("Shelf/Book 02");
    std::fs::create_dir(moved.parent().unwrap()).unwrap();
    std::fs::rename(&added, &moved).unwrap();
    rescan(&server, &owner).await;
    let after = server.get("/api/books", &owner).await;
    assert_eq!(after.text(), listed.text());
    assert_eq!(after.header(header::ETAG), tag, "a moved book");
    let played = server.get(&stream, &owner).await;
    assert_eq!(played.status, StatusCode::OK, "{}", played.text());

    std::fs::remove_dir_all(&moved).unwrap();
    tag = scan_change(&server, &owner, &tag, "a removed book").await;

    // Read here because the new audio above gave the book a new id.
    let (book, _) = server.first_book_and_track(&owner).await;
    // Saved edits replaced behind the catalogue, as a restore does.
    server
        .state
        .metadata_overrides
        .mutate(|overrides| {
            let edit = overrides.books.entry(book.clone()).or_default();
            edit.title = Some("Renamed".into());
            Ok(())
        })
        .await
        .unwrap();
    tag = scan_change(&server, &owner, &tag, "an edited title").await;
    let cover = cover_fixture([10, 10, 200]);
    let uploaded = server
        .upload_cover(&book, &owner, "cover.png", &cover)
        .await;
    assert_eq!(uploaded.status, StatusCode::OK, "{}", uploaded.text());
    tag = assert_listing_moved(&server, &owner, "/api/books", &tag, "a cover upload").await;
    server
        .state
        .metadata_overrides
        .mutate(|overrides| {
            let edit = overrides.books.get_mut(&book).unwrap();
            edit.cover_file_name = None;
            Ok(())
        })
        .await
        .unwrap();
    scan_change(&server, &owner, &tag, "a cover taken back").await;
}

#[tokio::test]
async fn library_listing_omits_duplicate_track_and_raw_metadata_while_detail_stays_full() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    {
        let mut library = server.state.library.write().await;
        let book = &mut library.books[0];
        book.description = Some("A long publisher blurb.".into());
        book.genres = vec!["Sci-Fi".into()];
        book.published_date = Some("2025-01-01".into());
        book.metadata.description = book.description.clone();
        book.metadata.genres = book.genres.clone();
        book.metadata.published_date = book.published_date.clone();
        book.metadata.publisher = Some("Orbit".into());
        book.metadata.series = Some("Culture".into());
        book.metadata.series_position = Some("1".into());
        book.metadata.raw_fields.push(MetadataField {
            key: "TXXX:AUDIBLE".into(),
            value: "x".repeat(2048),
            description: None,
        });
        for track in &mut book.tracks {
            track.metadata = book.metadata.clone();
            track.chapters.push(Chapter {
                id: "t-ch".into(),
                title: "Opening".into(),
                track_id: track.id.clone(),
                track_index: track.index,
                start_seconds: 0.0,
                end_seconds: Some(10.0),
                source: "embedded".into(),
            });
        }
    }

    let list_response = server.get("/api/books", &token).await;
    assert_eq!(list_response.status, StatusCode::OK);
    let listed_json = list_response.json();
    let listed = &listed_json.as_array().unwrap()[0];
    let id = listed["id"].as_str().unwrap();
    assert_eq!(listed["description"], "A long publisher blurb.");
    assert_eq!(listed["genres"][0], "Sci-Fi");
    assert_eq!(listed["publishedDate"], "2025-01-01");
    assert_eq!(listed["metadata"]["publisher"], "Orbit");
    assert_eq!(listed["metadata"]["series"], "Culture");
    assert_eq!(listed["metadata"]["seriesPosition"], "1");
    assert!(listed["metadata"].get("rawFields").is_none());
    assert!(listed["metadata"].get("description").is_none());
    assert!(listed["metadata"].get("genres").is_none());
    assert!(listed["metadata"].get("publishedDate").is_none());
    // Older bundled clients read these unguarded, so empty stand-ins stay.
    assert_eq!(listed["tracks"][0]["metadata"], serde_json::json!({}));
    assert_eq!(listed["tracks"][0]["chapters"], serde_json::json!([]));

    // Single-book detail retains the full Track chapters and raw metadata.
    let detail = server.get(&format!("/api/books/{id}"), &token).await.json();
    assert_eq!(detail["metadata"]["rawFields"].as_array().unwrap().len(), 1);
    assert_eq!(detail["tracks"][0]["chapters"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn polled_and_per_book_reads_answer_an_unchanged_body_with_304() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;
    let enabled = server
        .send_json(
            "PUT",
            "/api/experimental-features/chapter-notes/enabled",
            &token,
            serde_json::json!({ "enabled": true }),
        )
        .await;
    assert_eq!(enabled.status, StatusCode::OK, "{}", enabled.text());
    save_position(&server, &token, &book, &track, 1.0, serde_json::json!({})).await;

    for uri in [
        "/api/auth/me".to_string(),
        "/api/alignment/status".to_string(),
        "/api/libation/status".to_string(),
        "/api/profile/stats?tzOffsetMinutes=0".to_string(),
        format!("/api/books/{book}/clips"),
        format!("/api/books/{book}/highlights"),
        format!("/api/books/{book}/rating"),
        format!("/api/books/{book}/chapter-notes"),
        format!("/api/books/{book}/progress"),
    ] {
        let first = server.get(&uri, &token).await;
        assert_eq!(first.status, StatusCode::OK, "{uri}: {}", first.text());
        let etag = first.header(header::ETAG);
        assert!(!etag.is_empty(), "{uri} missing ETag");
        assert_eq!(
            first.header(header::CACHE_CONTROL),
            "private, no-cache",
            "{uri}"
        );
        let (status, _) = revalidate(&server, &token, &uri, &etag).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{uri}");
        let (status, _) = revalidate(&server, &token, &uri, "\"something-else\"").await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }

    // A change to what a route shows gives it a new body and tag.
    let rating_uri = format!("/api/books/{book}/rating");
    let before = server.get(&rating_uri, &token).await.header(header::ETAG);
    let rated = server
        .send_json(
            "PUT",
            &rating_uri,
            &token,
            serde_json::json!({ "rating": "liked" }),
        )
        .await;
    assert_eq!(rated.status, StatusCode::OK, "{}", rated.text());
    assert!(
        rated.header(header::ETAG).is_empty(),
        "a write was given a tag"
    );
    let (status, after) = revalidate(&server, &token, &rating_uri, &before).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(after, before);

    let progress_uri = format!("/api/books/{book}/progress");
    let before = server.get(&progress_uri, &token).await.header(header::ETAG);
    save_position(&server, &token, &book, &track, 2.0, serde_json::json!({})).await;
    let (status, _) = revalidate(&server, &token, &progress_uri, &before).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a moved position was confirmed as unchanged"
    );
}

#[tokio::test]
async fn polled_endpoints_return_etags_and_304_and_abs_list_omits_chapters() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let job_id = create_job(&server.state, "sync-generate").await;

    for uri in [
        "/api/activity/finishes".to_string(),
        "/api/jobs".to_string(),
        "/api/jobs?kind=sync-generate".to_string(),
        format!("/api/jobs/{job_id}"),
    ] {
        let first = server.get(&uri, &token).await;
        assert_eq!(first.status, StatusCode::OK, "{uri}");
        let etag = first.header(header::ETAG);
        assert!(!etag.is_empty(), "{uri} missing ETag");
        let cached = server
            .send(
                Request::builder()
                    .uri(&uri)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::IF_NONE_MATCH, &etag)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(cached.status, StatusCode::NOT_MODIFIED, "{uri}");
        assert!(cached.body.is_empty(), "{uri}");
    }

    // A tag that outlived a status change would hide the job finishing.
    let job_uri = format!("/api/jobs/{job_id}");
    let running_etag = server.get(&job_uri, &token).await.header(header::ETAG);
    update_job_finished(&server.state, &job_id, "completed", Some(0), None).await;
    let finished = server
        .send(
            Request::builder()
                .uri(&job_uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, &running_etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(finished.status, StatusCode::OK);
    assert_ne!(finished.header(header::ETAG), running_etag);
    assert_eq!(finished.json()["status"], "completed");

    let abs_list = server
        .get(
            &format!("/abs/api/libraries/{ABS_LIBRARY_ID}/items"),
            &token,
        )
        .await
        .json();
    let item = &abs_list["results"].as_array().unwrap()[0];
    let id = item["id"].as_str().unwrap();
    assert!(
        item["media"]
            .get("chapters")
            .and_then(|value| value.as_array())
            .is_none_or(Vec::is_empty),
        "ABS library list should omit per-item chapters"
    );
    let abs_detail = server
        .get(&format!("/abs/api/items/{id}"), &token)
        .await
        .json();
    assert!(
        !abs_detail["media"]["chapters"]
            .as_array()
            .unwrap()
            .is_empty(),
        "ABS item detail should retain chapters"
    );
}

#[tokio::test]
async fn the_library_can_be_walked_a_page_at_a_time() {
    let server = TestServer::start(5).await;
    let token = server.setup_owner().await;

    let whole = server.get("/api/books", &token).await.json();
    let whole: Vec<String> = whole
        .as_array()
        .unwrap()
        .iter()
        .map(|book| book["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(whole.len(), 5);

    let mut walked = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..10 {
        let uri = match &cursor {
            Some(cursor) => format!("/api/books?limit=2&cursor={cursor}"),
            None => "/api/books?limit=2".to_string(),
        };
        let page = server.get(&uri, &token).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.text());
        for book in page.json().as_array().unwrap() {
            walked.push(book["id"].as_str().unwrap().to_string());
        }
        let next = page.header(axum::http::HeaderName::from_static("x-next-cursor"));
        if next.is_empty() {
            break;
        }
        cursor = Some(next);
    }

    assert_eq!(walked, whole, "paging did not reproduce the whole library");
}

#[tokio::test]
async fn a_page_only_contains_books_the_listener_may_see() {
    let server = TestServer::start(4).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "paged").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let books = server.get("/api/books", &owner).await.json();
    let allowed: Vec<String> = books.as_array().unwrap()[..2]
        .iter()
        .map(|book| book["id"].as_str().unwrap().to_string())
        .collect();
    server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": allowed }),
        )
        .await;

    let page = server.get("/api/books?limit=10", &reader).await;
    let listed: Vec<String> = page
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|book| book["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        listed, allowed,
        "paging leaked a book the reader cannot see"
    );
}

/// A cursor can name a book that has since been removed, or that the listener
/// has just lost access to. Restarting the walk is recoverable; a 404 or an
/// empty page forever is not.
#[tokio::test]
async fn an_unknown_cursor_restarts_the_walk() {
    let server = TestServer::start(3).await;
    let token = server.setup_owner().await;

    let page = server
        .get("/api/books?limit=2&cursor=no-such-book", &token)
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text());
    assert_eq!(page.json().as_array().unwrap().len(), 2);
}

/// A page that was exactly full gains a next cursor when a later-sorting book
/// arrives, with a body that did not change. The tag covers the navigation
/// state, so the conditional refetch must not answer 304 and hide the new
/// page from a paginating client.
#[tokio::test]
async fn a_new_book_invalidates_a_full_page_that_gained_a_cursor() {
    let server = TestServer::start(2).await;
    let token = server.setup_owner().await;

    let next_cursor = axum::http::HeaderName::from_static("x-next-cursor");
    let first = server.get("/api/books?limit=2", &token).await;
    assert_eq!(first.status, StatusCode::OK);
    assert!(
        first.header(next_cursor.clone()).is_empty(),
        "the whole library fit on one page, so there was no cursor"
    );
    let etag = first.header(header::ETAG);

    // Sorts after both existing books, so the first page's body is unchanged.
    let folder = server.library_root.join("Book 99");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("01 Track.wav"), fixture_wav()).unwrap();
    let rescan = server
        .send_json("POST", "/api/library/rescan", &token, serde_json::json!({}))
        .await;
    assert_eq!(rescan.status, StatusCode::OK, "{}", rescan.text());

    let again = server
        .send(
            Request::builder()
                .uri("/api/books?limit=2")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(
        again.status,
        StatusCode::OK,
        "a stale tag was accepted after the page gained a next cursor"
    );
    assert_eq!(again.json().as_array().unwrap().len(), 2);
    assert!(
        !again.header(next_cursor).is_empty(),
        "the refetch did not reveal the new page"
    );
}

// ---------------------------------------------------------------------------
// Native CORS and cookie CSRF enforcement
// ---------------------------------------------------------------------------

#[tokio::test]
async fn android_origin_can_connect_sign_in_and_make_authenticated_changes() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;
    // Capacitor's Android default, deliberately independent of the allowlist.
    let origin = "https://localhost";

    let status = server
        .send(
            Request::builder()
                .uri("/api/auth/status")
                .header(header::ORIGIN, origin)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(status.status, StatusCode::OK);
    assert_eq!(status.header(header::ACCESS_CONTROL_ALLOW_ORIGIN), origin);
    assert_eq!(
        status.header(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
        "true"
    );

    for uri in ["/api/auth/login", "/api/auth/logout"] {
        let preflight = server
            .send(
                Request::builder()
                    .method("OPTIONS")
                    .uri(uri)
                    .header(header::ORIGIN, origin)
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "authorization,content-type",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert!(preflight.status.is_success());
        assert_eq!(
            preflight.header(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            origin
        );
        assert_eq!(
            preflight.header(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
            "true"
        );
        assert_eq!(
            preflight.header(header::ACCESS_CONTROL_ALLOW_METHODS),
            "POST"
        );
        assert_eq!(
            preflight.header(header::ACCESS_CONTROL_ALLOW_HEADERS),
            "authorization,content-type"
        );
    }

    let login = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::ORIGIN, origin)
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
    assert_eq!(login.header(header::ACCESS_CONTROL_ALLOW_ORIGIN), origin);
    let token = login.json()["token"].as_str().unwrap().to_string();

    // A trusted origin does not supply authentication on its own.
    for authorization in [None, Some("Bearer invalid-session")] {
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/auth/logout")
            .header(header::ORIGIN, origin);
        if let Some(authorization) = authorization {
            request = request.header(header::AUTHORIZATION, authorization);
        }
        let response = server.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
        assert_eq!(response.header(header::ACCESS_CONTROL_ALLOW_ORIGIN), origin);
    }

    let logout = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::ORIGIN, origin)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(logout.status, StatusCode::OK, "{}", logout.text());
    assert_eq!(logout.header(header::ACCESS_CONTROL_ALLOW_ORIGIN), origin);
    assert_eq!(
        server.get("/api/auth/me", &token).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Every app API call carries Authorization, so a preflight the browser
/// forgets after five seconds would double the requests the phone makes.
#[tokio::test]
async fn app_origin_preflights_are_cached_by_the_browser() {
    let server = TestServer::start(0).await;
    for origin in crate::auth::OFFICIAL_APP_ORIGINS {
        let preflight = server
            .send(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/books")
                    .header(header::ORIGIN, *origin)
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
                    .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "authorization")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert!(preflight.status.is_success(), "{origin}");
        assert_eq!(
            preflight.header(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            *origin
        );
        assert_eq!(preflight.header(header::ACCESS_CONTROL_MAX_AGE), "600");
    }
}

#[tokio::test]
async fn untrusted_origins_cannot_use_cors_or_make_cookie_authenticated_changes() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;
    let cookie = server.setup_owner_cookie().await;

    for origin in [
        "https://evil.example",
        "https://localhost.evil.example",
        // No shipped app loads from here; any local site on port 80 could.
        "http://localhost",
        "https://localhost:4444",
        "https://127.0.0.1",
        "null",
    ] {
        for method in ["GET", "OPTIONS"] {
            let response = server
                .send(
                    Request::builder()
                        .method(method)
                        .uri("/api/auth/status")
                        .header(header::ORIGIN, origin)
                        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                        .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "content-type")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
            assert!(
                response
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                    .is_empty(),
                "{origin}"
            );
        }
        let response = cookie_logout_with(&server, &cookie, &[("origin", origin)]).await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "{origin}: {}",
            response.text()
        );
        assert!(
            response
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_empty()
        );
    }

    let token = cookie.split_once('=').unwrap().1;
    assert_eq!(
        server.get("/api/auth/me", token).await.status,
        StatusCode::OK,
        "denied writes must not revoke the session"
    );
}

impl TestServer {
    /// Sign in as the owner through the real route and return the session
    /// cookie it sets.
    async fn setup_owner_cookie(&self) -> String {
        let response = self
            .send(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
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
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
        let set_cookie = response.header(SET_COOKIE);
        assert!(
            set_cookie.starts_with(super::SESSION_COOKIE_NAME),
            "login did not set the session cookie: {set_cookie}"
        );
        set_cookie.split(';').next().unwrap_or_default().to_string()
    }
}

/// POST a logout carrying only a session cookie, with extra headers.
async fn cookie_logout_with(
    server: &TestServer,
    cookie: &str,
    headers: &[(&'static str, &str)],
) -> TestResponse {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/auth/logout")
        .header(header::COOKIE, cookie);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    server.send(builder.body(Body::empty()).unwrap()).await
}

#[tokio::test]
async fn cookie_csrf_enforces_origin_and_referer_rules_without_affecting_bearer_or_anonymous() {
    let server = TestServer::start(1).await;
    let bearer = server.setup_owner().await;
    let cookie = server.setup_owner_cookie().await;
    let cookie_token = cookie.split_once('=').unwrap().1.to_string();

    // Foreign, missing, and null origins are refused and leave the session alive.
    for (label, headers) in [
        ("foreign origin", vec![("origin", "https://evil.example")]),
        ("missing origin/referer", vec![]),
        ("null origin", vec![("origin", "null")]),
    ] {
        let response = cookie_logout_with(&server, &cookie, &headers).await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "{label}: {}",
            response.text()
        );
        assert_eq!(
            server.get("/api/auth/me", &cookie_token).await.status,
            StatusCode::OK,
            "{label}: refused request must not revoke the session"
        );
    }

    // Anonymous callers see 401 rather than CSRF 403.
    let anonymous = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header("origin", "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    // Same-host Origin, matching Referer without Origin, and a server served at
    // an address matching an app origin (e.g. https://localhost) are accepted
    // and actually revoke their session.
    let accepted_cases: [(&str, &[(&str, &str)]); 3] = [
        (
            "same-host origin",
            &[
                ("origin", "http://operalibre.local:4000"),
                ("host", "operalibre.local:4000"),
            ],
        ),
        (
            "matching referer without origin",
            &[
                ("referer", "http://operalibre.local:4000/library"),
                ("host", "operalibre.local:4000"),
            ],
        ),
        (
            "server own origin matching app origin",
            &[("origin", "https://localhost"), ("host", "localhost")],
        ),
    ];
    for (index, (label, headers)) in accepted_cases.into_iter().enumerate() {
        let session_cookie = if index == 0 {
            cookie.clone()
        } else {
            server.setup_owner_cookie().await
        };
        let session_token = session_cookie.split_once('=').unwrap().1.to_string();
        let response = cookie_logout_with(&server, &session_cookie, headers).await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "{label}: {}",
            response.text()
        );
        assert_eq!(
            server.get("/api/auth/me", &session_token).await.status,
            StatusCode::UNAUTHORIZED,
            "{label}: accepted logout must revoke the session"
        );
    }

    // Bearer callers are exempt from the origin check.
    let bearer_logout = server
        .send(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
                .header("origin", "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(
        bearer_logout.status,
        StatusCode::OK,
        "{}",
        bearer_logout.text()
    );
    assert_eq!(
        server.get("/api/auth/me", &bearer).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// The apps sign in with bearer tokens, so a session cookie arriving from one
/// of their origins belongs to a browser tab on this server and was replayed by
/// whatever page now holds that origin. On a local install any program can
/// bind the macOS app's loopback port while the app is not running, and that
/// page is same-site with the server, so the browser sends the cookie.
#[tokio::test]
async fn a_cookie_session_is_not_honored_from_an_official_app_origin() {
    let server = TestServer::start(1).await;
    server.setup_owner().await;
    let cookie = server.setup_owner_cookie().await;
    let token = cookie.split_once('=').unwrap().1.to_string();

    for origin in [
        "capacitor://localhost",
        "https://localhost",
        "http://127.0.0.1:49201",
    ] {
        let request = |method: &str, uri: &str| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "127.0.0.1:4920")
                .header(header::ORIGIN, origin)
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap()
        };

        let me = server.send(request("GET", "/abs/api/me")).await;
        assert_eq!(me.status, StatusCode::UNAUTHORIZED, "{origin}");
        assert!(!me.text().contains(&token), "{origin}");

        let status = server.send(request("GET", "/api/auth/status")).await;
        assert_eq!(status.status, StatusCode::OK, "{origin}");
        // CORS stays open for the apps' bearer requests.
        assert_eq!(status.header(header::ACCESS_CONTROL_ALLOW_ORIGIN), origin);
        assert!(status.json()["user"].is_null(), "{origin}");
        assert!(status.json()["mediaToken"].is_null(), "{origin}");

        let logout = server.send(request("POST", "/api/auth/logout")).await;
        assert!(!logout.status.is_success(), "{origin}: {}", logout.text());
        assert_eq!(
            server.get("/api/auth/me", &token).await.status,
            StatusCode::OK,
            "{origin}: the refused write must not revoke the session"
        );
    }
}

/// The session cookie is HttpOnly so page scripts cannot read it; the
/// Audiobookshelf profile must not hand it back to one in the response body.
#[tokio::test]
async fn abs_me_echoes_only_a_bearer_token_never_the_session_cookie() {
    let server = TestServer::start(0).await;
    let bearer = server.setup_owner().await;
    let cookie = server.setup_owner_cookie().await;
    let cookie_token = cookie.split_once('=').unwrap().1.to_string();

    let me = server.get("/abs/api/me", &bearer).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.text());
    assert_eq!(me.json()["token"], bearer.as_str());
    assert_eq!(me.json()["username"], "owner");

    let me = server
        .send(
            Request::builder()
                .uri("/abs/api/me")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.text());
    assert_eq!(me.json()["username"], "owner");
    assert_eq!(me.json()["token"], "");
    assert!(!me.text().contains(&cookie_token));
}

/// An owner who lists an app origin in `allowed_origins` trusts it for cookies.
#[tokio::test]
async fn a_configured_origin_keeps_cookie_access_even_when_it_is_an_app_origin() {
    let mut server = TestServer::start(0).await;
    server.setup_owner().await;
    let origin = "http://127.0.0.1:49201";
    let mut state = server.state.clone();
    state.csrf_allowed_origins = Arc::new(build_csrf_allowed_origins(&[origin.to_string()]));
    server.router = build_router(state, None, &[origin.to_string()]).unwrap();
    let cookie = server.setup_owner_cookie().await;
    let token = cookie.split_once('=').unwrap().1.to_string();

    let response = cookie_logout_with(&server, &cookie, &[("origin", origin)]).await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(
        server.get("/api/auth/me", &token).await.status,
        StatusCode::UNAUTHORIZED,
        "accepted logout must revoke the session"
    );
}

// ---------------------------------------------------------------------------
// Operational surface
// ---------------------------------------------------------------------------

#[tokio::test]
async fn metrics_are_owner_only_and_count_listeners_not_books() {
    let server = TestServer::start(3).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "curious").await;

    let refused = server.get("/api/metrics", &reader).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let metrics = server.get("/api/metrics", &owner).await;
    assert_eq!(metrics.status, StatusCode::OK, "{}", metrics.text());
    let metrics = metrics.json();
    assert_eq!(metrics["books"], 3);
    assert_eq!(metrics["tracks"], 6);
    assert_eq!(metrics["users"], 2);
    assert_eq!(metrics["listeningNow"], 0);
    assert!(metrics["activeSessions"].as_u64().unwrap() >= 1);
    assert!(metrics["databaseBytes"].as_u64().unwrap() > 0);
    assert!(!metrics["version"].as_str().unwrap().is_empty());

    // One person touching two books is still one listener; two people on the
    // same book are two listeners.
    let books = server.get("/api/books", &owner).await.json();
    let books = books.as_array().unwrap();
    let book0 = books[0]["id"].as_str().unwrap();
    let track0 = books[0]["tracks"][0]["id"].as_str().unwrap();
    let book1 = books[1]["id"].as_str().unwrap();
    let track1 = books[1]["tracks"][0]["id"].as_str().unwrap();

    save_position(&server, &owner, book0, track0, 3.0, serde_json::json!({})).await;
    save_position(&server, &owner, book1, track1, 4.0, serde_json::json!({})).await;
    assert_eq!(
        server.get("/api/metrics", &owner).await.json()["listeningNow"],
        1,
        "one listener touching two books was counted twice"
    );

    save_position(&server, &reader, book0, track0, 4.0, serde_json::json!({})).await;
    assert_eq!(
        server.get("/api/metrics", &owner).await.json()["listeningNow"],
        2,
        "two listeners on one book were collapsed into one"
    );
}

/// A stray track beside nested book folders makes the parent folder a book of
/// its own. Deleting that book must not remove the books nested inside it.
#[tokio::test]
async fn deleting_a_folder_book_never_removes_books_nested_inside_it() {
    let server = TestServer::start(0).await;
    let token = server.setup_owner().await;
    let author = server.library_root.join("Author");
    std::fs::create_dir_all(author.join("Book One")).unwrap();
    std::fs::write(author.join("intro.wav"), fixture_wav()).unwrap();
    std::fs::write(author.join("Book One").join("01.wav"), fixture_wav()).unwrap();
    rescan_library(&server.state).await.unwrap();

    let parent = {
        let library = server.state.library.read().await;
        assert_eq!(library.book_paths.len(), 2);
        library
            .book_paths
            .iter()
            .find(|(_, path)| path.ends_with("Author"))
            .map(|(id, _)| id.clone())
            .unwrap()
    };

    let response = server
        .send_json(
            "DELETE",
            &format!("/api/books/{parent}/download"),
            &token,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert!(author.join("Book One").join("01.wav").exists());
    assert!(author.join("intro.wav").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn deleting_a_book_whose_folder_became_a_link_keeps_the_book_it_points_at() {
    let server = TestServer::start(2).await;
    let token = server.setup_owner().await;
    let (id, folder) = {
        let library = server.state.library.read().await;
        let (id, path) = library.book_paths.iter().next().unwrap();
        (id.clone(), path.clone())
    };
    let other = {
        let library = server.state.library.read().await;
        library
            .book_paths
            .values()
            .find(|path| **path != folder)
            .unwrap()
            .clone()
    };
    std::fs::remove_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink(&other, &folder).unwrap();

    let response = server
        .send_json(
            "DELETE",
            &format!("/api/books/{id}/download"),
            &token,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text());
    assert!(std::fs::read_dir(&other).unwrap().next().is_some());
}

#[cfg(unix)]
#[tokio::test]
async fn book_downloads_preserve_tracks_with_colliding_sanitized_names() {
    use std::io::Read;

    let server = TestServer::start(0).await;
    let token = server.setup_owner().await;
    let book_dir = server.library_root.join("Colliding names");
    std::fs::create_dir(&book_dir).unwrap();
    // These are distinct Unix filenames but collide after archive sanitizing.
    // A pre-existing suffix must remain unique too.
    let names = [
        "Chapter?.wav",
        "Chapter_.wav",
        "Chapter_ (2).wav",
        "Plain.wav",
    ];
    let mut expected = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let mut bytes = fixture_wav();
        *bytes.last_mut().unwrap() = index as u8;
        std::fs::write(book_dir.join(name), &bytes).unwrap();
        expected.push(bytes);
    }
    rescan_library(&server.state).await.unwrap();
    let (book, _) = server.first_book_and_track(&token).await;
    let response = server
        .get(&format!("/api/books/{book}/download"), &token)
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let mut archive = zip::ZipArchive::new(io::Cursor::new(response.body)).unwrap();
    assert_eq!(archive.len(), names.len());
    let mut actual = Vec::new();
    let mut entry_names = HashSet::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap();
        assert!(entry_names.insert(name.to_string()));
        assert!(name.ends_with(".wav"));
        assert!(!name.contains('?'));
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        actual.push(bytes);
    }
    assert!(entry_names.contains("Plain.wav"));
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}

/// A book whose archive runs to several download chunks, so that a client
/// who stops reading leaves the server with more to send.
async fn large_book(server: &TestServer, token: &str) -> String {
    let folder = server.library_root.join("Long book");
    std::fs::create_dir(&folder).unwrap();
    for track in 1..=2 {
        // About 1.9 MB each, against 256 KiB chunks.
        std::fs::write(folder.join(format!("{track:02}.wav")), silent_wav(120)).unwrap();
    }
    rescan_library(&server.state).await.unwrap();
    server.first_book_and_track(token).await.0
}

fn download_request(uri: &str, token: &str) -> Request<Body> {
    let mut request = Request::builder()
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            51234,
        ))));
    request
}

/// Start a download at `uri`, take its first chunk and nothing more. The
/// download must then end on its own: the slot it holds is the only one by
/// default, and an archive built on disk is as large as the book.
pub(super) async fn a_stalled_download_lets_go(server: &TestServer, uri: &str, token: &str) {
    use axum::body::HttpBody;
    let slots = server.state.download_task_slots.clone();
    let free = slots.available_permits();
    let response = server
        .router
        .clone()
        .oneshot(download_request(uri, token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let size: usize = response.headers()[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let mut body = response.into_body();
    let first = std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context))
        .await
        .expect("the download has begun")
        .unwrap()
        .into_data()
        .unwrap();
    assert!(first.len() < size, "the whole archive fit in one chunk");
    assert_eq!(slots.available_permits(), free - 1);

    // Nothing more is taken. With the clock paused it moves only when every
    // task is waiting on it, so the slot comes back at the stall limit or not
    // at all, without the test waiting in real time.
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let freed = tokio::time::timeout(4 * crate::media::DOWNLOAD_STALL, slots.acquire()).await;
    let waited = started.elapsed();
    tokio::time::resume();
    drop(freed.expect("a stalled download kept the download slot"));
    // The stall was timed from just before the clock was paused.
    assert!(waited + Duration::from_secs(1) >= crate::media::DOWNLOAD_STALL);
    let leftovers = std::fs::read_dir(&server.state.download_temp_dir)
        .unwrap()
        .count();
    assert_eq!(leftovers, 0, "a stalled download kept its archive");
    assert!(
        axum::body::to_bytes(body, usize::MAX).await.is_err(),
        "a download cut short arrived as a whole one"
    );

    let again = server.get(uri, token).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text());
    // Built afresh, so compared with its own declared size: two builds of a
    // read-along export need not be the same length.
    assert_eq!(
        again.body.len().to_string(),
        again.header(header::CONTENT_LENGTH)
    );
    assert!(again.body.len() > first.len());
}

#[tokio::test]
async fn a_stalled_book_download_gives_up_its_slot_and_archive() {
    let server = TestServer::start(0).await;
    let token = server.setup_owner().await;
    let book = large_book(&server, &token).await;
    a_stalled_download_lets_go(&server, &format!("/api/books/{book}/download"), &token).await;
}

#[tokio::test]
async fn an_expired_archive_wait_releases_the_account_slot() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let book = large_book(&server, &owner).await;
    let held = server.state.download_task_slots.acquire().await.unwrap();
    let uri = format!("/api/books/{book}/download");
    tokio::time::pause();
    let response = server
        .router
        .clone()
        .oneshot(download_request(&uri, &owner))
        .await
        .unwrap();
    tokio::time::resume();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        response.headers()[header::RETRY_AFTER],
        RETRY_AFTER_SECONDS.to_string()
    );
    drop(held);
    assert_eq!(server.get(&uri, &owner).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_waiting_reader_gets_the_next_archive_slot() {
    use crate::media::download_slot;
    let server = TestServer::start(0).await;
    let state = &server.state;
    let held = download_slot(state, "first").await.unwrap();
    let mut waiting = std::pin::pin!(download_slot(state, "second"));
    tokio::select! {
        biased;
        _ = &mut waiting => panic!("a waiting reader must queue for the only slot"),
        () = std::future::ready(()) => {}
    }
    drop(held);
    let mut again = std::pin::pin!(download_slot(state, "first"));
    tokio::select! {
        biased;
        _ = &mut again => panic!("the previous reader jumped the queue"),
        () = std::future::ready(()) => {}
    }
    drop(waiting.await.unwrap());
    drop(again.await.unwrap());
}

#[tokio::test]
async fn archive_slots_are_shared_between_readers_and_across_formats() {
    let server = TestServer::start(0).await;
    let owner = server.setup_owner().await;
    let book = large_book(&server, &owner).await;
    let first = server.add_reader(&owner, "first").await;
    let second = server.add_reader(&owner, "second").await;
    server.state.download_task_slots.add_permits(1);
    let held = start_download(&server, &book, &first).await;
    for format in ["download", "readalong.epub"] {
        let response = server
            .get(&format!("/api/books/{book}/{format}"), &first)
            .await;
        assert_eq!(response.status, StatusCode::TOO_MANY_REQUESTS, "{format}");
    }
    let other = start_download(&server, &book, &second).await;
    assert_eq!(server.state.download_task_slots.available_permits(), 0);
    drop((held, other));
    let _released = tokio::time::timeout(
        Duration::from_secs(5),
        server.state.download_task_slots.acquire_many(2),
    )
    .await
    .unwrap()
    .unwrap();
}

pub(super) async fn occasional_chunks_do_not_renew_an_archive(
    server: &TestServer,
    uri: &str,
    token: &str,
) {
    use axum::body::HttpBody;
    let response = server
        .router
        .clone()
        .oneshot(download_request(uri, token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let take = async |body: &mut Body| {
        std::future::poll_fn(|context| std::pin::Pin::new(&mut *body).poll_frame(context))
            .await
            .unwrap()
            .unwrap()
    };
    take(&mut body).await;
    tokio::time::pause();
    // Both pauses are shorter than the per-chunk timeout. The second
    // exceeds the total time allowed to send these small archives.
    let pause = crate::media::DOWNLOAD_STALL - Duration::from_secs(5);
    tokio::time::sleep(pause).await;
    take(&mut body).await;
    tokio::time::sleep(pause).await;
    let permits = server.state.download_task_slots.available_permits();
    tokio::time::resume();
    assert_eq!(permits, DEFAULT_MAX_CONCURRENT_BOOK_DOWNLOADS);
    assert!(axum::body::to_bytes(body, usize::MAX).await.is_err());
    assert_eq!(
        std::fs::read_dir(&server.state.download_temp_dir)
            .unwrap()
            .count(),
        0
    );
    assert_eq!(server.get(uri, token).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_book_download_has_a_total_time_limit() {
    let server = TestServer::start(0).await;
    let token = server.setup_owner().await;
    let book = large_book(&server, &token).await;
    occasional_chunks_do_not_renew_an_archive(
        &server,
        &format!("/api/books/{book}/download"),
        &token,
    )
    .await;
}

/// Allow a long network handoff followed by steady progress on a slow link.
#[tokio::test]
async fn a_slow_book_download_that_keeps_reading_is_not_cut_off() {
    use axum::body::HttpBody;
    let server = TestServer::start(0).await;
    let token = server.setup_owner().await;
    let book = large_book(&server, &token).await;
    let response = server
        .router
        .clone()
        .oneshot(download_request(
            &format!("/api/books/{book}/download"),
            &token,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let size: usize = response.headers()[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let mut body = response.into_body();

    // A paused clock jumps ahead only once the server is waiting on the
    // client, so each pause below starts after the next chunk is ready.
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let mut received = 0;
    while let Some(frame) =
        std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context)).await
    {
        let pause = if received == 0 {
            crate::media::DOWNLOAD_STALL - Duration::from_secs(5)
        } else {
            Duration::from_secs(4)
        };
        received += frame.unwrap().into_data().unwrap().len();
        tokio::time::sleep(pause).await;
    }
    let took = started.elapsed();
    tokio::time::resume();
    assert_eq!(received, size);
    assert!(
        took > crate::media::DOWNLOAD_STALL,
        "the download took {took:?}, too few chunks to tell"
    );
    assert_eq!(
        server.state.download_task_slots.available_permits(),
        DEFAULT_MAX_CONCURRENT_BOOK_DOWNLOADS
    );
}

async fn start_download(server: &TestServer, book: &str, token: &str) -> Body {
    let uri = format!("/api/books/{book}/download");
    let request = download_request(&uri, token);
    let response = server.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.into_body()
}

/// A download needs no room for a second copy of the book, so one works on a
/// server whose disk is full.
#[tokio::test]
async fn a_book_download_writes_nothing_and_needs_no_free_space() {
    use axum::body::HttpBody;
    let server = TestServer::start_with_download_reserve(0, u64::MAX / 2).await;
    let token = server.setup_owner().await;
    let book = large_book(&server, &token).await;
    let mut body = start_download(&server, &book, &token).await;
    std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context))
        .await
        .expect("the download has begun")
        .unwrap();
    let staged = std::fs::read_dir(&server.state.download_temp_dir)
        .unwrap()
        .count();
    assert_eq!(staged, 0, "the download was copied to disk first");
    axum::body::to_bytes(body, usize::MAX).await.unwrap();
}

/// The checksum goes out ahead of the audio, so a track that changes in
/// between must break the download off rather than complete a bad archive.
#[tokio::test]
async fn a_track_that_changes_during_a_download_ends_it_with_an_error() {
    use axum::body::HttpBody;
    use std::io::{Seek, Write};

    /// Change one byte near the end, keeping the size and the modified time.
    fn alter(path: &std::path::Path) {
        let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        let metadata = file.metadata().unwrap();
        file.seek(std::io::SeekFrom::Start(metadata.len() - 1))
            .unwrap();
        file.write_all(&[0x55]).unwrap();
        file.set_modified(metadata.modified().unwrap()).unwrap();
    }
    fn resize(path: &std::path::Path, by: i64) {
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        let length = file.metadata().unwrap().len();
        file.set_len(length.checked_add_signed(by).unwrap())
            .unwrap();
    }
    fn replace(path: &std::path::Path) {
        let next = path.with_extension("new");
        let modified = std::fs::metadata(path).unwrap().modified().unwrap();
        std::fs::copy(path, &next).unwrap();
        alter(&next);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&next)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        replace_file_blocking(&next, path).unwrap();
    }
    type Change = fn(&std::path::Path);
    let changes: [(&str, Change); 6] = [
        ("01.wav", alter),
        ("01.wav", |path| resize(path, 1)),
        ("01.wav", |path| resize(path, -1)),
        ("02.wav", |path| resize(path, 1)),
        ("02.wav", |path| std::fs::remove_file(path).unwrap()),
        ("02.wav", replace),
    ];
    for (index, (track, change)) in changes.into_iter().enumerate() {
        let server = TestServer::start(0).await;
        let token = server.setup_owner().await;
        let book = large_book(&server, &token).await;
        let mut body = start_download(&server, &book, &token).await;
        std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context))
            .await
            .expect("the download has begun")
            .unwrap();
        change(&server.library_root.join("Long book").join(track));
        assert!(
            axum::body::to_bytes(body, usize::MAX).await.is_err(),
            "change {index} to {track} went unnoticed"
        );
        // The slot is free again for the next download.
        drop(server.state.download_task_slots.acquire().await.unwrap());
    }
}

/// Read the download at `uri` up to the size it declared, as a client does. Its
/// slot must be free by then: the client may start another one right away.
pub(super) async fn a_finished_download_has_freed_its_slot(
    server: &TestServer,
    uri: &str,
    token: &str,
) {
    use axum::body::HttpBody;
    let slots = &server.state.download_task_slots;
    let free = slots.available_permits();
    let response = server
        .router
        .clone()
        .oneshot(download_request(uri, token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let size: usize = response.headers()[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let mut body = response.into_body();
    let mut read = 0;
    while read < size {
        let frame =
            std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context))
                .await
                .expect("the download ended short")
                .unwrap();
        read += frame.into_data().unwrap().len();
    }
    assert_eq!(read, size);
    assert_eq!(slots.available_permits(), free);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_book_download_releases_its_slot_before_the_last_bytes_arrive() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&token).await;
    let uri = format!("/api/books/{book}/download");
    a_finished_download_has_freed_its_slot(&server, &uri, &token).await;
}

#[tokio::test]
async fn a_head_request_for_a_book_download_gives_its_size_and_keeps_no_slot() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&token).await;
    let uri = format!("/api/books/{book}/download");
    let mut request = download_request(&uri, &token);
    *request.method_mut() = axum::http::Method::HEAD;
    let head = server.send(request).await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(head.body.is_empty());
    assert_eq!(
        server.state.download_task_slots.available_permits(),
        DEFAULT_MAX_CONCURRENT_BOOK_DOWNLOADS
    );
    let whole = server.get(&uri, &token).await;
    for name in [
        header::CONTENT_LENGTH,
        header::CONTENT_TYPE,
        header::CONTENT_DISPOSITION,
    ] {
        assert_eq!(head.header(name.clone()), whole.header(name));
    }
    assert_eq!(
        whole.header(header::CONTENT_LENGTH),
        whole.body.len().to_string()
    );
}

#[tokio::test]
async fn a_book_over_the_download_limit_is_refused() {
    let mut server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&token).await;
    server.state.max_book_download_bytes = Some(1);
    server.router = build_router(server.state.clone(), None, &[]).unwrap();
    let response = server
        .get(&format!("/api/books/{book}/download"), &token)
        .await;
    assert_eq!(response.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn an_oversized_json_body_is_refused() {
    let server = TestServer::start(1).await;
    let token = server.setup_owner().await;
    let (book, track) = server.first_book_and_track(&token).await;

    // Well past MAX_JSON_BODY_BYTES, padded with a field the payload ignores.
    let padding = "x".repeat(2 * 1024 * 1024);
    let response = server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/progress"),
            &token,
            serde_json::json!({
                "trackId": track,
                "positionSeconds": 1.0,
                "padding": padding,
            }),
        )
        .await;

    assert_eq!(response.status, StatusCode::PAYLOAD_TOO_LARGE);
}

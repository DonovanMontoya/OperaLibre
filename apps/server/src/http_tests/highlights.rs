use super::*;

const HIGHLIGHT_ID: &str = "fedcba9876543210fedcba9876543210";
const CFI: &str = "epubcfi(/6/4!/4/2,/1:0,/1:12)";

async fn put_highlight(
    server: &TestServer,
    token: &str,
    book: &str,
    id: &str,
    payload: serde_json::Value,
) -> TestResponse {
    server
        .send_json(
            "PUT",
            &format!("/api/books/{book}/highlights/{id}"),
            token,
            payload,
        )
        .await
}

async fn delete(server: &TestServer, token: &str, uri: String) -> TestResponse {
    server
        .send(
            Request::builder()
                .method("DELETE")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
}

async fn listed(server: &TestServer, token: &str, book: &str) -> Vec<serde_json::Value> {
    let response = server
        .get(&format!("/api/books/{book}/highlights"), token)
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    response.json()["highlights"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_highlight_is_saved_once_given_a_note_and_removed() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    let passage = serde_json::json!({ "cfi": CFI, "text": "A quiet line", "chapter": "One" });

    let first = put_highlight(&server, &owner, &book, HIGHLIGHT_ID, passage.clone()).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    let created = first.json()["createdAt"].clone();
    // The phone never saw the first reply and sends the save again.
    put_highlight(&server, &owner, &book, HIGHLIGHT_ID, passage).await;
    let noted = put_highlight(
        &server,
        &owner,
        &book,
        HIGHLIGHT_ID,
        serde_json::json!({ "cfi": CFI, "text": "A quiet line", "note": "  Come back here " }),
    )
    .await;
    assert_eq!(noted.status, StatusCode::OK, "{}", noted.text());

    let highlights = listed(&server, &owner, &book).await;
    assert_eq!(
        highlights.len(),
        1,
        "a repeated save made a second highlight"
    );
    assert_eq!(highlights[0]["note"], "Come back here");
    assert_eq!(highlights[0]["createdAt"], created);

    for _ in 0..2 {
        let removed = delete(
            &server,
            &owner,
            format!("/api/books/{book}/highlights/{HIGHLIGHT_ID}"),
        )
        .await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.text());
    }
    assert!(listed(&server, &owner, &book).await.is_empty());
}

#[tokio::test]
async fn a_highlight_needs_a_place_and_its_text() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    for (id, payload, why) in [
        (
            "not-an-id",
            serde_json::json!({ "cfi": CFI, "text": "A line" }),
            "a malformed id",
        ),
        (
            HIGHLIGHT_ID,
            serde_json::json!({ "cfi": "page 4", "text": "A line" }),
            "a place that is not a CFI",
        ),
        (
            HIGHLIGHT_ID,
            serde_json::json!({ "cfi": CFI, "text": "  " }),
            "blank text",
        ),
        (
            HIGHLIGHT_ID,
            serde_json::json!({ "cfi": CFI, "text": "x".repeat(10_001) }),
            "overlong text",
        ),
        (
            HIGHLIGHT_ID,
            serde_json::json!({ "cfi": CFI, "text": "A line", "note": "x".repeat(5_001) }),
            "an overlong note",
        ),
    ] {
        let refused = put_highlight(&server, &owner, &book, id, payload).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "accepted: {why}");
    }
    assert!(listed(&server, &owner, &book).await.is_empty());
}

#[tokio::test]
async fn highlights_are_private_and_follow_book_access() {
    let server = TestServer::start(2).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "margin-reader").await;
    let books = server.get("/api/books", &owner).await.json();
    let shared = books[0]["id"].as_str().unwrap().to_string();
    let denied = books[1]["id"].as_str().unwrap().to_string();
    let passage = serde_json::json!({ "cfi": CFI, "text": "The owner's line" });
    put_highlight(&server, &owner, &shared, HIGHLIGHT_ID, passage.clone()).await;

    assert!(
        listed(&server, &reader, &shared).await.is_empty(),
        "one reader's highlights were shown to another"
    );
    // The same id is the reader's own highlight, and removing it leaves the owner's.
    put_highlight(
        &server,
        &reader,
        &shared,
        HIGHLIGHT_ID,
        serde_json::json!({ "cfi": CFI, "text": "The reader's line" }),
    )
    .await;
    delete(
        &server,
        &reader,
        format!("/api/books/{shared}/highlights/{HIGHLIGHT_ID}"),
    )
    .await;
    let kept = listed(&server, &owner, &shared).await;
    assert_eq!(kept.len(), 1, "another reader removed the highlight");
    assert_eq!(kept[0]["text"], "The owner's line");

    // One id cannot move to a second book.
    let moved = put_highlight(&server, &owner, &denied, HIGHLIGHT_ID, passage.clone()).await;
    assert_eq!(moved.status, StatusCode::CONFLICT, "{}", moved.text());

    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    server
        .send_json(
            "PUT",
            &format!("/api/users/{reader_id}/book-access"),
            &owner,
            serde_json::json!({ "allowedBookIds": [shared] }),
        )
        .await;
    let hidden = server
        .get(&format!("/api/books/{denied}/highlights"), &reader)
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text());
    let refused = put_highlight(&server, &reader, &denied, HIGHLIGHT_ID, passage).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
}

#[tokio::test]
async fn highlights_leave_with_their_reader_and_return_with_a_backup() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let reader = server.add_reader(&owner, "margin-keeper").await;
    let reader_id = server.get("/api/auth/me", &reader).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (book, _) = server.first_book_and_track(&owner).await;

    let empty = server.get("/api/admin/backup", &owner).await.json();
    assert!(
        empty["data"].get("highlights").is_none(),
        "servers from before highlights reject a backup that names them"
    );

    for token in [&owner, &reader] {
        let saved = put_highlight(
            &server,
            token,
            &book,
            HIGHLIGHT_ID,
            serde_json::json!({ "cfi": CFI, "text": "Kept", "note": "Mine" }),
        )
        .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    }
    let before = listed(&server, &owner, &book).await;
    let backup = server.get("/api/admin/backup", &owner).await;
    assert_eq!(backup.status, StatusCode::OK, "{}", backup.text());

    let deleted = delete(&server, &owner, format!("/api/users/{reader_id}")).await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.text());
    let stored = || async {
        server
            .state
            .database
            .call(|connection| {
                connection.query_row("SELECT COUNT(*) FROM highlights", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .await
            .unwrap()
    };
    assert_eq!(stored().await, 1, "a deleted reader's highlight stayed");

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
    assert_eq!(stored().await, 2, "the backup dropped a highlight");
    assert_eq!(listed(&server, &owner, &book).await, before);
}

const HOUR: [&str; 4] = [
    "2026-01-05T08:00:00.000Z",
    "2026-01-05T09:00:00.120Z",
    "2026-01-05T10:00:00.000Z",
    "2026-01-05T11:00:00.000Z",
];

async fn save_at(
    server: &TestServer,
    token: &str,
    book: &str,
    note: &str,
    at: &str,
) -> TestResponse {
    put_highlight(
        server,
        token,
        book,
        HIGHLIGHT_ID,
        serde_json::json!({ "cfi": CFI, "text": "A quiet line", "note": note, "editedAt": at }),
    )
    .await
}

async fn remove_at(server: &TestServer, token: &str, book: &str, id: &str, at: &str) -> StatusCode {
    let uri = format!("/api/books/{book}/highlights/{id}?editedAt={at}");
    delete(server, token, uri).await.status
}

#[tokio::test]
async fn the_last_change_made_wins_whenever_it_arrives() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;

    let newer = save_at(&server, &owner, &book, "newer", HOUR[1]).await;
    assert_eq!(newer.status, StatusCode::OK, "{}", newer.text());
    assert_eq!(newer.json()["updatedAt"], HOUR[1]);
    assert_eq!(newer.json()["createdAt"], HOUR[1]);

    // An older save answers with what is stored. This one's time sorts after
    // the stored one as text, but names an earlier moment.
    for older in [HOUR[0], "2026-01-05T10:30:00+02:00"] {
        let stale = save_at(&server, &owner, &book, "stale", older).await;
        assert_eq!(stale.status, StatusCode::OK, "{}", stale.text());
        assert_eq!(stale.json(), newer.json());
    }
    assert_eq!(
        remove_at(&server, &owner, &book, HIGHLIGHT_ID, HOUR[0]).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(listed(&server, &owner, &book).await, [newer.json()]);

    // The same save again changes nothing.
    let repeated = save_at(&server, &owner, &book, "newer", HOUR[1]).await;
    assert_eq!(repeated.json(), newer.json());

    for _ in 0..2 {
        assert_eq!(
            remove_at(&server, &owner, &book, HIGHLIGHT_ID, HOUR[2]).await,
            StatusCode::NO_CONTENT
        );
    }
    for late in [HOUR[0], HOUR[1], HOUR[2]] {
        let gone = save_at(&server, &owner, &book, "stale", late).await;
        assert_eq!(gone.status, StatusCode::GONE, "{}", gone.text());
    }
    assert!(listed(&server, &owner, &book).await.is_empty());
    let kept: (String, String, Option<String>, Option<String>) = server
        .state
        .database
        .call(|connection| {
            connection.query_row(
                "SELECT cfi, text, chapter, note FROM highlights",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!(kept, (String::new(), String::new(), None, None));
    let backup = server.get("/api/admin/backup", &owner).await.json();
    assert!(backup["data"].get("highlights").is_none());

    let back = save_at(&server, &owner, &book, "changed my mind", HOUR[3]).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text());
    assert_eq!(listed(&server, &owner, &book).await, [back.json()]);
}

#[tokio::test]
async fn a_change_time_is_checked_and_never_in_the_future() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    let refused = save_at(&server, &owner, &book, "", "yesterday").await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    for (id, at) in [(HIGHLIGHT_ID, "yesterday"), ("not-an-id", HOUR[0])] {
        assert_eq!(
            remove_at(&server, &owner, &book, id, at).await,
            StatusCode::BAD_REQUEST
        );
    }

    let ahead = save_at(&server, &owner, &book, "", "2999-01-01T00:00:00.000Z").await;
    assert_eq!(ahead.status, StatusCode::OK, "{}", ahead.text());
    assert!(
        ahead.json()["updatedAt"].as_str().unwrap() < "2999",
        "{}",
        ahead.text()
    );
    // A device with the right time can still change it.
    tokio::time::sleep(Duration::from_millis(5)).await;
    let uri = format!("/api/books/{book}/highlights/{HIGHLIGHT_ID}");
    delete(&server, &owner, uri).await;
    assert!(listed(&server, &owner, &book).await.is_empty());
}

#[tokio::test]
async fn a_removal_that_arrives_before_its_save_still_counts() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    assert_eq!(
        remove_at(&server, &owner, &book, HIGHLIGHT_ID, HOUR[1]).await,
        StatusCode::NO_CONTENT
    );
    let late = save_at(&server, &owner, &book, "", HOUR[0]).await;
    assert_eq!(late.status, StatusCode::GONE, "{}", late.text());
}

/// Rows put straight into the table, `deleted` or not, with ids 0 and up.
async fn fill(server: &TestServer, token: &str, book: &str, count: i64, deleted: bool) {
    let user = server.get("/api/auth/me", token).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let book = book.to_string();
    server
        .state
        .database
        .call(move |connection| {
            connection.execute(
                "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i + 1 < ?3)
                 INSERT INTO highlights (user_id, id, book_id, cfi, text, created_at, updated_at, deleted)
                 SELECT ?1, printf('%032x', i), ?2, 'epubcfi(/6/4)', 'x', t, t, ?4
                 FROM (SELECT i, printf('2025-01-01T%02d:%02d:%02d.000Z', i / 3600, i / 60 % 60, i % 60) AS t FROM n)",
                rusqlite::params![user, book, count, deleted],
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_book_holds_a_limited_number_of_highlights() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    fill(&server, &owner, &book, 2_000, false).await;
    let full = save_at(&server, &owner, &book, "", HOUR[0]).await;
    assert_eq!(full.status, StatusCode::CONFLICT, "{}", full.text());
    // Changing one that is there still works, and removing one makes room.
    let first = format!("{:032x}", 0);
    let changed = put_highlight(
        &server,
        &owner,
        &book,
        &first,
        serde_json::json!({ "cfi": CFI, "text": "x" }),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text());
    delete(
        &server,
        &owner,
        format!("/api/books/{book}/highlights/{:032x}", 1),
    )
    .await;
    let fits = save_at(&server, &owner, &book, "", HOUR[0]).await;
    assert_eq!(fits.status, StatusCode::OK, "{}", fits.text());
}

#[tokio::test]
async fn only_the_latest_removals_are_remembered() {
    let server = TestServer::start(1).await;
    let owner = server.setup_owner().await;
    let (book, _) = server.first_book_and_track(&owner).await;
    fill(&server, &owner, &book, 5_000, true).await;
    remove_at(&server, &owner, &book, HIGHLIGHT_ID, HOUR[0]).await;
    let (count, oldest): (i64, String) = server
        .state
        .database
        .call(|connection| {
            connection.query_row("SELECT COUNT(*), MIN(id) FROM highlights", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
        })
        .await
        .unwrap();
    assert_eq!((count, oldest), (5_000, format!("{:032x}", 1)));
}

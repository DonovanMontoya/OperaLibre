use super::*;

// ---------------------------------------------------------------------------
// Importing an existing installation and exporting it back
// ---------------------------------------------------------------------------

/// Write a data directory that looks like a real installation before SQLite.
pub(super) fn legacy_data_dir(root: &std::path::Path) -> super::JsonLayout {
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let write = |name: &str, value: serde_json::Value| {
        std::fs::write(
            data_dir.join(name),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();
    };

    write(
        "progress.json",
        serde_json::json!({
            "user:alice:book:one": {
                "bookId": "one", "trackId": "t1",
                "positionSeconds": 12.5, "bookPositionSeconds": 12.5,
                "durationSeconds": 600.0, "updatedAt": "1750000000000",
                "finishedOverride": true
            },
            "user:bob:book:two": {
                "bookId": "two", "trackId": "t9",
                "positionSeconds": 3.0, "bookPositionSeconds": 903.0,
                "durationSeconds": null, "updatedAt": "1750000001000"
            }
        }),
    );
    write(
        "progress.backups.json",
        serde_json::json!({
            "user:alice:book:one": [{
                "bookId": "one", "trackId": "t1",
                "positionSeconds": 300.0, "bookPositionSeconds": 300.0,
                "durationSeconds": 600.0, "updatedAt": "1749999999000"
            }]
        }),
    );
    write(
        "book-settings.json",
        serde_json::json!({ "user:alice:book:one": { "volumeGain": 2.25 } }),
    );
    write(
        "users.json",
        serde_json::json!({
            "users": [
                {
                    "id": "alice", "username": "alice", "passwordHash": "hash-a",
                    "isAdmin": true, "isOwner": true,
                    "canApproveLibationRequests": true,
                    "allowedBookIds": null, "libationAccess": "direct",
                    "shareProgress": true, "createdAt": "2026-01-01T00:00:00Z"
                },
                {
                    "id": "bob", "username": "bob", "passwordHash": "hash-b",
                    "isAdmin": false, "isOwner": false,
                    "canApproveLibationRequests": false,
                    "allowedBookIds": ["two"], "libationAccess": "approval",
                    "shareProgress": false, "createdAt": "2026-01-02T00:00:00Z"
                }
            ],
            "permissions_version": 1
        }),
    );
    write(
        "sessions.json",
        // Sessions are the one store written in snake_case on disk.
        serde_json::json!({ "token-abc": { "user_id": "alice", "created_at": 1750000000u64 } }),
    );
    write(
        "activity.json",
        serde_json::json!({ "alice": { "2026-08-01": 1800.0, "2026-08-02": 60.0 } }),
    );
    write(
        "metadata-overrides.json",
        serde_json::json!({ "one": { "title": "Edited" } }),
    );
    write(
        "libation-requests.json",
        serde_json::json!({ "requests": [] }),
    );
    write(
        "libation-refreshes.json",
        serde_json::json!({ "manualRefreshes": {} }),
    );
    write(
        "libation-accounts.json",
        serde_json::json!({ "accounts": [] }),
    );

    super::JsonLayout {
        progress: data_dir.join("progress.json"),
        progress_backups: data_dir.join("progress.backups.json"),
        book_settings: data_dir.join("book-settings.json"),
        users: data_dir.join("users.json"),
        sessions: data_dir.join("sessions.json"),
        activity: data_dir.join("activity.json"),
        metadata_overrides: data_dir.join("metadata-overrides.json"),
        libation_requests: data_dir.join("libation-requests.json"),
        libation_refreshes: data_dir.join("libation-refreshes.json"),
        libation_accounts: data_dir.join("libation-accounts.json"),
    }
}

/// An absent optional field and one written as `null` mean the same thing to
/// serde, and an older release may have written either. Comparing round trips
/// should not care which form a file happens to use.
fn without_nulls(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(fields) => serde_json::Value::Object(
            fields
                .into_iter()
                .filter(|(_, field)| !field.is_null())
                .map(|(key, field)| (key, without_nulls(field)))
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(without_nulls).collect())
        }
        other => other,
    }
}

#[test]
fn a_progress_key_splits_back_into_its_two_halves() {
    assert_eq!(
        super::split_progress_key("user:alice:book:one"),
        Some(("alice".to_string(), "one".to_string()))
    );
    // Book ids are free-form and have contained colons.
    assert_eq!(
        super::split_progress_key("user:a:b:book:x:y"),
        Some(("a:b".to_string(), "x:y".to_string()))
    );
    assert_eq!(super::split_progress_key("nonsense"), None);
}

#[tokio::test]
async fn an_existing_installation_imports_and_exports_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let layout = legacy_data_dir(root.path());
    let data_dir = root.path().join("data");
    let database_path = data_dir.join("operalibre.db");

    let before: Vec<(String, String)> = [
        &layout.progress,
        &layout.progress_backups,
        &layout.book_settings,
        &layout.users,
        &layout.activity,
        &layout.metadata_overrides,
    ]
    .iter()
    .map(|path| {
        (
            path.file_name().unwrap().to_string_lossy().to_string(),
            std::fs::read_to_string(path).unwrap(),
        )
    })
    .collect();

    super::migrate_if_needed(&database_path, &data_dir, &layout).unwrap();
    assert!(database_path.is_file(), "the database was not created");

    // Non-session originals stay, and a copy is kept.
    for (name, contents) in &before {
        assert_eq!(
            &std::fs::read_to_string(data_dir.join(name)).unwrap(),
            contents,
            "{name} was modified by the import"
        );
        assert!(
            data_dir.join("backup-pre-sqlite").join(name).is_file(),
            "{name} was not backed up"
        );
    }
    assert!(
        !layout.sessions.exists(),
        "raw session tokens were left in JSON"
    );
    assert!(
        !data_dir.join("backup-pre-sqlite/sessions.json").exists(),
        "raw session tokens were left in the migration backup"
    );

    let database = super::Database::open(&database_path).unwrap();

    // Every record survives the round trip.
    let alice = database
        .call(|connection| {
            super::read_users_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    assert_eq!(alice.users.len(), 2);
    assert_eq!(alice.permissions_version, 1);
    let bob = alice.users.iter().find(|user| user.id == "bob").unwrap();
    assert_eq!(
        bob.allowed_book_ids.as_deref(),
        Some(&["two".to_string()][..])
    );
    let owner = alice.users.iter().find(|user| user.id == "alice").unwrap();
    assert!(
        owner.allowed_book_ids.is_none(),
        "an unrestricted account gained restrictions"
    );

    let store = super::ProgressStore::new(database.clone());
    let saved = store.get("alice", "one").await.unwrap().unwrap();
    assert!((saved.position_seconds - 12.5).abs() < 1e-9);
    assert_eq!(saved.finished_override, Some(true));
    let bobs = store.get("bob", "two").await.unwrap().unwrap();
    assert!((bobs.book_position_seconds - 903.0).abs() < 1e-9);
    assert_eq!(bobs.duration_seconds, None);

    let settings = super::BookSettingsStore::new(database.clone());
    let gain = |setting: super::BookVolumeSetting| setting.manual_gain.unwrap_or(1.0);
    assert!((gain(settings.get("alice", "one").await.unwrap()) - 2.25).abs() < 1e-9);
    assert!((gain(settings.get("bob", "two").await.unwrap()) - 1.0).abs() < 1e-9);

    // And the export reproduces what was imported.
    let exported_dir = root.path().join("exported");
    std::fs::create_dir_all(&exported_dir).unwrap();
    let export_layout = super::JsonLayout {
        progress: exported_dir.join("progress.json"),
        progress_backups: exported_dir.join("progress.backups.json"),
        book_settings: exported_dir.join("book-settings.json"),
        users: exported_dir.join("users.json"),
        sessions: exported_dir.join("sessions.json"),
        activity: exported_dir.join("activity.json"),
        metadata_overrides: exported_dir.join("metadata-overrides.json"),
        libation_requests: exported_dir.join("libation-requests.json"),
        libation_refreshes: exported_dir.join("libation-refreshes.json"),
        libation_accounts: exported_dir.join("libation-accounts.json"),
    };
    // Export replaces the JSON files migration intentionally leaves behind.
    // This also exercises the Windows replacement path, where a plain rename
    // cannot overwrite an existing destination.
    for name in [
        "progress.json",
        "progress.backups.json",
        "book-settings.json",
        "users.json",
        "sessions.json",
        "activity.json",
        "metadata-overrides.json",
        "libation-requests.json",
        "libation-refreshes.json",
        "libation-accounts.json",
    ] {
        std::fs::write(exported_dir.join(name), "stale export").unwrap();
    }
    database
        .call(move |connection| {
            super::export_json(connection, &export_layout)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();

    // Sessions are the one deliberate change: the import keys them by digest,
    // so the export carries the same sessions under digests of the tokens.
    let exported_sessions: std::collections::HashMap<String, super::Session> =
        serde_json::from_str(&std::fs::read_to_string(exported_dir.join("sessions.json")).unwrap())
            .unwrap();
    assert_eq!(exported_sessions.len(), 1);
    let exported = &exported_sessions[&super::session_id_for_token("token-abc")];
    assert_eq!(exported.user_id, "alice");
    assert_eq!(exported.created_at, 1750000000);
    assert!(!exported_sessions.contains_key("token-abc"));

    for name in [
        "progress.json",
        "progress.backups.json",
        "book-settings.json",
        "users.json",
        "activity.json",
        "metadata-overrides.json",
    ] {
        let original: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(data_dir.join(name)).unwrap()).unwrap();
        let exported: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(exported_dir.join(name)).unwrap())
                .unwrap();
        assert_eq!(
            without_nulls(original),
            without_nulls(exported),
            "{name} did not survive the round trip"
        );
    }
}

#[tokio::test]
async fn a_second_start_does_not_import_again() {
    let root = tempfile::tempdir().unwrap();
    let layout = legacy_data_dir(root.path());
    let data_dir = root.path().join("data");
    let database_path = data_dir.join("operalibre.db");

    super::migrate_if_needed(&database_path, &data_dir, &layout).unwrap();

    // A position saved after the import must not be overwritten by a second
    // pass re-reading the now-stale JSON file.
    let database = super::Database::open(&database_path).unwrap();
    let store = super::ProgressStore::new(database.clone());
    store
        .set(
            "alice",
            "one",
            super::Progress {
                recording: None,
                book_id: "one".to_string(),
                track_id: "t1".to_string(),
                position_seconds: 400.0,
                book_position_seconds: 400.0,
                duration_seconds: Some(600.0),
                updated_at: super::unix_now_millis().to_string(),
                finished_override: None,
                finished_marked_at: None,
            },
        )
        .await
        .unwrap();
    drop(store);
    drop(database);

    // Builds before the session cleanup left raw tokens in both places.
    let raw_sessions = serde_json::json!({
        "token-abc": { "user_id": "alice", "created_at": 1750000000u64 }
    });
    std::fs::write(&layout.sessions, raw_sessions.to_string()).unwrap();
    std::fs::write(
        data_dir.join("backup-pre-sqlite/sessions.json"),
        raw_sessions.to_string(),
    )
    .unwrap();

    super::migrate_if_needed(&database_path, &data_dir, &layout).unwrap();
    assert!(!layout.sessions.exists());
    assert!(!data_dir.join("backup-pre-sqlite/sessions.json").exists());

    let database = super::Database::open(&database_path).unwrap();
    let store = super::ProgressStore::new(database);
    let saved = store.get("alice", "one").await.unwrap().unwrap();
    assert!(
        (saved.position_seconds - 400.0).abs() < 1e-9,
        "a second import reverted a position saved after the first"
    );
}

#[tokio::test]
async fn a_finished_mark_keeps_its_time_and_reads_as_finished_to_older_builds() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("operalibre.db");
    let store = super::ProgressStore::new(super::Database::open(&database_path).unwrap());
    let connection = super::db::open(&database_path).unwrap();
    let marked_at = 1_750_000_000_000;
    for (finished, marked, column) in [
        (Some(true), Some(marked_at), Some(1_750_000_000_000_i64)),
        (Some(true), None, Some(1)),
        (Some(false), None, Some(0)),
        (None, None, None),
    ] {
        let progress = super::Progress {
            recording: None,
            book_id: "one".to_string(),
            track_id: "t1".to_string(),
            position_seconds: 400.0,
            book_position_seconds: 400.0,
            duration_seconds: Some(600.0),
            updated_at: "1".to_string(),
            finished_override: finished,
            finished_marked_at: marked,
        };
        store.set("alice", "one", progress).await.unwrap();
        // Builds before the time was kept read any value but 0 as finished.
        let stored: Option<i64> = connection
            .query_row("SELECT finished_override FROM progress", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(stored, column);
        let saved = store.get("alice", "one").await.unwrap().unwrap();
        assert_eq!(saved.finished_override, finished);
        assert_eq!(saved.finished_marked_at, marked);
    }
}

#[test]
fn an_incomplete_database_does_not_suppress_a_legacy_import_retry() {
    let root = tempfile::tempdir().unwrap();
    let layout = legacy_data_dir(root.path());
    let data_dir = root.path().join("data");
    let database_path = data_dir.join("operalibre.db");

    // This is the state an earlier implementation could leave after creating
    // the schema but before committing its import transaction.
    drop(super::db::open(&database_path).unwrap());
    super::migrate_if_needed(&database_path, &data_dir, &layout).unwrap();

    let connection = super::db::open(&database_path).unwrap();
    let progress: i64 = connection
        .query_row("SELECT COUNT(*) FROM progress", [], |row| row.get(0))
        .unwrap();
    assert_eq!(progress, 2, "the legacy positions were skipped");
}

#[test]
fn export_opening_a_missing_database_does_not_create_it() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("missing.db");

    assert!(super::db::open_existing(&database_path).is_err());
    assert!(
        !database_path.exists(),
        "export setup created an empty database instead of refusing"
    );
}

#[test]
fn a_failed_import_leaves_no_database_behind() {
    let root = tempfile::tempdir().unwrap();
    let layout = legacy_data_dir(root.path());
    let data_dir = root.path().join("data");
    // Corrupt one file so the import cannot complete.
    std::fs::write(&layout.users, b"{ not json").unwrap();

    let database_path = data_dir.join("operalibre.db");
    let result = super::migrate_if_needed(&database_path, &data_dir, &layout);

    assert!(result.is_err(), "a corrupt file was imported anyway");
    assert!(
        !database_path.exists(),
        "a half-built database was left behind for the next start to adopt"
    );
    // The originals are untouched, so the server can carry on reading them.
    assert!(layout.progress.is_file());
    assert_eq!(
        std::fs::read_to_string(&layout.users).unwrap(),
        "{ not json"
    );
    assert!(
        layout.sessions.is_file(),
        "failed import lost the session source"
    );
}

/// The media route resolves its caller through a reverse index rather than by
/// hashing every live session. An index that outlived the session it points at
/// would keep a signed-out listener streaming, so it is rebuilt on every
/// change rather than patched.
#[tokio::test]
async fn the_media_token_index_follows_the_sessions_it_points_at() {
    let root = tempfile::tempdir().unwrap();
    let database = super::Database::open(&root.path().join("operalibre.db")).unwrap();
    let sessions = super::SessionStore::new(
        database,
        super::StoreShape::Sessions,
        std::collections::HashMap::new(),
    );

    let token = "session-one".to_string();
    let session_id = super::session_id_for_token(&token);
    let media = super::media_token_for_session(&token);
    sessions
        .mutate(|live| {
            live.insert(
                session_id.clone(),
                super::Session::new("reader", super::unix_now_seconds(), &token),
            );
            Ok(())
        })
        .await
        .unwrap();

    assert_eq!(
        sessions.session_for_media_token(&media).await,
        Some(session_id.clone())
    );
    assert_eq!(
        sessions.session_for_media_token("not-a-media-token").await,
        None
    );

    sessions
        .mutate(|live| {
            live.remove(&session_id);
            Ok(())
        })
        .await
        .unwrap();

    assert_eq!(
        sessions.session_for_media_token(&media).await,
        None,
        "a signed-out session was still reachable through its media token"
    );
}

/// Cover art is extracted to disk during the scan instead of being held in
/// memory. A rescan that finds the same art must not rewrite the file, and art
/// belonging to a book that has left the library must not linger.
#[test]
fn extracted_cover_art_is_reused_and_tidied_up() {
    let root = tempfile::tempdir().unwrap();
    let covers = root.path().join("covers");

    let image = |bytes: &[u8]| super::EmbeddedImage {
        mime_type: "image/jpeg".to_string(),
        data: bytes.to_vec(),
        etag: super::bytes_etag(bytes),
    };

    let first = super::write_covers(
        &covers,
        vec![
            ("book-one".to_string(), image(b"first cover bytes")),
            ("book-two".to_string(), image(b"second cover bytes")),
        ],
        &std::collections::HashMap::new(),
    )
    .unwrap()
    .0;
    assert_eq!(first.len(), 2);
    let one = first["book-one"].clone();
    assert_eq!(one.len, b"first cover bytes".len() as u64);
    assert_eq!(std::fs::read(&one.path).unwrap(), b"first cover bytes");

    let written_at = std::fs::metadata(&one.path).unwrap().modified().unwrap();

    // A rescan finding the same art for one book, new art for the other, and
    // no art at all for a book that has been removed.
    let (second, stale) = super::write_covers(
        &covers,
        vec![
            ("book-one".to_string(), image(b"first cover bytes")),
            ("book-three".to_string(), image(b"third cover bytes")),
        ],
        &first,
    )
    .unwrap();

    assert_eq!(
        std::fs::metadata(&one.path).unwrap().modified().unwrap(),
        written_at,
        "unchanged cover art was rewritten"
    );
    // After a restart nothing is published yet, so the file is read back to
    // confirm it, and still left alone.
    super::write_covers(
        &covers,
        vec![("book-one".to_string(), image(b"first cover bytes"))],
        &std::collections::HashMap::new(),
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(&one.path).unwrap().modified().unwrap(),
        written_at,
        "unchanged cover art was rewritten after a restart"
    );
    assert_eq!(
        std::fs::read(&second["book-three"].path).unwrap(),
        b"third cover bytes"
    );
    // Stale art is reported rather than removed, so the published library can
    // finish serving it; the caller tidies up once the new snapshot is live.
    assert!(
        first["book-two"].path.exists(),
        "stale art was removed early"
    );
    super::remove_stale_covers(&stale);
    assert!(
        !first["book-two"].path.exists(),
        "cover art for a departed book was left behind"
    );
}

/// The etag identifies the image, so replacing a book's art must change it.
#[test]
fn replacing_cover_art_replaces_the_file_and_its_etag() {
    let root = tempfile::tempdir().unwrap();
    let covers = root.path().join("covers");
    let image = |bytes: &[u8]| super::EmbeddedImage {
        mime_type: "image/jpeg".to_string(),
        data: bytes.to_vec(),
        etag: super::bytes_etag(bytes),
    };

    let published = super::write_covers(
        &covers,
        vec![("book".to_string(), image(b"old art"))],
        &std::collections::HashMap::new(),
    )
    .unwrap()
    .0;
    let before = published["book"].clone();
    let after = super::write_covers(
        &covers,
        vec![("book".to_string(), image(b"replacement art"))],
        &published,
    )
    .unwrap()
    .0["book"]
        .clone();

    assert_ne!(before.etag, after.etag);
    assert_eq!(before.path, after.path, "the cache path should be stable");
    assert_eq!(std::fs::read(&after.path).unwrap(), b"replacement art");
}

/// Overlapping mutations must not be able to publish their index snapshots
/// out of order. Without the mutation gate, the loser of a race could
/// overwrite a newer index with its own older snapshot, leaving a
/// just-signed-in session's media token unresolvable until the next session
/// change.
#[tokio::test]
async fn overlapping_session_mutations_keep_the_media_index_current() {
    let root = tempfile::tempdir().unwrap();
    let database = super::Database::open(&root.path().join("operalibre.db")).unwrap();
    let sessions = std::sync::Arc::new(super::SessionStore::new(
        database,
        super::StoreShape::Sessions,
        std::collections::HashMap::new(),
    ));

    let mut handles = Vec::new();
    for index in 0..32 {
        let sessions = sessions.clone();
        handles.push(tokio::spawn(async move {
            let token = format!("session-{index}");
            sessions
                .mutate(|live| {
                    live.insert(
                        super::session_id_for_token(&token),
                        super::Session::new("reader", super::unix_now_seconds(), &token),
                    );
                    Ok(())
                })
                .await
                .unwrap();
            super::media_token_for_session(&token)
        }));
    }

    for handle in handles {
        let media = handle.await.unwrap();
        assert!(
            sessions.session_for_media_token(&media).await.is_some(),
            "a committed session's media token was missing from the index"
        );
    }
}

/// A restore adopts replacement caches while holding the database state gate.
/// A mutation that arrived during that window must draft from the replacement,
/// not commit a clone of the pre-restore cache after the database swap.
#[tokio::test]
async fn administrative_restore_quiesces_cached_store_mutations() {
    let root = tempfile::tempdir().unwrap();
    let database = super::Database::open(&root.path().join("operalibre.db")).unwrap();
    let store = std::sync::Arc::new(super::CachedStore::new(
        database.clone(),
        super::StoreShape::Document("restore-gate-test"),
        std::collections::HashMap::from([("old".to_string(), "state".to_string())]),
    ));

    let restore_guard = database.quiesce_state().await;
    let mut mutation = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .mutate(|draft| {
                    draft.insert("new".to_string(), "write".to_string());
                    Ok(())
                })
                .await
        }
    });
    tokio::task::yield_now().await;
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(25), &mut mutation)
            .await
            .is_err(),
        "a cached mutation passed the exclusive restore gate"
    );

    store
        .adopt_restored(std::collections::HashMap::from([(
            "restored".to_string(),
            "state".to_string(),
        )]))
        .await;
    drop(restore_guard);
    mutation.await.unwrap().unwrap();

    let cached = store.read().await;
    assert!(!cached.contains_key("old"));
    assert_eq!(cached.get("restored").map(String::as_str), Some("state"));
    assert_eq!(cached.get("new").map(String::as_str), Some("write"));
}

/// Atom requires a real RFC 3339 instant in `<updated>`; the server's own
/// timestamps are bare unix seconds, which a strict reader rejects.
#[test]
fn rfc3339_formats_an_instant_a_feed_reader_will_accept() {
    assert_eq!(super::rfc3339_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(super::rfc3339_utc(1_750_000_000), "2025-06-15T15:06:40Z");
    // Last second of a day, and the first of the next.
    assert_eq!(super::rfc3339_utc(86_399), "1970-01-01T23:59:59Z");
    assert_eq!(super::rfc3339_utc(86_400), "1970-01-02T00:00:00Z");
}

/// An old copy left behind at a stale alias matches the identity's *history*.
/// The live book matches its current fingerprint. Current evidence has to win,
/// or the identity — and the progress and grants hanging off it — follows the
/// abandoned copy.
#[test]
fn a_current_fingerprint_outranks_a_historical_one() {
    for reversed in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let original = write_book(root.path(), "A", "01.mp3", b"first pressing");

        let mut identities = super::LibraryIdentityStore::default();
        let before = resolve_scan(
            &mut identities,
            &[IdentityFixture::read("A", std::slice::from_ref(&original))],
        );
        let book_id = before[0].0.clone();

        // The book is rewritten in place, so its old digest becomes history.
        std::fs::write(&original, b"second pressing, different bytes").unwrap();
        resolve_scan(
            &mut identities,
            &[IdentityFixture::read("A", std::slice::from_ref(&original))],
        );

        // Now it moves to B, and a copy of the ORIGINAL bytes reappears at A.
        std::fs::create_dir_all(root.path().join("B")).unwrap();
        let moved = root.path().join("B/01.mp3");
        std::fs::rename(&original, &moved).unwrap();
        let stale = write_book(root.path(), "A", "01.mp3", b"first pressing");

        let stale_fixture = IdentityFixture::read("A", std::slice::from_ref(&stale));
        let live_fixture = IdentityFixture::read("B", std::slice::from_ref(&moved));
        let scan = if reversed {
            vec![live_fixture, stale_fixture]
        } else {
            vec![stale_fixture, live_fixture]
        };
        let after = resolve_scan(&mut identities, &scan);
        let (live, stale_out) = if reversed {
            (&after[0], &after[1])
        } else {
            (&after[1], &after[0])
        };

        assert_eq!(
            live.0, book_id,
            "the live book keeps the identity (reversed = {reversed})"
        );
        assert_ne!(
            stale_out.0, book_id,
            "an old copy at a stale alias must not claim it (reversed = {reversed})"
        );
    }
}

/// One stored identity, two scanned books that both match it. Neither may
/// claim it, and the result must not depend on which is scanned first.
#[test]
fn an_identity_claimed_by_two_groups_goes_to_neither() {
    let root = tempfile::tempdir().unwrap();
    let original = write_book(root.path(), "Book", "01.mp3", b"shared bytes");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Book",
            std::slice::from_ref(&original),
        )],
    );
    let book_id = before[0].0.clone();

    // A second, byte-identical copy appears elsewhere. Both now match the one
    // stored identity by fingerprint, and neither sits at its remembered path.
    let copy = write_book(root.path(), "Elsewhere", "01.mp3", b"shared bytes");
    std::fs::create_dir_all(root.path().join("Moved")).unwrap();
    let moved = root.path().join("Moved/01.mp3");
    std::fs::rename(&original, &moved).unwrap();

    let mut forward = identities.clone();
    let a = resolve_scan(
        &mut forward,
        &[
            IdentityFixture::read("Elsewhere", std::slice::from_ref(&copy)),
            IdentityFixture::read("Moved", std::slice::from_ref(&moved)),
        ],
    );
    let mut backward = identities.clone();
    let b = resolve_scan(
        &mut backward,
        &[
            IdentityFixture::read("Moved", std::slice::from_ref(&moved)),
            IdentityFixture::read("Elsewhere", std::slice::from_ref(&copy)),
        ],
    );

    let claimed_forward = a.iter().filter(|(id, _)| id == &book_id).count();
    let claimed_backward = b.iter().filter(|(id, _)| id == &book_id).count();
    assert_eq!(
        claimed_forward, claimed_backward,
        "scan order must not decide who gets an ambiguous identity"
    );
    assert_eq!(
        claimed_forward, 0,
        "an identity two books both claim is given to neither"
    );
}

/// The staleness boundary on the path-only tier, isolated from minting.
#[test]
fn the_path_tier_closes_once_an_identity_goes_stale() {
    let run = |age: u64| {
        let root = tempfile::tempdir().unwrap();
        let track = write_book(root.path(), "Book", "01.m4b", b"original container");
        let mut identities = super::LibraryIdentityStore::default();
        let before = resolve_scan(
            &mut identities,
            &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
        );

        identities.scan_counter += age;
        std::fs::write(&track, b"remuxed container, same audio, other bytes").unwrap();
        let after = resolve_scan(
            &mut identities,
            &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
        );
        (before[0].0.clone(), after[0].0.clone())
    };

    let (before, after) = run(super::PATH_TIER_STALE_AFTER_SCANS - 1);
    assert_eq!(before, after, "a recently seen identity still carries");

    let (before, after) = run(super::PATH_TIER_STALE_AFTER_SCANS + 1);
    assert_ne!(before, after, "a stale identity no longer claims by path");
}

/// Before hidden files were skipped, AppleDouble sidecars were catalogued as
/// tracks, so the book's digest covered them. Once they are ignored the digest
/// changes and the track count drops, which closes every other tier; the book
/// must still keep its id and its real tracks must keep theirs.
#[test]
fn a_book_keeps_its_identity_when_ignored_sidecar_tracks_disappear() {
    let root = tempfile::tempdir().unwrap();
    let one = write_book(root.path(), "Book", "01.mp3", b"chapter one audio");
    let two = write_book(root.path(), "Book", "02.mp3", b"chapter two audio");
    let junk_one = write_book(root.path(), "Book", "._01.mp3", b"appledouble one");
    let junk_two = write_book(root.path(), "Book", "._02.mp3", b"appledouble two");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Book",
            &[junk_one, junk_two, one.clone(), two.clone()],
        )],
    );
    let (book_id, old_track_ids) = before[0].clone();
    let (junk_ids, real_ids) = old_track_ids.split_at(2);

    let real = [one, two];
    let after = resolve_scan(&mut identities, &[IdentityFixture::read("Book", &real)]);
    assert_eq!(after[0].0, book_id, "the book keeps its id");
    assert_eq!(after[0].1, real_ids, "the real tracks keep their ids");

    let identity = &identities.books[0];
    assert_eq!(identities.books.len(), 1, "no second identity is minted");
    assert_eq!(identity.track_count, 2);
    let stored_ids = identity
        .tracks
        .iter()
        .map(|track| track.track_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(stored_ids, real_ids, "the sidecar tracks are retired");
    assert!(junk_ids.iter().all(|id| !stored_ids.contains(&id.as_str())));

    // Later scans match on the new digest alone. Aging the identity past the
    // path tier proves nothing weaker than a plain match is carrying it.
    identities.scan_counter += super::PATH_TIER_STALE_AFTER_SCANS + 5;
    let third = resolve_scan(&mut identities, &[IdentityFixture::read("Book", &real)]);
    assert_eq!(third[0], after[0]);
    assert_eq!(identities.books.len(), 1);
}

#[test]
fn abs_positions_are_only_clamped_against_a_known_duration() {
    assert_eq!(super::clamp_abs_book_position(1_500.0, 1_200.0), 1_200.0);
    assert_eq!(super::clamp_abs_book_position(-5.0, 1_200.0), 0.0);
    // No track carries a duration: the position must be taken as reported,
    // not pinned to the start of the book.
    assert_eq!(super::clamp_abs_book_position(1_500.0, 0.0), 1_500.0);
    assert_eq!(super::clamp_abs_book_position(-5.0, 0.0), 0.0);
}

pub(super) fn abs_decision_book() -> super::Book {
    book_with_tracks(
        Some(7_200.0),
        vec![
            track_with_duration("t1", 0, Some(3_600.0)),
            track_with_duration("t2", 1, Some(3_600.0)),
        ],
    )
}

/// The whole-book position an Audiobookshelf PATCH would store, or `None`
/// when the stored one is kept.
fn abs_decided_position(
    previous: Option<&super::Progress>,
    current_time: f64,
    last_update: Option<u64>,
) -> Option<f64> {
    let book = abs_decision_book();
    match super::decide_abs_progress_write(
        &book,
        previous,
        Some(current_time),
        None,
        last_update,
        &book.tracks[0],
        super::unix_now_millis(),
    ) {
        super::ProgressDecision::Keep => None,
        super::ProgressDecision::Store { saved, .. } => Some(saved.book_position_seconds),
    }
}

#[test]
fn an_abs_client_may_rewind_ten_minutes_without_a_seek_flag() {
    let previous = stored_at(3_000.0, 5_000);
    assert_eq!(
        abs_decided_position(Some(&previous), 2_400.0, None),
        Some(2_400.0)
    );
    // With a fresh timestamp as well.
    assert_eq!(
        abs_decided_position(Some(&previous), 2_400.0, Some(super::unix_now_millis())),
        Some(2_400.0)
    );
}

#[test]
fn an_abs_client_may_rewind_thirty_seconds_into_the_first_minute() {
    let previous = stored_at(80.0, 5_000);
    for last_update in [None, Some(super::unix_now_millis())] {
        assert_eq!(
            abs_decided_position(Some(&previous), 50.0, last_update),
            Some(50.0)
        );
    }
}

#[test]
fn a_stale_abs_rewind_into_the_first_minute_is_still_refused() {
    let previous = stored_at(80.0, 1_000);
    let an_hour_ago = super::unix_now_millis().saturating_sub(3_600_000);
    assert_eq!(
        abs_decided_position(Some(&previous), 50.0, Some(an_hour_ago)),
        None
    );
}

#[test]
fn an_abs_rewind_past_the_ceiling_is_still_refused() {
    let previous = stored_at(5_000.0, 5_000);
    assert_eq!(abs_decided_position(Some(&previous), 3_000.0, None), None);
    assert_eq!(abs_decided_position(Some(&previous), 3_200.0, None), None);
    // Just inside the ceiling is accepted.
    assert_eq!(
        abs_decided_position(Some(&previous), 3_300.0, None),
        Some(3_300.0)
    );
}

#[test]
fn an_abs_client_that_failed_to_restore_still_cannot_reset_the_book() {
    // Near zero over five minutes of progress is the suspect-reset signature,
    // and a rewind that small would otherwise be inside the ceiling.
    let previous = stored_at(400.0, 5_000);
    assert_eq!(abs_decided_position(Some(&previous), 10.0, None), None);
    assert_eq!(
        abs_decided_position(Some(&previous), 10.0, Some(super::unix_now_millis())),
        None
    );
}

#[test]
fn a_stale_abs_rewind_is_still_refused() {
    let previous = stored_at(3_000.0, 1_000);
    let an_hour_ago = super::unix_now_millis().saturating_sub(3_600_000);
    assert_eq!(
        abs_decided_position(Some(&previous), 2_400.0, Some(an_hour_ago)),
        None
    );
}

// ---------------------------------------------------------------------------
// The database and the legacy JSON files
// ---------------------------------------------------------------------------

#[test]
fn a_fresh_database_is_not_rebuilt_from_json_files_that_appear_later() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("data");
    let database_path = data_dir.join("operalibre.db");

    // A fresh install: the database is opened for serving with no JSON files
    // anywhere near it.
    drop(super::Database::open(&database_path).unwrap());

    // Later, legacy files turn up beside it — an old data directory copied
    // in, say. They must not read as an interrupted import.
    let layout = legacy_data_dir(root.path());
    super::migrate_if_needed(&database_path, &data_dir, &layout).unwrap();

    let connection = super::db::open(&database_path).unwrap();
    let progress: i64 = connection
        .query_row("SELECT COUNT(*) FROM progress", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        progress, 0,
        "the live database was replaced by an import of the JSON files"
    );
}

fn schema_v1_database(path: &std::path::Path, with_first_column: bool) {
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE schema_version (version INTEGER NOT NULL);
             INSERT INTO schema_version (version) VALUES (1);
             CREATE TABLE users (
                 id TEXT PRIMARY KEY,
                 username TEXT NOT NULL,
                 password_hash TEXT NOT NULL,
                 is_admin INTEGER NOT NULL,
                 is_owner INTEGER NOT NULL,
                 can_approve_libation_requests INTEGER NOT NULL,
                 libation_access TEXT NOT NULL,
                 share_progress INTEGER NOT NULL,
                 created_at TEXT NOT NULL,
                 restricted INTEGER NOT NULL
             );",
        )
        .unwrap();
    if with_first_column {
        connection
            .execute_batch(
                "ALTER TABLE users ADD COLUMN announce_finishes INTEGER NOT NULL DEFAULT 1;",
            )
            .unwrap();
    }
}

fn user_columns(connection: &rusqlite::Connection) -> Vec<String> {
    let mut statement = connection.prepare("PRAGMA table_info(users)").unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[test]
fn the_v1_schema_upgrade_can_run_twice_and_from_a_half_applied_state() {
    for half_applied in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let database_path = root.path().join("operalibre.db");
        schema_v1_database(&database_path, half_applied);

        for _ in 0..2 {
            let connection = super::db::open(&database_path).unwrap();
            let version: i64 = connection
                .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
                .unwrap();
            assert_eq!(version, super::SCHEMA_VERSION);
            let columns = user_columns(&connection);
            for column in ["announce_finishes", "notify_finishes"] {
                assert_eq!(
                    columns.iter().filter(|name| *name == column).count(),
                    1,
                    "half_applied={half_applied}: {columns:?}"
                );
            }
        }
    }
}

/// Schema 5 adds the auto-volume columns. A level saved before it was set by
/// hand, so it must come through as the listener's own level, which keeps
/// winning over any suggested gain.
#[tokio::test]
async fn the_v4_schema_upgrade_keeps_saved_levels_as_the_listeners_own() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("operalibre.db");
    {
        let connection = rusqlite::Connection::open(&database_path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE schema_version (version INTEGER NOT NULL);
                 INSERT INTO schema_version (version) VALUES (4);
                 CREATE TABLE book_settings (
                     user_id     TEXT NOT NULL,
                     book_id     TEXT NOT NULL,
                     volume_gain REAL NOT NULL,
                     PRIMARY KEY (user_id, book_id)
                 );
                 INSERT INTO book_settings VALUES ('alice', 'quiet', 3.0);",
            )
            .unwrap();
    }
    for _ in 0..2 {
        let connection = super::db::open(&database_path).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, super::SCHEMA_VERSION);
    }
    let database = super::Database::open(&database_path).unwrap();
    let settings = super::BookSettingsStore::new(database);
    assert_eq!(
        settings.get("alice", "quiet").await.unwrap(),
        super::BookVolumeSetting {
            manual_gain: Some(3.0),
            auto_volume: true,
        }
    );
}

/// Schema 3 stores digests in place of session and media tokens. A session
/// written by schema 2 must come through signed in: reachable by its token
/// and by the media token already handed to the client, with neither token
/// left anywhere in the database.
#[tokio::test]
async fn the_v2_schema_upgrade_hashes_live_sessions_without_signing_them_out() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("operalibre.db");
    let token = "raw-session-token";
    let media_token = super::media_token_for_session(token);
    {
        let connection = super::db::open(&database_path).unwrap();
        connection
            .execute_batch("UPDATE schema_version SET version = 2;")
            .unwrap();
        connection
            .execute(
                "INSERT INTO sessions (token, user_id, created_at, media_token)
                 VALUES (?1, 'alice', 1750000000, ?2)",
                rusqlite::params![token, media_token],
            )
            .unwrap();
    }

    // Opening twice proves the rehash runs once, not on every start.
    for _ in 0..2 {
        let connection = super::db::open(&database_path).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, super::SCHEMA_VERSION);
        let sessions = super::read_sessions_rows(&connection).unwrap();
        let session_id = super::session_id_for_token(token);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[&session_id].user_id, "alice");
        assert_eq!(
            sessions[&session_id].media_token_hash,
            super::media_token_lookup_key(&media_token)
        );
        let stored: (String, String) = connection
            .query_row("SELECT token, media_token FROM sessions", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_ne!(stored.0, token, "the raw session token is still stored");
        assert_ne!(stored.1, media_token, "the raw media token is still stored");
    }

    let database = super::Database::open(&database_path).unwrap();
    let sessions = database
        .call(|connection| {
            super::read_sessions_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    let store = super::SessionStore::new(database, super::StoreShape::Sessions, sessions);
    assert_eq!(
        store.session_for_media_token(&media_token).await,
        Some(super::session_id_for_token(token)),
        "a media link handed out before the upgrade stopped working"
    );
}

// ---------------------------------------------------------------------------
// Atomic writes leave nothing behind
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_failed_atomic_write_removes_its_temporary_file() {
    let root = tempfile::tempdir().unwrap();
    // The destination is a directory with something in it, so the rename
    // cannot succeed.
    let destination = root.path().join("store.json");
    std::fs::create_dir_all(&destination).unwrap();
    std::fs::write(destination.join("occupied"), b"x").unwrap();

    assert!(
        super::write_bytes_atomic(&destination, b"contents")
            .await
            .is_err()
    );
    let leftovers = std::fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .filter(|name| name.ends_with(".tmp"))
        .collect::<Vec<_>>();
    assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
}

// ---------------------------------------------------------------------------
// Background jobs that stop reporting
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[tokio::test]
async fn a_job_whose_task_panics_is_marked_failed() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let job_id = super::create_job(&state, "test-job").await;

    let task = tokio::spawn(super::run_job(state.clone(), job_id.clone(), async {
        panic!("the job's task fell over");
    }));
    assert!(task.await.is_err());

    // The guard reports from a task of its own; the waiter sees it land.
    assert!(
        !super::await_job_outcome_within(&state, &job_id, std::time::Duration::from_secs(5)).await
    );
    let job = state.jobs.read().await.get(&job_id).cloned().unwrap();
    assert_eq!(job.status, "failed");
    assert!(job.finished_at.is_some());
    assert!(job.error.is_some());

    // And the dead job no longer pins deduplicated requests to it.
    let (next_id, created) = super::create_queued_job(&state, "test-job", None).await;
    assert!(created);
    assert_ne!(next_id, job_id);
}

#[cfg(unix)]
#[tokio::test]
async fn a_job_that_ends_without_reporting_is_marked_failed() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let job_id = super::create_job(&state, "test-job").await;
    super::run_job(state.clone(), job_id.clone(), async {}).await;
    let job = state.jobs.read().await.get(&job_id).cloned().unwrap();
    assert_eq!(job.status, "failed");

    // A job that did report keeps its result.
    let job_id = super::create_job(&state, "test-job").await;
    let reporting_state = state.clone();
    let reporting_id = job_id.clone();
    super::run_job(state.clone(), job_id.clone(), async move {
        super::update_job_finished(&reporting_state, &reporting_id, "completed", Some(0), None)
            .await;
    })
    .await;
    let job = state.jobs.read().await.get(&job_id).cloned().unwrap();
    assert_eq!(job.status, "completed");
}

#[cfg(unix)]
#[tokio::test]
async fn waiting_on_a_job_gives_up_at_the_ceiling() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let job_id = super::create_job(&state, "test-job").await;
    let started = std::time::Instant::now();
    assert!(
        !super::await_job_outcome_within(&state, &job_id, std::time::Duration::from_millis(250))
            .await
    );
    assert!(started.elapsed() >= std::time::Duration::from_millis(250));
}

// ---------------------------------------------------------------------------
// Activity rows are written one at a time
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[tokio::test]
async fn recording_activity_updates_one_row_and_the_cache() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state
        .users
        .mutate(|users| {
            users.users.push(stored_user("reader", false, false));
            users.users.push(stored_user("other", false, false));
            Ok(())
        })
        .await
        .unwrap();
    // Seed another listener through the whole-store path so the targeted
    // write can be seen to leave them alone.
    state
        .activity
        .mutate(|activity| {
            activity
                .by_user
                .entry("other".to_string())
                .or_default()
                .insert("2026-01-01".to_string(), 42.0);
            Ok(())
        })
        .await
        .unwrap();

    super::record_activity(&state, "reader", 30.0, 0).await;
    super::record_activity(&state, "reader", 45.5, 0).await;

    let today = super::today_ymd(0);
    let cached = state.activity.read().await.clone();
    assert_eq!(cached.by_user["reader"][&today], 75.5);
    assert_eq!(cached.by_user["other"]["2026-01-01"], 42.0);

    let stored = state
        .database
        .call(|connection| {
            super::read_activity_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    assert_eq!(stored.by_user["reader"][&today], 75.5);
    assert_eq!(stored.by_user["reader"].len(), 1);
    assert_eq!(stored.by_user["other"]["2026-01-01"], 42.0);
}

#[test]
fn byte_ranges_distinguish_ignorable_headers_from_unsatisfiable_ones() {
    use super::ByteRange;

    assert_eq!(
        super::parse_byte_range("bytes=0-99", 1000),
        ByteRange::Satisfiable(0, 99)
    );
    assert_eq!(
        super::parse_byte_range("bytes=500-", 1000),
        ByteRange::Satisfiable(500, 999)
    );
    assert_eq!(
        super::parse_byte_range("bytes=-100", 1000),
        ByteRange::Satisfiable(900, 999)
    );
    // An end or suffix past the file is clamped to it.
    assert_eq!(
        super::parse_byte_range("bytes=0-4999", 1000),
        ByteRange::Satisfiable(0, 999)
    );
    assert_eq!(
        super::parse_byte_range("bytes=-5000", 1000),
        ByteRange::Satisfiable(0, 999)
    );
    // Outside the file: refused with 416.
    assert_eq!(
        super::parse_byte_range("bytes=1000-", 1000),
        ByteRange::Unsatisfiable
    );
    assert_eq!(
        super::parse_byte_range("bytes=-0", 1000),
        ByteRange::Unsatisfiable
    );
    // Not something this server serves: ignored, full body with 200.
    assert_eq!(
        super::parse_byte_range("items=0-99", 1000),
        ByteRange::Unsupported
    );
    assert_eq!(
        super::parse_byte_range("bytes=0-1,5-6", 1000),
        ByteRange::Unsupported
    );
    assert_eq!(
        super::parse_byte_range("bytes=abc-def", 1000),
        ByteRange::Unsupported
    );
    assert_eq!(
        super::parse_byte_range("bytes=5-2", 1000),
        ByteRange::Unsupported
    );
}

#[test]
fn byte_ranges_on_an_empty_file_do_not_underflow() {
    use super::ByteRange;

    assert_eq!(
        super::parse_byte_range("bytes=0-", 0),
        ByteRange::Unsatisfiable
    );
    assert_eq!(
        super::parse_byte_range("bytes=-1", 0),
        ByteRange::Unsatisfiable
    );
    assert_eq!(
        super::parse_byte_range("items=0-", 0),
        ByteRange::Unsupported
    );
}

#[test]
fn cover_art_is_only_served_under_an_image_type() {
    assert_eq!(
        super::cover_art_content_type(Some("image/jpeg")),
        "image/jpeg"
    );
    assert_eq!(
        super::cover_art_content_type(Some("image/jpg")),
        "image/jpeg"
    );
    assert_eq!(
        super::cover_art_content_type(Some("IMAGE/PNG")),
        "image/png"
    );
    assert_eq!(
        super::cover_art_content_type(Some("image/webp; charset=binary")),
        "image/webp"
    );
    assert_eq!(
        super::cover_art_content_type(Some("image/gif")),
        "image/gif"
    );
    assert_eq!(
        super::cover_art_content_type(Some("image/bmp")),
        "image/bmp"
    );
    assert_eq!(
        super::cover_art_content_type(Some("text/html")),
        "application/octet-stream"
    );
    assert_eq!(
        super::cover_art_content_type(Some("image/svg+xml")),
        "application/octet-stream"
    );
    assert_eq!(
        super::cover_art_content_type(None),
        "application/octet-stream"
    );
}

#[test]
fn leftover_download_archives_are_swept_at_startup() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::write(dir.join("operalibre-abc123.zip"), b"partial").unwrap();
    std::fs::write(dir.join("operalibre-def456.zip"), b"partial").unwrap();
    std::fs::write(dir.join("operalibre-clip-0a1b.m4a"), b"partial").unwrap();
    std::fs::write(dir.join("unrelated.zip"), b"keep").unwrap();
    std::fs::write(dir.join("chapter.m4a"), b"keep").unwrap();
    std::fs::write(dir.join("operalibre-notes.txt"), b"keep").unwrap();
    std::fs::create_dir(dir.join("operalibre-folder.zip")).unwrap();

    assert_eq!(super::sweep_download_temp_dir(dir).unwrap(), 3);

    assert!(!dir.join("operalibre-abc123.zip").exists());
    assert!(!dir.join("operalibre-def456.zip").exists());
    assert!(!dir.join("operalibre-clip-0a1b.m4a").exists());
    assert!(dir.join("unrelated.zip").exists());
    assert!(dir.join("chapter.m4a").exists());
    assert!(dir.join("operalibre-notes.txt").exists());
    assert!(dir.join("operalibre-folder.zip").is_dir());
    assert_eq!(super::sweep_download_temp_dir(dir).unwrap(), 0);
}

#[test]
fn leftover_upload_staging_folders_are_swept_at_startup() {
    let root = tempfile::tempdir().unwrap();
    let library = root.path().join("library");
    std::fs::create_dir_all(library.join(".operalibre-upload-abc")).unwrap();
    std::fs::write(
        library.join(".operalibre-upload-abc").join("01.mp3"),
        b"partial",
    )
    .unwrap();
    std::fs::create_dir_all(library.join("A Real Book")).unwrap();
    std::fs::write(library.join(".operalibre-upload-file"), b"not a dir").unwrap();

    assert_eq!(super::sweep_upload_staging_dirs(&library).unwrap(), 1);
    assert!(!library.join(".operalibre-upload-abc").exists());
    assert!(library.join("A Real Book").is_dir());
    assert!(library.join(".operalibre-upload-file").is_file());

    // A library root that does not exist yet simply has nothing to sweep.
    assert_eq!(
        super::sweep_upload_staging_dirs(&root.path().join("missing")).unwrap(),
        0
    );
}

#[test]
fn account_lockouts_are_keyed_by_address_and_name() {
    let alice: std::net::IpAddr = "203.0.113.5".parse().unwrap();
    let mallory: std::net::IpAddr = "198.51.100.7".parse().unwrap();
    assert_ne!(
        super::login_account_throttle_key(alice, "reader"),
        super::login_account_throttle_key(mallory, "reader")
    );
    assert_eq!(
        super::login_account_throttle_key(alice, "Reader"),
        super::login_account_throttle_key(alice, "reader")
    );
    assert_ne!(
        super::login_account_throttle_key(alice, "reader"),
        super::login_ip_throttle_key(alice)
    );

    // A host on a public IPv6 network can pick any address in its /64, so the
    // per-address counter covers the /64. The pair stays per device, so one
    // device on the network cannot lock another out of an account.
    let ipv6 = |text: &str| text.parse::<std::net::IpAddr>().unwrap();
    assert_eq!(
        super::login_ip_throttle_key(ipv6("2001:db8:1:2::1")),
        super::login_ip_throttle_key(ipv6("2001:db8:1:2:abcd::99"))
    );
    assert_ne!(
        super::login_ip_throttle_key(ipv6("2001:db8:1:2::1")),
        super::login_ip_throttle_key(ipv6("2001:db8:1:3::1"))
    );
    assert_ne!(
        super::login_account_throttle_key(ipv6("2001:db8:1:2::1"), "reader"),
        super::login_account_throttle_key(ipv6("2001:db8:1:2::2"), "reader")
    );
    // Link-local, unique local and Tailscale addresses are each one device.
    for (first, second) in [
        ("fe80::1", "fe80::2"),
        ("fd12:3456:789a:1::1", "fd12:3456:789a:1::2"),
        ("fd7a:115c:a1e0::1", "fd7a:115c:a1e0::2"),
    ] {
        assert_ne!(
            super::login_ip_throttle_key(ipv6(first)),
            super::login_ip_throttle_key(ipv6(second))
        );
    }
    // An IPv4 client seen through a dual-stack socket counts as itself.
    assert_eq!(
        super::login_ip_throttle_key(ipv6("::ffff:203.0.113.5")),
        super::login_ip_throttle_key(alice)
    );
    assert_eq!(
        super::login_account_throttle_key(ipv6("::ffff:203.0.113.5"), "reader"),
        super::login_account_throttle_key(alice, "reader")
    );
}

#[test]
fn head_requests_may_carry_a_query_token_on_media_routes() {
    use super::Method;

    assert!(super::query_token_allowed(
        &Method::HEAD,
        "/api/books/book/tracks/track/stream"
    ));
    assert!(super::query_token_allowed(
        &Method::HEAD,
        "/api/books/book/cover"
    ));
    assert!(!super::query_token_allowed(&Method::HEAD, "/api/users"));
    assert!(!super::query_token_allowed(
        &Method::POST,
        "/api/books/book/tracks/track/stream"
    ));
}

#[test]
fn download_filenames_carry_an_encoded_form_beside_the_ascii_one() {
    let disposition = super::download_content_disposition("Les Misérables", "zip");
    assert_eq!(
        disposition,
        "attachment; filename=\"Les Mis_rables.zip\"; filename*=UTF-8''Les%20Mis%C3%A9rables.zip"
    );
    assert_eq!(super::rfc8187_encode("plain-name_1.0"), "plain-name_1.0");
    assert_eq!(super::rfc8187_encode("a b"), "a%20b");
}

#[test]
fn a_newer_identities_file_is_a_distinct_error() {
    let contents = serde_json::json!({ "version": 99, "books": [] }).to_string();
    let error = super::parse_library_identities(&contents).unwrap_err();
    assert!(
        error.downcast_ref::<super::NewerIdentityFormat>().is_some(),
        "{error}"
    );
    assert!(error.to_string().contains("newer OperaLibre"));

    let garbage = super::parse_library_identities("{not json").unwrap_err();
    assert!(
        garbage
            .downcast_ref::<super::NewerIdentityFormat>()
            .is_none()
    );
}

#[test]
fn allowed_origins_are_validated_and_normalized_once() {
    let normalized = super::normalize_allowed_origins(vec![
        "HTTPS://Reader.Example.NET".to_string(),
        "http://b.example:5173/".to_string(),
        "https://reader.example.net".to_string(),
    ])
    .unwrap();
    assert_eq!(
        normalized,
        vec![
            "https://reader.example.net".to_string(),
            "http://b.example:5173".to_string()
        ]
    );

    assert!(super::normalize_allowed_origins(vec!["reader.example".to_string()]).is_err());
    assert!(
        super::normalize_allowed_origins(vec!["https://reader.example/app".to_string()]).is_err()
    );
    assert!(
        super::normalize_allowed_origins(vec!["https://reader.example?x=1".to_string()]).is_err()
    );
    assert!(
        super::normalize_allowed_origins(Vec::new())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn malformed_port_environment_values_are_errors() {
    const KEY: &str = "OPERALIBRE_TEST_PORT_PARSE";
    let lookup = |value: Option<&str>| {
        let value = value.map(std::ffi::OsString::from);
        super::env_u16_value_from(&|k| (k == KEY).then(|| value.clone()).flatten(), KEY)
    };
    assert!(lookup(Some("eighty")).is_err());
    assert_eq!(lookup(Some("8080")).unwrap(), Some(8080));
    assert_eq!(lookup(None).unwrap(), None);
}

/// Failures count against three counters at once. The (address, username)
/// pair locks fast, so a handful of bad passwords from one address cannot
/// deny the account's owner from anywhere else. Once a username has drawn
/// many failures from many addresses, each address that has failed against
/// it is held to one guess a lockout window, while an address that has not
/// failed against it is still let in.
#[cfg(unix)]
#[tokio::test]
async fn account_lockouts_slow_spread_guessing_without_locking_out_the_owner() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let now = super::unix_now_seconds();

    // Six failures from one address lock only that address's pair.
    let alice = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5));
    let bob = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
    let alice_on_victim = super::LoginThrottleKeys::new(alice, "victim");
    for _ in 0..=super::LOGIN_MAX_FAILURES {
        super::record_login_failures(&state, alice_on_victim.all()).await;
    }
    {
        let attempts = state.login_attempts.lock().await;
        assert!(alice_on_victim.is_locked(&attempts, now));
        assert!(!super::LoginThrottleKeys::new(bob, "victim").is_locked(&attempts, now));
        assert!(!super::LoginThrottleKeys::new(alice, "other").is_locked(&attempts, now));
    }

    // Below the username ceiling an address keeps its ordinary allowance.
    let attacker = |host: u32| {
        let address = IpAddr::V4(Ipv4Addr::from(u32::from(Ipv4Addr::new(10, 0, 0, 0)) + host));
        super::LoginThrottleKeys::new(address, "target")
    };
    super::record_login_failures(&state, attacker(1).all()).await;
    {
        let attempts = state.login_attempts.lock().await;
        assert!(!attacker(1).is_locked(&attempts, now));
    }
    for host in 2..=super::LOGIN_ACCOUNT_MAX_FAILURES {
        super::record_login_failures(&state, attacker(host).all()).await;
    }

    // At the ceiling, every address that has guessed is refused after a single
    // failure, far short of the pair lock.
    {
        let attempts = state.login_attempts.lock().await;
        for host in 1..=super::LOGIN_ACCOUNT_MAX_FAILURES {
            let keys = attacker(host);
            assert_eq!(attempts[&keys.account].failures, 1);
            assert!(
                keys.is_locked(&attempts, now),
                "address {host} may guess again"
            );
        }
        // The window passing gives an address back one guess, not five.
        assert!(!attacker(1).is_locked(&attempts, now + super::LOGIN_LOCKOUT_SECONDS));
    }

    // An address that has not failed against the name is still let in, and
    // its own first wrong guess puts it under the same one-guess rule.
    let owner_device = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 44));
    let owner_keys = super::LoginThrottleKeys::new(owner_device, "target");
    {
        let attempts = state.login_attempts.lock().await;
        assert!(!owner_keys.is_locked(&attempts, now));
    }
    let wrong = super::authenticate_and_open_session(
        &state,
        SocketAddr::new(owner_device, 40_000),
        &super::HeaderMap::new(),
        super::LoginRequest {
            username: "target".to_string(),
            password: super::mint_identity_id(),
        },
    )
    .await
    .expect_err("there is no such account");
    assert_eq!(wrong.status, super::StatusCode::UNAUTHORIZED);

    // The refusal is what the sign-in handler answers with, before it does
    // any password work.
    let refused = super::authenticate_and_open_session(
        &state,
        SocketAddr::new(owner_device, 40_001),
        &super::HeaderMap::new(),
        super::LoginRequest {
            username: "target".to_string(),
            password: super::mint_identity_id(),
        },
    )
    .await
    .expect_err("an address that just failed waits out the window");
    assert_eq!(refused.status, super::StatusCode::TOO_MANY_REQUESTS);
}

/// A full throttle map makes room for a new attempt instead of refusing it:
/// stale entries go first, then the weakest and oldest, and an entry that is
/// holding a lock outlasts them.
#[cfg(unix)]
#[tokio::test]
async fn a_full_login_throttle_map_evicts_stale_then_oldest_entries() {
    use std::net::{IpAddr, Ipv4Addr};

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let now = super::unix_now_seconds();
    let entry = |failures, age| super::LoginThrottle {
        failures,
        last_failure: now - age,
        run: 0,
    };
    {
        let mut attempts = state.login_attempts.lock().await;
        attempts.insert(
            "stale".to_string(),
            entry(super::LOGIN_IP_MAX_FAILURES, super::LOGIN_LOCKOUT_SECONDS),
        );
        attempts.insert(
            "locked".to_string(),
            entry(
                super::LOGIN_IP_MAX_FAILURES,
                super::LOGIN_LOCKOUT_SECONDS - 5,
            ),
        );
        // Live address counters are never evicted, so the weak entries are
        // username counters.
        attempts.insert(
            "user:oldest".to_string(),
            entry(1, super::LOGIN_LOCKOUT_SECONDS - 10),
        );
        for index in attempts.len()..super::LOGIN_THROTTLE_MAX_ENTRIES {
            attempts.insert(format!("user:filler-{index}"), entry(1, 1));
        }
    }

    let newcomer = super::LoginThrottleKeys::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)), "new");
    super::record_login_failures(&state, newcomer.all()).await;

    let attempts = state.login_attempts.lock().await;
    assert_eq!(attempts.len(), super::LOGIN_THROTTLE_MAX_ENTRIES);
    for key in newcomer.all() {
        assert_eq!(attempts.get(key).map(|throttle| throttle.failures), Some(1));
    }
    assert!(!attempts.contains_key("stale"));
    assert!(!attempts.contains_key("user:oldest"));
    assert!(attempts.contains_key("locked"));
}

/// Entries holding locks are never evicted. A map full of them grows past the
/// eviction cap rather than refusing a newcomer, and only at the hard ceiling
/// is a newcomer refused, with every lock left in place.
#[cfg(unix)]
#[tokio::test]
async fn a_login_throttle_map_full_of_locks_grows_to_a_ceiling_then_refuses() {
    use std::net::{IpAddr, Ipv4Addr};

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let now = super::unix_now_seconds();
    let fill_with_locks = |attempts: &mut std::collections::HashMap<_, _>, size| {
        attempts.clear();
        for index in 0..size {
            attempts.insert(
                format!("ip:198.18.{}.{}", index / 256, index % 256),
                super::LoginThrottle {
                    failures: super::LOGIN_IP_MAX_FAILURES,
                    last_failure: now,
                    run: 0,
                },
            );
        }
    };
    let newcomer =
        |host| super::LoginThrottleKeys::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, host)), "new");

    fill_with_locks(
        &mut *state.login_attempts.lock().await,
        super::LOGIN_THROTTLE_MAX_ENTRIES,
    );
    assert!(super::record_login_failures(&state, newcomer(1).all()).await);
    assert_eq!(
        state.login_attempts.lock().await.len(),
        super::LOGIN_THROTTLE_MAX_ENTRIES + 3
    );

    fill_with_locks(
        &mut *state.login_attempts.lock().await,
        super::LOGIN_THROTTLE_LOCKED_MAX_ENTRIES,
    );
    assert!(!super::record_login_failures(&state, newcomer(2).all()).await);
    let attempts = state.login_attempts.lock().await;
    assert_eq!(attempts.len(), super::LOGIN_THROTTLE_LOCKED_MAX_ENTRIES);
    assert!(!attempts.contains_key(&newcomer(2).account));
    assert!(attempts.contains_key("ip:198.18.0.0"));
}

/// Under a map full of locks, the only evictable entries would be /64
/// counters below their limit. Two public networks alternating fresh
/// addresses against an attacked name must not evict each other's counters
/// and reset their budgets.
#[cfg(unix)]
#[tokio::test]
async fn public_ipv6_networks_cannot_evict_each_others_budget_under_a_full_map() {
    use std::net::{IpAddr, Ipv6Addr};

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let now = super::unix_now_seconds();
    {
        let mut attempts = state.login_attempts.lock().await;
        for index in 0..super::LOGIN_THROTTLE_MAX_ENTRIES {
            attempts.insert(
                format!("ip:198.18.{}.{}", index / 256, index % 256),
                super::LoginThrottle {
                    failures: super::LOGIN_IP_MAX_FAILURES,
                    last_failure: now,
                    run: 0,
                },
            );
        }
        attempts.insert(
            super::login_throttle_key("target"),
            super::LoginThrottle {
                failures: super::LOGIN_ACCOUNT_MAX_FAILURES,
                last_failure: now,
                run: 0,
            },
        );
    }

    let networks = [0x2001_0db8_0000_0001_u64, 0x2001_0db8_0000_0002];
    let mut admitted = [0_u32; 2];
    for host in 1..=u64::from(super::LOGIN_IP_MAX_FAILURES) * 2 {
        for (network, admitted) in networks.iter().zip(&mut admitted) {
            let address = Ipv6Addr::from((u128::from(*network) << 64) | u128::from(host));
            let keys = super::LoginThrottleKeys::new(IpAddr::V6(address), "target");
            if keys.is_locked(&*state.login_attempts.lock().await, now) {
                continue;
            }
            assert!(super::record_login_failures(&state, keys.all()).await);
            *admitted += 1;
        }
    }

    assert_eq!(admitted, [super::LOGIN_IP_MAX_FAILURES; 2]);
}

/// The same holds for IPv4 and other single-address counters: two addresses
/// taking turns under a full map must not evict each other's counters and
/// guess without limit.
#[cfg(unix)]
#[tokio::test]
async fn ipv4_addresses_cannot_evict_each_others_budget_under_a_full_map() {
    use std::net::{IpAddr, Ipv4Addr};

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let now = super::unix_now_seconds();
    {
        let mut attempts = state.login_attempts.lock().await;
        for index in 0..super::LOGIN_THROTTLE_MAX_ENTRIES {
            attempts.insert(
                format!("ip:198.18.{}.{}", index / 256, index % 256),
                super::LoginThrottle {
                    failures: super::LOGIN_IP_MAX_FAILURES,
                    last_failure: now,
                    run: 0,
                },
            );
        }
    }

    let guessers = [
        (IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)), "alice"),
        (IpAddr::V4(Ipv4Addr::new(203, 0, 113, 2)), "bob"),
    ];
    let mut admitted = [0_u32; 2];
    for _ in 0..super::LOGIN_IP_MAX_FAILURES * 4 {
        for ((address, name), admitted) in guessers.iter().zip(&mut admitted) {
            let keys = super::LoginThrottleKeys::new(*address, name);
            if keys.is_locked(&*state.login_attempts.lock().await, now) {
                continue;
            }
            assert!(super::record_login_failures(&state, keys.all()).await);
            *admitted += 1;
        }
    }

    assert!(
        admitted
            .iter()
            .all(|count| *count <= super::LOGIN_IP_MAX_FAILURES),
        "admitted {admitted:?}"
    );
}

#[test]
fn nonpositive_prefix_durations_do_not_discard_reported_book_positions() {
    for duration in [None, Some(0.0), Some(-1.0)] {
        let book = book_with_tracks(
            None,
            vec![
                track_with_duration("t1", 0, duration),
                track_with_duration("t2", 1, Some(3600.0)),
            ],
        );
        assert_eq!(
            super::validated_book_position_seconds(&book, &book.tracks[1], 30.0, Some(7230.0)),
            7230.0
        );
    }
    let book = book_with_tracks(
        None,
        vec![
            track_with_duration("t1", 0, Some(3600.0)),
            track_with_duration("t2", 1, Some(3600.0)),
        ],
    );
    assert_eq!(
        super::validated_book_position_seconds(&book, &book.tracks[1], 30.0, Some(99999.0)),
        3630.0
    );
}

#[cfg(unix)]
#[tokio::test]
async fn job_list_filters_by_kind_and_preserves_unfiltered_listing() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let sync_id = super::create_job(&state, "sync-generate").await;
    super::create_job(&state, "library-scan").await;
    for (kind, expected) in [(None, 2), (Some("sync-generate"), 1), (Some("unknown"), 0)] {
        let list = super::list_jobs(
            super::State(state.clone()),
            super::AdminUser(admin_user()),
            super::Query(super::ListJobsQuery {
                kind: kind.map(str::to_owned),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(list.len(), expected);
        if kind == Some("sync-generate") {
            assert_eq!(list[0].id, sync_id);
        }
    }
}

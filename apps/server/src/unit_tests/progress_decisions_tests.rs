use super::*;

// ---------------------------------------------------------------------------
// The progress decision rules, without any storage
// ---------------------------------------------------------------------------

#[test]
fn playback_snapshots_follow_catalogue_edits() {
    let mut library = LibraryState::default();
    let book = decision_book();
    let id = book.id.clone();
    library.books.push(book);
    library.rebuild_book_indices();
    let before = library.playback_book(&id).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &before,
        &library.playback_book(&id).unwrap()
    ));
    library.book_mut(&id).unwrap().title = "Updated".into();
    let after = library.playback_book(&id).unwrap();
    assert_eq!(after.title, "Updated");
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
}

pub(super) fn decision_book() -> super::Book {
    book_with_tracks(
        Some(1200.0),
        vec![
            track_with_duration("t1", 0, Some(600.0)),
            track_with_duration("t2", 1, Some(600.0)),
        ],
    )
}

pub(super) fn decision_update(position_seconds: f64) -> super::ProgressUpdate {
    super::ProgressUpdate {
        track_id: "t1".to_string(),
        position_seconds,
        book_position_seconds: Some(position_seconds),
        duration_seconds: Some(600.0),
        updated_at_ms: None,
        intentional_regression: false,
        intentional_seek: false,
        tz_offset_minutes: None,
        speed: None,
        client: None,
    }
}

#[test]
fn reading_log_metadata_is_parsed_and_sanitized() {
    let update: super::ProgressUpdate = serde_json::from_value(serde_json::json!({
        "trackId": "t1",
        "positionSeconds": 12.0,
        "speed": 1.5,
        "client": "ios"
    }))
    .unwrap();
    assert_eq!(super::sanitized_playback_speed(update.speed), Some(1.5));
    assert_eq!(
        super::sanitized_client_name(update.client.as_deref()),
        Some("ios".to_string())
    );
    assert_eq!(super::sanitized_playback_speed(Some(f64::INFINITY)), None);
    assert_eq!(super::sanitized_client_name(Some("\nnot-a-client")), None);
}

// The wire name is the contract: serde ignores an unknown key, so a renamed
// field would silently record completions on the UTC day.
#[test]
fn playback_completion_timezone_is_parsed() {
    let update: super::CompletionUpdate = serde_json::from_value(serde_json::json!({
        "finished": true,
        "tzOffsetMinutes": -240
    }))
    .unwrap();
    assert_eq!(
        super::sanitized_tz_offset_minutes(update.tz_offset_minutes),
        -240
    );
}

pub(super) fn stored_at(book_position_seconds: f64, age_ms: u64) -> super::Progress {
    super::Progress {
        recording: None,
        book_id: "book".to_string(),
        track_id: "t1".to_string(),
        position_seconds: book_position_seconds,
        book_position_seconds,
        duration_seconds: Some(600.0),
        updated_at: super::unix_now_millis().saturating_sub(age_ms).to_string(),
        finished_override: None,
        finished_marked_at: None,
    }
}

/// The position a decision would store, or `None` when it keeps what is there.
pub(super) fn decided_position(
    previous: Option<&super::Progress>,
    update: &super::ProgressUpdate,
) -> Option<f64> {
    let book = decision_book();
    match super::decide_progress_write(
        &book,
        &book.tracks[0],
        previous,
        update,
        super::unix_now_millis(),
    ) {
        super::ProgressDecision::Keep => None,
        super::ProgressDecision::Store { saved, .. } => Some(saved.book_position_seconds),
    }
}

#[test]
fn a_first_position_is_always_stored() {
    assert_eq!(decided_position(None, &decision_update(42.0)), Some(42.0));
}

#[test]
fn moving_forward_is_stored() {
    let previous = stored_at(100.0, 5_000);
    assert_eq!(
        decided_position(Some(&previous), &decision_update(160.0)),
        Some(160.0)
    );
}

#[test]
fn an_unknown_track_duration_cannot_hide_a_rewind_on_the_next_track() {
    let mut book = decision_book();
    book.tracks[0].duration_seconds = None;
    let track = &book.tracks[1];
    let mut previous = stored_at(600.0, 0);
    previous.track_id = track.id.clone();
    previous.position_seconds = 80.0;
    for (offset, should_acknowledge) in [(78.0, true), (76.0, false)] {
        let mut update = decision_update(offset);
        update.track_id = track.id.clone();
        update.book_position_seconds = Some(600.0);
        match super::decide_progress_write(
            &book,
            track,
            Some(&previous),
            &update,
            super::unix_now_millis(),
        ) {
            super::ProgressDecision::Store { saved, .. } => {
                assert!(should_acknowledge);
                assert_eq!(saved.position_seconds, 80.0);
                assert_eq!(saved.book_position_seconds, 600.0);
                previous = saved;
            }
            super::ProgressDecision::Keep => assert!(!should_acknowledge),
        }
    }
}

#[test]
fn a_replayed_checkpoint_is_refused() {
    let book = decision_book();
    let now = 1_750_000_000_000_u64;
    let mut previous = stored_at(300.0, 0);
    previous.updated_at = (now - 1_000).to_string();

    // Both a forward move and a deliberate seek would be accepted if fresh,
    // so only the stale-timestamp guard can refuse these replays.
    let mut stale_forward = decision_update(400.0);
    stale_forward.updated_at_ms = Some(now - 3_600_000);
    assert!(matches!(
        super::decide_progress_write(&book, &book.tracks[0], Some(&previous), &stale_forward, now),
        super::ProgressDecision::Keep
    ));

    let mut stale_seek = decision_update(100.0);
    stale_seek.intentional_seek = true;
    stale_seek.updated_at_ms = Some(now - 3_600_000);
    assert!(matches!(
        super::decide_progress_write(&book, &book.tracks[0], Some(&previous), &stale_seek, now),
        super::ProgressDecision::Keep
    ));
}

#[test]
fn a_backwards_jump_nobody_asked_for_is_refused() {
    let previous = stored_at(300.0, 5_000);
    assert_eq!(
        decided_position(Some(&previous), &decision_update(10.0)),
        None
    );
}

#[test]
fn a_deliberate_seek_backwards_is_honoured() {
    let previous = stored_at(300.0, 5_000);
    let mut update = decision_update(10.0);
    update.intentional_seek = true;
    assert_eq!(decided_position(Some(&previous), &update), Some(10.0));
}

#[test]
fn a_client_that_failed_to_restore_does_not_reset_the_book() {
    let previous = stored_at(300.0, 5_000);
    assert_eq!(
        decided_position(Some(&previous), &decision_update(0.0)),
        None
    );
}

/// `intentionalSeek` and `intentionalRegression` are not interchangeable. A
/// seek may move backwards, but only an explicit restart may drop a book that
/// is hours in back to near zero -- which is exactly what a client that failed
/// to restore its position looks like.
#[test]
fn a_seek_alone_cannot_reset_a_book_that_is_hours_in() {
    let previous = stored_at(500.0, 5_000);
    let mut seek_only = decision_update(1.0);
    seek_only.intentional_seek = true;
    assert_eq!(decided_position(Some(&previous), &seek_only), None);

    let mut restart = decision_update(1.0);
    restart.intentional_regression = true;
    assert_eq!(decided_position(Some(&previous), &restart), Some(1.0));
}

#[test]
fn a_large_drop_asks_for_the_previous_position_to_be_kept() {
    let previous = stored_at(500.0, 5_000);
    let mut update = decision_update(1.0);
    update.intentional_regression = true;
    let book = decision_book();
    let decision = super::decide_progress_write(
        &book,
        &book.tracks[0],
        Some(&previous),
        &update,
        super::unix_now_millis(),
    );
    match decision {
        super::ProgressDecision::Store {
            backup_previous, ..
        } => assert!(
            backup_previous,
            "a large deliberate drop should back the old position up first"
        ),
        super::ProgressDecision::Keep => panic!("an explicit restart should be stored"),
    }
}

#[test]
fn a_future_skewed_clock_does_not_lock_out_a_healthy_device() {
    let book = decision_book();
    let now = super::unix_now_millis();
    // The skewed device writes first, a year ahead.
    let previous = stored_at(100.0, 0);
    let mut update = decision_update(200.0);
    update.updated_at_ms = Some(now.saturating_add(31_536_000_000));
    let saved =
        match super::decide_progress_write(&book, &book.tracks[0], Some(&previous), &update, now) {
            super::ProgressDecision::Store { saved, .. } => saved,
            super::ProgressDecision::Keep => panic!("skewed forward write should be stored"),
        };
    assert_eq!(saved.book_position_seconds, 200.0);
    let saved_at: u64 = saved.updated_at.parse().unwrap();
    assert!(
        saved_at <= now.saturating_add(60_000),
        "future client timestamp must be clamped near server time, got {saved_at} vs {now}"
    );

    // A correctly-clocked device must still be able to move forward against the stored progress.
    let mut healthy = decision_update(250.0);
    healthy.updated_at_ms = Some(now.saturating_add(1_000));
    assert_eq!(decided_position(Some(&saved), &healthy), Some(250.0));
}

/// A handler that rejects a request after editing the account list used to
/// leave the in-memory copy changed and the stored copy untouched, and the two
/// disagreed until the next restart. `mutate` works on a draft and adopts it
/// only once the change succeeds and the write commits.
#[tokio::test]
async fn a_rejected_account_change_touches_neither_the_cache_nor_the_database() {
    let root = tempfile::tempdir().unwrap();
    let database = super::Database::open(&root.path().join("operalibre.db")).unwrap();
    let store = super::UserStore::new(
        database.clone(),
        super::StoreShape::Users,
        super::UsersStore::default(),
    );

    store
        .mutate(|users| {
            users.users = vec![stored_user("owner", true, true)];
            Ok(())
        })
        .await
        .unwrap();

    let rejected = store
        .mutate(|users| {
            // Edit first, then refuse -- the order that used to leave a mess.
            users.users.push(stored_user("intruder", true, true));
            Err::<(), _>(super::ApiError::conflict("nope"))
        })
        .await;
    assert!(rejected.is_err());

    assert_eq!(
        store.read().await.users.len(),
        1,
        "a rejected change was left in the cache"
    );
    let stored = database
        .call(|connection| {
            super::read_users_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    assert_eq!(
        stored.users.len(),
        1,
        "a rejected change reached the database"
    );
}

#[tokio::test]
async fn a_chosen_picture_is_stored_with_the_account() {
    let root = tempfile::tempdir().unwrap();
    let database = super::Database::open(&root.path().join("operalibre.db")).unwrap();
    let store = super::UserStore::new(
        database.clone(),
        super::StoreShape::Users,
        super::UsersStore::default(),
    );

    store
        .mutate(|users| {
            let mut reader = stored_user("reader", false, false);
            reader.avatar = Some("owl".to_string());
            users.users = vec![stored_user("owner", true, true), reader];
            Ok(())
        })
        .await
        .unwrap();

    let stored = database
        .call(|connection| {
            super::read_users_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    let avatars: Vec<_> = stored
        .users
        .iter()
        .map(|user| (user.id.as_str(), user.avatar.as_deref()))
        .collect();
    assert!(avatars.contains(&("reader", Some("owl"))), "{avatars:?}");
    assert!(avatars.contains(&("owner", None)), "{avatars:?}");

    // Going back to the initial has to reach the database too.
    store
        .mutate(|users| {
            users.users[1].avatar = None;
            Ok(())
        })
        .await
        .unwrap();
    let stored = database
        .call(|connection| {
            super::read_users_rows(connection)
                .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))
        })
        .await
        .unwrap();
    assert!(stored.users.iter().all(|user| user.avatar.is_none()));
}

fn checkpoint_at(
    position: f64,
    recorded_at: u64,
    sent_at: u64,
    base_updated_at: Option<&str>,
) -> super::ProgressCheckpoint {
    let mut update = decision_update(position);
    update.updated_at_ms = Some(recorded_at);
    super::ProgressCheckpoint {
        seen_finished_mark: None,
        recording: None,
        update,
        sent_at_ms: Some(sent_at),
        base_updated_at: base_updated_at.map(str::to_string),
    }
}

#[test]
fn a_delayed_automatic_checkpoint_cannot_undo_another_devices_rewind() {
    let book = abs_decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(3_500.0, 0);
    previous.updated_at = (now - 60_000).to_string();
    let automatic = checkpoint_at(
        3_600.0,
        now - 1_000,
        now - 1_000,
        Some(&previous.updated_at),
    );
    let mut rewind = checkpoint_at(1_800.0, now, now, Some(&previous.updated_at));
    rewind.update.intentional_seek = true;
    let rewound = match super::decide_progress_checkpoint(
        &book,
        &book.tracks[0],
        Some(&previous),
        &rewind,
        now,
    ) {
        super::ProgressDecision::Store { saved, .. } => saved,
        super::ProgressDecision::Keep => {
            panic!("a rewind based on the current revision was refused")
        }
    };
    assert_eq!(rewound.book_position_seconds, 1_800.0);
    assert_eq!(
        super::server_domain_timestamp_ms(
            automatic.update.updated_at_ms,
            automatic.sent_at_ms,
            now + 5_000,
        ),
        Some(now + 5_000),
        "network delay makes the old automatic position look newer by timestamp alone"
    );
    assert!(matches!(
        super::decide_progress_checkpoint(
            &book,
            &book.tracks[0],
            Some(&rewound),
            &automatic,
            now + 5_000,
        ),
        super::ProgressDecision::Keep
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn the_progress_route_persists_a_rewind_over_a_delayed_automatic_save() {
    use tower::ServiceExt;

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let book = abs_decision_book();
    state.library.write().await.books.push(book.clone());
    let auth = admin_user();
    let app = super::Router::new()
        .route(
            "/books/{book_id}/progress",
            super::put(super::update_progress).get(super::get_progress),
        )
        .layer(super::Extension(auth.clone()))
        .with_state(state.clone());
    let now = super::unix_now_millis();
    let mut base = "removed-server-revision".to_string();
    let mut rewind_revision = String::new();
    for (position, intentional_seek, accepted) in [
        (3_500.0, false, true),
        (1_800.0, true, true),
        (3_600.0, false, false),
        // Equal positions still reject an obsolete base revision.
        (1_800.0, false, false),
    ] {
        let payload = serde_json::json!({
            "trackId": book.tracks[0].id,
            "positionSeconds": position,
            "updatedAtMs": now - 600_000,
            "sentAtMs": now - 600_000,
            "baseUpdatedAt": base,
            "intentionalSeek": intentional_seek
        });
        let response = app
            .clone()
            .oneshot(
                super::Request::builder()
                    .method(super::Method::PUT)
                    .uri(format!("/books/{}/progress", book.id))
                    .header(super::CONTENT_TYPE, "application/json")
                    .body(super::Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), super::StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["accepted"], accepted);
        let saved: super::Progress = serde_json::from_value(value).unwrap();
        if position == 3_500.0 {
            // A retained client revision can initialize a missing server row.
            assert_eq!(saved.book_position_seconds, position);
            base = saved.updated_at;
        } else if intentional_seek {
            assert_eq!(saved.book_position_seconds, 1_800.0);
            rewind_revision = saved.updated_at;
        } else {
            assert_eq!(saved.book_position_seconds, 1_800.0);
            assert_eq!(saved.updated_at, rewind_revision);
        }
    }
    let persisted = state
        .progress
        .get(&auth.id, &book.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.book_position_seconds, 1_800.0);
    assert_eq!(persisted.updated_at, rewind_revision);
    let fetched = app
        .oneshot(
            super::Request::builder()
                .uri(format!("/books/{}/progress", book.id))
                .body(super::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fetched.status(), super::StatusCode::OK);
    let body = axum::body::to_bytes(fetched.into_body(), usize::MAX)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["bookPositionSeconds"], 1_800.0);
    assert!(value.get("accepted").is_none(), "GET has no write outcome");
}

#[test]
fn a_same_revision_checkpoint_accepts_clock_skew_and_offline_progress() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(100.0, 0);
    previous.updated_at = (now - 7_200_000).to_string();
    // Both devices were offline for an hour after recording the checkpoint.
    // Their clocks differ from the server in opposite directions.
    for sent_at in [now - 600_000, now + 600_000] {
        let checkpoint = checkpoint_at(
            160.0,
            sent_at - 3_600_000,
            sent_at,
            Some(&previous.updated_at),
        );
        match super::decide_progress_checkpoint(
            &book,
            &book.tracks[0],
            Some(&previous),
            &checkpoint,
            now,
        ) {
            super::ProgressDecision::Store { saved, .. } => {
                assert_eq!(saved.book_position_seconds, 160.0);
                assert_eq!(saved.updated_at, now.to_string());
            }
            super::ProgressDecision::Keep => {
                panic!("unchanged server progress blocked an offline save")
            }
        }
    }
}

#[test]
fn native_recovery_after_an_old_replay_uses_its_revision_not_its_age() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(100.0, 0);
    previous.updated_at = (now - 7_200_000).to_string();
    let replay = checkpoint_at(160.0, now - 5_400_000, now, Some(&previous.updated_at));
    let replayed = match super::decide_progress_checkpoint(
        &book,
        &book.tracks[0],
        Some(&previous),
        &replay,
        now,
    ) {
        super::ProgressDecision::Store { saved, .. } => saved,
        super::ProgressDecision::Keep => panic!("the older local replay should be accepted"),
    };
    for recorded_age in [200_000, 400_000, 3_600_000] {
        for cross_track in [false, true] {
            let mut native =
                checkpoint_at(240.0, now - recorded_age, now, Some(&replayed.updated_at));
            let track = &book.tracks[usize::from(cross_track)];
            native.update.track_id = track.id.clone();
            native.update.book_position_seconds = Some(if cross_track { 840.0 } else { 240.0 });
            match super::decide_progress_checkpoint(&book, track, Some(&replayed), &native, now + 1)
            {
                super::ProgressDecision::Store { saved, .. } => {
                    assert_eq!(saved.track_id, track.id);
                    assert_eq!(saved.position_seconds, 240.0);
                    assert_eq!(saved.updated_at, (now + 1).to_string());
                }
                super::ProgressDecision::Keep => {
                    panic!("a current revision must recover older native listening")
                }
            }
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_progress_route_recovers_old_native_listening_after_a_library_replay() {
    use tower::ServiceExt;

    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let book = decision_book();
    state.library.write().await.books.push(book.clone());
    let auth = admin_user();
    let app = super::Router::new()
        .route(
            "/books/{book_id}/progress",
            super::put(super::update_progress),
        )
        .layer(super::Extension(auth.clone()))
        .with_state(state.clone());
    let now = super::unix_now_millis();
    let mut previous = stored_at(100.0, 0);
    previous.updated_at = (now - 7_200_000).to_string();
    state
        .progress
        .set(&auth.id, &book.id, previous.clone())
        .await
        .unwrap();
    let mut base = previous.updated_at;
    for (track_index, position, book_position, recorded_age) in [
        (0, 160.0, 160.0, 5_400_000),
        (0, 240.0, 240.0, 3_600_000),
        (1, 240.0, 840.0, 3_000_000),
    ] {
        let payload = serde_json::json!({
            "trackId": book.tracks[track_index].id,
            "positionSeconds": position,
            "bookPositionSeconds": book_position,
            "updatedAtMs": now - recorded_age,
            "sentAtMs": now,
            "baseUpdatedAt": base
        });
        let response = app
            .clone()
            .oneshot(
                super::Request::builder()
                    .method(super::Method::PUT)
                    .uri(format!("/books/{}/progress", book.id))
                    .header(super::CONTENT_TYPE, "application/json")
                    .body(super::Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), super::StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["accepted"], true);
        assert_eq!(value["bookPositionSeconds"], book_position);
        base = value["updatedAt"].as_str().unwrap().to_string();
    }
    let persisted = state
        .progress
        .get(&auth.id, &book.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.track_id, book.tracks[1].id);
    assert_eq!(persisted.book_position_seconds, 840.0);
    assert_eq!(persisted.updated_at, base);
}

#[test]
fn a_current_revision_keeps_automatic_regression_and_reset_guards() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(500.0, 0);
    previous.updated_at = now.to_string();
    for (position, intentional_seek) in [(400.0, false), (0.0, false), (0.0, true)] {
        let mut checkpoint =
            checkpoint_at(position, now - 3_600_000, now, Some(&previous.updated_at));
        checkpoint.update.intentional_seek = intentional_seek;
        assert!(matches!(
            super::decide_progress_checkpoint(
                &book,
                &book.tracks[0],
                Some(&previous),
                &checkpoint,
                now
            ),
            super::ProgressDecision::Keep
        ));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn lost_confirmation_recovery_is_durable_and_cannot_cross_a_foreign_write() {
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let book = decision_book();
    state.library.write().await.books.push(book.clone());
    let auth = admin_user();
    let app = super::Router::new()
        .route(
            "/books/{book_id}/progress",
            super::put(super::update_progress),
        )
        .layer(super::Extension(auth.clone()))
        .with_state(state.clone());
    let now = super::unix_now_millis();
    let mut initial = stored_at(100.0, 0);
    initial.updated_at = (now - 7_200_000).to_string();
    state
        .progress
        .set(&auth.id, &book.id, initial.clone())
        .await
        .unwrap();
    let base = initial.updated_at;
    let mut revision = base.clone();
    let own_id = "11111111111111111111111111111111";
    let foreign_id = "22222222222222222222222222222222";
    for (index, (track, position, sequence, id, seek, accepted)) in [
        (0, 160.0, 1, Some(own_id), false, true),
        (0, 160.0, 1, Some(own_id), false, true),
        (1, 240.0, 2, Some(own_id), false, true),
        (1, 300.0, 1, Some(own_id), false, false),
        (0, 160.0, 1, Some(foreign_id), true, true),
        (1, 300.0, 3, Some(own_id), false, false),
        (0, 240.0, 0, None, false, true),
        (1, 300.0, 4, Some(own_id), false, false),
    ]
    .into_iter()
    .enumerate()
    {
        let payload = serde_json::json!({
            "trackId": book.tracks[track].id,
            "positionSeconds": position,
            "updatedAtMs": now - 3_600_000,
            "sentAtMs": now,
            "baseUpdatedAt": if seek || id.is_none() { &revision } else { &base },
            "intentionalSeek": seek,
            "intentionalRegression": seek,
            "recording": id.map(|id| serde_json::json!({"id": id, "sequence": sequence}))
        });
        let response = app
            .clone()
            .oneshot(
                super::Request::builder()
                    .method(super::Method::PUT)
                    .uri(format!("/books/{}/progress", book.id))
                    .header(super::CONTENT_TYPE, "application/json")
                    .body(super::Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), super::StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["accepted"], accepted, "step {index}: {value}");
        if index == 1 || !accepted {
            assert_eq!(
                value["updatedAt"], revision,
                "retry or rejection must not advance the revision"
            );
        }
        revision = value["updatedAt"].as_str().unwrap().to_string();
        if index == 0 {
            // Reopen the database after discarding the first confirmation.
            let reopened = super::ProgressStore::new(
                super::Database::open(&root.path().join("data/operalibre.db")).unwrap(),
            );
            let stored = reopened.get(&auth.id, &book.id).await.unwrap().unwrap();
            assert_eq!(stored.recording.unwrap().id, own_id);
        }
        if index == 2 {
            assert_eq!(value["bookPositionSeconds"], 840.0);
        }
        if index == 5 {
            assert_eq!(value["bookPositionSeconds"], 160.0);
        }
        if index == 7 {
            assert_eq!(value["bookPositionSeconds"], 240.0);
        }
    }
}

#[tokio::test]
async fn progress_summaries_omit_the_recording_but_keep_position_and_completion() {
    let root = tempfile::tempdir().unwrap();
    let database = Database::open(&root.path().join("operalibre.db")).unwrap();
    let store = ProgressStore::new(database);
    let mut saved = stored_at(45.0, 0);
    saved.finished_override = Some(false);
    saved.recording = Some(
        serde_json::from_value(serde_json::json!({"id": "a".repeat(32), "sequence": 5})).unwrap(),
    );
    store.set("reader", "book", saved.clone()).await.unwrap();

    let own = store.summaries_for_user("reader").await.unwrap();
    let readers = HashSet::from(["reader".to_owned(), "other".to_owned(), "idle".to_owned()]);
    store
        .set("other", "book", stored_at(90.0, 0))
        .await
        .unwrap();
    store
        .set("other", "elsewhere", saved.clone())
        .await
        .unwrap();
    let (shared, lookups) = store.summaries_for_users(&readers, None).await.unwrap();
    assert_eq!(lookups.len(), 3);
    for lookup in lookups {
        assert_eq!(lookup.has_rows, lookup.user_id.as_ref() != "idle");
    }
    let (single, _) = store
        .summaries_for_users(&readers, Some("book"))
        .await
        .unwrap();
    assert_eq!(shared.len(), 3);
    assert_eq!(single.len(), 2);
    let other = progress_key("other", "book");
    for row in [&shared[&other], &single[&other]] {
        assert_eq!(row.book_id, "book");
        assert_eq!(row.book_position_seconds, 90.0);
    }
    assert_eq!(
        shared[&progress_key("other", "elsewhere")].book_id,
        "elsewhere"
    );
    let full = store.get("reader", "book").await.unwrap().unwrap();
    assert_eq!(full.recording, saved.recording);

    saved.recording = None;
    let key = progress_key("reader", "book");
    for row in [&own["book"], &shared[&key], &single[&key]] {
        assert_eq!(
            serde_json::to_value(row).unwrap(),
            serde_json::to_value(&saved).unwrap()
        );
    }
}

#[test]
fn progress_recording_schema_upgrade_preserves_existing_positions() {
    for half_applied in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("operalibre.db");
        {
            let connection = super::db::open(&path).unwrap();
            connection
                .execute_batch(
                    "INSERT INTO progress
                (user_id, book_id, track_id, position_seconds, book_position_seconds, updated_at)
                VALUES ('reader', 'book', 'track', 1800, 1800, '1790769600000');
                UPDATE schema_version SET version = 3;",
                )
                .unwrap();
            if !half_applied {
                connection
                    .execute_batch("ALTER TABLE progress DROP COLUMN recording;")
                    .unwrap();
            }
        }
        for _ in 0..2 {
            let connection = super::db::open(&path).unwrap();
            let progress = connection
                .query_row("SELECT * FROM progress", [], |row| {
                    super::progress_from_row(row, "book".to_string())
                })
                .unwrap();
            assert_eq!(progress.book_position_seconds, 1800.0);
            assert_eq!(progress.updated_at, "1790769600000");
            assert_eq!(progress.recording, None);
        }
    }
}

#[test]
fn recording_continuations_keep_position_guards_and_order_intentional_seeks() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(500.0, 0);
    previous.updated_at = now.to_string();
    let recording = Box::new(super::ProgressRecording {
        id: "11111111111111111111111111111111".to_string(),
        sequence: 2,
        edit_id: None,
        parent_edit_id: None,
        deliberate: false,
        branch_id: None,
        fork_base: None,
        prior_branches: Default::default(),
    });
    previous.recording = Some(recording.clone());
    for position in [0.0, 400.0] {
        let mut checkpoint = checkpoint_at(position, now - 3_600_000, now, Some("old-base"));
        checkpoint.recording = Some(Box::new(super::ProgressRecording {
            sequence: 3,
            ..(*recording).clone()
        }));
        assert!(matches!(
            super::decide_progress_checkpoint(
                &book,
                &book.tracks[0],
                Some(&previous),
                &checkpoint,
                now
            ),
            super::ProgressDecision::Keep
        ));
    }
    let mut seek = checkpoint_at(160.0, now - 3_600_000, now, Some("old-base"));
    seek.recording = Some(Box::new(super::ProgressRecording {
        sequence: 3,
        ..(*recording).clone()
    }));
    seek.update.intentional_seek = true;
    seek.update.intentional_regression = true;
    let rewound = match super::decide_progress_checkpoint(
        &book,
        &book.tracks[0],
        Some(&previous),
        &seek,
        now,
    ) {
        super::ProgressDecision::Store { saved, .. } => saved,
        super::ProgressDecision::Keep => {
            panic!("an ordered local seek must survive its earlier lost acknowledgment")
        }
    };
    let mut stale = checkpoint_at(550.0, now, now, Some(&rewound.updated_at));
    stale.recording = Some(recording);
    assert!(matches!(
        super::decide_progress_checkpoint(&book, &book.tracks[0], Some(&rewound), &stale, now),
        super::ProgressDecision::Keep
    ));
}

#[test]
fn a_checkpoint_based_on_an_older_revision_cannot_replace_remote_progress() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(300.0, 0);
    previous.updated_at = (now - 1_000).to_string();
    for position in [160.0, 360.0] {
        let mut checkpoint = checkpoint_at(position, now, now, Some("1749999900000"));
        checkpoint.update.intentional_seek = true;
        assert!(matches!(
            super::decide_progress_checkpoint(
                &book,
                &book.tracks[0],
                Some(&previous),
                &checkpoint,
                now,
            ),
            super::ProgressDecision::Keep
        ));
    }
}

#[test]
fn a_checkpoint_without_a_base_revision_keeps_legacy_timestamp_behavior() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = stored_at(100.0, 0);
    previous.updated_at = (now - 1_000).to_string();
    let checkpoint = checkpoint_at(160.0, now - 600_000, now - 600_000, None);
    assert!(matches!(
        super::decide_progress_checkpoint(
            &book,
            &book.tracks[0],
            Some(&previous),
            &checkpoint,
            now,
        ),
        super::ProgressDecision::Store { .. }
    ));
    let stale = checkpoint_at(160.0, now - 3_600_000, now, None);
    assert!(matches!(
        super::decide_progress_checkpoint(&book, &book.tracks[0], Some(&previous), &stale, now,),
        super::ProgressDecision::Keep
    ));
}

#[test]
fn an_unobserved_server_revision_only_initializes_an_empty_progress_record() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let checkpoint = checkpoint_at(160.0, now, now, Some(""));
    assert!(matches!(
        super::decide_progress_checkpoint(&book, &book.tracks[0], None, &checkpoint, now),
        super::ProgressDecision::Store { .. }
    ));
    let previous = stored_at(100.0, 0);
    assert!(matches!(
        super::decide_progress_checkpoint(
            &book,
            &book.tracks[0],
            Some(&previous),
            &checkpoint,
            now,
        ),
        super::ProgressDecision::Keep
    ));
}

#[test]
fn a_retained_base_revision_can_restore_a_missing_server_record() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let checkpoint = checkpoint_at(160.0, now, now, Some("1749999900000"));
    match super::decide_progress_checkpoint(&book, &book.tracks[0], None, &checkpoint, now) {
        super::ProgressDecision::Store { saved, .. } => {
            assert_eq!(saved.book_position_seconds, 160.0);
        }
        super::ProgressDecision::Keep => panic!("there is no stored position to retain"),
    }
}

fn mark(previous: &super::Progress, finished: bool, now: u64) -> super::Progress {
    let book = decision_book();
    match super::decide_completion_write(
        &book,
        &book.tracks[0],
        Some(previous),
        &completion_update(finished, None),
        None,
        now,
    ) {
        super::ProgressDecision::Store { saved, .. } => {
            assert_eq!(saved.updated_at, previous.updated_at);
            saved
        }
        super::ProgressDecision::Keep => panic!("a completion write was refused"),
    }
}

/// A book at 500 s that another device marked finished, which leaves the
/// revision alone.
fn marked_finished_at(marked_at: u64) -> super::Progress {
    let mut previous = stored_at(500.0, 0);
    previous.updated_at = (marked_at - 60_000).to_string();
    mark(&previous, true, marked_at)
}

fn restart_at(position: f64, seen: Option<i64>, now: u64, base: &str) -> super::ProgressCheckpoint {
    let mut restart = checkpoint_at(position, now, now, Some(base));
    restart.update.intentional_seek = true;
    restart.update.intentional_regression = true;
    restart.seen_finished_mark = seen;
    restart
}

fn stored_after(
    previous: &super::Progress,
    checkpoint: &super::ProgressCheckpoint,
    now: u64,
) -> super::Progress {
    let book = decision_book();
    match super::decide_progress_checkpoint(&book, &book.tracks[0], Some(previous), checkpoint, now)
    {
        super::ProgressDecision::Store { saved, .. } => saved,
        super::ProgressDecision::Keep => panic!("the newest place was refused"),
    }
}

#[test]
fn a_restart_clears_only_the_finished_mark_it_names() {
    let now = 1_750_000_000_000;
    let first = marked_finished_at(now - 60_000);
    let seen = first.finished_override_column();
    // Another device takes the mark off and puts it back.
    let again = mark(&mark(&first, false, now - 40_000), true, now - 30_000);
    assert_ne!(again.finished_override_column(), seen);
    let mut untimed = first.clone();
    untimed.finished_marked_at = None;
    for (previous, seen, still_finished) in [
        (&first, seen, false),
        (&again, seen, true),
        (&again, again.finished_override_column(), false),
        (&first, Some(0), true),
        (&first, Some(1), true),
        (&untimed, Some(1), false),
        (&untimed, Some(0), true),
    ] {
        // The save is dated now, long after every mark.
        let saved = stored_after(
            previous,
            &restart_at(10.0, seen, now, &previous.updated_at),
            now,
        );
        assert_eq!(saved.book_position_seconds, 10.0);
        assert_eq!(saved.finished_override, still_finished.then_some(true));
        assert_eq!(
            saved.finished_marked_at,
            previous.finished_marked_at.filter(|_| still_finished)
        );
    }
}

#[test]
fn an_older_app_clears_a_mark_as_before_but_not_through_a_kept_recording() {
    let now = 1_750_000_000_000;
    let recording = |sequence| {
        Some(Box::new(super::ProgressRecording {
            id: "1".repeat(32),
            sequence,
            edit_id: None,
            parent_edit_id: None,
            deliberate: false,
            branch_id: None,
            fork_base: None,
            prior_branches: Default::default(),
        }))
    };
    let mut previous = marked_finished_at(now - 60_000);
    previous.recording = recording(1);
    let current = restart_at(10.0, None, now, &previous.updated_at);
    assert_eq!(
        stored_after(&previous, &current, now).finished_override,
        None
    );
    // Its last save was stored, but it never heard back.
    let mut unheard = restart_at(10.0, None, now, "1749999000000");
    unheard.recording = recording(2);
    let saved = stored_after(&previous, &unheard, now);
    assert_eq!(saved.book_position_seconds, 10.0);
    assert_eq!(saved.finished_override, Some(true));
}

#[test]
fn a_late_near_zero_clock_still_cannot_reset_a_finished_book() {
    let book = decision_book();
    let now = 1_750_000_000_000;
    let previous = marked_finished_at(now - 60_000);
    let mut stray = restart_at(0.0, Some(0), now, &previous.updated_at);
    stray.update.intentional_regression = false;
    assert!(matches!(
        super::decide_progress_checkpoint(&book, &book.tracks[0], Some(&previous), &stray, now),
        super::ProgressDecision::Keep
    ));
}

#[test]
fn a_rewind_from_an_app_that_did_not_know_of_the_finish_keeps_the_mark() {
    // The web app sends this without `intentionalSeek`, which servers that
    // cannot tell marks apart honour too.
    let book = decision_book();
    let now = 1_750_000_000_000;
    let mut previous = marked_finished_at(now - 60_000);
    previous.finished_marked_at = None;
    let mut rewind = restart_at(0.0, None, now, &previous.updated_at);
    rewind.update.intentional_seek = false;
    match super::decide_progress_checkpoint(&book, &book.tracks[0], Some(&previous), &rewind, now) {
        super::ProgressDecision::Store { saved, .. } => {
            assert_eq!(saved.book_position_seconds, 0.0);
            assert_eq!(saved.finished_override, Some(true));
        }
        super::ProgressDecision::Keep => panic!("a deliberate rewind was refused"),
    }
}

// ---------------------------------------------------------------------------
// Completion writes keep a rollback copy on a large drop
// ---------------------------------------------------------------------------

fn completion_update(finished: bool, position_seconds: Option<f64>) -> super::CompletionUpdate {
    super::CompletionUpdate {
        finished,
        track_id: position_seconds.map(|_| "t1".to_string()),
        position_seconds,
        book_position_seconds: position_seconds,
        duration_seconds: Some(600.0),
        tz_offset_minutes: None,
    }
}

#[test]
fn a_completion_write_that_drops_far_back_keeps_the_previous_position() {
    let book = decision_book();
    let previous = stored_at(500.0, 5_000);
    let now = super::unix_now_millis();
    let update = completion_update(false, Some(10.0));
    match super::decide_completion_write(
        &book,
        &book.tracks[0],
        Some(&previous),
        &update,
        Some((&book.tracks[0], 10.0)),
        now,
    ) {
        super::ProgressDecision::Store {
            saved,
            backup_previous,
        } => {
            // Explicit instruction: the position is taken as given...
            assert_eq!(saved.book_position_seconds, 10.0);
            assert_eq!(saved.finished_override, Some(false));
            // ...and the place it replaced is kept for recovery.
            assert!(backup_previous, "a 490 s drop was not backed up");
        }
        super::ProgressDecision::Keep => panic!("a completion write was refused"),
    }
}

#[test]
fn a_completion_write_near_the_stored_position_keeps_no_copy() {
    let book = decision_book();
    let previous = stored_at(500.0, 5_000);
    let now = super::unix_now_millis();
    let update = completion_update(true, Some(590.0));
    match super::decide_completion_write(
        &book,
        &book.tracks[0],
        Some(&previous),
        &update,
        Some((&book.tracks[0], 590.0)),
        now,
    ) {
        super::ProgressDecision::Store {
            saved,
            backup_previous,
        } => {
            assert_eq!(saved.book_position_seconds, 590.0);
            assert_eq!(saved.finished_override, Some(true));
            assert!(!backup_previous);
        }
        super::ProgressDecision::Keep => panic!("a completion write was refused"),
    }
}

#[test]
fn a_status_only_completion_leaves_the_position_and_keeps_no_copy() {
    let book = decision_book();
    let previous = stored_at(500.0, 5_000);
    let now = super::unix_now_millis();
    let update = completion_update(true, None);
    match super::decide_completion_write(
        &book,
        &book.tracks[0],
        Some(&previous),
        &update,
        None,
        now,
    ) {
        super::ProgressDecision::Store {
            saved,
            backup_previous,
        } => {
            assert_eq!(saved.book_position_seconds, 500.0);
            assert_eq!(saved.updated_at, previous.updated_at);
            assert_eq!(saved.finished_override, Some(true));
            assert!(!backup_previous);
        }
        super::ProgressDecision::Keep => panic!("a completion write was refused"),
    }
}

// ---------------------------------------------------------------------------
// Audiobookshelf positions
// ---------------------------------------------------------------------------

/// A row migrated from the JSON store: the track offset survived, the
/// whole-book position defaulted to zero.
fn legacy_progress_two_hours_in() -> (super::Book, super::Progress) {
    let book = book_with_tracks(
        Some(10_800.0),
        vec![
            track_with_duration("t1", 0, Some(3_600.0)),
            track_with_duration("t2", 1, Some(7_200.0)),
        ],
    );
    let previous = super::Progress {
        recording: None,
        book_id: "book".to_string(),
        track_id: "t2".to_string(),
        position_seconds: 3_600.0,
        book_position_seconds: 0.0,
        duration_seconds: Some(7_200.0),
        updated_at: super::unix_now_millis().saturating_sub(5_000).to_string(),
        finished_override: None,
        finished_marked_at: None,
    };
    (book, previous)
}

#[test]
fn a_legacy_row_without_a_book_position_still_refuses_a_reset() {
    let (book, previous) = legacy_progress_two_hours_in();
    let now = super::unix_now_millis();
    let reset = decision_update(0.0);
    assert!(matches!(
        super::decide_progress_write(&book, &book.tracks[0], Some(&previous), &reset, now),
        super::ProgressDecision::Keep
    ));

    let mut seek = decision_update(1_800.0);
    seek.intentional_seek = true;
    match super::decide_progress_write(&book, &book.tracks[0], Some(&previous), &seek, now) {
        super::ProgressDecision::Store {
            backup_previous, ..
        } => assert!(backup_previous, "the two hours being replaced are kept"),
        super::ProgressDecision::Keep => panic!("a deliberate seek is honoured"),
    }

    let abs_reset = super::decide_abs_progress_write(
        &book,
        Some(&previous),
        Some(0.0),
        None,
        Some(now),
        &book.tracks[0],
        now,
    );
    assert!(matches!(abs_reset, super::ProgressDecision::Keep));
}

#[test]
fn finishing_at_the_start_backs_up_a_legacy_position() {
    let (book, previous) = legacy_progress_two_hours_in();
    let decision = super::decide_completion_write(
        &book,
        &book.tracks[0],
        Some(&previous),
        &completion_update(false, Some(0.0)),
        Some((&book.tracks[0], 0.0)),
        super::unix_now_millis(),
    );
    match decision {
        super::ProgressDecision::Store {
            backup_previous, ..
        } => assert!(backup_previous),
        super::ProgressDecision::Keep => panic!("completion writes are always stored"),
    }
}

#[test]
fn marking_a_legacy_row_finished_does_not_back_it_up() {
    let (book, previous) = legacy_progress_two_hours_in();
    match super::decide_completion_write(
        &book,
        &book.tracks[0],
        Some(&previous),
        &completion_update(true, None),
        None,
        super::unix_now_millis(),
    ) {
        super::ProgressDecision::Store {
            backup_previous, ..
        } => assert!(!backup_previous, "nothing moved, so nothing needs a copy"),
        super::ProgressDecision::Keep => panic!("completion writes are always stored"),
    }
}

#[test]
fn epub_archives_open_with_or_without_bytes_before_them() {
    let root = tempfile::tempdir().unwrap();
    let epub = crate::alignment::build_test_epub_with_text("<p>A meadow</p>", "<p>Later</p>");
    let plain = root.path().join("plain.epub");
    let prefixed = root.path().join("prefixed.epub");
    std::fs::write(&plain, &epub).unwrap();
    std::fs::write(&prefixed, [b"stub loader ".as_slice(), &epub].concat()).unwrap();
    for path in [&plain, &prefixed] {
        let mut archive = crate::util::open_zip_file(std::fs::File::open(path).unwrap()).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("OEBPS/text/ch1.xhtml").unwrap(),
            &mut text,
        )
        .unwrap();
        assert!(text.contains("meadow"), "{}", path.display());
    }
    let not_zip = root.path().join("not.epub");
    std::fs::write(&not_zip, b"plain text").unwrap();
    assert!(crate::util::open_zip_file(std::fs::File::open(&not_zip).unwrap()).is_err());
}

// apps/web/test/progressRules.test.ts applies the same cases, so the server
// and the clients cannot disagree on when a book is finished or a write is a
// suspect reset.
#[test]
fn progress_rules_match_the_shared_fixture() {
    let rules: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/progress-rules.json")).unwrap();
    let number = |value: &serde_json::Value| value.as_f64();
    let close = |actual: Option<f64>, expected: &serde_json::Value, label: &str, name: &str| match (
        actual,
        number(expected),
    ) {
        (None, None) => {}
        (Some(actual), Some(expected)) if (actual - expected).abs() < 1e-9 => {}
        (actual, expected) => panic!("{name}: {label} was {actual:?}, expected {expected:?}"),
    };
    for rule in rules["summary"].as_array().unwrap() {
        let name = rule["name"].as_str().unwrap();
        let tracks = rule["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, duration)| {
                track_with_duration(&format!("t{index}"), index, number(duration))
            })
            .collect();
        let book = book_with_tracks(number(&rule["bookDuration"]), tracks);
        let position = number(&rule["bookPosition"]).unwrap();
        let progress = super::Progress {
            book_id: "book".into(),
            track_id: "t0".into(),
            position_seconds: position,
            book_position_seconds: position,
            duration_seconds: None,
            updated_at: "1".into(),
            finished_override: rule["finishedOverride"].as_bool(),
            finished_marked_at: None,
            recording: None,
        };
        let summary = super::summarize_book_progress(&book, &progress);
        let status = serde_json::to_value(summary.status).unwrap();
        assert_eq!(status, rule["expect"]["status"], "{name}: status");
        let expect = &rule["expect"];
        close(
            Some(summary.book_position_seconds),
            &expect["bookPosition"],
            "position",
            name,
        );
        close(
            summary.duration_seconds,
            &expect["duration"],
            "duration",
            name,
        );
        close(
            summary.remaining_seconds,
            &expect["remaining"],
            "remaining",
            name,
        );
        close(
            summary.percent_complete,
            &expect["percent"],
            "percent",
            name,
        );
    }
    for rule in rules["suspectReset"].as_array().unwrap() {
        let name = rule["name"].as_str().unwrap();
        let previous = number(&rule["previous"]).unwrap();
        let incoming = number(&rule["incoming"]).unwrap();
        assert_eq!(
            progress_write_is_suspect_reset(previous, incoming, false),
            rule["expect"].as_bool().unwrap(),
            "{name}"
        );
        assert!(
            !progress_write_is_suspect_reset(previous, incoming, true),
            "{name}: a write the listener made on purpose is never a suspect reset"
        );
    }
}

use super::*;

#[test]
fn a_composer_names_the_narrator_only_when_another_tag_names_the_author() {
    use lofty::tag::{ItemKey, Tag, TagType};

    let mut tag = Tag::new(TagType::Mp4Ilst);
    tag.insert_text(ItemKey::Composer, "Rob Inglis".to_string());

    assert_eq!(
        composer_narrator(&tag, Some("J. R. R. Tolkien")),
        Some("Rob Inglis".to_string())
    );
    // With no other credit the composer is the author, so it is not a
    // narrator as well.
    assert_eq!(composer_narrator(&tag, None), None);
    assert_eq!(composer_narrator(&tag, Some("Rob Inglis")), None);
    assert_eq!(
        composer_narrator(&Tag::new(TagType::Mp4Ilst), Some("Anyone")),
        None
    );
}

#[test]
fn late_automatic_checkpoints_cannot_rollback_completion() {
    assert!(progress_write_is_unintentional_regression(
        36_000.0, 35_990.0, false
    ));
    assert!(!progress_write_is_unintentional_regression(
        36_000.0, 35_990.0, true
    ));
    // Sub-second decoder jitter around a pause is harmless.
    assert!(!progress_write_is_unintentional_regression(
        36_000.0, 35_999.25, false
    ));
    // Two seconds of slack, so a checkpoint just past it is refused, and a
    // late checkpoint near the start is refused like any other.
    assert!(!progress_write_is_unintentional_regression(
        36_000.0, 35_998.0, false
    ));
    assert!(progress_write_is_unintentional_regression(
        36_000.0, 35_997.9, false
    ));
    assert!(progress_write_is_unintentional_regression(30.0, 0.0, false));
}

#[test]
fn track_positions_stay_inside_known_media() {
    assert_eq!(clamped_track_position(90.0, Some(600.0)), 90.0);
    assert_eq!(clamped_track_position(-5.0, Some(600.0)), 0.0);
    assert_eq!(clamped_track_position(900.0, Some(600.0)), 600.0);
    // An unknown, zero, or unreadable duration cannot bound the position,
    // which is still kept off negative time.
    assert_eq!(clamped_track_position(900.0, None), 900.0);
    assert_eq!(clamped_track_position(900.0, Some(0.0)), 900.0);
    assert_eq!(clamped_track_position(900.0, Some(f64::NAN)), 900.0);
    assert_eq!(clamped_track_position(-5.0, None), 0.0);
    assert_eq!(clamped_track_position(f64::NAN, Some(600.0)), 0.0);
}

#[test]
fn custom_book_tags_are_cleaned_ordered_and_deduplicated() {
    let tags = super::clean_book_tags(vec![
        super::BookTag {
            name: "  Cosmere  ".to_string(),
            position: Some("  1  ".to_string()),
        },
        super::BookTag {
            name: "cosmere".to_string(),
            position: Some("2".to_string()),
        },
        super::BookTag {
            name: " Epic   Fantasy ".to_string(),
            position: Some("   ".to_string()),
        },
        super::BookTag {
            name: " ".to_string(),
            position: None,
        },
    ]);

    assert_eq!(
        tags,
        vec![
            super::BookTag {
                name: "Cosmere".to_string(),
                position: Some("1".to_string()),
            },
            super::BookTag {
                name: "Epic Fantasy".to_string(),
                position: None,
            },
        ]
    );
}

/// A gain arrives from whatever client the listener is holding, so the
/// server is the only place that can keep a hand-edited or buggy value from
/// becoming an eardrum-splitting multiplier on every other device.
#[test]
fn a_book_volume_gain_is_clamped_to_the_supported_range() {
    assert_eq!(super::clamp_book_volume_gain(2.5), 2.5);
    assert_eq!(
        super::clamp_book_volume_gain(50.0),
        super::BOOK_VOLUME_GAIN_MAX
    );
    assert_eq!(
        super::clamp_book_volume_gain(-3.0),
        super::BOOK_VOLUME_GAIN_MIN
    );
    assert_eq!(
        super::clamp_book_volume_gain(f64::NAN),
        super::BOOK_VOLUME_GAIN_DEFAULT
    );
}

/// Books nobody has tuned must read back as unity rather than as silence, and
/// a stored value that predates a narrowed range must still be safe to hand to
/// a client. The clamp therefore applies on the way out, not only on the way in.
#[tokio::test]
async fn an_untuned_book_reads_back_at_unity_and_a_stored_extreme_is_clamped() {
    let root = tempfile::tempdir().unwrap();
    let database = super::Database::open(&root.path().join("operalibre.db")).unwrap();
    let settings = super::BookSettingsStore::new(database.clone());

    settings.set_gain("reader", "quiet", 2.0).await.unwrap();
    // Written straight past the store, the way an older release or a hand
    // edit would have left it.
    database
        .call(|connection| {
            connection.execute(
                "INSERT INTO book_settings (user_id, book_id, volume_gain)
                 VALUES ('reader', 'loud', 99.0)",
                [],
            )
        })
        .await
        .unwrap();

    assert_eq!(
        settings.get("reader", "untouched").await.unwrap(),
        super::BookVolumeSetting::default()
    );
    assert_eq!(
        settings.get("reader", "quiet").await.unwrap().manual_gain,
        Some(2.0)
    );
    assert_eq!(
        settings.get("reader", "loud").await.unwrap().manual_gain,
        Some(super::BOOK_VOLUME_GAIN_MAX),
        "a stored gain above the supported range reached a client"
    );

    let listed = settings.list_for_user("reader").await.unwrap();
    assert_eq!(
        listed.get("loud").and_then(|setting| setting.manual_gain),
        Some(super::BOOK_VOLUME_GAIN_MAX)
    );
    assert_eq!(
        listed.get("quiet").and_then(|setting| setting.manual_gain),
        Some(2.0)
    );
    assert!(!listed.contains_key("untouched"));
}

/// lofty reports Duration::ZERO for media it cannot measure. Treating that
/// as a known zero-length book clamps the stored position to 0 and reports
/// the book as not started — and the library summary is what a reinstalled
/// client resumes from when /progress is unavailable.
#[test]
fn an_unmeasurable_book_does_not_report_its_position_as_zero() {
    let book = book_with_tracks(
        Some(0.0),
        vec![
            track_with_duration("t1", 0, Some(0.0)),
            track_with_duration("t2", 1, Some(0.0)),
        ],
    );
    let stored = super::Progress {
        recording: None,
        book_id: String::new(),
        track_id: "t2".to_string(),
        position_seconds: 1_800.0,
        book_position_seconds: 7_200.0,
        duration_seconds: None,
        updated_at: "1785801600".to_string(),
        finished_override: None,
    };

    let summary = super::summarize_book_progress(&book, &stored);
    assert_eq!(summary.book_position_seconds, 7_200.0);
    assert_eq!(summary.duration_seconds, None);
    assert!(matches!(
        summary.status,
        super::BookProgressStatus::InProgress
    ));
}

#[test]
fn a_partial_duration_cannot_falsely_finish_a_book() {
    let book = book_with_tracks(
        None,
        vec![
            track_with_duration("t1", 0, Some(3_600.0)),
            track_with_duration("t2", 1, None),
        ],
    );
    let stored = super::Progress {
        recording: None,
        book_id: String::new(),
        track_id: "t2".to_string(),
        position_seconds: 600.0,
        book_position_seconds: 4_200.0,
        duration_seconds: None,
        updated_at: "1785801600000".to_string(),
        finished_override: None,
    };

    let summary = super::summarize_book_progress(&book, &stored);
    assert_eq!(summary.book_position_seconds, 4_200.0);
    assert_eq!(summary.duration_seconds, None);
    assert!(matches!(
        summary.status,
        super::BookProgressStatus::InProgress
    ));
}

/// With every duration unknown the server cannot derive an offset, so the
/// client's reported whole-book position must be trusted — otherwise every
/// track collapses onto the same offset and advancing looks like a
/// regression the write guard then rejects.
#[test]
fn unknown_durations_keep_each_track_at_a_distinct_whole_book_offset() {
    let book = book_with_tracks(
        None,
        vec![
            track_with_duration("t1", 0, None),
            track_with_duration("t2", 1, None),
            track_with_duration("t3", 2, None),
        ],
    );
    let third = &book.tracks[2];

    let derived = super::validated_book_position_seconds(&book, third, 30.0, Some(7_230.0));
    assert_eq!(derived, 7_230.0);
    // And that position must not then read as a regression from track one.
    assert!(!super::progress_write_is_unintentional_regression(
        3_600.0, derived, false
    ));
}

#[test]
fn fuzz_accepted_progress_revisions_are_strictly_monotonic() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut previous = super::Progress {
        recording: None,
        book_id: String::new(),
        track_id: String::new(),
        position_seconds: 0.0,
        book_position_seconds: 0.0,
        duration_seconds: None,
        updated_at: "1785801600".to_string(),
        finished_override: None,
    };
    previous.updated_at = "9007199254740993".into();
    assert_eq!(
        super::next_progress_timestamp(Some(&previous), 0),
        "9007199254740994"
    );
    previous.updated_at = "9007199254740993.0".into();
    assert!(
        super::next_progress_timestamp(Some(&previous), 0)
            .parse::<u64>()
            .unwrap()
            > 9_007_199_254_740_993
    );
    previous.updated_at = "1785801600".into();
    for step in 0..500_u64 {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let prev_ms = super::progress_timestamp_millis(&previous.updated_at);
        let now = if step % 2 == 0 {
            prev_ms.saturating_add(state % 10_000)
        } else {
            prev_ms.saturating_sub(state % 10_000)
        };
        let next = super::next_progress_timestamp(Some(&previous), now);
        assert!(super::progress_timestamp_millis(&next) > prev_ms);
        previous.updated_at = next;
    }
}

#[test]
fn stale_progress_writes_are_detected_with_clock_slack() {
    // A replayed checkpoint from hours before the stored copy is stale.
    assert!(progress_write_is_stale("1753200000", 1753100000.0));
    // Ordinary clock skew between devices must not block saves.
    assert!(!progress_write_is_stale("1753200000", 1753199800.0));
    // Newer writes always pass.
    assert!(!progress_write_is_stale("1753200000", 1753200050.0));
    // Unparsable stored stamps never block a write.
    assert!(!progress_write_is_stale("2025-07-11T01:00:00.000Z", 0.0));
}

#[test]
fn book_access_defaults_to_full_library_and_honors_restrictions() {
    let unrestricted = AuthUser {
        id: "reader".to_string(),
        username: "reader".to_string(),
        is_admin: false,
        is_owner: false,
        can_approve_libation_requests: false,
        allowed_book_ids: None,
        libation_access: super::LibationAccess::Approval,
        share_progress: true,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
    };
    assert!(can_access_book(&unrestricted, "book-a"));

    let restricted = AuthUser {
        allowed_book_ids: Some(vec!["book-a".to_string()]),
        ..unrestricted.clone()
    };
    assert!(can_access_book(&restricted, "book-a"));
    assert!(!can_access_book(&restricted, "book-b"));

    let admin = AuthUser {
        is_admin: true,
        allowed_book_ids: Some(Vec::new()),
        ..unrestricted
    };
    assert!(can_access_book(&admin, "book-b"));
    let many = AuthUser {
        allowed_book_ids: Some((0..100).map(|n| format!("book-{n}")).collect()),
        ..restricted.clone()
    };
    let empty = AuthUser {
        allowed_book_ids: Some(vec![]),
        ..restricted.clone()
    };
    for reader in [&admin, &restricted, &many, &empty] {
        let allowed = reader.book_access();
        for id in ["book-0", "book-99", "book-100", "book-a", "book-b"] {
            assert_eq!(allowed(id), can_access_book(reader, id));
        }
    }
}

#[test]
fn legacy_readers_default_to_per_download_libation_approval() {
    let user: super::User = serde_json::from_value(serde_json::json!({
        "id": "reader",
        "username": "reader",
        "passwordHash": "unused",
        "isAdmin": false,
        "allowedBookIds": null,
        "createdAt": "0"
    }))
    .unwrap();
    assert_eq!(user.libation_access, super::LibationAccess::Approval);
    // Accounts that predate the setting share by default, matching new ones.
    assert!(user.share_progress);
}

#[cfg(test)]
fn sharing_user(id: &str, share_progress: bool) -> super::User {
    super::User {
        id: id.to_string(),
        username: id.to_string(),
        password_hash: "unused".to_string(),
        is_admin: false,
        is_owner: false,
        can_approve_libation_requests: false,
        allowed_book_ids: None,
        libation_access: super::LibationAccess::Approval,
        share_progress,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
        created_at: "0".to_string(),
    }
}

#[cfg(test)]
fn viewer(id: &str, share_progress: bool) -> AuthUser {
    AuthUser {
        id: id.to_string(),
        username: id.to_string(),
        is_admin: false,
        is_owner: false,
        can_approve_libation_requests: false,
        allowed_book_ids: None,
        libation_access: super::LibationAccess::Approval,
        share_progress,
        announce_finishes: true,
        notify_finishes: true,
        avatar: None,
    }
}

#[test]
fn progress_sharing_is_reciprocal_and_excludes_the_viewer() {
    let users = vec![
        sharing_user("me", true),
        sharing_user("sharer", true),
        sharing_user("private", false),
    ];

    let visible = super::visible_sharers(&users, &viewer("me", true));
    assert_eq!(
        visible,
        vec![("sharer".to_string(), "sharer".to_string())],
        "a sharing viewer sees other sharers, never themselves or opted-out users"
    );

    assert!(
        super::visible_sharers(&users, &viewer("private", false)).is_empty(),
        "opting out of sharing also hides everyone else"
    );
}

#[test]
fn shared_progress_skips_untouched_books_and_leads_with_finishers() {
    let book = book_with_tracks(
        Some(1000.0),
        vec![track_with_duration("track", 0, Some(1000.0))],
    );

    let stored = |position: f64| super::Progress {
        recording: None,
        book_id: "book".to_string(),
        track_id: "track".to_string(),
        position_seconds: position,
        book_position_seconds: position,
        duration_seconds: Some(1000.0),
        updated_at: "1".to_string(),
        finished_override: None,
    };

    let mut saved = std::collections::HashMap::new();
    saved.insert(super::progress_key("halfway", "book"), stored(500.0));
    saved.insert(super::progress_key("done", "book"), stored(1000.0));
    // A row exists as soon as a book is opened; it must not read as reading.
    saved.insert(super::progress_key("opened", "book"), stored(0.0));

    let sharers = vec![
        ("halfway".to_string(), "Halfway".to_string()),
        ("opened".to_string(), "Opened".to_string()),
        ("done".to_string(), "Done".to_string()),
    ];
    let shared = super::collect_shared_progress(
        &book,
        &saved,
        &sharers,
        &super::FinishedWorks::default(),
        &super::SharedRatings::default(),
    );

    let names: Vec<&str> = shared.iter().map(|entry| entry.username.as_str()).collect();
    assert_eq!(names, vec!["Done", "Halfway"]);
    assert_eq!(shared[0].status, super::BookProgressStatus::Finished);
    assert_eq!(shared[1].status, super::BookProgressStatus::InProgress);
    assert_eq!(shared[1].percent_complete, Some(50.0));
}

#[test]
fn a_new_edition_inherits_the_finished_label_without_inheriting_a_position() {
    let book = book_with_tracks(
        Some(1000.0),
        vec![track_with_duration("new-track", 0, Some(1000.0))],
    );
    let works: super::WorkStore = serde_json::from_value(serde_json::json!({
        "works": [{
            "id": "work",
            "title": "Same story",
            "bookIds": ["old-edition", "book"],
            "durationSeconds": 1000.0,
            "createdAtMs": 1
        }]
    }))
    .unwrap();
    let old_progress = super::Progress {
        recording: None,
        book_id: "old-edition".to_string(),
        track_id: "old-track".to_string(),
        position_seconds: 1000.0,
        book_position_seconds: 1000.0,
        duration_seconds: Some(1000.0),
        updated_at: "1000".to_string(),
        finished_override: Some(true),
    };
    let mut saved = std::collections::HashMap::from([(
        super::progress_key("reader", "old-edition"),
        old_progress,
    )]);
    let readers = std::collections::HashSet::from(["reader".to_string(), "other".to_string()]);
    let finished =
        super::FinishedWorks::new(&works, std::slice::from_ref(&book), &saved, &[], &readers);

    let inherited = super::progress_for_reader(&book, "reader", &saved, &finished).unwrap();
    assert_eq!(inherited.status, super::BookProgressStatus::Finished);
    assert_eq!(inherited.book_position_seconds, 0.0);
    assert_eq!(inherited.finished_override, None);
    assert!(super::progress_for_reader(&book, "other", &saved, &finished).is_none());
    assert_eq!(
        super::collect_shared_progress(
            &book,
            &saved,
            &[("reader".to_string(), "Reader".to_string())],
            &finished,
            &super::SharedRatings::default(),
        )[0]
        .status,
        super::BookProgressStatus::Finished
    );

    saved
        .get_mut(&super::progress_key("reader", "old-edition"))
        .unwrap()
        .finished_override = None;
    let naturally_finished =
        super::FinishedWorks::new(&works, std::slice::from_ref(&book), &saved, &[], &readers);
    assert_eq!(
        super::progress_for_reader(&book, "reader", &saved, &naturally_finished)
            .unwrap()
            .status,
        super::BookProgressStatus::Finished
    );

    saved.insert(
        super::progress_key("reader", "book"),
        super::Progress {
            recording: None,
            book_id: "book".to_string(),
            track_id: "new-track".to_string(),
            position_seconds: 0.0,
            book_position_seconds: 0.0,
            duration_seconds: Some(1000.0),
            updated_at: "2000".to_string(),
            finished_override: Some(false),
        },
    );
    let unfinished = super::progress_for_reader(&book, "reader", &saved, &finished).unwrap();
    assert_eq!(unfinished.status, super::BookProgressStatus::NotStarted);
    saved
        .get_mut(&super::progress_key("reader", "book"))
        .unwrap()
        .finished_override = None;
    saved
        .get_mut(&super::progress_key("reader", "book"))
        .unwrap()
        .book_position_seconds = 500.0;
    let rereading = super::progress_for_reader(&book, "reader", &saved, &finished).unwrap();
    assert_eq!(rereading.status, super::BookProgressStatus::InProgress);
    assert_eq!(rereading.book_position_seconds, 500.0);
}

#[test]
fn legacy_permissions_promote_the_first_admin_to_owner() {
    let mut store: super::UsersStore = serde_json::from_value(serde_json::json!({
        "users": [
            { "id": "first", "username": "first", "passwordHash": "unused", "isAdmin": true, "createdAt": "0" },
            { "id": "second", "username": "second", "passwordHash": "unused", "isAdmin": true, "createdAt": "1" }
        ]
    }))
    .unwrap();

    assert!(super::migrate_users_permissions(&mut store));
    assert_eq!(store.permissions_version, 1);
    assert!(store.users[0].is_owner);
    assert!(!store.users[1].is_owner);
    assert!(
        store
            .users
            .iter()
            .all(|user| user.can_approve_libation_requests)
    );
    assert!(
        store
            .users
            .iter()
            .all(|user| user.libation_access == super::LibationAccess::Direct)
    );
    assert!(!super::migrate_users_permissions(&mut store));
}

#[test]
fn unreadable_permissions_version_does_not_rerun_the_admin_migration() {
    let root = tempfile::tempdir().unwrap();
    let connection = super::db::open(&root.path().join("operalibre.db")).unwrap();
    assert_eq!(
        super::read_users_rows(&connection)
            .unwrap()
            .permissions_version,
        0
    );

    super::db::write_document(&connection, super::USERS_PERMISSIONS_VERSION_DOCUMENT, "1").unwrap();
    assert_eq!(
        super::read_users_rows(&connection)
            .unwrap()
            .permissions_version,
        1
    );

    super::db::write_document(
        &connection,
        super::USERS_PERMISSIONS_VERSION_DOCUMENT,
        "one",
    )
    .unwrap();
    assert!(super::read_users_rows(&connection).is_err());
}

#[test]
fn interrupted_libation_approvals_preserve_the_decision() {
    let mut store: super::LibationRequestStore = serde_json::from_value(serde_json::json!({
        "requests": [
            {
                "id": "request-1",
                "userId": "reader",
                "username": "reader",
                "asin": "B000TEST10",
                "title": "Interrupted",
                "status": "approved",
                "requestedAt": "1",
                "decidedAt": "2",
                "decidedBy": "owner",
                "jobId": "job-1"
            },
            {
                "id": "request-2",
                "userId": "reader",
                "username": "reader",
                "asin": "B000TEST11",
                "title": "Finished",
                "status": "completed",
                "requestedAt": "1",
                "decidedAt": "2",
                "decidedBy": "owner",
                "jobId": "job-2"
            }
        ]
    }))
    .unwrap();

    assert!(super::recover_interrupted_libation_requests(&mut store));
    assert_eq!(store.requests[0].status, "approved");
    assert_eq!(store.requests[0].decided_at.as_deref(), Some("2"));
    assert_eq!(store.requests[0].decided_by.as_deref(), Some("owner"));
    assert!(store.requests[0].job_id.is_none());
    assert_eq!(store.requests[1].status, "completed");
    assert!(!super::recover_interrupted_libation_requests(&mut store));
}

#[test]
fn libation_cover_urls_accept_amazon_picture_ids_only() {
    assert_eq!(
        libation_cover_art_url(Some("51Ab+cD._SX50_")),
        Some("/api/libation/covers/51Ab+cD._SX50_".to_string())
    );
    assert_eq!(libation_cover_art_url(Some("../Settings.json")), None);
    assert_eq!(
        libation_cover_art_url(Some("https://example.com/cover")),
        None
    );
    assert_eq!(libation_cover_art_url(None), None);
    assert_eq!(
        super::libation_cover_art_url_from_ids(
            Some("https://example.com/invalid-large-cover"),
            Some("51FallbackCover")
        ),
        Some("/api/libation/covers/51FallbackCover".to_string())
    );
}

#[test]
fn upload_names_cannot_escape_the_library_folder() {
    assert_eq!(
        sanitize_filename("../../Dune: Part One"),
        "_.._Dune_ Part One"
    );
    assert_eq!(sanitize_filename("..."), "audiobook");
    assert!(!sanitize_filename("../book").contains('/'));
    assert!(!sanitize_filename("..\\book").contains('\\'));
}

#[test]
fn audiobook_upload_accepts_only_scannable_audio_extensions() {
    assert!(is_supported_audio_file(super::FsPath::new("Book.M4B")));
    assert!(is_supported_audio_file(super::FsPath::new("01.mp3")));
    assert!(!is_supported_audio_file(super::FsPath::new("book.epub")));
    assert!(!is_supported_audio_file(super::FsPath::new("payload.exe")));
}

#[test]
fn library_scan_ignores_incomplete_upload_staging_folders() {
    let root = tempfile::tempdir().unwrap();
    let complete = root.path().join("Complete Book");
    let staging = root
        .path()
        .join(format!("{}test", super::UPLOAD_STAGING_PREFIX));
    std::fs::create_dir_all(&complete).unwrap();
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(complete.join("book.m4b"), b"complete").unwrap();
    std::fs::write(staging.join("partial.m4b"), b"partial").unwrap();

    let files = walk_audio_files_checked(root.path()).files;
    assert_eq!(files, vec![complete.join("book.m4b")]);
}

#[test]
fn library_scan_ignores_faststart_work_files() {
    let root = tempfile::tempdir().unwrap();
    let book = root.path().join("Book");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::write(book.join("book.m4b"), b"real").unwrap();
    // A conversion in flight writes these beside the book, and the
    // temporary remux deliberately carries the book's own extension.
    std::fs::write(
        book.join(format!("{}abcd1234.m4b", super::faststart::TEMP_PREFIX)),
        b"half written",
    )
    .unwrap();
    std::fs::write(
        book.join(format!("{}backup-abcd1234", super::faststart::TEMP_PREFIX)),
        b"backup link",
    )
    .unwrap();

    let files = walk_audio_files_checked(root.path()).files;
    assert_eq!(files, vec![book.join("book.m4b")]);
}

#[test]
fn library_scan_ignores_hidden_and_recycle_bin_entries() {
    let root = tempfile::tempdir().unwrap();
    let book = write_book(root.path(), "Real Book", "01 Track.mp3", b"audio");
    // macOS writes an AppleDouble sidecar beside every file on SMB and FAT.
    write_book(
        root.path(),
        "Real Book",
        "._01 Track.mp3",
        b"\x00\x05\x16\x07",
    );
    write_book(root.path(), "Real Book", ".hidden.mp3", b"hidden");
    write_book(root.path(), ".Trash-1000", "Deleted.mp3", b"trash");
    write_book(root.path(), ".Trashes/501", "Deleted.mp3", b"trash");
    write_book(root.path(), "Real Book/.stversions", "01 Track.mp3", b"old");
    write_book(root.path(), ".AppleDouble", "Real.mp3", b"sidecar");
    for name in [
        "#recycle",
        "@Recycle",
        "@eaDir",
        "$RECYCLE.BIN",
        "System Volume Information",
        "lost+found",
        // Compared without regard to case.
        "#RECYCLE",
        "$Recycle.Bin",
        "SYSTEM VOLUME INFORMATION",
    ] {
        write_book(root.path(), &format!("{name}/Gone Book"), "01.mp3", b"gone");
    }
    // A name merely containing one of the ignored names is an ordinary book.
    let lookalike = write_book(root.path(), "My lost+found Book", "01.mp3", b"kept");

    let files = walk_audio_files_checked(root.path()).files;
    assert_eq!(files, vec![lookalike, book]);
}

/// Real titles begin with an ellipsis, so two leading dots are not "hidden".
#[test]
fn library_scan_keeps_titles_that_begin_with_an_ellipsis() {
    let root = tempfile::tempdir().unwrap();
    let folder = write_book(
        root.path(),
        "...And Then There Were None",
        "01.mp3",
        b"audio",
    );
    let flat = write_book(root.path(), "", "...Baby.mp3", b"audio");

    let files = walk_audio_files_checked(root.path()).files;
    assert_eq!(files, vec![folder, flat]);
}

#[test]
fn library_scan_walks_a_root_whose_own_name_is_hidden() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join(".audiobooks");
    let book = write_book(&root, "Book", "01.mp3", b"audio");

    let files = walk_audio_files_checked(&root).files;
    assert_eq!(files, vec![book]);
}

#[test]
fn companion_listings_leave_out_audio_and_hidden_files() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Real Book");
    std::fs::create_dir_all(&dir).unwrap();
    for name in [
        "Real Book.epub",
        "Real Book.M4B",
        "._Real Book.epub",
        "cover.jpg",
        "._cover.jpg",
        "...Baby.epub",
    ] {
        std::fs::write(dir.join(name), b"x").unwrap();
    }

    let mut listings = super::DirectoryFiles::default();
    let mut names = listings
        .non_audio_files(&dir)
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, ["...Baby.epub", "Real Book.epub", "cover.jpg"]);
}

/// An M4B keeps its artwork in the `covr` atom, which has no `ItemKey` of
/// its own. lofty 0.25.0 dropped every unmapped atom while flattening the
/// iTunes tag, so covers silently disappeared from the whole library on a
/// rescan while titles and durations still read fine — the only visible
/// artwork left was whatever a device had already downloaded.
#[test]
fn m4b_cover_art_survives_the_tag_read() {
    let Some(tools) = super::faststart::discover_tools(None, None) else {
        eprintln!("skipping: ffmpeg is not installed");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let book = root.path().join("book.m4b");
    let created = std::process::Command::new(&tools.ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x64:d=1",
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "aac",
            "-c:v",
            "mjpeg",
            "-frames:v",
            "1",
            "-disposition:v",
            "attached_pic",
        ])
        .arg(&book)
        .status()
        .expect("ffmpeg should run");
    assert!(created.success());

    let cover = super::read_track_metadata(&book)
        .cover_art
        .expect("the embedded cover should be read back");
    assert!(cover.len > 0);
}

#[test]
fn clean_imported_title_strips_trailing_audible_asin() {
    assert_eq!(clean_imported_title("Dune [B002V1OF70]"), "Dune");
    assert_eq!(clean_imported_title("Dune (B002V1OF70)"), "Dune");
    assert_eq!(clean_imported_title("Dune - [B002V1OF70]"), "Dune");
}

#[test]
fn clean_imported_title_keeps_non_asin_brackets() {
    assert_eq!(
        clean_imported_title("Dune [Unabridged]"),
        "Dune [Unabridged]"
    );
    assert_eq!(clean_imported_title("[B002V1OF70]"), "[B002V1OF70]");
}

#[test]
fn libation_sidecar_supplies_series_and_catalog_metadata() {
    let sidecar = super::parse_libation_sidecar(
        r#"{
            "product": {
                "title": "The Way of Kings",
                "asin": "B003ZWFO7E",
                "authors": [{ "name": "Brandon Sanderson" }],
                "narrators": [{ "name": "Michael Kramer" }, { "name": "Kate Reading" }],
                "publisher_summary": "A storm is coming.",
                "publisher_name": "Macmillan Audio",
                "category_ladders": [{ "ladder": [{ "name": "Fantasy" }]}],
                "series": [{ "title": "The Stormlight Archive", "sequence": "1" }]
            }
        }"#,
    )
    .expect("valid Libation sidecar");

    assert_eq!(sidecar.title.as_deref(), Some("The Way of Kings"));
    assert_eq!(sidecar.asin.as_deref(), Some("B003ZWFO7E"));
    assert_eq!(sidecar.author.as_deref(), Some("Brandon Sanderson"));
    assert_eq!(
        sidecar.narrator.as_deref(),
        Some("Michael Kramer, Kate Reading")
    );
    assert_eq!(
        sidecar.summary.series.as_deref(),
        Some("The Stormlight Archive")
    );
    assert_eq!(sidecar.summary.series_position.as_deref(), Some("1"));
    assert_eq!(sidecar.summary.genres, vec!["Fantasy"]);
}

#[test]
fn libation_sidecar_is_only_claimed_by_the_book_it_names() {
    let root = tempfile::tempdir().expect("temp dir");
    let sidecar = |asin: &str| {
        format!(r#"{{ "product": {{ "title": "Sidecar {asin}", "asin": "{asin}" }} }}"#)
    };

    // Two loose single-file books sharing `library_root` with one sidecar.
    std::fs::write(root.path().join("Other [B003ZWFO7E].m4b"), b"").unwrap();
    std::fs::write(
        root.path().join("Other [B003ZWFO7E].metadata.json"),
        sidecar("B003ZWFO7E"),
    )
    .unwrap();
    let unrelated = root.path().join("Unrelated.m4b");
    std::fs::write(&unrelated, b"").unwrap();

    assert!(
        super::libation_sidecar_for_group(
            &unrelated,
            std::slice::from_ref(&unrelated),
            &mut super::DirectoryFiles::default(),
        )
        .is_none(),
        "a loose book must not adopt a neighbour's Libation record"
    );

    let named = root.path().join("Other [B003ZWFO7E].m4b");
    assert_eq!(
        super::libation_sidecar_for_group(
            &named,
            std::slice::from_ref(&named),
            &mut super::DirectoryFiles::default(),
        )
        .and_then(|found| found.asin),
        Some("B003ZWFO7E".to_string())
    );

    // A folder book still adopts the single sidecar beside its tracks even
    // when neither name carries an ASIN.
    let folder = root.path().join("Renamed Book");
    std::fs::create_dir(&folder).unwrap();
    let track = folder.join("part 1.m4b");
    std::fs::write(&track, b"").unwrap();
    std::fs::write(folder.join("audible.metadata.json"), sidecar("B002V1OF70")).unwrap();
    assert_eq!(
        super::libation_sidecar_for_group(
            &folder,
            std::slice::from_ref(&track),
            &mut super::DirectoryFiles::default(),
        )
        .and_then(|found| found.asin),
        Some("B002V1OF70".to_string())
    );
}

/// Loose books sharing one folder with sidecars that match by ASIN, by name,
/// by both, by neither, or cannot be used at all. Returns each book with the
/// title it must take.
fn loose_books_with_mixed_sidecars(
    root: &std::path::Path,
) -> Vec<(std::path::PathBuf, Option<&'static str>)> {
    let record = |title: &str, asin: &str| format!(r#"{{ "title": "{title}", "asin": "{asin}" }}"#);
    let oversized = format!(
        r#"{{ "title": "Oversized", "publisher_summary": "{}" }}"#,
        "x".repeat(super::MAX_LIBATION_METADATA_BYTES as usize)
    );
    for (name, contents) in [
        ("Asin.metadata.json", record("By ASIN", "B000000001")),
        ("Stem.METADATA.JSON", record("By stem", "B000000002")),
        // Two records name the same book: the first path wins, whichever
        // of the ASIN or the file name matched.
        ("A copy.metadata.json", record("First copy", "B000000003")),
        (
            "Twice [B000000003].metadata.json",
            record("Second copy", "B000000003"),
        ),
        ("Named.metadata.json", record("Named first", "B000000004")),
        ("Z copy.metadata.json", record("Named later", "B000000005")),
        // Both names fold to the same key.
        (
            "Same, Name.metadata.json",
            record("Folded first", "B000000006"),
        ),
        ("Same-- Name.metadata.json", "{}".to_string()),
        (
            "Same. Name.metadata.json",
            record("Folded later", "B000000007"),
        ),
        // A broken record must not hide a usable one behind it.
        (
            "0 broken.metadata.json",
            r#"{ "asin": "B000000008""#.to_string(),
        ),
        ("1 usable.metadata.json", record("Usable", "B000000008")),
        ("Oversized.metadata.json", oversized),
        ("Malformed.metadata.json", "not json".to_string()),
        ("Orphan.metadata.json", record("Orphan", "B000000009")),
        ("Plain.json", record("Not a sidecar", "B000000010")),
    ] {
        std::fs::write(root.join(name), contents).unwrap();
    }
    [
        ("Renamed [B000000001].m4b", Some("By ASIN")),
        ("Stem.m4b", Some("By stem")),
        ("Stem.mp3", Some("By stem")),
        ("Twice [B000000003].m4b", Some("First copy")),
        ("Named [B000000005].m4b", Some("Named later")),
        ("Named.m4b", Some("Named first")),
        ("Same Name.m4b", Some("Folded first")),
        ("Broken [B000000008].m4b", Some("Usable")),
        ("Oversized.m4b", None),
        ("Malformed.m4b", None),
        ("Plain.m4b", None),
        ("Unrelated.m4b", None),
    ]
    .into_iter()
    .map(|(name, title)| {
        let path = root.join(name);
        std::fs::write(&path, b"").unwrap();
        (path, title)
    })
    .collect()
}

#[test]
fn loose_books_claim_the_same_sidecars_with_shared_or_fresh_listings() {
    let root = tempfile::tempdir().unwrap();
    let books = loose_books_with_mixed_sidecars(root.path());
    let mut shared = super::DirectoryFiles::default();
    for (path, title) in &books {
        let files = std::slice::from_ref(path);
        for listings in [&mut shared, &mut super::DirectoryFiles::default()] {
            assert_eq!(
                super::libation_sidecar_for_group(path, files, listings)
                    .and_then(|found| found.title)
                    .as_deref(),
                *title,
                "{}",
                path.display()
            );
        }
    }
}

#[test]
fn loose_books_read_a_shared_folder_of_sidecars_once_per_scan() {
    let root = tempfile::tempdir().unwrap();
    let books = loose_books_with_mixed_sidecars(root.path());
    let mut listings = super::DirectoryFiles::default();
    let mut claim = |path: &std::path::PathBuf| {
        super::libation_sidecar_for_group(path, std::slice::from_ref(path), &mut listings)
            .and_then(|found| found.title)
    };
    claim(&books[0].0);
    // With the files gone, only what the first book read can answer the rest.
    for entry in std::fs::read_dir(root.path()).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("json"))
        {
            std::fs::remove_file(path).unwrap();
        }
    }
    for (path, title) in &books {
        assert_eq!(claim(path).as_deref(), *title, "{}", path.display());
    }
}

#[test]
fn sidecars_past_the_memory_limit_are_read_again_when_claimed() {
    let folder = tempfile::tempdir().unwrap();
    let books = loose_books_with_mixed_sidecars(folder.path());
    let root = super::ScanRoot::new(folder.path()).unwrap();
    let files = super::DirectoryFiles::default()
        .non_audio_files(folder.path())
        .to_vec();
    for limit in [0, 40] {
        let sidecars = super::LibationSidecars::read(&root, &files, limit);
        for (path, title) in &books {
            assert_eq!(
                sidecars
                    .claim(&root, path, std::slice::from_ref(path))
                    .and_then(|found| found.title)
                    .as_deref(),
                *title,
                "{}",
                path.display()
            );
        }
    }

    // A record that was replaced since it was indexed belongs to another book.
    let sidecars = super::LibationSidecars::read(&root, &files, 0);
    let stem = folder.path().join("Stem.m4b");
    std::fs::write(
        folder.path().join("Stem.METADATA.JSON"),
        r#"{ "title": "Replaced", "asin": "B000000011" }"#,
    )
    .unwrap();
    assert!(
        sidecars
            .claim(&root, &stem, std::slice::from_ref(&stem))
            .is_none()
    );
}

#[test]
fn mpeg4_audio_is_served_as_the_registered_container_type() {
    for name in ["book.m4b", "book.m4a", "book.mp4", "BOOK.M4B"] {
        assert_eq!(
            media_content_type(super::FsPath::new(name)),
            "audio/mp4",
            "{name} should not be served as an unregistered or video type"
        );
    }
}

#[test]
fn other_media_extensions_keep_the_guessed_type() {
    assert_eq!(
        media_content_type(super::FsPath::new("book.mp3")),
        "audio/mpeg"
    );
    assert_eq!(
        media_content_type(super::FsPath::new("book.flac")),
        "audio/flac"
    );
    assert_eq!(
        media_content_type(super::FsPath::new("book.epub")),
        "application/epub+zip"
    );
    assert_eq!(
        media_content_type(super::FsPath::new("book.unknown")),
        "application/octet-stream"
    );
}

#[tokio::test]
async fn invalid_requested_range_returns_416_with_file_size() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("audio.mp3");
    std::fs::write(&path, vec![0_u8; 1000]).unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::RANGE,
        HeaderValue::from_static("bytes=1000-"),
    );

    let response = super::serve_file_response(
        &path,
        &[root.path()],
        headers,
        None,
        super::FileCaching::Private,
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        response.headers()[axum::http::header::CONTENT_RANGE],
        "bytes */1000"
    );
}

async fn private_audio_with_range(
    path: &std::path::Path,
    root: &std::path::Path,
    if_range: Option<&str>,
) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::RANGE,
        HeaderValue::from_static("bytes=600-"),
    );
    if let Some(validator) = if_range {
        headers.insert(axum::http::header::IF_RANGE, validator.parse().unwrap());
    }
    super::serve_file_response(path, &[root], headers, None, super::FileCaching::Private)
        .await
        .unwrap()
}

/// A download resumed with `If-Range` gets the rest of the file only while
/// the file is the one the first bytes came from. A same-sized rewrite in
/// place (faststart, a replaced track) must restart the download with a full
/// 200 instead of a 206 that would be appended to the old prefix.
#[tokio::test]
async fn if_range_resumes_only_the_same_audio_file() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("audio.m4b");
    std::fs::write(&path, vec![1_u8; 1000]).unwrap();

    let first = private_audio_with_range(&path, root.path(), None).await;
    assert_eq!(first.status(), StatusCode::PARTIAL_CONTENT);
    let validator = first.headers()[super::ETAG].to_str().unwrap().to_string();
    assert!(!validator.starts_with("W/"));

    let resumed = private_audio_with_range(&path, root.path(), Some(&validator)).await;
    assert_eq!(resumed.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        resumed.headers()[axum::http::header::CONTENT_RANGE],
        "bytes 600-999/1000"
    );

    // Same length, later modification time: a rewrite in place.
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, vec![2_u8; 1000]).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime + std::time::Duration::from_secs(5))
        .unwrap();
    let changed = private_audio_with_range(&path, root.path(), Some(&validator)).await;
    assert_eq!(changed.status(), StatusCode::OK);
    assert!(
        changed
            .headers()
            .get(axum::http::header::CONTENT_RANGE)
            .is_none()
    );
    assert_ne!(changed.headers()[super::ETAG], validator.as_str());
    assert_eq!(
        axum::body::to_bytes(changed.into_body(), usize::MAX)
            .await
            .unwrap()
            .as_ref(),
        vec![2_u8; 1000].as_slice()
    );

    // A weak tag or a date never matches, so the full file goes out.
    for stale in [
        format!("W/{validator}"),
        "Wed, 09 Dec 2026 00:00:00 GMT".to_string(),
    ] {
        let response = private_audio_with_range(&path, root.path(), Some(&stale)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }
}

/// A companion too large to hash has no validator, so `If-Range` can never
/// match and the whole file is sent.
#[tokio::test]
async fn if_range_without_a_validator_sends_the_whole_file() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("large.pdf");
    std::fs::File::create(&path)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::RANGE,
        HeaderValue::from_static("bytes=0-0"),
    );
    headers.insert(
        axum::http::header::IF_RANGE,
        HeaderValue::from_static("\"anything\""),
    );
    let response = super::serve_file_response(
        &path,
        &[root.path()],
        headers,
        None,
        super::FileCaching::Revalidated,
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(super::ETAG).is_none());
}

/// A same-sized rewrite that keeps the previous modification time must not
/// answer 304. Length and mtime can both stay put across that rewrite; the
/// bytes are what the client is caching.
#[tokio::test]
async fn revalidated_etag_tracks_bytes_when_mtime_and_length_stay_put() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.sync.json");
    let original = br#"{"start":0.0}"#;
    std::fs::write(&path, original).unwrap();
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

    let first = super::serve_file_response(
        &path,
        &[root.path()],
        HeaderMap::new(),
        None,
        super::FileCaching::Revalidated,
    )
    .await
    .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let etag = first.headers()[super::ETAG].to_str().unwrap().to_string();
    assert_eq!(
        axum::body::to_bytes(first.into_body(), usize::MAX)
            .await
            .unwrap()
            .as_ref(),
        original
    );

    let rewritten = br#"{"start":1.0}"#;
    assert_eq!(rewritten.len(), original.len());
    std::fs::write(&path, rewritten).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    let metadata = std::fs::metadata(&path).unwrap();
    assert_eq!(metadata.len(), original.len() as u64);
    assert_eq!(metadata.modified().unwrap(), mtime);

    let mut headers = HeaderMap::new();
    headers.insert(super::IF_NONE_MATCH, etag.parse().unwrap());
    let updated = super::serve_file_response(
        &path,
        &[root.path()],
        headers,
        None,
        super::FileCaching::Revalidated,
    )
    .await
    .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let new_etag = updated.headers()[super::ETAG].to_str().unwrap().to_string();
    assert_ne!(new_etag, etag);
    assert_eq!(
        axum::body::to_bytes(updated.into_body(), usize::MAX)
            .await
            .unwrap()
            .as_ref(),
        rewritten
    );

    let mut headers = HeaderMap::new();
    headers.insert(super::IF_NONE_MATCH, new_etag.parse().unwrap());
    let cached = super::serve_file_response(
        &path,
        &[root.path()],
        headers,
        None,
        super::FileCaching::Revalidated,
    )
    .await
    .unwrap();
    assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(cached.headers()[super::ETAG], new_etag);
    assert!(
        axum::body::to_bytes(cached.into_body(), usize::MAX)
            .await
            .unwrap()
            .is_empty()
    );

    // A timestamp bump that does not change the bytes is the same representation.
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime + std::time::Duration::from_secs(30))
        .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(super::IF_NONE_MATCH, new_etag.parse().unwrap());
    let untouched = super::serve_file_response(
        &path,
        &[root.path()],
        headers,
        None,
        super::FileCaching::Revalidated,
    )
    .await
    .unwrap();
    assert_eq!(untouched.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(untouched.headers()[super::ETAG], new_etag);
}

#[tokio::test]
async fn empty_file_without_range_returns_empty_200() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("empty.txt");
    std::fs::write(&path, []).unwrap();

    let response = super::serve_file_response(
        &path,
        &[root.path()],
        HeaderMap::new(),
        None,
        super::FileCaching::Private,
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[axum::http::header::CONTENT_LENGTH], "0");
}

#[test]
fn contained_file_open_accepts_regular_files_and_rejects_outside_files() {
    let approved = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let inside_path = approved.path().join("track.mp3");
    let outside_path = outside.path().join("secret.txt");
    std::fs::write(&inside_path, b"audio").unwrap();
    std::fs::write(&outside_path, b"secret").unwrap();

    let roots = [approved.path().to_path_buf()];
    let (_, metadata) = super::open_contained_file(&inside_path, &roots).unwrap();
    assert_eq!(metadata.len(), 5);
    assert!(super::open_contained_file(&outside_path, &roots).is_err());
}

#[cfg(unix)]
#[test]
fn contained_file_open_rejects_post_scan_symlink_substitution() {
    use std::os::unix::fs::symlink;

    let approved = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let cached_path = approved.path().join("track.mp3");
    let secret_path = outside.path().join("secret.txt");
    std::fs::write(&cached_path, b"audio").unwrap();
    std::fs::write(&secret_path, b"secret").unwrap();

    std::fs::remove_file(&cached_path).unwrap();
    symlink(&secret_path, &cached_path).unwrap();

    let roots = [approved.path().to_path_buf()];
    assert!(super::open_contained_file(&cached_path, &roots).is_err());
}

#[test]
fn activity_delta_ignores_seeks_and_caps_impossible_movement() {
    let previous = super::Progress {
        recording: None,
        book_id: "book".to_string(),
        track_id: "track".to_string(),
        position_seconds: 100.0,
        book_position_seconds: 100.0,
        duration_seconds: Some(1000.0),
        updated_at: "1000".to_string(),
        finished_override: None,
    };
    let saved = super::Progress {
        position_seconds: 700.0,
        book_position_seconds: 700.0,
        updated_at: "1002".to_string(),
        ..previous.clone()
    };

    assert_eq!(
        super::plausible_listened_delta(Some(&previous), &saved, true),
        0.0
    );
    assert_eq!(
        super::plausible_listened_delta(Some(&previous), &saved, false),
        9.2
    );
    assert_eq!(super::plausible_listened_delta(None, &saved, false), 0.0);
}

#[test]
fn restarting_a_finished_book_clears_the_completion_override() {
    let finished = super::Progress {
        recording: None,
        book_id: "book".to_string(),
        track_id: "track".to_string(),
        position_seconds: 3_600.0,
        book_position_seconds: 3_600.0,
        duration_seconds: Some(3_600.0),
        updated_at: "1000".to_string(),
        finished_override: Some(true),
    };

    // A deliberate jump back to the opening is a re-listen.
    assert_eq!(
        super::carried_finished_override(Some(&finished), 4.0, true),
        None
    );
    // Ordinary playback reports near zero cannot erase the choice, and a
    // deliberate seek elsewhere in the book keeps it.
    assert_eq!(
        super::carried_finished_override(Some(&finished), 4.0, false),
        Some(true)
    );
    assert_eq!(
        super::carried_finished_override(Some(&finished), 1_800.0, true),
        Some(true)
    );
    // An explicit "unfinished" is never turned back into "no choice".
    let unfinished = super::Progress {
        finished_override: Some(false),
        ..finished
    };
    assert_eq!(
        super::carried_finished_override(Some(&unfinished), 4.0, true),
        Some(false)
    );
}

#[test]
fn explicit_completion_overrides_position_without_moving_it() {
    assert!(matches!(
        super::book_progress_status(Some(1000.0), Some(900.0), 100.0, Some(true)),
        super::BookProgressStatus::Finished
    ));
    assert!(matches!(
        super::book_progress_status(Some(1000.0), Some(0.0), 1000.0, Some(false)),
        super::BookProgressStatus::InProgress
    ));
    assert!(matches!(
        super::book_progress_status(Some(1000.0), Some(0.0), 1000.0, None),
        super::BookProgressStatus::Finished
    ));
}

/// Older stores opened with a synthetic "everything before tracking started"
/// bucket, estimated from how far into each book a reader had reached. It
/// conflated ground covered with time spent listening, so it must not survive
/// the move into the database either.
#[test]
fn the_legacy_position_estimate_is_dropped_when_an_installation_is_imported() {
    let root = tempfile::tempdir().unwrap();
    let layout = legacy_data_dir(root.path());
    let data_dir = root.path().join("data");
    std::fs::write(
        &layout.activity,
        serde_json::json!({
            "reader": {
                "2026-07-23": 600.0,
                // Fifty hours the reader never demonstrably spent listening.
                super::ACTIVITY_BASELINE_KEY: 180_000.0,
            }
        })
        .to_string(),
    )
    .unwrap();

    let database_path = data_dir.join("operalibre.db");
    super::migrate_if_needed(&database_path, &data_dir, &layout).unwrap();

    let connection = super::db::open(&database_path).unwrap();
    let store = super::read_activity_rows(&connection).unwrap();
    let reader = &store.by_user["reader"];
    assert_eq!(reader.len(), 1);
    assert_eq!(reader["2026-07-23"], 600.0);
    assert!(!reader.contains_key(super::ACTIVITY_BASELINE_KEY));
}

#[test]
fn reached_position_never_exceeds_the_books_real_length() {
    let book = book_with_tracks(
        Some(3_600.0),
        vec![track_with_duration("track", 0, Some(3_600.0))],
    );
    let progress = super::Progress {
        recording: None,
        book_id: book.id.clone(),
        track_id: "track".to_string(),
        position_seconds: 3_600.0,
        // A client that reported a whole-book position for a book whose
        // track durations it could not read. Left unclamped this alone
        // would add ten hours to the all-time total, permanently.
        book_position_seconds: 36_000.0,
        duration_seconds: Some(3_600.0),
        updated_at: "1000".to_string(),
        finished_override: None,
    };
    assert_eq!(super::reached_position_seconds(&book, &progress), 3_600.0);

    let negative = super::Progress {
        position_seconds: 0.0,
        book_position_seconds: -50.0,
        ..progress
    };
    assert_eq!(super::reached_position_seconds(&book, &negative), 0.0);
}

#[test]
fn activity_days_follow_the_listeners_clock_not_the_servers() {
    // 2026-08-04T02:30:00Z is still the evening of the 3rd in Los Angeles.
    let utc_evening = 1_785_810_600i64;
    let day_utc = utc_evening.div_euclid(86_400);
    let day_pacific = (utc_evening + -7 * 60 * 60).div_euclid(86_400);
    assert_eq!(super::days_to_ymd(day_utc), "2026-08-04");
    assert_eq!(super::days_to_ymd(day_pacific), "2026-08-03");

    assert_eq!(super::sanitized_tz_offset_minutes(Some(-420)), -420);
    assert_eq!(super::sanitized_tz_offset_minutes(None), 0);
    // Outside the real range of UTC offsets, so the calendar is not moved.
    assert_eq!(super::sanitized_tz_offset_minutes(Some(-100_000)), 0);
    assert_eq!(super::sanitized_tz_offset_minutes(Some(1_440)), 0);
}

#[test]
fn streak_calendar_starts_on_a_monday_and_covers_today() {
    // 2026-08-04 is a Tuesday.
    let today = super::ymd_to_days("2026-08-04").unwrap();
    let calendar = super::build_streak_calendar(&std::collections::BTreeMap::new(), 8, today);

    assert_eq!(calendar.len(), 56);
    // The label column is a fixed Monday-to-Sunday, so every seventh cell
    // starting at zero has to actually be a Monday.
    assert_eq!(calendar[0].date, "2026-06-15");
    for index in (0..56).step_by(7) {
        let day = super::ymd_to_days(&calendar[index].date).unwrap();
        assert_eq!(
            super::weekday_from_monday(day),
            0,
            "{}",
            calendar[index].date
        );
    }
    assert!(calendar.iter().any(|day| day.date == "2026-08-04"));
}

#[test]
fn streaks_are_measured_against_the_listeners_today() {
    let today = super::ymd_to_days("2026-08-04").unwrap();
    let activity = std::collections::BTreeMap::from([
        ("2026-08-02".to_string(), 600.0),
        ("2026-08-03".to_string(), 600.0),
        ("2026-08-04".to_string(), 600.0),
        // Below the 30 second floor, so it neither counts nor bridges.
        ("2026-07-20".to_string(), 10.0),
        ("2026-07-18".to_string(), 600.0),
    ]);
    assert_eq!(super::compute_streaks(&activity, today), (3, 3));

    // A week later the run is over and nothing is current.
    assert_eq!(super::compute_streaks(&activity, today + 7).0, 0);
}

#[test]
fn normalize_asin_accepts_only_audible_ids() {
    assert_eq!(
        normalize_asin(" B002v1of70 "),
        Some("B002V1OF70".to_string())
    );
    // Audible sells plenty of titles under an ISBN-10 rather than a
    // B-prefixed ASIN; these are ordinary owned books, not bad input.
    assert_eq!(normalize_asin("125077795x"), Some("125077795X".to_string()));
    assert_eq!(normalize_asin("1705009050"), Some("1705009050".to_string()));
    assert_eq!(normalize_asin("1234567891"), None);
    assert_eq!(normalize_asin("Unabridged"), None);
    assert_eq!(normalize_asin("B002V1OF7"), None);
    assert_eq!(normalize_asin("B002V1OF701"), None);
    assert_eq!(normalize_asin("B002V1OF7!"), None);
    assert_eq!(normalize_asin("../../etc/pw"), None);
}

#[test]
fn normalize_guessed_asin_still_requires_the_b_prefix() {
    assert_eq!(
        normalize_guessed_asin("B002V1OF70"),
        Some("B002V1OF70".to_string())
    );
    // Ten letters, and a very common file-name suffix.
    assert_eq!(normalize_guessed_asin("Unabridged"), None);
    assert_eq!(normalize_guessed_asin("125077795X"), None);
}

#[test]
fn parse_origin_list_splits_and_normalizes() {
    assert_eq!(
        parse_origin_list("https://a.example/, http://b.example:5173 ,,".to_string()),
        vec![
            "https://a.example".to_string(),
            "http://b.example:5173".to_string()
        ]
    );
    assert!(parse_origin_list("  ".to_string()).is_empty());
}

#[test]
fn if_none_match_recognizes_matching_etags() {
    let etag = bytes_etag(b"cover-bytes");
    assert!(etag.starts_with('"') && etag.ends_with('"'));

    let mut headers = HeaderMap::new();
    headers.insert(super::IF_NONE_MATCH, etag.parse().unwrap());
    assert!(if_none_match_matches(&headers, &etag));

    let mut weak = HeaderMap::new();
    weak.insert(
        super::IF_NONE_MATCH,
        format!("W/{etag}, \"other\"").parse().unwrap(),
    );
    assert!(if_none_match_matches(&weak, &etag));

    let mut star = HeaderMap::new();
    star.insert(super::IF_NONE_MATCH, "*".parse().unwrap());
    assert!(if_none_match_matches(&star, &etag));

    let mut mismatch = HeaderMap::new();
    mismatch.insert(super::IF_NONE_MATCH, "\"different\"".parse().unwrap());
    assert!(!if_none_match_matches(&mismatch, &etag));
    assert!(!if_none_match_matches(&HeaderMap::new(), &etag));
}

#[test]
fn login_throttle_key_is_bounded() {
    let long_name = "A".repeat(10_000);
    let key = super::login_throttle_key(&long_name);
    assert_eq!(
        key.chars().count(),
        "user:".len() + super::LOGIN_THROTTLE_KEY_MAX_CHARS
    );
    assert_eq!(super::login_throttle_key(" Reader "), "user: reader ");
}

#[test]
fn proxy_client_addresses_are_trusted_only_from_loopback() {
    let mut headers = super::HeaderMap::new();
    headers.insert("x-forwarded-for", "127.0.0.1, 203.0.113.8".parse().unwrap());
    assert_eq!(
        super::request_client_ip("127.0.0.1:4000".parse().unwrap(), &headers),
        "203.0.113.8".parse::<std::net::IpAddr>().unwrap()
    );
    assert_eq!(
        super::request_client_ip("198.51.100.4:4000".parse().unwrap(), &headers),
        "198.51.100.4".parse::<std::net::IpAddr>().unwrap()
    );

    // The same two peers, as a listener on `::` sees them.
    assert_eq!(
        super::request_client_ip("[::ffff:127.0.0.1]:4000".parse().unwrap(), &headers),
        "203.0.113.8".parse::<std::net::IpAddr>().unwrap()
    );
    assert_eq!(
        super::request_client_ip("[::ffff:198.51.100.4]:4000".parse().unwrap(), &headers),
        "198.51.100.4".parse::<std::net::IpAddr>().unwrap()
    );

    // A proxy that adds its own line rather than merging leaves the client's
    // forged line first; the proxy's observed address is still the one used.
    let mut headers = super::HeaderMap::new();
    headers.append("x-forwarded-for", "192.0.2.1".parse().unwrap());
    headers.append("x-forwarded-for", "10.0.0.5, 203.0.113.9".parse().unwrap());
    assert_eq!(
        super::request_client_ip("127.0.0.1:4000".parse().unwrap(), &headers),
        "203.0.113.9".parse::<std::net::IpAddr>().unwrap()
    );
    assert_eq!(
        super::request_client_ip("198.51.100.4:4000".parse().unwrap(), &headers),
        "198.51.100.4".parse::<std::net::IpAddr>().unwrap()
    );
}

#[test]
fn session_cookies_require_https() {
    let cookie = super::session_cookie("token", true);
    assert!(cookie.contains("; Secure;"));
    assert!(cookie.contains("; HttpOnly;"));
    assert!(cookie.contains("; SameSite=Lax"));

    let lan_cookie = super::session_cookie("token", false);
    assert!(!lan_cookie.contains("; Secure"));
    assert!(lan_cookie.contains("; HttpOnly;"));
}

#[test]
fn cookie_csrf_requires_the_target_or_an_explicit_origin() {
    let mut headers = super::HeaderMap::new();
    headers.insert(super::HOST, "books.example.com".parse().unwrap());
    headers.insert(super::ORIGIN, "https://books.example.com".parse().unwrap());
    assert!(super::cookie_request_origin_allowed(
        &std::collections::HashSet::new(),
        &headers
    ));

    headers.insert(super::ORIGIN, "https://evil.example.com".parse().unwrap());
    assert!(!super::cookie_request_origin_allowed(
        &std::collections::HashSet::new(),
        &headers
    ));

    let configured = std::collections::HashSet::from(["https://reader.example.net".to_string()]);
    headers.insert(super::ORIGIN, "https://reader.example.net".parse().unwrap());
    assert!(super::cookie_request_origin_allowed(&configured, &headers));

    headers.remove(super::ORIGIN);
    assert!(!super::cookie_request_origin_allowed(&configured, &headers));
}

#[test]
fn csrf_origins_hold_only_configured_origins() {
    let origins = super::build_csrf_allowed_origins(&["HTTPS://Reader.Example.NET/".to_string()]);
    assert_eq!(
        origins,
        std::collections::HashSet::from(["https://reader.example.net".to_string()])
    );
}

#[test]
fn password_lengths_are_bounded() {
    assert!(super::validate_password(&"x".repeat(super::MIN_PASSWORD_CHARS)).is_ok());
    assert!(super::validate_password(&"x".repeat(super::MIN_PASSWORD_CHARS - 1)).is_err());
    assert!(super::validate_password(&"x".repeat(super::MAX_PASSWORD_CHARS + 1)).is_err());
}

#[test]
fn stored_password_hashes_keep_verifying_across_argon2_upgrades() {
    // Written by argon2 0.5.3 with the default parameters. Every existing
    // account holds a hash like this, so a crate upgrade must still accept it.
    let stored = "$argon2id$v=19$m=19456,t=2,p=1$0jA1wa7HSpYyTt+A36Tk8g$uHCtHp/ZxgYcV0/Fkg4kCSufUf0oyNhPmtRmUuLGRHQ";
    let passphrase = ["correct", "horse", "battery", "staple"].join(" ");
    let wrong_passphrase = format!("{passphrase}r");
    assert!(super::verify_password(&passphrase, stored));
    assert!(!super::verify_password(&wrong_passphrase, stored));

    let fresh = super::hash_password_production(&passphrase).unwrap();
    assert!(fresh.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
    assert!(super::verify_password(&passphrase, &fresh));
}

#[test]
fn deployment_profiles_choose_safe_defaults() {
    assert_eq!(
        super::DeploymentMode::parse("local")
            .unwrap()
            .default_host(),
        "127.0.0.1"
    );
    assert_eq!(
        super::DeploymentMode::parse("lan").unwrap().default_host(),
        "0.0.0.0"
    );
    assert!(
        super::DeploymentMode::parse("proxy")
            .unwrap()
            .secure_cookies()
    );
    assert!(!super::DeploymentMode::Lan.secure_cookies());
    assert!(super::DeploymentMode::Proxy.setup_token_required());
    assert!(!super::DeploymentMode::Lan.setup_token_required());
    assert!(!super::DeploymentMode::Local.setup_token_required());
    assert!(super::DeploymentMode::parse("public").is_err());

    let (legacy_mode, legacy_host) =
        super::resolve_deployment_settings(None, Some("0.0.0.0".to_string())).unwrap();
    assert_eq!(legacy_mode, super::DeploymentMode::Lan);
    assert_eq!(legacy_host.to_string(), "0.0.0.0");

    let (lan_mode, lan_host) =
        super::resolve_deployment_settings(Some("lan".to_string()), None).unwrap();
    assert_eq!(lan_mode, super::DeploymentMode::Lan);
    assert_eq!(lan_host.to_string(), "0.0.0.0");

    for (host, mode) in [
        ("::", super::DeploymentMode::Lan),
        ("::1", super::DeploymentMode::Local),
    ] {
        assert_eq!(
            super::resolve_deployment_settings(None, Some(host.to_string())).unwrap(),
            (mode, host.parse().unwrap())
        );
    }

    assert!(
        super::resolve_deployment_settings(Some("proxy".to_string()), Some("0.0.0.0".to_string()))
            .is_err()
    );
}

#[test]
fn setup_tokens_are_bounded_and_expire() {
    let token = super::SetupToken::new("one-time-secret", 100);
    assert!(token.matches("one-time-secret", 100));
    assert!(!token.matches("wrong-secret", 100));
    assert!(!token.matches(
        "one-time-secret",
        100 + super::SETUP_TOKEN_LIFETIME_SECONDS + 1
    ));
}

#[test]
fn transfer_limits_are_configurable_and_bounded() {
    let mut values = std::collections::HashMap::new();
    assert_eq!(
        super::config_gib_limit(&values, "max_upload_gib", 20).unwrap(),
        Some(20 * super::GIBIBYTE_BYTES)
    );

    values.insert("max_upload_gib".to_string(), "0".to_string());
    assert_eq!(
        super::config_gib_limit(&values, "max_upload_gib", 20).unwrap(),
        None
    );
    values.insert("max_upload_gib".to_string(), "2".to_string());
    assert_eq!(
        super::config_gib_limit(&values, "max_upload_gib", 20).unwrap(),
        Some(2 * super::GIBIBYTE_BYTES)
    );

    values.insert(
        "max_concurrent_book_downloads".to_string(),
        "32".to_string(),
    );
    assert_eq!(
        super::config_bounded_usize(&values, "max_concurrent_book_downloads", 1, 1, 32).unwrap(),
        32
    );
    values.insert(
        "max_concurrent_book_downloads".to_string(),
        "33".to_string(),
    );
    assert!(
        super::config_bounded_usize(&values, "max_concurrent_book_downloads", 1, 1, 32).is_err()
    );

    assert!(super::download_volume_has_capacity(30, 20, 10));
    assert!(!super::download_volume_has_capacity(29, 20, 10));
    assert!(!super::download_volume_has_capacity(u64::MAX, u64::MAX, 1));
}

#[test]
fn query_tokens_are_limited_to_read_only_media_routes() {
    use super::Method;

    assert!(super::query_token_allowed(
        &Method::GET,
        "/api/books/book/cover"
    ));
    assert!(super::query_token_allowed(
        &Method::GET,
        "/api/books/book/tracks/track/stream"
    ));
    assert!(super::query_token_allowed(
        &Method::GET,
        "/api/libation/covers/picture"
    ));
    assert!(super::query_token_allowed(&Method::GET, "/api/opds"));
    assert!(super::query_token_allowed(&Method::GET, "/api/opds/books"));
    assert!(super::query_token_allowed(
        &Method::GET,
        "/abs/api/books/book/cover"
    ));
    assert!(super::query_token_allowed(
        &Method::GET,
        "/abs/api/books/book/tracks/track/stream"
    ));
    // The reader in the phone apps fetches the ebook and its sync map with
    // the media token: no cookie, and a plain fetch carries no bearer.
    assert!(super::query_token_allowed(
        &Method::GET,
        "/api/books/book/companions/file"
    ));
    assert!(super::query_token_allowed(
        &Method::GET,
        "/api/books/book/sync"
    ));
    assert!(!super::query_token_allowed(
        &Method::GET,
        "/api/books/book/sync/generate"
    ));
    assert!(!super::query_token_allowed(&Method::GET, "/api/users"));
    assert!(!super::query_token_allowed(
        &Method::DELETE,
        "/api/books/book/download"
    ));
}

#[test]
fn media_credentials_are_distinct_from_session_credentials() {
    let session = "secret-session-token";
    let media = super::media_token_for_session(session);
    assert_ne!(media, session);
    assert_eq!(media, super::media_token_for_session(session));
    assert_ne!(media, super::media_token_for_session("another-session"));
}

#[test]
fn login_throttle_locks_after_max_failures() {
    let now = 10_000;
    let below_limit = LoginThrottle {
        failures: super::LOGIN_MAX_FAILURES - 1,
        last_failure: now,
        run: 0,
    };
    assert!(!below_limit.is_locked(now, super::LOGIN_MAX_FAILURES));

    let at_limit = LoginThrottle {
        failures: super::LOGIN_MAX_FAILURES,
        last_failure: now,
        run: 0,
    };
    assert!(at_limit.is_locked(now, super::LOGIN_MAX_FAILURES));
    assert!(at_limit.is_locked(
        now + super::LOGIN_LOCKOUT_SECONDS - 1,
        super::LOGIN_MAX_FAILURES
    ));
    assert!(!at_limit.is_locked(
        now + super::LOGIN_LOCKOUT_SECONDS,
        super::LOGIN_MAX_FAILURES
    ));
    assert!(at_limit.is_stale(now + super::LOGIN_LOCKOUT_SECONDS));
}

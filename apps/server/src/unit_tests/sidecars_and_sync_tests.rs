use super::*;

/// A book catalogued with one sidecar track beside its two real ones, and the
/// real files the next scan will see.
fn catalogue_book_with_sidecars(
    root: &std::path::Path,
) -> (super::LibraryIdentityStore, String, [std::path::PathBuf; 2]) {
    let one = write_book(root, "Book", "01.mp3", b"chapter one audio");
    let two = write_book(root, "Book", "02.mp3", b"chapter two audio");
    let junk = write_book(root, "Book", "._01.mp3", b"appledouble one");
    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Book",
            &[junk, one.clone(), two.clone()],
        )],
    );
    (identities, before[0].0.clone(), [one, two])
}

fn migrate_sidecar_fixture(
    identities: &super::LibraryIdentityStore,
    present_in_last_scan: bool,
) -> super::LibraryIdentityStore {
    let books = identities
        .books
        .iter()
        .map(|book| {
            serde_json::json!({
                "fingerprint": book.fingerprint,
                "bookId": book.book_id,
                "paths": book.paths.iter().map(|path| &path.relative_path).collect::<Vec<_>>(),
                "tracks": book.tracks.iter().map(|track| serde_json::json!({
                    "fingerprint": track.fingerprint,
                    "trackId": track.track_id,
                    "paths": track.paths.iter().map(|path| &path.relative_path).collect::<Vec<_>>()
                })).collect::<Vec<_>>()
            })
        })
        .collect::<Vec<_>>();
    let mut cache = serde_json::Map::new();
    if present_in_last_scan {
        for book in &identities.books {
            for track in &book.tracks {
                for path in &track.paths {
                    cache.insert(
                        path.relative_path.clone(),
                        serde_json::json!({
                            "fingerprint": track.fingerprint, "size": 42, "modifiedMs": 7
                        }),
                    );
                }
            }
        }
    }
    let legacy = serde_json::json!({ "books": books, "fingerprintCache": cache });
    let loaded = super::parse_library_identities(&legacy.to_string()).unwrap();
    assert!(loaded.migrated);
    loaded.store
}

#[test]
fn sidecar_cleanup_preserves_legacy_book_and_track_ids_on_the_first_scan() {
    let root = tempfile::tempdir().unwrap();
    let (identities, book_id, real) = catalogue_book_with_sidecars(root.path());
    let real_ids = identities.books[0].tracks[1..]
        .iter()
        .map(|track| track.track_id.clone())
        .collect::<Vec<_>>();
    let mut migrated = migrate_sidecar_fixture(&identities, true);
    assert_eq!(migrated.books[0].last_seen_scan, 0);

    let after = resolve_scan(&mut migrated, &[IdentityFixture::read("Book", &real)]);
    assert_eq!(after[0], (book_id, real_ids));
    assert_eq!(migrated.books.len(), 1);
    assert_eq!(migrated.books[0].tracks.len(), 2);
    let again = resolve_scan(&mut migrated, &[IdentityFixture::read("Book", &real)]);
    assert_eq!(again, after);
}

#[test]
fn sidecar_cleanup_rejects_a_missing_real_track_in_both_identity_formats() {
    for legacy in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (mut identities, book_id, real) = catalogue_book_with_sidecars(root.path());
        if legacy {
            identities = migrate_sidecar_fixture(&identities, true);
        }
        let old_tracks = identities.books[0].tracks.len();
        let after = resolve_scan(
            &mut identities,
            &[IdentityFixture::read("Book", &real[..1])],
        );
        assert_ne!(
            after[0].0, book_id,
            "legacy={legacy}: a real chapter is missing"
        );
        assert_eq!(identities.books[0].tracks.len(), old_tracks);
    }
}

#[test]
fn sidecar_cleanup_does_not_revive_unconfirmed_legacy_identities() {
    for (present, already_scanned) in [(false, false), (true, true)] {
        let root = tempfile::tempdir().unwrap();
        let (identities, book_id, real) = catalogue_book_with_sidecars(root.path());
        let mut migrated = migrate_sidecar_fixture(&identities, present);
        if already_scanned {
            // The book was absent from the first scan after migration.
            resolve_scan(&mut migrated, &[]);
        }
        let after = resolve_scan(&mut migrated, &[IdentityFixture::read("Book", &real)]);
        assert_ne!(after[0].0, book_id, "a legacy path alone is not enough");
    }
}

#[test]
fn sidecar_cleanup_leaves_ambiguous_legacy_candidates_unclaimed() {
    let root = tempfile::tempdir().unwrap();
    let (mut identities, book_id, real) = catalogue_book_with_sidecars(root.path());
    let mut duplicate = identities.books[0].clone();
    duplicate.book_id = "another-identity".to_string();
    identities.books.push(duplicate);
    let mut migrated = migrate_sidecar_fixture(&identities, true);
    let after = resolve_scan(&mut migrated, &[IdentityFixture::read("Book", &real)]);
    assert_ne!(after[0].0, book_id);
    assert_ne!(after[0].0, "another-identity");
}

/// Without a sidecar track to explain it, a folder that lost a track is a
/// different book, exactly as before.
#[test]
fn a_book_that_lost_a_real_track_still_gets_a_new_identity() {
    let root = tempfile::tempdir().unwrap();
    let one = write_book(root.path(), "Book", "01.mp3", b"chapter one audio");
    let two = write_book(root.path(), "Book", "02.mp3", b"chapter two audio");
    let three = write_book(root.path(), "Book", "03.mp3", b"chapter three audio");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Book",
            &[one.clone(), two.clone(), three],
        )],
    );
    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", &[one, two])],
    );
    assert_ne!(after[0].0, before[0].0);
}

/// Every scanned track must already belong to the identity. A track with a
/// fingerprint it has never seen means the content changed, not just the junk.
#[test]
fn sidecar_carry_over_closes_when_a_scanned_track_is_unknown() {
    let root = tempfile::tempdir().unwrap();
    let (mut identities, book_id, real) = catalogue_book_with_sidecars(root.path());
    std::fs::write(&real[1], b"chapter two, replaced by another recording").unwrap();

    let after = resolve_scan(&mut identities, &[IdentityFixture::read("Book", &real)]);
    assert_ne!(after[0].0, book_id);
}

/// A scanned track that is known by fingerprint but sits at another path is
/// not the file the listener was playing.
#[test]
fn sidecar_carry_over_closes_when_a_known_track_sits_at_another_path() {
    let root = tempfile::tempdir().unwrap();
    let (mut identities, book_id, real) = catalogue_book_with_sidecars(root.path());
    let mut fixture = IdentityFixture::read("Book", &real);
    fixture.track_aliases[1] = "Book/elsewhere.mp3".into();

    let after = resolve_scan(&mut identities, &[fixture]);
    assert_ne!(after[0].0, book_id);
}

#[test]
fn sidecar_carry_over_closes_once_the_identity_is_stale() {
    let root = tempfile::tempdir().unwrap();
    let (mut identities, book_id, real) = catalogue_book_with_sidecars(root.path());
    identities.scan_counter += super::PATH_TIER_STALE_AFTER_SCANS + 1;

    let after = resolve_scan(&mut identities, &[IdentityFixture::read("Book", &real)]);
    assert_ne!(after[0].0, book_id);
}

/// The carry-over is for a book whose sidecars vanished, not for one that
/// still exists elsewhere. Here the old digest is present twice at other
/// locations, so no pass can pick one of them, but the identity is plainly
/// alive and a bare folder at its old path must not take it.
#[test]
fn sidecar_carry_over_closes_when_the_identity_is_alive_elsewhere() {
    let root = tempfile::tempdir().unwrap();
    let one = write_book(root.path(), "Book", "01.mp3", b"chapter one audio");
    let junk = write_book(root.path(), "Book", "._01.mp3", b"appledouble one");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", &[junk.clone(), one.clone()])],
    );
    let copy = |folder: &str| {
        let one = write_book(root.path(), folder, "01.mp3", b"chapter one audio");
        let junk = write_book(root.path(), folder, "._01.mp3", b"appledouble one");
        IdentityFixture::read(folder, &[junk, one])
    };
    let bare = IdentityFixture::read("Book", &[one]);

    let after = resolve_scan(&mut identities, &[bare, copy("Copy A"), copy("Copy B")]);
    assert_ne!(after[0].0, before[0].0, "the bare folder does not claim it");
}

/// A faststart remux preserves duration exactly; a different book at the same
/// path does not. That is what separates the two cases the path-only tier
/// otherwise cannot tell apart.
#[test]
fn the_path_tier_rejects_a_replacement_with_a_different_runtime() {
    let root = tempfile::tempdir().unwrap();
    let track = write_book(root.path(), "Book", "01.m4b", b"original container");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
    );

    // Same path, same filename, different bytes — but eleven hours instead of
    // one. This is a replacement, not a remux.
    std::fs::write(&track, b"an entirely different audiobook").unwrap();
    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(39_600.0)],
    );
    assert_ne!(
        after[0].0, before[0].0,
        "content of a different length must not inherit the identity"
    );

    // The remux case, by contrast, is carried.
    let root = tempfile::tempdir().unwrap();
    let track = write_book(root.path(), "Book", "01.m4b", b"trailing moov");
    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
    );
    std::fs::write(&track, b"leading moov, different bytes entirely").unwrap();
    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
    );
    assert_eq!(
        after[0].0, before[0].0,
        "a remux keeps its duration, and its identity"
    );
}

/// A library that really did shrink must not be stranded. The gate withholds
/// the first observations and accepts the reduction once it is confirmed.
#[test]
fn a_repeated_shrink_is_eventually_accepted() {
    let mut identities = super::LibraryIdentityStore::default();
    identities.manifests.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::RootManifest {
            book_fingerprints: (0..100).map(|index| format!("fp{index}")).collect(),
            scan: 1,
        },
    );
    let root = std::path::Path::new("/library");

    for observation in 1..super::SHRINK_CONFIRMATIONS {
        let verdict = super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(20),
            &[],
            root,
        );
        assert!(!verdict.commits(), "observation {observation} is withheld");
        match verdict {
            super::ScanVerdict::Withhold {
                record_shrink: Some((count, signature)),
            } => {
                let pending = identities
                    .pending_shrink
                    .entry(super::DEFAULT_ROOT_ID.to_string())
                    .or_default();
                pending.book_count = count;
                pending.signature = signature;
                pending.observations += 1;
            }
            _ => panic!("a shrink must be recorded so it can be confirmed"),
        }
    }

    assert!(
        super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(20),
            &[],
            root
        )
        .commits(),
        "a consistently reported reduction is accepted rather than stranding the library"
    );

    // A different count restarts the count: a flapping mount never confirms.
    assert!(
        !super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(5),
            &[],
            root
        )
        .commits(),
        "a different reduced count is not a confirmation of the previous one"
    );
}

/// A traversal failure says nothing about how big the library is, so it must
/// never count towards confirming a shrink.
#[test]
fn a_traversal_failure_does_not_confirm_a_shrink() {
    let mut identities = super::LibraryIdentityStore::default();
    identities.manifests.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::RootManifest {
            book_fingerprints: (0..100).map(|index| format!("fp{index}")).collect(),
            scan: 1,
        },
    );
    identities.pending_shrink.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::PendingShrink {
            book_count: 20,
            signature: super::scan_signature(&book_aliases(20)),
            observations: super::SHRINK_CONFIRMATIONS - 1,
        },
    );

    let verdict = super::assess_scan(
        &identities,
        super::DEFAULT_ROOT_ID,
        &book_aliases(20),
        &["I/O error".to_string()],
        std::path::Path::new("/library"),
    );
    assert!(!verdict.commits());
    assert!(
        matches!(
            verdict,
            super::ScanVerdict::Withhold {
                record_shrink: None
            }
        ),
        "an errored scan must not be counted as evidence of the library's size"
    );
}

/// Two files inside one book can share a fingerprint — an intro sting, a
/// silent gap, a duplicated chapter. Track ids sit on progress rows, so a
/// stored track id going to the wrong file moves a saved position within the
/// book.
///
/// The graph here is deliberately asymmetric: the first file has exactly one
/// candidate track, the second has two, and the single candidate is shared. A
/// symmetric graph does not distinguish the resolvers — both refuse it — so it
/// has to be this shape to guard the bug. Granting the certain claim would
/// consume the shared track and cascade the second file onto the remaining
/// one, which is precisely the order-dependent behaviour being prevented.
#[test]
fn a_track_two_files_can_claim_is_not_given_to_the_certain_one() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Book");
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("01.mp3");
    let second = dir.join("02.mp3");
    // Byte-identical, so both files carry one fingerprint.
    std::fs::write(&first, b"identical chapter bytes").unwrap();
    std::fs::write(&second, b"identical chapter bytes").unwrap();
    let shared_fingerprint = super::file_identity_fingerprint(&first).unwrap();

    // T1 has lived at both aliases; T2 only at the second. So "Book/01.mp3"
    // has one candidate and "Book/02.mp3" has two, with T1 in both.
    let track_one = super::TrackIdentity {
        fingerprint: shared_fingerprint.clone(),
        track_id: "track-one".to_string(),
        paths: vec![
            super::IdentityPath::new(super::DEFAULT_ROOT_ID, "Book/01.mp3"),
            super::IdentityPath::new(super::DEFAULT_ROOT_ID, "Book/02.mp3"),
        ],
    };
    let track_two = super::TrackIdentity {
        fingerprint: shared_fingerprint.clone(),
        track_id: "track-two".to_string(),
        paths: vec![super::IdentityPath::new(
            super::DEFAULT_ROOT_ID,
            "Book/02.mp3",
        )],
    };

    let fixture = IdentityFixture::read("Book", &[first.clone(), second.clone()]);
    let mut identities = super::LibraryIdentityStore {
        version: super::IDENTITY_FORMAT_VERSION,
        ..Default::default()
    };
    identities.books.push(super::BookIdentity {
        fingerprint: fixture.book_fingerprint.clone(),
        fingerprint_history: Vec::new(),
        book_id: "the-book".to_string(),
        paths: vec![super::IdentityPath::new(super::DEFAULT_ROOT_ID, "Book")],
        tracks: vec![track_one, track_two],
        last_seen_scan: 1,
        track_count: 2,
        duration_seconds: None,
        added_at: 0,
    });
    identities.scan_counter = 1;

    let resolved = resolve_scan(&mut identities, std::slice::from_ref(&fixture));
    let (book_id, track_ids) = resolved[0].clone();
    assert_eq!(book_id, "the-book", "the book itself still resolves");

    assert!(
        !track_ids.contains(&"track-one".to_string()),
        "a track two files can equally claim must not be granted to whichever asked first"
    );
    assert!(
        !track_ids.contains(&"track-two".to_string()),
        "and the cascade that would follow from granting it must not happen either"
    );
    assert_ne!(track_ids[0], track_ids[1], "two files, two distinct ids");
}

/// Two byte-identical books share a digest. Remuxing one of them must not be
/// blocked just because its twin still carries the original fingerprint.
#[test]
fn remuxing_one_of_two_identical_copies_keeps_its_identity() {
    let root = tempfile::tempdir().unwrap();
    let main = write_book(root.path(), "Dune", "01.m4b", b"identical bytes");
    let backup = write_book(root.path(), "Backup/Dune", "01.m4b", b"identical bytes");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[
            IdentityFixture::read("Dune", std::slice::from_ref(&main)).with_duration(3600.0),
            IdentityFixture::read("Backup/Dune", std::slice::from_ref(&backup))
                .with_duration(3600.0),
        ],
    );

    // Only the main copy is remuxed. Its bytes change; the backup's do not.
    std::fs::write(&main, b"faststart layout, same audio, other bytes").unwrap();
    let after = resolve_scan(
        &mut identities,
        &[
            IdentityFixture::read("Dune", std::slice::from_ref(&main)).with_duration(3600.0),
            IdentityFixture::read("Backup/Dune", std::slice::from_ref(&backup))
                .with_duration(3600.0),
        ],
    );

    assert_eq!(
        after[0].0, before[0].0,
        "the remuxed copy keeps its identity even though its twin still holds the old digest"
    );
    assert_eq!(after[1].0, before[1].0, "the untouched copy is unaffected");
}

/// A freshly minted identity is stamped with when it was added; rescanning
/// the same book afterwards must not disturb that stamp, since it is what the
/// "newest" sort orders by.
#[test]
fn a_new_book_is_stamped_with_its_addition_time_and_keeps_it_on_rescan() {
    let root = tempfile::tempdir().unwrap();
    let track = write_book(root.path(), "Book", "01.m4b", b"original container");

    let before_scan = super::unix_now_seconds();
    let mut identities = super::LibraryIdentityStore::default();
    resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
    );
    let after_scan = super::unix_now_seconds();

    let added_at = identities.books[0].added_at;
    assert!(
        added_at >= before_scan && added_at <= after_scan,
        "a newly minted identity is stamped with the time it was minted"
    );

    resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
    );
    assert_eq!(
        identities.books[0].added_at, added_at,
        "rescanning an unchanged book must not move its addition stamp"
    );
}

#[test]
fn historical_addition_dates_prefer_creation_and_handle_missing_or_invalid_dates() {
    use std::time::{Duration, UNIX_EPOCH};
    let old = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let recent = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let future = std::time::SystemTime::now() + Duration::from_secs(86400);
    assert_eq!(
        super::historical_file_time(Some(recent), Some(old)),
        Some(1_700_000_000)
    );
    assert_eq!(
        super::historical_file_time(None, Some(old)),
        Some(1_600_000_000)
    );
    assert_eq!(
        super::historical_file_time(Some(future), Some(old)),
        Some(1_600_000_000)
    );
    assert_eq!(
        super::historical_file_time(Some(UNIX_EPOCH), Some(old)),
        Some(1_600_000_000)
    );
    assert_eq!(super::historical_file_time(None, None), None);
}

#[test]
fn existing_books_recover_missing_addition_dates_once_and_persist_them() {
    let root = tempfile::tempdir().unwrap();
    let track = write_book(root.path(), "Book", "01.m4b", b"original container");
    let mut identities = super::LibraryIdentityStore::default();
    let scan = |store: &mut super::LibraryIdentityStore| {
        resolve_scan(
            store,
            &[IdentityFixture::read("Book", std::slice::from_ref(&track))],
        )
    };
    let original = scan(&mut identities);
    // Simulate a store written before added_at existed, including serde's default.
    let mut json = serde_json::to_value(&identities).unwrap();
    assert!(
        json["books"][0]
            .as_object_mut()
            .unwrap()
            .remove("addedAt")
            .is_some()
    );
    identities = serde_json::from_value(json).unwrap();
    assert_eq!(identities.books[0].added_at, 0);
    assert_eq!(scan(&mut identities), original);
    let recovered = identities.books[0].added_at;
    assert!(recovered > 0);
    let metadata = std::fs::metadata(&track).unwrap();
    assert_eq!(
        Some(recovered),
        super::historical_file_time(metadata.created().ok(), metadata.modified().ok())
    );
    identities = serde_json::from_slice(&serde_json::to_vec(&identities).unwrap()).unwrap();
    assert_eq!(identities.books[0].added_at, recovered);
    // An established date is authoritative even when file timestamps differ.
    identities.books[0].added_at = 1_600_000_000;
    scan(&mut identities);
    assert_eq!(identities.books[0].added_at, 1_600_000_000);
}

/// Unreadable tags look exactly like a replacement. Once a book's runtime is
/// known, a scan that cannot produce one must not be waved through the
/// path-only tier.
#[test]
fn the_path_tier_closes_when_a_known_duration_goes_missing() {
    let root = tempfile::tempdir().unwrap();
    let track = write_book(root.path(), "Book", "01.m4b", b"original container");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track)).with_duration(3600.0)],
    );

    std::fs::write(&track, b"different content, unreadable tags").unwrap();
    let after = resolve_scan(
        &mut identities,
        // No duration this time.
        &[IdentityFixture::read("Book", std::slice::from_ref(&track))],
    );
    assert_ne!(
        after[0].0, before[0].0,
        "a known duration that cannot be confirmed closes the path tier"
    );
}

/// "Three consecutive scans" has to mean three scans that actually saw the
/// library. A drive alternating between readable and unreadable must never
/// accumulate its way to confirming a reduction it never demonstrated.
#[test]
fn a_traversal_error_interrupts_a_shrink_run() {
    let mut identities = super::LibraryIdentityStore::default();
    identities.manifests.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::RootManifest {
            book_fingerprints: (0..100).map(|index| format!("fp{index}")).collect(),
            scan: 1,
        },
    );
    identities.pending_shrink.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::PendingShrink {
            book_count: 20,
            signature: super::scan_signature(&book_aliases(20)),
            observations: super::SHRINK_CONFIRMATIONS - 1,
        },
    );
    let root = std::path::Path::new("/library");

    // The errored scan clears the run rather than leaving it standing.
    let verdict = super::assess_scan(
        &identities,
        super::DEFAULT_ROOT_ID,
        &book_aliases(20),
        &["I/O error".to_string()],
        root,
    );
    assert!(matches!(
        verdict,
        super::ScanVerdict::Withhold {
            record_shrink: None
        }
    ));
    identities.pending_shrink.remove(super::DEFAULT_ROOT_ID);

    assert!(
        !super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(20),
            &[],
            root
        )
        .commits(),
        "after an interruption the run starts again rather than completing"
    );
}

/// An identity wanted by one certain group and one uncertain group is still
/// contested. Counting only the certain group's claim would hand it over on
/// evidence that is not actually exclusive.
///
/// The store is built by hand because the shape needed — one identity
/// remembering two aliases, a second identity sharing one of them and the same
/// digest — takes several scans to arrive at through the filesystem and is
/// clearer stated directly.
#[test]
fn an_identity_two_groups_can_claim_is_not_given_to_the_certain_one() {
    let shared = "shared-digest".to_string();
    let mut identities = super::LibraryIdentityStore {
        version: super::IDENTITY_FORMAT_VERSION,
        ..Default::default()
    };
    // I1 has lived at both aliases, so it is a candidate at either.
    identities.books.push(super::BookIdentity {
        fingerprint: shared.clone(),
        fingerprint_history: Vec::new(),
        book_id: "identity-one".to_string(),
        paths: vec![
            super::IdentityPath::new(super::DEFAULT_ROOT_ID, "X"),
            super::IdentityPath::new(super::DEFAULT_ROOT_ID, "Y"),
        ],
        tracks: Vec::new(),
        last_seen_scan: 1,
        track_count: 1,
        duration_seconds: Some(3600.0),
        added_at: 0,
    });
    // I2 sits at Y with the same digest, so Y has two candidates while X has one.
    identities.books.push(super::BookIdentity {
        fingerprint: shared.clone(),
        fingerprint_history: Vec::new(),
        book_id: "identity-two".to_string(),
        paths: vec![super::IdentityPath::new(super::DEFAULT_ROOT_ID, "Y")],
        tracks: Vec::new(),
        last_seen_scan: 1,
        track_count: 1,
        duration_seconds: Some(3600.0),
        added_at: 0,
    });
    identities.scan_counter = 1;

    let root = tempfile::tempdir().unwrap();
    let x_file = write_book(root.path(), "X", "01.mp3", b"x");
    let y_file = write_book(root.path(), "Y", "01.mp3", b"y");

    let mut at_x = IdentityFixture::read("X", std::slice::from_ref(&x_file));
    at_x.book_fingerprint = shared.clone();
    let mut at_y = IdentityFixture::read("Y", std::slice::from_ref(&y_file));
    at_y.book_fingerprint = shared.clone();

    let groups = [&at_x, &at_y]
        .iter()
        .map(|fixture| super::ScannedGroup {
            book_fingerprint: &fixture.book_fingerprint,
            group_alias: &fixture.alias,
            root_id: super::DEFAULT_ROOT_ID,
            grouped_files: &fixture.files,
            track_fingerprints: &fixture.track_fingerprints,
            track_aliases: &fixture.track_aliases,
            duration_seconds: fixture.duration_seconds,
        })
        .collect::<Vec<_>>();

    let resolved = super::resolve_library_identities(
        &mut identities,
        &groups,
        &mut (super::mint_identity_id as fn() -> String),
    );

    // X's only candidate is I1 — but I1 is equally a candidate at Y, so the
    // claim is not exclusive and must not be granted on that basis.
    assert_ne!(
        resolved[0].0, "identity-one",
        "an identity another group can also claim is still contested"
    );
    assert_ne!(
        resolved[1].0, "identity-one",
        "and the contested identity goes to neither group"
    );
}

/// A mount returning a different twenty books each time has not demonstrated
/// anything about the library's real size, however many times it does it.
/// Confirmation compares which books were found, not how many.
#[test]
fn a_shrink_confirms_only_when_the_same_books_are_found() {
    let mut identities = super::LibraryIdentityStore::default();
    identities.manifests.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::RootManifest {
            book_fingerprints: (0..100).map(|index| format!("fp{index}")).collect(),
            scan: 1,
        },
    );
    let root = std::path::Path::new("/library");

    // Twenty books, but a different twenty every time.
    for round in 0..(super::SHRINK_CONFIRMATIONS + 2) {
        let aliases = (0..20)
            .map(|index| format!("Book {}", index + round * 20))
            .collect::<Vec<_>>();
        let verdict = super::assess_scan(&identities, super::DEFAULT_ROOT_ID, &aliases, &[], root);
        assert!(
            !verdict.commits(),
            "a different set of books each time never confirms (round {round})"
        );
        if let super::ScanVerdict::Withhold {
            record_shrink: Some((count, signature)),
        } = verdict
        {
            let pending = identities
                .pending_shrink
                .entry(super::DEFAULT_ROOT_ID.to_string())
                .or_default();
            pending.book_count = count;
            pending.signature = signature;
            pending.observations += 1;
        }
    }

    // The same twenty, repeated, does confirm.
    let steady = book_aliases(20);
    for _ in 0..super::SHRINK_CONFIRMATIONS.saturating_sub(1) {
        let verdict = super::assess_scan(&identities, super::DEFAULT_ROOT_ID, &steady, &[], root);
        if let super::ScanVerdict::Withhold {
            record_shrink: Some((count, signature)),
        } = verdict
        {
            let pending = identities
                .pending_shrink
                .entry(super::DEFAULT_ROOT_ID.to_string())
                .or_default();
            if pending.signature == signature {
                pending.observations += 1;
            } else {
                pending.book_count = count;
                pending.signature = signature;
                pending.observations = 1;
            }
        }
    }
    assert!(
        super::assess_scan(&identities, super::DEFAULT_ROOT_ID, &steady, &[], root).commits(),
        "a stable reduced library is eventually accepted"
    );
}

#[test]
fn sync_files_are_only_named_after_plain_book_ids() {
    assert_eq!(
        crate::sync::sync_file_book_id("a1f092a9b8796c43").unwrap(),
        "a1f092a9b8796c43"
    );
    assert!(crate::sync::sync_file_book_id("book-1_2").is_ok());
    for bad in ["", "../etc/passwd", "a/b", "a\\b", "id.json", "id name"] {
        assert!(
            crate::sync::sync_file_book_id(bad).is_err(),
            "{bad:?} was accepted"
        );
        // The scan builds the same path from the same id, so it refuses on
        // the shared predicate rather than a check of its own.
        assert!(
            !crate::library::is_plain_file_token(bad),
            "{bad:?} was accepted for a scanned path"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn an_expired_libation_sign_in_releases_the_job_lock() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts.push(super::ManagedLibationAccount {
                id: "profile-1".to_string(),
                label: "Family".to_string(),
                account_id: "reader@example.com".to_string(),
                locale: "us".to_string(),
                added_by: "admin".to_string(),
                added_at: super::now_unix_string(),
                connection_state: "signing_in".to_string(),
                authenticated: false,
                last_successful_auth: None,
                last_successful_refresh: None,
                last_error: None,
            });
            Ok(())
        })
        .await
        .unwrap();

    // A sign-in that was abandoned in the browser: its session parks the
    // job lock and its deadline has already passed.
    let (response_sender, _response_receiver) = std::sync::mpsc::channel::<String>();
    let (_completion_sender, completion) =
        tokio::sync::oneshot::channel::<Result<String, String>>();
    let job_guard = state.libation_job_lock.clone().lock_owned().await;
    state.libation_login_sessions.lock().await.insert(
        "session-1".to_string(),
        super::PendingLibationLogin {
            login_url: "https://www.amazon.com/ap/signin".to_string(),
            profile_id: "profile-1".to_string(),
            started_by: "admin".to_string(),
            created_account: false,
            expires_at: super::unix_now_seconds().saturating_sub(1),
            response_sender,
            completion,
            _job_guard: super::Arc::new(job_guard),
        },
    );
    assert!(
        state.libation_job_lock.try_lock().is_err(),
        "the parked session must hold the job lock"
    );

    super::prune_expired_libation_login_sessions(&state).await;

    assert!(state.libation_login_sessions.lock().await.is_empty());
    assert!(
        state.libation_job_lock.try_lock().is_ok(),
        "pruning an expired session must release the job lock"
    );
    let account = state.libation_accounts.read().await.accounts[0].clone();
    assert_eq!(account.connection_state, "needs_sign_in");
    assert_eq!(
        account.last_error.as_deref(),
        Some("The Audible sign-in session expired.")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn an_expired_libation_sign_in_does_not_block_account_deletion() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    state
        .libation_accounts
        .mutate(|store| {
            store.accounts.push(super::ManagedLibationAccount {
                id: "profile-1".to_string(),
                label: "Family".to_string(),
                account_id: "reader@example.com".to_string(),
                locale: "us".to_string(),
                added_by: "admin".to_string(),
                added_at: super::now_unix_string(),
                connection_state: "signing_in".to_string(),
                authenticated: false,
                last_successful_auth: None,
                last_successful_refresh: None,
                last_error: None,
            });
            Ok(())
        })
        .await
        .unwrap();

    let (response_sender, _response_receiver) = std::sync::mpsc::channel::<String>();
    let (_completion_sender, completion) =
        tokio::sync::oneshot::channel::<Result<String, String>>();
    let job_guard = state.libation_job_lock.clone().lock_owned().await;
    state.libation_login_sessions.lock().await.insert(
        "expired-session".to_string(),
        super::PendingLibationLogin {
            login_url: "https://www.amazon.com/ap/signin".to_string(),
            profile_id: "profile-1".to_string(),
            started_by: "admin".to_string(),
            created_account: false,
            expires_at: super::unix_now_seconds().saturating_sub(1),
            response_sender,
            completion,
            _job_guard: super::Arc::new(job_guard),
        },
    );

    let response = super::delete_libation_account(
        super::State(state.clone()),
        super::OwnerUser,
        super::Path("profile-1".to_string()),
    )
    .await
    .unwrap();

    assert_eq!(response, super::StatusCode::NO_CONTENT);
    assert!(state.libation_login_sessions.lock().await.is_empty());
    assert!(state.libation_accounts.read().await.accounts.is_empty());
}

#[test]
fn audible_response_urls_reject_control_characters() {
    assert!(
        super::validate_libation_response_url(
            "https://www.amazon.com/ap/maplanding?openid=example\r\nscan"
        )
        .is_err()
    );
    assert!(
        super::validate_libation_response_url(
            "https://www.amazon.com/ap/maplanding?openid=\u{1b}[2J"
        )
        .is_err()
    );
    assert_eq!(
        super::validate_libation_response_url(
            "https://www.amazon.com/ap/maplanding?openid=example"
        )
        .unwrap(),
        "https://www.amazon.com/ap/maplanding?openid=example"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn one_broken_libation_login_does_not_block_the_other_accounts() {
    // Libation's CLI aborts a scan of every account when one cannot sign in,
    // and files a shared title under whichever account scanned it last.
    // Without a per-account fallback, the healthy account never refreshes
    // and its copies of shared titles stay stuck on the broken one.
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\ndad@example.com\tDad\tuk\tyes\tyes\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("libation-broken-account"),
        "marge@example.com",
    )
    .unwrap();

    let profile = super::all_libation_profiles(&state).await.remove(0);
    let attempts = super::scan_libation_profile(&profile).await;
    let outcomes = attempts
        .iter()
        .map(|attempt| (attempt.account.as_deref(), attempt.succeeded()))
        .collect::<Vec<_>>();
    assert_eq!(outcomes, vec![(Some("Marge"), false), (Some("Dad"), true)]);
    let scans = std::fs::read_to_string(root.path().join("libation-scans.log")).unwrap();
    assert_eq!(
        scans.lines().collect::<Vec<_>>(),
        vec!["scan marge@example.com", "scan dad@example.com"]
    );

    // A healthy shared profile still scans each account so duplicate
    // ownership can be captured before the next scan reassigns it.
    std::fs::remove_file(root.path().join("libation-broken-account")).unwrap();
    std::fs::remove_file(root.path().join("libation-scans.log")).unwrap();
    let attempts = super::scan_libation_profile(&profile).await;
    assert_eq!(attempts.len(), 2);
    assert!(attempts.iter().all(|attempt| attempt.succeeded()));
}

#[cfg(unix)]
#[tokio::test]
async fn shared_legacy_title_remains_visible_under_both_accounts() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    std::fs::write(root.path().join("libation-shared-asin"), "B000SHAR00").unwrap();

    let created =
        super::sync_libation_library(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "completed", "{:?}; {}", job.error, job.output);
    let connection = rusqlite::Connection::open(&state.database_path).unwrap();
    let persisted: super::LibationRefreshStore =
        super::read_document_store(&connection, super::LIBATION_REFRESHES_DOCUMENT).unwrap();
    assert_eq!(persisted.legacy_ownership.len(), 2);

    let books =
        super::list_libation_books(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    let shared = books
        .iter()
        .filter(|book| book.asin == "B000SHAR00")
        .collect::<Vec<_>>();
    assert_eq!(shared.len(), 2);
    let ids = super::parse_libation_accounts(accounts)
        .into_iter()
        .map(|account| account.id)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        shared
            .iter()
            .map(|book| book.profile_id.clone())
            .collect::<std::collections::HashSet<_>>(),
        ids
    );

    // A later broken Marge login must not erase her last confirmed ownership,
    // while Dad's healthy scan still refreshes his copy.
    std::fs::write(
        root.path().join("libation-broken-account"),
        "marge@example.com",
    )
    .unwrap();
    let created =
        super::sync_libation_library(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "failed");
    let books =
        super::list_libation_books(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    assert_eq!(
        books
            .iter()
            .filter(|book| book.asin == "B000SHAR00")
            .count(),
        2
    );

    let dad_id = super::parse_libation_accounts(accounts)[1].id.clone();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"marge@example.com","Locale":"us","Audible Product Id":"B000SHAR00","Title":"Shared title"}]"#,
    )
    .unwrap();
    let created = super::liberate_profile_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path((dad_id, "B000SHAR00".to_string())),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "completed", "{:?}; {}", job.error, job.output);
    let scans = std::fs::read_to_string(root.path().join("libation-scans.log")).unwrap();
    assert_eq!(scans.lines().last(), Some("scan dad@example.com"));
}

#[cfg(unix)]
#[tokio::test]
async fn shared_title_restores_an_owner_from_another_marketplace() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tuk\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"dad@example.com","Locale":"uk","Audible Product Id":"B000SHAR00","Title":"Shared title"}]"#,
    )
    .unwrap();
    let marge_id = super::parse_libation_accounts(accounts)[0].id.clone();
    state
        .libation_refreshes
        .mutate(|store| {
            store.legacy_ownership.insert(
                marge_id.clone(),
                super::LegacyLibationOwnership {
                    account_id: "marge@example.com".to_string(),
                    locale: "us".to_string(),
                    purchased_asins: None,
                    asins: vec!["B000SHAR00".to_string()],
                },
            );
            Ok(())
        })
        .await
        .unwrap();
    let books = super::list_libation_books(super::State(state), super::Extension(admin_user()))
        .await
        .unwrap()
        .0;
    let shared = books
        .iter()
        .filter(|book| book.asin == "B000SHAR00")
        .collect::<Vec<_>>();
    assert_eq!(shared.len(), 2);
    assert_eq!(
        shared
            .iter()
            .find(|book| book.profile_id == marge_id)
            .and_then(|book| book.locale.as_deref()),
        Some("us")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn first_refresh_preserves_the_existing_owner_when_its_login_is_broken() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"marge@example.com","Locale":"us","Audible Product Id":"B000SHAR00","Title":"Shared title"}]"#,
    )
    .unwrap();
    std::fs::write(root.path().join("libation-shared-asin"), "B000SHAR00").unwrap();
    std::fs::write(
        root.path().join("libation-broken-account"),
        "marge@example.com",
    )
    .unwrap();

    let created =
        super::sync_libation_library(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(
        job.status, "failed",
        "Marge's scan should still be reported"
    );
    let books =
        super::list_libation_books(super::State(state.clone()), super::Extension(admin_user()))
            .await
            .unwrap()
            .0;
    let owners = books
        .iter()
        .filter(|book| book.asin == "B000SHAR00")
        .map(|book| book.profile_id.clone())
        .collect::<std::collections::HashSet<_>>();
    let expected = super::parse_libation_accounts(accounts)
        .into_iter()
        .map(|account| account.id)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(owners, expected);
}

#[cfg(unix)]
#[tokio::test]
async fn bulk_download_uses_the_healthy_account_for_shared_books() {
    let root = tempfile::tempdir().unwrap();
    let (state, log_path) = fake_libation_state(root.path());
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("libation-broken-account"),
        "marge@example.com",
    )
    .unwrap();
    std::fs::write(
        root.path().join("libation-shared-asin"),
        "B000SHAR00\nB000SHAR01\n",
    )
    .unwrap();

    let created = super::liberate_all_libation_books(
        super::State(state.clone()),
        super::AdminUser(admin_user()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "failed", "Marge's failed scan must be reported");
    assert!(job.error.unwrap().contains("Marge scan failed"));
    let scans = std::fs::read_to_string(root.path().join("libation-scans.log")).unwrap();
    assert_eq!(
        scans.lines().collect::<Vec<_>>(),
        vec!["scan marge@example.com", "scan dad@example.com"]
    );
    let log = std::fs::read_to_string(log_path).unwrap();
    assert!(log.contains("start B000SHAR00"));
    assert!(log.contains("start B000SHAR01"));
    let library = state.library.read().await;
    for asin in ["B000SHAR00", "B000SHAR01"] {
        assert!(
            library
                .books
                .iter()
                .any(|book| book.asin.as_deref() == Some(asin)),
            "Dad's {asin} was not downloaded"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn selected_account_cannot_download_a_title_only_in_another_account() {
    let root = tempfile::tempdir().unwrap();
    let (state, log_path) = fake_libation_state(root.path());
    let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"marge@example.com","Locale":"us","Audible Product Id":"B000SHAR00","Title":"Marge only"}]"#,
    )
    .unwrap();
    let dad_id = super::parse_libation_accounts(accounts)[1].id.clone();
    let created = super::liberate_profile_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path((dad_id, "B000SHAR00".to_string())),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "failed");
    assert!(
        job.error
            .unwrap()
            .contains("not found in the selected Audible account")
    );
    assert!(
        !std::fs::read_to_string(log_path)
            .unwrap()
            .contains("start B000SHAR00"),
        "Libation tried to liberate through the wrong account"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn asin_only_download_requires_a_choice_when_accounts_are_shared() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let dad = "dad@example.com\tDad\tus\tyes\tyes\n";
    std::fs::write(
        root.path().join("libation-accounts.tsv"),
        format!("marge@example.com\tMarge\tus\tyes\tyes\n{dad}"),
    )
    .unwrap();
    let refused = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path("B000SHAR00".to_string()),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.status, super::StatusCode::BAD_REQUEST);
    assert!(state.jobs.read().await.is_empty());

    // Existing ASIN-only clients still work with a single account, and the
    // server resolves that account before starting the download.
    std::fs::write(root.path().join("libation-accounts.tsv"), dad).unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"dad@example.com","Locale":"us","Audible Product Id":"B000SHAR00","Title":"Dad title"}]"#,
    )
    .unwrap();
    let created = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path("B000SHAR00".to_string()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "completed", "{:?}; {}", job.error, job.output);
    assert!(
        job.target_id
            .as_deref()
            .is_some_and(|target| target.starts_with("legacy-") && target.ends_with(":B000SHAR00"))
    );

    // Two marketplace rows for Dad are still one login. The current book's
    // locale determines which account-specific profile to resolve.
    let markets = format!("{dad}dad@example.com\tDad UK\tuk\tyes\tyes\n");
    std::fs::write(root.path().join("libation-accounts.tsv"), &markets).unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"dad@example.com","Locale":"uk","Audible Product Id":"B000SHAR01","Title":"Dad UK title"}]"#,
    )
    .unwrap();
    let created = super::liberate_libation_book(
        super::State(state.clone()),
        super::Extension(admin_user()),
        super::Path("B000SHAR01".to_string()),
    )
    .await
    .unwrap()
    .0;
    let job = wait_for_finished_job(&state, &created.job_id).await;
    assert_eq!(job.status, "completed", "{:?}; {}", job.error, job.output);
    let uk_id = super::parse_libation_accounts(&markets)[1].id.clone();
    assert_eq!(
        job.target_id.as_deref(),
        Some(format!("{uk_id}:B000SHAR01").as_str())
    );
}

#[cfg(unix)]
#[tokio::test]
async fn selected_account_access_grant_checks_current_ownership() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let accounts = "marge@example.com\tMarge\tus\tyes\tyes\ndad@example.com\tDad\tus\tyes\tyes\n";
    std::fs::write(root.path().join("libation-accounts.tsv"), accounts).unwrap();
    std::fs::write(
        root.path().join("libation-export.json"),
        r#"[{"Account":"marge@example.com","Locale":"us","Audible Product Id":"B000SHAR00","Title":"Shared title"}]"#,
    )
    .unwrap();
    let dad_id = super::parse_libation_accounts(accounts)[1].id.clone();
    let dad = super::find_libation_profile(&state, &dad_id).await.unwrap();
    assert!(
        !super::profile_owns_asin(&state, &dad, "B000SHAR00")
            .await
            .unwrap()
    );

    std::fs::write(root.path().join("libation-shared-asin"), "B000SHAR00").unwrap();
    assert!(
        super::profile_owns_asin(&state, &dad, "B000SHAR00")
            .await
            .unwrap()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn concurrent_libation_listings_reuse_one_export() {
    let root = tempfile::tempdir().unwrap();
    let (state, log_path) = fake_libation_state(root.path());

    let first =
        super::list_libation_books(super::State(state.clone()), super::Extension(admin_user()));
    let second =
        super::list_libation_books(super::State(state.clone()), super::Extension(admin_user()));
    let (first, second) = tokio::join!(first, second);
    let _ = first.unwrap();
    let _ = second.unwrap();
    let exports = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .filter(|line| *line == "start export")
        .count();
    assert_eq!(exports, 1, "each listing ran the export again");

    // A finished job changes what Libation would report, so the next
    // listing must go back to the CLI.
    super::invalidate_libation_export_cache().await;
    let _ = super::list_libation_books(super::State(state.clone()), super::Extension(admin_user()))
        .await
        .unwrap();
    let exports = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .filter(|line| *line == "start export")
        .count();
    assert_eq!(exports, 2);
}

// ---------------------------------------------------------------------------
// Client clocks, corrected into the server's domain
// ---------------------------------------------------------------------------

#[test]
fn a_client_running_behind_the_server_is_not_refused_as_a_replay() {
    // The stored revision is server-issued; the client's clock is ten minutes
    // behind it. It records a position "now" by its own clock and sends it
    // at once. With `sentAtMs` the skew is measured and removed.
    let now = super::unix_now_millis();
    let previous = stored_at(100.0, 1_000);
    let client_now = now - 600_000;
    let mut update = decision_update(160.0);
    update.updated_at_ms =
        super::server_domain_timestamp_ms(Some(client_now), Some(client_now), now);
    assert_eq!(update.updated_at_ms, Some(now));
    assert_eq!(
        decided_position(Some(&previous), &update),
        Some(160.0),
        "a skewed clock locked the client out of its own book"
    );
}

#[test]
fn without_a_send_time_a_client_running_behind_is_still_refused() {
    // Documents the legacy behaviour: nothing to correct with, so the raw
    // client timestamp is compared and looks ten minutes stale.
    let now = super::unix_now_millis();
    let previous = stored_at(100.0, 1_000);
    let client_now = now - 600_000;
    let mut update = decision_update(160.0);
    update.updated_at_ms = super::server_domain_timestamp_ms(Some(client_now), None, now);
    assert_eq!(update.updated_at_ms, Some(client_now));
    assert_eq!(decided_position(Some(&previous), &update), None);
}

#[test]
fn a_genuine_replay_is_still_refused_after_clock_correction() {
    // An offline queue flushing: recorded an hour before it was sent. The
    // correction removes skew, not age, so the stored newer row wins.
    let now = super::unix_now_millis();
    let previous = stored_at(300.0, 1_000);
    let sent_at = now - 200_000;
    let mut update = decision_update(10.0);
    update.updated_at_ms =
        super::server_domain_timestamp_ms(Some(sent_at - 3_600_000), Some(sent_at), now);
    assert_eq!(update.updated_at_ms, Some(now - 3_600_000));
    assert_eq!(decided_position(Some(&previous), &update), None);
}

#[test]
fn a_client_running_ahead_cannot_lock_other_devices_out() {
    let now = super::unix_now_millis();
    let book = decision_book();
    // Ten minutes ahead, and reporting a position it "recorded" later than it
    // sent it. Whatever it claims, the stored revision is server-issued.
    let mut ahead = decision_update(120.0);
    ahead.updated_at_ms =
        super::server_domain_timestamp_ms(Some(now + 660_000), Some(now + 600_000), now);
    let saved = match super::decide_progress_write(&book, &book.tracks[0], None, &ahead, now) {
        super::ProgressDecision::Store { saved, .. } => saved,
        super::ProgressDecision::Keep => panic!("a first position must be stored"),
    };
    assert_eq!(saved.updated_at, now.to_string());

    // A second device with an honest clock and no send time carries on.
    let mut honest = decision_update(150.0);
    honest.updated_at_ms = Some(now + 5);
    assert_eq!(decided_position(Some(&saved), &honest), Some(150.0));
}

#[test]
fn clock_correction_never_goes_below_zero() {
    assert_eq!(
        super::server_domain_timestamp_ms(Some(1_000), Some(5_000_000), 10),
        Some(0)
    );
    assert_eq!(super::server_domain_timestamp_ms(None, Some(5), 10), None);
}

#[test]
fn a_progress_checkpoint_parses_its_send_time_and_base_revision_alongside_the_update() {
    let checkpoint: super::ProgressCheckpoint = serde_json::from_value(serde_json::json!({
        "trackId": "t1",
        "positionSeconds": 12,
        "updatedAtMs": 1_750_000_000_000u64,
        "sentAtMs": 1_750_000_000_500u64,
        "baseUpdatedAt": "1749999999000",
        "intentionalSeek": true
    }))
    .unwrap();
    assert_eq!(checkpoint.update.track_id, "t1");
    assert_eq!(checkpoint.update.position_seconds, 12.0);
    assert_eq!(checkpoint.update.updated_at_ms, Some(1_750_000_000_000));
    assert_eq!(checkpoint.sent_at_ms, Some(1_750_000_000_500));
    assert_eq!(checkpoint.base_updated_at.as_deref(), Some("1749999999000"));
    assert!(checkpoint.update.intentional_seek);
    assert!(!checkpoint.update.intentional_regression);

    let legacy: super::ProgressCheckpoint = serde_json::from_value(serde_json::json!({
        "trackId": "t1",
        "positionSeconds": 12.5
    }))
    .unwrap();
    assert_eq!(legacy.sent_at_ms, None);
    assert_eq!(legacy.base_updated_at, None);
    assert_eq!(legacy.update.updated_at_ms, None);
}

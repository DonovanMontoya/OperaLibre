use super::*;

/// One book, described the way the scanner describes it.
pub(super) struct IdentityFixture {
    pub(super) alias: String,
    pub(super) files: Vec<std::path::PathBuf>,
    pub(super) track_fingerprints: Vec<String>,
    pub(super) track_aliases: Vec<String>,
    pub(super) book_fingerprint: String,
    pub(super) duration_seconds: Option<f64>,
}

impl IdentityFixture {
    pub(super) fn read(alias: &str, files: &[std::path::PathBuf]) -> Self {
        let track_fingerprints = files
            .iter()
            .map(|path| super::file_identity_fingerprint(path).unwrap())
            .collect::<Vec<_>>();
        let track_aliases = files
            .iter()
            .map(|path| format!("{alias}/{}", path.file_name().unwrap().to_string_lossy()))
            .collect::<Vec<_>>();
        Self {
            alias: alias.to_string(),
            files: files.to_vec(),
            book_fingerprint: super::book_identity_fingerprint(&track_fingerprints),
            track_fingerprints,
            track_aliases,
            duration_seconds: None,
        }
    }

    /// The same book, with a known runtime. The layout guard only has
    /// something to compare once a duration has been recorded.
    pub(super) fn with_duration(mut self, duration_seconds: f64) -> Self {
        self.duration_seconds = Some(duration_seconds);
        self
    }
}

/// Resolve a whole scan, the way `rescan_library` does.
pub(super) fn resolve_scan(
    identities: &mut super::LibraryIdentityStore,
    fixtures: &[IdentityFixture],
) -> Vec<(String, Vec<String>)> {
    let groups = fixtures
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
    super::resolve_library_identities(
        identities,
        &groups,
        &mut (super::mint_identity_id as fn() -> String),
    )
}

/// N distinct book locations, for exercising the scan gate.
pub(super) fn book_aliases(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("Book {index}")).collect()
}

pub(super) fn write_book(
    root: &std::path::Path,
    folder: &str,
    name: &str,
    bytes: &[u8],
) -> std::path::PathBuf {
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, bytes).unwrap();
    file
}

#[test]
fn library_identity_survives_folder_and_track_renames() {
    let root = tempfile::tempdir().unwrap();
    let first_track = write_book(
        root.path(),
        "Old Book Name",
        "01 old name.mp3",
        b"stable audiobook bytes",
    );

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Old Book Name",
            std::slice::from_ref(&first_track),
        )],
    );

    std::fs::rename(
        root.path().join("Old Book Name"),
        root.path().join("New Book Name"),
    )
    .unwrap();
    let renamed = root.path().join("New Book Name").join("01 new name.mp3");
    std::fs::rename(
        root.path().join("New Book Name").join("01 old name.mp3"),
        &renamed,
    )
    .unwrap();

    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "New Book Name",
            std::slice::from_ref(&renamed),
        )],
    );

    assert_eq!(after[0].0, before[0].0, "book id must survive a rename");
    assert_eq!(after[0].1, before[0].1, "track ids must survive a rename");
}

/// Faststart conversion rewrites a track's bytes at the same path, so the
/// fingerprint changes while the path does not. Saved progress is keyed on
/// the book and track ids, so those must not move.
#[test]
fn library_identity_survives_a_rewritten_track_at_the_same_path() {
    let root = tempfile::tempdir().unwrap();
    let track = write_book(root.path(), "Book", "01.m4b", b"trailing moov layout");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track))],
    );

    std::fs::write(&track, b"faststart layout, different bytes and length").unwrap();
    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read("Book", std::slice::from_ref(&track))],
    );

    assert_eq!(after[0].0, before[0].0);
    assert_eq!(after[0].1, before[0].1);
}

/// The reported bug. Rename a book, drop unrelated content at the path it used
/// to occupy, and the newcomer must not inherit the original's identity —
/// progress, settings and access grants all hang off that id.
#[test]
fn a_recycled_path_does_not_steal_a_book_identity() {
    let root = tempfile::tempdir().unwrap();
    let original = write_book(root.path(), "Old Book", "01.mp3", b"the original recording");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Old Book",
            std::slice::from_ref(&original),
        )],
    );
    let original_book_id = before[0].0.clone();
    let original_track_ids = before[0].1.clone();

    // The original moves to a name that sorts after the intruder, which is the
    // ordering that made the old resolver hand over the identity.
    std::fs::rename(root.path().join("Old Book"), root.path().join("Zebra Book")).unwrap();
    let moved = root.path().join("Zebra Book").join("01.mp3");
    let intruder = write_book(
        root.path(),
        "Old Book",
        "01.mp3",
        b"a completely different audiobook",
    );

    let after = resolve_scan(
        &mut identities,
        &[
            IdentityFixture::read("Old Book", std::slice::from_ref(&intruder)),
            IdentityFixture::read("Zebra Book", std::slice::from_ref(&moved)),
        ],
    );

    let (intruder_book_id, intruder_track_ids) = after[0].clone();
    let (moved_book_id, moved_track_ids) = after[1].clone();

    assert_eq!(
        moved_book_id, original_book_id,
        "the renamed book keeps its identity"
    );
    assert_eq!(moved_track_ids, original_track_ids);
    assert_ne!(
        intruder_book_id, original_book_id,
        "unrelated content at a recycled path must not inherit the book id"
    );
    assert_ne!(
        intruder_track_ids, original_track_ids,
        "unrelated content at a recycled path must not inherit track ids"
    );
}

/// Rejecting the stale identity is not enough on its own. Minting used to
/// derive the id from the path, so the newcomer was handed the exact id the
/// resolver had just refused it.
#[test]
fn a_rejected_identity_is_not_reminted_from_the_path() {
    let root = tempfile::tempdir().unwrap();
    let original = write_book(root.path(), "Book", "01.mp3", b"first recording");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Book",
            std::slice::from_ref(&original),
        )],
    );
    let original_book_id = before[0].0.clone();

    // Age the identity past the path tier, then put different content at the
    // same path. The only tier that could match is the path one, and it is now
    // closed, so this must mint rather than reuse.
    identities.scan_counter += super::PATH_TIER_STALE_AFTER_SCANS + 5;
    std::fs::write(&original, b"an entirely different recording").unwrap();

    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Book",
            std::slice::from_ref(&original),
        )],
    );

    assert_ne!(
        after[0].0, original_book_id,
        "a freshly minted identity must not reproduce the id of the path's previous occupant"
    );
}

/// Two byte-identical copies produce the same book fingerprint by
/// construction, so only their paths tell them apart. Matching on fingerprint
/// alone would let them trade identities from one scan to the next.
#[test]
fn identical_duplicate_books_keep_separate_identities() {
    let root = tempfile::tempdir().unwrap();
    let main = write_book(root.path(), "Dune", "01.m4b", b"identical bytes");
    let backup = write_book(root.path(), "Backup/Dune", "01.m4b", b"identical bytes");

    let mut identities = super::LibraryIdentityStore::default();
    let first = resolve_scan(
        &mut identities,
        &[
            IdentityFixture::read("Dune", std::slice::from_ref(&main)),
            IdentityFixture::read("Backup/Dune", std::slice::from_ref(&backup)),
        ],
    );
    assert_ne!(first[0].0, first[1].0, "duplicates start as separate books");

    for _ in 0..3 {
        let again = resolve_scan(
            &mut identities,
            &[
                IdentityFixture::read("Dune", std::slice::from_ref(&main)),
                IdentityFixture::read("Backup/Dune", std::slice::from_ref(&backup)),
            ],
        );
        assert_eq!(again[0].0, first[0].0, "the main copy keeps its id");
        assert_eq!(again[1].0, first[1].0, "the backup keeps its id");
    }
}

#[test]
fn repeated_saved_aliases_do_not_change_book_or_track_ids() {
    let root = tempfile::tempdir().unwrap();
    let copies = ["Main", "Backup"].map(|folder| {
        let tracks = ["01.mp3", "02.mp3"]
            .map(|name| write_book(root.path(), folder, name, b"same recording"));
        IdentityFixture::read(folder, &tracks)
    });
    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(&mut identities, &copies);
    for (book, other_copy) in identities.books.iter_mut().zip(copies.iter().rev()) {
        book.paths.extend_from_within(..);
        book.paths
            .push(super::IdentityPath::new("other-root", &other_copy.alias));
        for track in &mut book.tracks {
            track.paths.extend_from_within(..);
        }
    }
    assert_eq!(resolve_scan(&mut identities, &copies), before);
}

/// A book that genuinely moves, with no duplicate to confuse it, is carried by
/// the fingerprint tier alone.
#[test]
fn a_uniquely_fingerprinted_book_survives_a_move() {
    let root = tempfile::tempdir().unwrap();
    let before_path = write_book(root.path(), "Loose", "01.mp3", b"unique recording");

    let mut identities = super::LibraryIdentityStore::default();
    let before = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Loose",
            std::slice::from_ref(&before_path),
        )],
    );

    std::fs::create_dir_all(root.path().join("Author/Title")).unwrap();
    let after_path = root.path().join("Author/Title/01.mp3");
    std::fs::rename(&before_path, &after_path).unwrap();

    let after = resolve_scan(
        &mut identities,
        &[IdentityFixture::read(
            "Author/Title",
            std::slice::from_ref(&after_path),
        )],
    );
    assert_eq!(after[0].0, before[0].0);
    assert_eq!(after[0].1, before[0].1);
}

#[test]
fn restoring_an_older_recording_at_a_new_path_keeps_its_book_id() {
    let root = tempfile::tempdir().unwrap();
    let original = write_book(root.path(), "Old", "01.mp3", b"original recording");
    let mut identities = super::LibraryIdentityStore::default();
    let mut scan =
        |folder, track| resolve_scan(&mut identities, &[IdentityFixture::read(folder, &[track])]);
    let before = scan("Old", original.clone());
    std::fs::write(&original, b"retagged recording").unwrap();
    assert_eq!(scan("Old", original.clone()), before);

    std::fs::remove_file(original).unwrap();
    let restored = write_book(root.path(), "Restored", "01.mp3", b"original recording");
    assert_eq!(scan("Restored", restored)[0].0, before[0].0);
}

/// Identity ids are what progress and access grants hang off, so a format
/// migration that changed them would silently detach every listener's history.
#[test]
fn legacy_identity_files_migrate_without_changing_ids() {
    let legacy = serde_json::json!({
        "books": [{
            "fingerprint": "abc123",
            "bookId": "0123456789abcdef",
            "paths": ["Dune [B0001]"],
            "tracks": [{
                "fingerprint": "def456",
                "trackId": "fedcba9876543210",
                "paths": ["Dune [B0001]/01.m4b"]
            }]
        }],
        "fingerprintCache": {
            "Dune [B0001]/01.m4b": { "fingerprint": "def456", "size": 42, "modifiedMs": 7 }
        }
    })
    .to_string();

    let loaded = super::parse_library_identities(&legacy).unwrap();
    assert!(
        loaded.migrated,
        "a pre-versioned file is reported as migrated"
    );
    let store = loaded.store;

    assert_eq!(store.version, super::IDENTITY_FORMAT_VERSION);
    assert_eq!(store.books[0].book_id, "0123456789abcdef");
    assert_eq!(store.books[0].tracks[0].track_id, "fedcba9876543210");
    assert_eq!(store.books[0].paths[0].root_id, super::DEFAULT_ROOT_ID);
    assert_eq!(store.books[0].paths[0].relative_path, "Dune [B0001]");
    assert_eq!(
        store.books[0].tracks[0].paths[0].relative_path,
        "Dune [B0001]/01.m4b"
    );
    assert_eq!(
        store.fingerprint_cache[super::DEFAULT_ROOT_ID]["Dune [B0001]/01.m4b"].size,
        42
    );

    // A migrated store round-trips as the current format.
    let round_tripped =
        super::parse_library_identities(&serde_json::to_string(&store).unwrap()).unwrap();
    assert!(
        !round_tripped.migrated,
        "an already-versioned file is not migrated again"
    );
    assert_eq!(round_tripped.store.books[0].book_id, "0123456789abcdef");
}

#[tokio::test]
async fn legacy_identity_migration_creates_and_repairs_its_backup() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("library-identities.json");
    let backup = root.path().join("library-identities.json.pre-v1");
    let legacy = serde_json::json!({
        "books": [{
            "fingerprint": "abc123",
            "bookId": "0123456789abcdef",
            "paths": ["Dune"],
            "tracks": []
        }]
    })
    .to_string();
    std::fs::write(&path, &legacy).unwrap();

    super::load_library_identities(&path).await.unwrap();
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), legacy);

    std::fs::write(&backup, "{truncated").unwrap();
    super::load_library_identities(&path).await.unwrap();
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), legacy);
    assert!(
        std::fs::read_dir(root.path())
            .unwrap()
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp"))
    );
}

/// The shrink gate has no baseline until a scan commits one, so without help a
/// migrated store treats the upgrade scan as a first scan and commits whatever
/// it finds. That is the one scan where a silently partial walk is most costly:
/// the store still holds the whole established library.
#[test]
fn a_migrated_store_carries_a_shrink_baseline_into_its_first_scan() {
    let books = (0..100)
        .map(|index| {
            serde_json::json!({
                "fingerprint": format!("book{index}"),
                "bookId": format!("{index:016x}"),
                "paths": [format!("Book {index}")],
                "tracks": [{
                    "fingerprint": format!("track{index}"),
                    "trackId": format!("{:016x}", index + 1000),
                    "paths": [format!("Book {index}/01.m4b")]
                }]
            })
        })
        .collect::<Vec<_>>();
    // Only the first ninety are still on disk. The other ten are identities of
    // books deleted long ago, which the pre-versioned format never pruned.
    let cache = (0..90)
        .map(|index| {
            (
                format!("Book {index}/01.m4b"),
                serde_json::json!({
                    "fingerprint": format!("track{index}"),
                    "size": 42,
                    "modifiedMs": 7
                }),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let legacy = serde_json::json!({ "books": books, "fingerprintCache": cache }).to_string();

    let store = super::parse_library_identities(&legacy).unwrap().store;
    let baseline = &store.manifests[super::DEFAULT_ROOT_ID];
    assert_eq!(
        baseline.book_fingerprints.len(),
        90,
        "the baseline counts the books the legacy cache shows were present, \
         not every identity ever issued"
    );

    let root = std::path::Path::new("/library");
    assert!(
        !super::assess_scan(&store, super::DEFAULT_ROOT_ID, &book_aliases(3), &[], root).commits(),
        "an error-free but nearly empty first scan after migrating is withheld"
    );
    assert!(
        super::assess_scan(&store, super::DEFAULT_ROOT_ID, &book_aliases(88), &[], root).commits(),
        "a first scan that finds the library commits"
    );
}

/// A legacy store with nothing in its fingerprint cache — written before the
/// cache existed, or by a scan that could fingerprint nothing — has no usable
/// baseline. Inventing one from the unpruned identity list would withhold a
/// perfectly good scan, so migration leaves the gate open as it was.
#[test]
fn a_migrated_store_with_no_cached_evidence_claims_no_baseline() {
    let legacy = serde_json::json!({
        "books": [{
            "fingerprint": "abc123",
            "bookId": "0123456789abcdef",
            "paths": ["Dune [B0001]"],
            "tracks": [{
                "fingerprint": "def456",
                "trackId": "fedcba9876543210",
                "paths": ["Dune [B0001]/01.m4b"]
            }]
        }]
    })
    .to_string();

    let store = super::parse_library_identities(&legacy).unwrap().store;
    assert!(store.manifests.is_empty());
    assert!(
        super::assess_scan(
            &store,
            super::DEFAULT_ROOT_ID,
            &book_aliases(0),
            &[],
            std::path::Path::new("/library")
        )
        .commits()
    );
}

#[test]
fn a_scan_that_loses_most_of_the_library_is_not_committed() {
    let mut identities = super::LibraryIdentityStore::default();
    identities.manifests.insert(
        super::DEFAULT_ROOT_ID.to_string(),
        super::RootManifest {
            book_fingerprints: (0..100).map(|index| format!("fp{index}")).collect(),
            scan: 1,
        },
    );
    let root = std::path::Path::new("/library");

    assert!(
        !super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(0),
            &[],
            root
        )
        .commits(),
        "an empty scan against a known-populated library is suspect"
    );
    assert!(
        !super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(10),
            &[],
            root
        )
        .commits(),
        "losing 90% of the library in one scan is suspect"
    );
    assert!(
        super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(96),
            &[],
            root
        )
        .commits(),
        "ordinary churn still commits"
    );
    assert!(
        !super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(100),
            &["permission denied".to_string()],
            root
        )
        .commits(),
        "a traversal error is never committed, however complete the result looks"
    );
}

#[test]
fn a_first_scan_commits_even_though_it_has_no_baseline() {
    let identities = super::LibraryIdentityStore::default();
    assert!(
        super::assess_scan(
            &identities,
            super::DEFAULT_ROOT_ID,
            &book_aliases(0),
            &[],
            std::path::Path::new("/library")
        )
        .commits()
    );
}

#[test]
fn fingerprint_history_retires_the_previous_digest_instead_of_erasing_it() {
    let mut identity = super::BookIdentity {
        fingerprint: "one".to_string(),
        fingerprint_history: Vec::new(),
        book_id: "book".to_string(),
        paths: Vec::new(),
        tracks: Vec::new(),
        last_seen_scan: 1,
        track_count: 1,
        duration_seconds: None,
        added_at: 0,
    };

    identity.record_fingerprint("two");
    assert!(identity.matches_fingerprint("two"));
    assert!(
        identity.matches_fingerprint("one"),
        "the previous digest is still evidence of this book"
    );

    // Re-recording an existing digest must not grow history without bound.
    for _ in 0..50 {
        identity.record_fingerprint("two");
    }
    assert!(identity.fingerprint_history.len() <= 8);
}

#[test]
fn minting_retries_when_an_id_is_already_taken() {
    let root = tempfile::tempdir().unwrap();
    let first = write_book(root.path(), "A", "01.mp3", b"first");
    let second = write_book(root.path(), "B", "01.mp3", b"second");

    // A generator that hands out the same id twice before yielding a fresh one.
    let mut issued = 0;
    let mut mint = move || {
        issued += 1;
        match issued {
            1 | 2 => "collide".to_string(),
            _ => format!("unique-{issued}"),
        }
    };

    let mut identities = super::LibraryIdentityStore::default();
    let a = IdentityFixture::read("A", std::slice::from_ref(&first));
    let b = IdentityFixture::read("B", std::slice::from_ref(&second));
    let groups = [&a, &b]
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

    let resolved = super::resolve_library_identities(&mut identities, &groups, &mut mint);
    assert_ne!(
        resolved[0].0, resolved[1].0,
        "a collision must be retried, never silently reused"
    );
}

/// The taken-ID sets are built once per scan and updated as IDs are minted,
/// rather than rebuilt from the store for every book. That is only sound while
/// the running set stays complete, and a track ID reused across two books would
/// move a listening position from one book into another.
#[test]
fn minting_will_not_reuse_a_track_id_across_books_in_one_scan() {
    let root = tempfile::tempdir().unwrap();
    let first = write_book(root.path(), "A", "01.mp3", b"first");
    let second = write_book(root.path(), "B", "01.mp3", b"second");

    // Book IDs are minted for the whole scan first, then a track ID per book.
    // The fourth draw repeats the third, which belongs to the other book.
    let mut issued = 0;
    let mut mint = move || {
        issued += 1;
        match issued {
            1 => "book-a".to_string(),
            2 => "book-b".to_string(),
            3 | 4 => "shared-track".to_string(),
            _ => format!("track-{issued}"),
        }
    };

    let mut identities = super::LibraryIdentityStore::default();
    let a = IdentityFixture::read("A", std::slice::from_ref(&first));
    let b = IdentityFixture::read("B", std::slice::from_ref(&second));
    let groups = [&a, &b]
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

    let resolved = super::resolve_library_identities(&mut identities, &groups, &mut mint);
    assert_eq!(resolved[0].1[0], "shared-track");
    assert_ne!(
        resolved[1].1[0], resolved[0].1[0],
        "a track ID already issued to another book must be retried"
    );
}

#[test]
fn unchanged_tracks_reuse_cached_fingerprints_and_removed_ones_are_pruned() {
    let root = tempfile::tempdir().unwrap();
    let track = root.path().join("01 chapter.mp3");
    std::fs::write(&track, b"stable audiobook bytes").unwrap();
    let files = std::slice::from_ref(&track);

    let (first, cache) =
        super::fingerprint_tracks(root.path(), files, std::collections::BTreeMap::new());
    assert_eq!(cache.len(), 1);
    assert!(cache.contains_key("01 chapter.mp3"));

    // A cached digest is trusted while size and mtime hold, so a doctored
    // entry coming back out proves the file was not re-read.
    let mut doctored = cache.clone();
    doctored.get_mut("01 chapter.mp3").unwrap().fingerprint = "cached-digest".to_string();
    let (reused, _) = super::fingerprint_tracks(root.path(), files, doctored.clone());
    assert_eq!(reused[&track], "cached-digest");

    // A size change invalidates the entry and forces a real read.
    let mut stale = doctored;
    stale.get_mut("01 chapter.mp3").unwrap().size += 1;
    let (rehashed, retained) = super::fingerprint_tracks(root.path(), files, stale);
    assert_eq!(rehashed[&track], first[&track]);

    let (_, pruned) = super::fingerprint_tracks(root.path(), &[], retained);
    assert!(pruned.is_empty());
}

#[test]
fn libation_account_rows_keep_distinct_server_identities() {
    let accounts = super::parse_libation_accounts(
        "first@example.com\tFamily\tus\tyes\tyes\nsecond@example.com\tTravel\tuk\tyes\tno\n",
    );
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].name.as_deref(), Some("Family"));
    assert_ne!(accounts[0].id, accounts[1].id);
    assert!(accounts[0].authenticated);
    assert_eq!(accounts[0].connection_state, "connected");
    assert!(!accounts[1].authenticated);
    assert_eq!(accounts[1].connection_state, "needs_sign_in");
}

#[tokio::test]
async fn managed_libation_profiles_bootstrap_required_settings() {
    let root = tempfile::tempdir().unwrap();
    let library = root.path().join("library");
    let profile = root.path().join("account");
    std::fs::create_dir(&library).unwrap();

    super::initialize_managed_libation_profile(&profile, &library)
        .await
        .unwrap();

    let settings = serde_json::from_str::<serde_json::Value>(
        &tokio::fs::read_to_string(profile.join("Settings.json"))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        settings["Books"].as_str(),
        Some(library.to_string_lossy().as_ref())
    );
    assert_eq!(
        settings["InProgress"].as_str(),
        Some(profile.join("InProgress").to_string_lossy().as_ref())
    );
    assert!(profile.join("InProgress").is_dir());
}

#[test]
fn audible_login_urls_accept_marketplaces_but_reject_lookalike_hosts() {
    assert!(
        super::validate_libation_response_url(
            "https://www.amazon.com/ap/maplanding?openid=example"
        )
        .is_ok()
    );
    assert!(
        super::validate_libation_response_url(
            "https://www.amazon.co.uk/ap/maplanding?openid=example"
        )
        .is_ok()
    );
    assert!(
        super::validate_libation_response_url(
            "https://www.amazon.com.attacker.example/ap/maplanding"
        )
        .is_err()
    );
    assert!(super::validate_libation_response_url("javascript:alert(1)").is_err());
}

#[test]
fn libation_login_output_redacts_urls() {
    let output = "Open this URL:\nhttps://www.amazon.com/ap/signin?secret=value\nPaste URL:";
    assert_eq!(
        super::sanitize_libation_login_output(output),
        "Open this URL:"
    );
}

/// Book IDs are random now, so a rescan that dies between writing them and
/// persisting them does not reproduce them: it mints different ones. Anything
/// that recorded the first set therefore holds references the library will
/// never hand out again, and the work store never prunes book IDs. Identities
/// have to be durable before anything downstream is allowed to name them.
#[cfg(unix)]
#[tokio::test]
async fn a_failed_identity_write_leaves_nothing_downstream_referring_to_the_lost_ids() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = fake_libation_state(root.path());
    let book_dir = state.library_root.join("Dune");
    std::fs::create_dir_all(&book_dir).unwrap();
    std::fs::copy(root.path().join("template.wav"), book_dir.join("01.wav")).unwrap();

    // Its own directory, so revoking write permission stops the identity write
    // without touching the database the work store lives in.
    let identity_dir = root.path().join("data").join("identities");
    std::fs::create_dir_all(&identity_dir).unwrap();
    state.library_identities_file = identity_dir.join("library-identities.json");
    std::fs::set_permissions(&identity_dir, std::fs::Permissions::from_mode(0o500)).unwrap();

    let failed = super::rescan_library(&state).await;
    // Restore before any assertion, so a failure still lets the tempdir clean up.
    std::fs::set_permissions(&identity_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    assert!(
        failed.is_err(),
        "a rescan that cannot persist identities must fail"
    );
    assert!(
        state.works.read().await.works.is_empty(),
        "no work may reference a book ID that was never persisted"
    );

    // With the directory writable the retry succeeds, and the IDs it does
    // persist are the ones the work store ends up holding.
    super::rescan_library(&state).await.unwrap();
    let book_id = state.library.read().await.books[0].id.clone();
    let works = state.works.read().await.clone();
    assert_eq!(works.works.len(), 1);
    assert_eq!(works.works[0].book_ids, vec![book_id]);
}

#[cfg(unix)]
#[tokio::test]
async fn faststart_status_without_pending_files_does_not_wait_for_progress() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = fake_libation_state(root.path());
    let job_id = super::create_job(&state, super::FASTSTART_JOB_KIND).await;

    // Block SQLite reads. No pending book needs an active-listener check.
    let _guard = state.database.quiesce_state().await;
    let status = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        super::faststart_status(super::State(state), super::AdminUser(admin_user())),
    )
    .await
    .expect("an empty survey should not consult saved positions")
    .unwrap()
    .0;
    assert!(status.books.is_empty());
    assert_eq!(status.pending_files, 0);
    assert_eq!(status.active_job_id, Some(job_id));
}

/// Builds a library holding one real, trailing-`moov` M4B. Returns `None`
/// where ffmpeg is not installed, which is also where the feature is off.
#[cfg(unix)]
async fn faststart_library(
    root: &std::path::Path,
) -> Option<(super::AppState, std::path::PathBuf, String, String)> {
    let tools = super::faststart::discover_tools(None, None)?;
    let (mut state, _) = fake_libation_state(root);
    let ffmpeg = tools.ffmpeg.clone();
    state.faststart_tools = Some(tools);

    let book_dir = state.library_root.join("Trailing Book");
    std::fs::create_dir_all(&book_dir).unwrap();
    let track = book_dir.join("01.m4b");
    let created = std::process::Command::new(ffmpeg)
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
            "-c:a",
            "aac",
        ])
        .arg(&track)
        .status()
        .expect("ffmpeg should run");
    assert!(created.success());
    assert_eq!(
        super::faststart::inspect(&track).unwrap(),
        super::faststart::Layout::Trailing
    );

    super::rescan_library(&state).await.unwrap();
    let (book_id, track_id) = {
        let library = state.library.read().await;
        let book = library.books.first().expect("the book should be scanned");
        (book.id.clone(), book.tracks[0].id.clone())
    };
    Some((state, track, book_id, track_id))
}

#[cfg(unix)]
fn saved_position(book_id: &str, track_id: &str, age_ms: u64) -> super::Progress {
    super::Progress {
        recording: None,
        book_id: book_id.to_string(),
        track_id: track_id.to_string(),
        position_seconds: 1.5,
        book_position_seconds: 1.5,
        duration_seconds: Some(3.0),
        updated_at: super::unix_now_millis().saturating_sub(age_ms).to_string(),
        finished_override: None,
        finished_marked_at: None,
    }
}

#[cfg(unix)]
#[tokio::test]
async fn faststart_conversion_keeps_book_identity_and_saved_progress() {
    let root = tempfile::tempdir().unwrap();
    let Some((state, track, book_id, track_id)) = faststart_library(root.path()).await else {
        eprintln!("skipping: ffmpeg is not installed");
        return;
    };

    state
        .progress
        .set(
            "admin",
            &book_id,
            saved_position(&book_id, &track_id, 60 * 60 * 1_000),
        )
        .await
        .unwrap();

    let job_id = super::create_job(&state, super::FASTSTART_JOB_KIND).await;
    let report = super::run_faststart_job(&state, &job_id, &super::FaststartRequest::default())
        .await
        .unwrap();
    assert_eq!(report.converted, 1);
    assert_eq!(report.failed, 0);
    assert_eq!(
        super::faststart::inspect(&track).unwrap(),
        super::faststart::Layout::Faststart
    );

    // The rescan after conversion must not mint new ids: the saved
    // position is keyed on the book, and its resume point on the track.
    let library = state.library.read().await;
    assert_eq!(library.books.len(), 1);
    assert_eq!(library.books[0].id, book_id);
    assert_eq!(library.books[0].tracks[0].id, track_id);
    drop(library);

    let entry = state
        .progress
        .get("admin", &book_id)
        .await
        .unwrap()
        .expect("progress should survive conversion");
    assert_eq!(entry.track_id, track_id);
    assert!((entry.position_seconds - 1.5).abs() < 1e-9);
}

#[cfg(unix)]
#[tokio::test]
async fn faststart_conversion_leaves_a_book_somebody_is_listening_to() {
    let root = tempfile::tempdir().unwrap();
    let Some((state, track, book_id, track_id)) = faststart_library(root.path()).await else {
        eprintln!("skipping: ffmpeg is not installed");
        return;
    };

    state
        .progress
        .set(
            "admin",
            &book_id,
            saved_position(&book_id, &track_id, 5_000),
        )
        .await
        .unwrap();

    let status =
        super::faststart_status(super::State(state.clone()), super::AdminUser(admin_user()))
            .await
            .unwrap()
            .0;
    assert_eq!(status.books.len(), 1);
    assert!(status.books[0].in_use);

    let job_id = super::create_job(&state, super::FASTSTART_JOB_KIND).await;
    let report = super::run_faststart_job(&state, &job_id, &super::FaststartRequest::default())
        .await
        .unwrap();
    assert_eq!(report.converted, 0);
    assert_eq!(report.skipped, 1);
    assert_eq!(
        super::faststart::inspect(&track).unwrap(),
        super::faststart::Layout::Trailing
    );

    // The same run asked for explicitly converts it.
    let job_id = super::create_job(&state, super::FASTSTART_JOB_KIND).await;
    let report = super::run_faststart_job(
        &state,
        &job_id,
        &super::FaststartRequest {
            book_id: Some(book_id),
            include_active: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(report.converted, 1);
    assert_eq!(
        super::faststart::inspect(&track).unwrap(),
        super::faststart::Layout::Faststart
    );
}

/// Somebody with write access to the library folder swaps a scanned track for
/// a link to an MP4 elsewhere. Neither the job nor a conversion started after
/// its survey may read that file or copy it into the library.
#[cfg(unix)]
#[tokio::test]
async fn faststart_conversion_refuses_a_track_swapped_for_a_link_after_the_scan() {
    let root = tempfile::tempdir().unwrap();
    let Some((state, track, _, _)) = faststart_library(root.path()).await else {
        eprintln!("skipping: ffmpeg is not installed");
        return;
    };
    let outside_dir = tempfile::tempdir().unwrap();
    let outside = outside_dir.path().join("elsewhere.m4b");
    std::fs::rename(&track, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &track).unwrap();
    let outside_bytes = std::fs::read(&outside).unwrap();

    let job_id = super::create_job(&state, super::FASTSTART_JOB_KIND).await;
    let report = super::run_faststart_job(&state, &job_id, &super::FaststartRequest::default())
        .await
        .unwrap();
    assert_eq!(report.converted, 0);

    // The same guard holds when the swap lands between survey and conversion.
    let tools = state.faststart_tools.clone().unwrap();
    let error = super::convert_contained_candidate(&tools, &track, &state.library_root, 0)
        .expect_err("a link must not be converted");
    assert!(matches!(error, super::faststart::ConversionError::Io(_)));

    assert!(std::fs::symlink_metadata(&track).unwrap().is_symlink());
    assert_eq!(std::fs::read(&outside).unwrap(), outside_bytes);
    let work_files = std::fs::read_dir(track.parent().unwrap())
        .unwrap()
        .chain(std::fs::read_dir(outside_dir.path()).unwrap())
        .filter_map(Result::ok)
        .filter(|entry| super::faststart::is_work_file(&entry.path()))
        .count();
    assert_eq!(work_files, 0);
}

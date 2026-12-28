use super::*;

pub(crate) async fn load_library_identities(path: &FsPath) -> anyhow::Result<LibraryIdentityStore> {
    match fs::read_to_string(path).await {
        Ok(contents) => {
            let LoadedIdentities { store, migrated } = parse_library_identities(&contents)?;
            if !migrated {
                return Ok(store);
            }
            let backup = path.with_extension("json.pre-v1");
            let valid_backup = match fs::read_to_string(&backup).await {
                Ok(existing) => {
                    parse_library_identities(&existing).is_ok_and(|loaded| loaded.migrated)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            if !valid_backup {
                write_bytes_atomic(&backup, contents.as_bytes())
                    .await
                    .map_err(|error| {
                        anyhow::anyhow!(
                            "could not back up {} before migrating identities: {}",
                            path.display(),
                            error.message
                        )
                    })?;
            }
            Ok(store)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LibraryIdentityStore {
            version: IDENTITY_FORMAT_VERSION,
            ..Default::default()
        }),
        Err(error) => Err(error.into()),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LegacyIdentityStore {
    #[serde(default)]
    books: Vec<LegacyBookIdentity>,
    #[serde(default)]
    fingerprint_cache: BTreeMap<String, CachedFingerprint>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LegacyBookIdentity {
    fingerprint: String,
    book_id: String,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    tracks: Vec<LegacyTrackIdentity>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LegacyTrackIdentity {
    fingerprint: String,
    track_id: String,
    #[serde(default)]
    paths: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct LoadedIdentities {
    pub(crate) store: LibraryIdentityStore,
    pub(crate) migrated: bool,
}

#[derive(Debug)]
pub(crate) struct NewerIdentityFormat {
    pub(crate) version: u64,
}

impl std::fmt::Display for NewerIdentityFormat {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "library-identities.json was written by a newer OperaLibre (format {}, this build understands {IDENTITY_FORMAT_VERSION}).",
            self.version
        )
    }
}

impl std::error::Error for NewerIdentityFormat {}

pub(crate) fn parse_library_identities(contents: &str) -> anyhow::Result<LoadedIdentities> {
    let value: serde_json::Value = serde_json::from_str(contents)?;
    let versioned = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if versioned >= 1 {
        if versioned > u64::from(IDENTITY_FORMAT_VERSION) {
            return Err(NewerIdentityFormat { version: versioned }.into());
        }
        return Ok(LoadedIdentities {
            store: serde_json::from_value(value)?,
            migrated: false,
        });
    }

    let legacy: LegacyIdentityStore = serde_json::from_value(value)?;
    Ok(LoadedIdentities {
        store: migrate_legacy_identities(legacy),
        migrated: true,
    })
}

pub(super) fn migrate_legacy_identities(legacy: LegacyIdentityStore) -> LibraryIdentityStore {
    let books: Vec<BookIdentity> = legacy
        .books
        .into_iter()
        .map(|book| BookIdentity {
            fingerprint: book.fingerprint,
            fingerprint_history: Vec::new(),
            book_id: book.book_id,
            paths: book
                .paths
                .iter()
                .map(|path| IdentityPath::new(DEFAULT_ROOT_ID, path))
                .collect(),
            tracks: book
                .tracks
                .into_iter()
                .map(|track| TrackIdentity {
                    fingerprint: track.fingerprint,
                    track_id: track.track_id,
                    paths: track
                        .paths
                        .iter()
                        .map(|path| IdentityPath::new(DEFAULT_ROOT_ID, path))
                        .collect(),
                })
                .collect(),
            last_seen_scan: 0,
            track_count: 0,
            duration_seconds: None,
            added_at: 0,
        })
        .collect();

    let cached_aliases = legacy
        .fingerprint_cache
        .keys()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let present_fingerprints = books
        .iter()
        .filter(|book| {
            book.tracks.iter().any(|track| {
                track
                    .paths
                    .iter()
                    .any(|path| cached_aliases.contains(path.relative_path.as_str()))
            })
        })
        .map(|book| book.fingerprint.clone())
        .collect::<Vec<_>>();
    let mut manifests = BTreeMap::new();
    if !present_fingerprints.is_empty() {
        manifests.insert(
            DEFAULT_ROOT_ID.to_string(),
            RootManifest {
                book_fingerprints: present_fingerprints,
                scan: 0,
            },
        );
    }

    let mut fingerprint_cache = BTreeMap::new();
    fingerprint_cache.insert(DEFAULT_ROOT_ID.to_string(), legacy.fingerprint_cache);

    LibraryIdentityStore {
        version: IDENTITY_FORMAT_VERSION,
        books,
        fingerprint_cache,
        scan_counter: 0,
        manifests,
        pending_shrink: BTreeMap::new(),
    }
}

pub(crate) fn library_identity_path(root: &FsPath, path: &FsPath) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) fn remember_identity_path(paths: &mut Vec<IdentityPath>, path: IdentityPath) {
    const MAX_IDENTITY_PATH_ALIASES: usize = 32;
    paths.retain(|candidate| candidate != &path);
    paths.push(path);
    let excess = paths.len().saturating_sub(MAX_IDENTITY_PATH_ALIASES);
    paths.drain(..excess);
}

pub(crate) fn mint_identity_id() -> String {
    hex_digest(random_bytes::<16>())
}

#[cfg(test)]
pub(crate) fn file_identity_fingerprint(path: &FsPath) -> anyhow::Result<String> {
    let root = ScanRoot::new(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("missing parent"))?,
    )?;
    let (mut file, metadata) = root.open(path)?;
    file_identity_fingerprint_file(&mut file, metadata.len())
}
fn file_identity_fingerprint_file(file: &mut std::fs::File, size: u64) -> anyhow::Result<String> {
    const SAMPLE_BYTES: usize = 64 * 1024;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());

    let mut sample = vec![0_u8; SAMPLE_BYTES];
    let first_read = read_sample(file, &mut sample)?;
    hasher.update((first_read as u64).to_le_bytes());
    hasher.update(&sample[..first_read]);

    if size > SAMPLE_BYTES as u64 {
        std::io::Seek::seek(file, std::io::SeekFrom::End(-(SAMPLE_BYTES as i64)))?;
        let last_read = read_sample(file, &mut sample)?;
        hasher.update((last_read as u64).to_le_bytes());
        hasher.update(&sample[..last_read]);
    }

    Ok(hex_digest(hasher.finalize()))
}

pub(crate) fn read_sample(
    reader: &mut impl std::io::Read,
    sample: &mut [u8],
) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < sample.len() {
        match reader.read(&mut sample[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

pub(crate) fn path_identity_fingerprint(path: &FsPath) -> String {
    format!("path:{}", stable_id(&path.to_string_lossy()))
}

pub(super) type ScannedFingerprint = (PathBuf, String, String, u64, u64);
#[cfg(test)]
pub(crate) fn fingerprint_tracks(
    library_root: &FsPath,
    files: &[PathBuf],
    previous: BTreeMap<String, CachedFingerprint>,
) -> (
    HashMap<PathBuf, String>,
    BTreeMap<String, CachedFingerprint>,
) {
    fingerprint_tracks_in(
        &ScanRoot::new(library_root).unwrap(),
        library_root,
        files,
        previous,
        |_| Ok(()),
    )
    .unwrap()
}
/// An opened audio file, on its way from the fingerprint to the tag parser.
pub(super) struct ScannedFile<'a> {
    pub(super) path: &'a FsPath,
    pub(super) alias: &'a str,
    pub(super) file: std::fs::File,
    pub(super) metadata: &'a std::fs::Metadata,
    /// The previous scan's fingerprint still stands.
    pub(super) fingerprint_known: bool,
}
pub(super) fn fingerprint_tracks_in(
    root: &ScanRoot,
    library_root: &FsPath,
    files: &[PathBuf],
    previous: BTreeMap<String, CachedFingerprint>,
    read_metadata: impl FnMut(ScannedFile<'_>) -> anyhow::Result<()> + Send,
) -> anyhow::Result<(
    HashMap<PathBuf, String>,
    BTreeMap<String, CachedFingerprint>,
)> {
    // Fingerprinting can overlap the one bounded metadata parser. Pass
    // the same checked file on to it, with at most one file per worker.
    let read_metadata = std::sync::Mutex::new(read_metadata);
    let scanned: Vec<ScannedFingerprint> = parallel_map_slice(files, |path| {
        let alias = library_identity_path(library_root, path);
        let (mut file, metadata) = root.open(path)?;
        let size = metadata.len();
        let modified_ms = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|since_epoch| u64::try_from(since_epoch.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        let cached = previous
            .get(&alias)
            .filter(|entry| entry.size == size && entry.modified_ms == modified_ms);
        let fingerprint = match cached {
            Some(entry) => entry.fingerprint.clone(),
            None => {
                let sampled =
                    file_identity_fingerprint_file(&mut file, size).unwrap_or_else(|error| {
                        tracing::warn!("could not fingerprint {}: {error}", path.display());
                        path_identity_fingerprint(path)
                    });
                std::io::Seek::rewind(&mut file)?;
                sampled
            }
        };
        read_metadata
            .lock()
            .unwrap_or_else(|error| error.into_inner())(ScannedFile {
            path,
            alias: &alias,
            file,
            metadata: &metadata,
            fingerprint_known: cached.is_some(),
        })?;
        Ok((path.clone(), alias, fingerprint, size, modified_ms))
    })
    .into_iter()
    .collect::<anyhow::Result<Vec<_>>>()?;

    let mut fingerprints = HashMap::with_capacity(files.len());
    let mut cache = BTreeMap::new();
    for (path, alias, fingerprint, size, modified_ms) in scanned {
        if !fingerprint.starts_with("path:") {
            cache.insert(
                alias,
                CachedFingerprint {
                    fingerprint: fingerprint.clone(),
                    size,
                    modified_ms,
                },
            );
        }
        fingerprints.insert(path, fingerprint);
    }

    Ok((fingerprints, cache))
}

pub(crate) fn book_identity_fingerprint(track_fingerprints: &[String]) -> String {
    let mut sorted = track_fingerprints.to_vec();
    sorted.sort();
    let mut hasher = Sha256::new();
    for fingerprint in sorted {
        hasher.update((fingerprint.len() as u64).to_le_bytes());
        hasher.update(fingerprint.as_bytes());
    }
    hex_digest(hasher.finalize())
}

pub(crate) const PATH_TIER_STALE_AFTER_SCANS: u64 = 3;

pub(crate) struct ScannedGroup<'a> {
    pub(crate) book_fingerprint: &'a str,
    pub(crate) group_alias: &'a str,
    pub(crate) root_id: &'a str,
    pub(crate) grouped_files: &'a [PathBuf],
    pub(crate) track_fingerprints: &'a [String],
    pub(crate) track_aliases: &'a [String],
    pub(crate) duration_seconds: Option<f64>,
}

pub(super) fn historical_addition_time(files: &[PathBuf]) -> u64 {
    files
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok())
        .filter_map(|metadata| {
            historical_file_time(metadata.created().ok(), metadata.modified().ok())
        })
        .min()
        .unwrap_or(0)
}

pub(crate) fn historical_file_time(
    created: Option<std::time::SystemTime>,
    modified: Option<std::time::SystemTime>,
) -> Option<u64> {
    let now = unix_now_seconds();
    [created, modified].into_iter().flatten().find_map(|time| {
        time.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs())
            .filter(|seconds| *seconds > 0 && *seconds <= now)
    })
}

#[derive(Eq, Hash, PartialEq)]
enum IdentityKey<'a> {
    Path(&'a str, &'a str),
    Fingerprint(&'a str),
}

#[derive(Default)]
struct IdentityMatcher<'a> {
    by_key: HashMap<IdentityKey<'a>, Vec<usize>>,
    used: Vec<bool>,
}

impl<'a> IdentityMatcher<'a> {
    fn add(&mut self, paths: &'a [IdentityPath], fingerprint: &'a str, history: &'a [String]) {
        let index = self.used.len();
        self.used.push(false);
        let paths = paths
            .iter()
            .map(|path| IdentityKey::Path(&path.root_id, &path.relative_path));
        let fingerprints = std::iter::once(fingerprint).chain(history.iter().map(String::as_str));
        for key in paths.chain(fingerprints.map(IdentityKey::Fingerprint)) {
            let indices = self.by_key.entry(key).or_default();
            // A repeated alias in a saved identity is still only one candidate.
            if indices.last() != Some(&index) {
                indices.push(index);
            }
        }
    }

    /// Claim only one-to-one matches. Even a group with several candidates
    /// competes for each of them until this pass is complete.
    fn claim<'b>(
        &mut self,
        claimed: &mut [Option<usize>],
        keys: impl Iterator<Item = IdentityKey<'b>>,
        eligible: impl Fn(usize, usize) -> bool,
    ) {
        let mut demand = vec![0usize; self.used.len()];
        let mut proposals = Vec::new();
        let mut matches = Vec::new();
        for (position, (claim, key)) in claimed.iter().zip(keys).enumerate() {
            if claim.is_some() {
                continue;
            }
            let Some(indices) = self.by_key.get(&key) else {
                continue;
            };
            matches.clear();
            for &index in indices {
                if !self.used[index] && eligible(position, index) {
                    demand[index] += 1;
                    matches.push(index);
                }
            }
            if let [only] = matches[..] {
                proposals.push((position, only));
            }
        }
        for (position, index) in proposals {
            if demand[index] == 1 {
                claimed[position] = Some(index);
                self.used[index] = true;
            }
        }
    }
}

pub(crate) fn resolve_library_identities(
    store: &mut LibraryIdentityStore,
    groups: &[ScannedGroup<'_>],
    mint: &mut dyn FnMut() -> String,
) -> Vec<(String, Vec<String>)> {
    let scan = store.scan_counter.saturating_add(1);
    let mut claimed_by: Vec<Option<usize>> = vec![None; groups.len()];
    let mut matcher = IdentityMatcher::default();
    for book in &store.books {
        matcher.add(&book.paths, &book.fingerprint, &book.fingerprint_history);
    }
    let paths = || {
        groups
            .iter()
            .map(|group| IdentityKey::Path(group.root_id, group.group_alias))
    };
    let fingerprints = || {
        groups
            .iter()
            .map(|group| IdentityKey::Fingerprint(group.book_fingerprint))
    };

    let scanned_fingerprints: HashSet<&str> = groups
        .iter()
        .map(|group| group.book_fingerprint)
        .collect::<HashSet<_>>();

    fn unclaimed_fingerprints<'a>(
        groups: &[ScannedGroup<'a>],
        claimed_by: &[Option<usize>],
    ) -> HashSet<&'a str> {
        groups
            .iter()
            .enumerate()
            .filter(|(position, _)| claimed_by[*position].is_none())
            .map(|(_, group)| group.book_fingerprint)
            .collect()
    }
    let current_is_present = |identity: &BookIdentity, unclaimed: &HashSet<&str>| {
        unclaimed.contains(identity.fingerprint.as_str())
    };

    let layout_matches = |identity: &BookIdentity, group: &ScannedGroup<'_>| {
        if identity.track_count != 0 && identity.track_count != group.grouped_files.len() {
            return false;
        }
        match (identity.duration_seconds, group.duration_seconds) {
            (Some(known), Some(found)) => {
                let tolerance = (known.abs() * LAYOUT_DURATION_TOLERANCE).max(2.0);
                (known - found).abs() <= tolerance
            }
            (Some(_), None) => false,
            (None, _) => true,
        }
    };

    let absent_from_scan = |identity: &BookIdentity, unclaimed: &HashSet<&str>| {
        !current_is_present(identity, unclaimed)
            && !identity
                .fingerprint_history
                .iter()
                .any(|candidate| scanned_fingerprints.contains(candidate.as_str()))
    };
    let recently_seen = |identity: &BookIdentity| {
        identity.last_seen_scan != 0
            && scan.saturating_sub(identity.last_seen_scan) <= PATH_TIER_STALE_AFTER_SCANS
    };

    let ignored_track_indexes = |identity: &BookIdentity, group: &ScannedGroup<'_>| {
        if group.track_aliases.is_empty()
            || group.track_aliases.len() != group.track_fingerprints.len()
        {
            return None;
        }
        let mut matched: HashSet<usize> = HashSet::new();
        for (alias, fingerprint) in group.track_aliases.iter().zip(group.track_fingerprints) {
            let (index, _) = identity.tracks.iter().enumerate().find(|(index, track)| {
                !matched.contains(index)
                    && track.fingerprint == *fingerprint
                    && track
                        .paths
                        .iter()
                        .any(|path| path.root_id == group.root_id && path.relative_path == *alias)
            })?;
            matched.insert(index);
        }
        let mut ignored = Vec::new();
        for (index, track) in identity.tracks.iter().enumerate() {
            if matched.contains(&index) {
                continue;
            }
            let path = track.paths.last()?;
            let name = path.relative_path.rsplit('/').next().unwrap_or_default();
            if !is_ignored_library_entry(name, false) {
                return None;
            }
            ignored.push(index);
        }
        (!ignored.is_empty()).then_some(ignored)
    };

    let current_matches = |position: usize, index: usize| {
        store.books[index].fingerprint == groups[position].book_fingerprint
    };
    matcher.claim(&mut claimed_by, paths(), current_matches);
    matcher.claim(&mut claimed_by, fingerprints(), current_matches);

    let unclaimed = unclaimed_fingerprints(groups, &claimed_by);
    matcher.claim(&mut claimed_by, paths(), |position, index| {
        let identity = &store.books[index];
        !current_is_present(identity, &unclaimed)
            && identity.matches_fingerprint(groups[position].book_fingerprint)
    });

    let unclaimed = unclaimed_fingerprints(groups, &claimed_by);
    matcher.claim(&mut claimed_by, fingerprints(), |_, index| {
        !current_is_present(&store.books[index], &unclaimed)
    });

    let unclaimed_p5 = unclaimed_fingerprints(groups, &claimed_by);
    matcher.claim(&mut claimed_by, paths(), |position, index| {
        let identity = &store.books[index];
        absent_from_scan(identity, &unclaimed_p5)
            && recently_seen(identity)
            && layout_matches(identity, &groups[position])
    });

    let unclaimed_p6 = unclaimed_fingerprints(groups, &claimed_by);
    let before_pass_6 = claimed_by.clone();
    matcher.claim(&mut claimed_by, paths(), |position, index| {
        let identity = &store.books[index];
        let group = &groups[position];
        absent_from_scan(identity, &unclaimed_p6)
            && (recently_seen(identity)
                || (identity.last_seen_scan == 0
                    && store.scan_counter == 0
                    && store.manifests.get(group.root_id).is_some_and(|manifest| {
                        manifest.scan == 0
                            && manifest.book_fingerprints.contains(&identity.fingerprint)
                    })))
            && ignored_track_indexes(identity, group).is_some()
    });
    drop(matcher);
    let retirements: Vec<(usize, Vec<usize>)> = claimed_by
        .iter()
        .zip(&before_pass_6)
        .zip(groups)
        .filter(|((now, before), _)| now.is_some() && before.is_none())
        .filter_map(|((now, _), group)| {
            let index = (*now)?;
            Some((index, ignored_track_indexes(&store.books[index], group)?))
        })
        .collect();
    for (index, mut ignored) in retirements {
        ignored.sort_unstable_by(|a, b| b.cmp(a));
        for track in ignored {
            store.books[index].tracks.remove(track);
        }
    }

    let mut taken_book_ids = collect_book_ids(&store.books);
    let mut taken_track_ids = collect_track_ids(&store.books);
    for (position, group) in groups.iter().enumerate() {
        if claimed_by[position].is_some() {
            continue;
        }
        let index = store.books.len();
        let book_id = mint_unique_id(mint, &taken_book_ids);
        taken_book_ids.insert(book_id.clone());
        store.books.push(BookIdentity {
            fingerprint: group.book_fingerprint.to_string(),
            fingerprint_history: Vec::new(),
            book_id,
            paths: vec![IdentityPath::new(group.root_id, group.group_alias)],
            tracks: Vec::new(),
            last_seen_scan: scan,
            track_count: group.grouped_files.len(),
            duration_seconds: group.duration_seconds,
            added_at: unix_now_seconds(),
        });
        claimed_by[position] = Some(index);
    }

    let mut outcomes = Vec::with_capacity(groups.len());
    for (position, group) in groups.iter().enumerate() {
        let index = claimed_by[position].expect("every group is claimed or minted above");
        let identity = &mut store.books[index];
        if identity.added_at == 0 {
            identity.added_at = historical_addition_time(group.grouped_files);
        }
        identity.record_fingerprint(group.book_fingerprint);
        identity.last_seen_scan = scan;
        identity.track_count = group.grouped_files.len();
        if group.duration_seconds.is_some() {
            identity.duration_seconds = group.duration_seconds;
        }
        remember_identity_path(
            &mut identity.paths,
            IdentityPath::new(group.root_id, group.group_alias),
        );
        let track_ids = resolve_track_identities(identity, group, mint, &mut taken_track_ids);
        outcomes.push((identity.book_id.clone(), track_ids));
    }

    store.scan_counter = scan;
    outcomes
}

pub(super) fn collect_book_ids(books: &[BookIdentity]) -> HashSet<String> {
    books.iter().map(|book| book.book_id.clone()).collect()
}

pub(super) fn collect_track_ids(books: &[BookIdentity]) -> HashSet<String> {
    books
        .iter()
        .flat_map(|book| book.tracks.iter().map(|track| track.track_id.clone()))
        .collect()
}

pub(super) fn mint_unique_id(mint: &mut dyn FnMut() -> String, taken: &HashSet<String>) -> String {
    for _ in 0..64 {
        let candidate = mint();
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    panic!("could not mint a unique identity ID after 64 attempts");
}

pub(super) fn resolve_track_identities(
    identity: &mut BookIdentity,
    group: &ScannedGroup<'_>,
    mint: &mut dyn FnMut() -> String,
    taken_track_ids: &mut HashSet<String>,
) -> Vec<String> {
    let mut claimed: Vec<Option<usize>> = vec![None; group.grouped_files.len()];

    let scanned: HashSet<&str> = group
        .track_fingerprints
        .iter()
        .map(String::as_str)
        .collect();

    let mut matcher = IdentityMatcher::default();
    for track in &identity.tracks {
        matcher.add(&track.paths, &track.fingerprint, &[]);
    }
    let paths = || {
        group
            .track_aliases
            .iter()
            .map(|alias| IdentityKey::Path(group.root_id, alias))
    };
    let fingerprints = group
        .track_fingerprints
        .iter()
        .map(|fp| IdentityKey::Fingerprint(fp));
    matcher.claim(&mut claimed, paths(), |position, index| {
        identity.tracks[index].fingerprint == group.track_fingerprints[position]
    });
    matcher.claim(&mut claimed, fingerprints, |_, _| true);
    matcher.claim(&mut claimed, paths(), |_, index| {
        !scanned.contains(identity.tracks[index].fingerprint.as_str())
    });

    let mut track_ids = Vec::with_capacity(group.grouped_files.len());
    for (position, alias) in group.track_aliases.iter().enumerate() {
        let fingerprint = group.track_fingerprints[position].clone();
        let index = match claimed[position] {
            Some(index) => index,
            None => {
                let index = identity.tracks.len();
                let track_id = mint_unique_id(mint, taken_track_ids);
                taken_track_ids.insert(track_id.clone());
                identity.tracks.push(TrackIdentity {
                    fingerprint: fingerprint.clone(),
                    track_id,
                    paths: vec![IdentityPath::new(group.root_id, alias)],
                });
                index
            }
        };
        let track = &mut identity.tracks[index];
        track.fingerprint = fingerprint;
        remember_identity_path(&mut track.paths, IdentityPath::new(group.root_id, alias));
        track_ids.push(track.track_id.clone());
    }
    track_ids
}

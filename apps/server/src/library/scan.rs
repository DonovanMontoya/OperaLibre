use super::parsed_tracks::ParsedTracks;
use super::*;

pub(crate) const SCAN_SHRINK_FLOOR: f64 = 0.5;

pub(crate) enum ScanVerdict {
    Commit,
    Withhold {
        record_shrink: Option<(usize, String)>,
    },
}

impl ScanVerdict {
    #[cfg(test)]
    pub(crate) fn commits(&self) -> bool {
        matches!(self, ScanVerdict::Commit)
    }
}

pub(crate) fn scan_signature(aliases: &[String]) -> String {
    let mut sorted = aliases.to_vec();
    sorted.sort();
    let mut hasher = Sha256::new();
    for alias in sorted {
        hasher.update((alias.len() as u64).to_le_bytes());
        hasher.update(alias.as_bytes());
    }
    hex_digest(hasher.finalize())
}

pub(crate) fn assess_scan(
    identities: &LibraryIdentityStore,
    root_id: &str,
    scanned_aliases: &[String],
    walk_errors: &[String],
    root: &FsPath,
) -> ScanVerdict {
    let scanned_books = scanned_aliases.len();
    if !walk_errors.is_empty() {
        tracing::warn!(
            "library scan hit {} traversal error(s); identities left unchanged. First: {}",
            walk_errors.len(),
            walk_errors[0]
        );
        return ScanVerdict::Withhold {
            record_shrink: None,
        };
    }

    let known = identities
        .manifests
        .get(root_id)
        .map(|manifest| manifest.book_fingerprints.len())
        .unwrap_or(0);
    if known == 0 {
        return ScanVerdict::Commit;
    }

    let ratio = scanned_books as f64 / known as f64;
    if scanned_books > 0 && ratio >= SCAN_SHRINK_FLOOR {
        return ScanVerdict::Commit;
    }

    let signature = scan_signature(scanned_aliases);
    let confirmations = identities
        .pending_shrink
        .get(root_id)
        .filter(|pending| pending.signature == signature)
        .map(|pending| pending.observations)
        .unwrap_or(0);
    if confirmations + 1 >= SHRINK_CONFIRMATIONS {
        tracing::warn!(
            "library scan at {} found {scanned_books} books, down from {known}, for {} consecutive scans; accepting the reduction.",
            root.display(),
            confirmations + 1
        );
        return ScanVerdict::Commit;
    }

    tracing::warn!(
        "library scan at {} found {scanned_books} books, down from {known}; identities left unchanged (confirmation {} of {SHRINK_CONFIRMATIONS}).",
        root.display(),
        confirmations + 1
    );
    ScanVerdict::Withhold {
        record_shrink: Some((scanned_books, signature)),
    }
}

pub(super) fn note_shrink_observation(
    identities: &mut LibraryIdentityStore,
    record_shrink: Option<(usize, String)>,
) {
    match record_shrink {
        Some((book_count, signature)) => {
            let pending = identities
                .pending_shrink
                .entry(DEFAULT_ROOT_ID.to_string())
                .or_default();
            if pending.signature == signature {
                pending.observations = pending.observations.saturating_add(1);
            } else {
                pending.book_count = book_count;
                pending.signature = signature;
                pending.observations = 1;
            }
        }
        None => {
            identities.pending_shrink.remove(DEFAULT_ROOT_ID);
        }
    }
}

pub(crate) async fn rescan_library(state: &AppState) -> anyhow::Result<()> {
    let _rescan_guard = state.rescan_lock.lock().await;
    rescan_library_locked(&state.current_library()).await
}

/// Rescan for an owner who asked: every audio file is read, changed or not.
pub(crate) async fn reread_library(state: &AppState) -> anyhow::Result<()> {
    let _rescan_guard = state.rescan_lock.lock().await;
    scan_library(&state.current_library(), true).await
}

pub(crate) async fn rescan_library_locked(state: &AppState) -> anyhow::Result<()> {
    scan_library(state, false).await
}

async fn scan_library(state: &AppState, read_every_file: bool) -> anyhow::Result<()> {
    let mut identities = match load_library_identities(&state.library_identities_file).await {
        Ok(identities) => identities,
        Err(error) if error.downcast_ref::<NewerIdentityFormat>().is_some() => {
            tracing::warn!("library scan withheld: {error}");
            return Ok(());
        }
        Err(error) => return Err(error),
    };

    let input_root = match ScanRoot::new(&state.library_root) {
        Ok(root) => root,
        Err(error) => {
            if identities.pending_shrink.remove(DEFAULT_ROOT_ID).is_some() {
                write_json_atomic(&state.library_identities_file, &identities)
                    .await
                    .map_err(|error| anyhow::anyhow!(error.message))?;
            }
            return Err(error);
        }
    };
    let scan_root = state.library_root.clone();
    let (groups, cue_sheets, walk_errors) = tokio::task::spawn_blocking(move || {
        let walk = walk_audio_files_checked(&scan_root);
        (
            group_files_into_books(&scan_root, walk.files),
            walk.cue_sheets,
            walk.errors,
        )
    })
    .await?;
    let scanned_aliases = groups
        .iter()
        .map(|(group_key, _)| library_identity_path(&state.library_root, group_key))
        .collect::<Vec<_>>();
    if let ScanVerdict::Withhold { record_shrink } = assess_scan(
        &identities,
        DEFAULT_ROOT_ID,
        &scanned_aliases,
        &walk_errors,
        state.library_root.as_path(),
    ) {
        note_shrink_observation(&mut identities, record_shrink);
        write_json_atomic(&state.library_identities_file, &identities)
            .await
            .map_err(|error| anyhow::anyhow!(error.message))?;
        return Ok(());
    }

    let scanned_files = groups
        .iter()
        .flat_map(|(_, grouped_files)| grouped_files.iter().cloned())
        .collect::<Vec<_>>();
    let library_root = state.library_root.clone();
    let cached_fingerprints = identities
        .fingerprint_cache
        .remove(DEFAULT_ROOT_ID)
        .unwrap_or_default();

    let metadata_root = input_root.clone();
    let covers_dir = state.covers_dir.clone();
    let parsed_tracks_file = state
        .library_identities_file
        .with_file_name("parsed-tracks.cache");
    let saved_tracks = parsed_tracks_file.clone();
    let (
        track_fingerprints_by_path,
        fingerprint_cache,
        mut metadata_by_path,
        mut covers_by_path,
        mut normalized_covers,
        parsed_tracks,
    ) = tokio::task::spawn_blocking(move || {
        let mut normalized_covers = NormalizedCovers::load(&covers_dir);
        let mut parsed_tracks = ParsedTracks::load(&saved_tracks, read_every_file);
        let mut metadata_by_path = HashMap::with_capacity(scanned_files.len());
        let mut covers_by_path = HashMap::new();
        let mut budget = MetadataCounter {
            remaining: 128 * 1024 * 1024,
        };
        let (fingerprints, cache) = fingerprint_tracks_in(
            &metadata_root,
            &library_root,
            &scanned_files,
            cached_fingerprints,
            |scanned| {
                let path = scanned.path;
                let mut metadata = parsed_tracks.read(scanned, &mut normalized_covers);
                if let Some(cover) = metadata.cover_art.take() {
                    let cover = ScannedCover::new(metadata_root.clone(), path, cover);
                    covers_by_path.insert(path.to_path_buf(), cover);
                }
                serde_json::to_writer(&mut budget, &metadata)?;
                metadata_by_path.insert(path.to_path_buf(), metadata);
                Ok(())
            },
        )?;
        cue::apply_cue_sheets(
            &metadata_root,
            &cue_sheets,
            &mut metadata_by_path,
            &mut budget,
        )?;
        Ok::<_, anyhow::Error>((
            fingerprints,
            cache,
            metadata_by_path,
            covers_by_path,
            normalized_covers,
            parsed_tracks,
        ))
    })
    .await??;
    identities
        .fingerprint_cache
        .insert(DEFAULT_ROOT_ID.to_string(), fingerprint_cache);

    let metadata_overrides = state.metadata_overrides.read().await.clone();
    let mut reading_paths = HashMap::new();

    struct PreparedGroup {
        group_key: PathBuf,
        grouped_files: Vec<PathBuf>,
        track_fingerprints: Vec<String>,
        track_aliases: Vec<String>,
        book_fingerprint: String,
        group_alias: String,
        duration_seconds: Option<f64>,
    }

    let prepared = groups
        .into_iter()
        .map(|(group_key, grouped_files)| {
            let track_fingerprints = grouped_files
                .iter()
                .map(|path| {
                    track_fingerprints_by_path
                        .get(path)
                        .cloned()
                        .unwrap_or_else(|| path_identity_fingerprint(path))
                })
                .collect::<Vec<_>>();
            let track_aliases = grouped_files
                .iter()
                .map(|path| library_identity_path(&state.library_root, path))
                .collect::<Vec<_>>();
            let duration_seconds = grouped_files
                .iter()
                .try_fold(0.0_f64, |total, path| {
                    metadata_by_path
                        .get(path)
                        .and_then(|metadata| metadata.duration_seconds)
                        .map(|duration| total + duration)
                })
                .filter(|total| *total > 0.0);
            PreparedGroup {
                book_fingerprint: book_identity_fingerprint(&track_fingerprints),
                group_alias: library_identity_path(&state.library_root, &group_key),
                duration_seconds,
                group_key,
                grouped_files,
                track_fingerprints,
                track_aliases,
            }
        })
        .collect::<Vec<_>>();

    let (mut identities, prepared, resolved) = tokio::task::spawn_blocking(move || {
        let mut identities = identities;
        let scanned_groups = prepared
            .iter()
            .map(|group| ScannedGroup {
                book_fingerprint: &group.book_fingerprint,
                group_alias: &group.group_alias,
                root_id: DEFAULT_ROOT_ID,
                grouped_files: &group.grouped_files,
                track_fingerprints: &group.track_fingerprints,
                track_aliases: &group.track_aliases,
                duration_seconds: group.duration_seconds,
            })
            .collect::<Vec<_>>();
        let resolved = resolve_library_identities(
            &mut identities,
            &scanned_groups,
            &mut (mint_identity_id as fn() -> String),
        );
        (identities, prepared, resolved)
    })
    .await?;

    let added_at_by_book_id: HashMap<String, u64> = identities
        .books
        .iter()
        .map(|identity| (identity.book_id.clone(), identity.added_at))
        .collect();

    let library_root = state.library_root.clone();
    let companion_root = input_root.clone();
    let sync_dir = state.sync_dir.clone();
    let (previous_sync_probes, previous_analyses) = {
        let library = state.library.read().await;
        (
            library.sync_probes.clone(),
            library.companion_analyses.clone(),
        )
    };
    let scan_cache_file = scan_cache_file(state);
    let (scan_cache, previous_sync_probes, previous_analyses) =
        tokio::task::spawn_blocking(move || {
            ScanCache::load(scan_cache_file, previous_sync_probes, previous_analyses)
        })
        .await?;
    let (
        metadata_overrides,
        mut books,
        book_paths,
        track_paths,
        sync_paths,
        sync_probes,
        extracted_covers,
        pending_companions,
        mut normalized_covers,
    ) = tokio::task::spawn_blocking(move || {
        let mut listings = DirectoryFiles::default();
        let sync_root = ScanRoot::new(&sync_dir).ok();
        let mut track_paths = HashMap::new();
        let mut book_paths = HashMap::new();
        let mut sync_paths = HashMap::new();
        let mut sync_candidates: Vec<(String, Option<PathBuf>)> = Vec::new();
        let mut extracted_covers: Vec<(String, ScannedCover)> = Vec::new();
        let mut books = Vec::new();
        let mut pending_companions: Vec<(usize, Vec<PathBuf>)> = Vec::new();
        for (position, group) in prepared.into_iter().enumerate() {
            let PreparedGroup {
                group_key,
                grouped_files,
                book_fingerprint,
                ..
            } = group;
            let (book_id, track_ids) = resolved[position].clone();
            book_paths.insert(book_id.clone(), group_key.clone());
            let mut metadata = grouped_files
                .iter()
                .map(|file_path| metadata_by_path.remove(file_path).unwrap_or_default())
                .collect::<Vec<_>>();

            let tracks = build_tracks(&book_id, &grouped_files, &track_ids, &metadata);
            for (track, file_path) in tracks.iter().zip(&grouped_files) {
                track_paths.insert(track.id.clone(), file_path.clone());
            }

            let duration_seconds = tracks
                .iter()
                .map(|track| track.duration_seconds)
                .try_fold(0.0, |sum, duration| duration.map(|value| sum + value));

            let mut title = book_title_for_group(&group_key, &grouped_files, &metadata);

            let embedded_cover = grouped_files
                .iter()
                .find_map(|file_path| covers_by_path.remove(file_path));
            let cover_art_url = embedded_cover
                .as_ref()
                .map(|_| format!("/api/books/{book_id}/cover"));
            let mut metadata_summary = merge_metadata_summary(&metadata);
            if let Some(imported) = libro_metadata_for_group_in(&input_root, &group_key) {
                title = clean_imported_title(&imported.title);
                if let Some(first) = metadata.first_mut() {
                    if !imported.authors.is_empty() {
                        first.author = Some(imported.authors.join(", "));
                    }
                    if !imported.audiobook_info.narrators.is_empty() {
                        first.narrator = Some(imported.audiobook_info.narrators.join(", "));
                    }
                }
                let summary = MetadataSummary {
                    description: (!imported.description.is_empty()).then_some(imported.description),
                    publisher: (!imported.publisher.is_empty()).then_some(imported.publisher),
                    published_date: (!imported.publication_date.is_empty())
                        .then_some(imported.publication_date),
                    series: imported.series,
                    series_position: imported.series_num.map(|n| {
                        n.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| n.to_string())
                    }),
                    genres: imported.genres.into_iter().map(|g| g.name).collect(),
                    raw_fields: vec![MetadataField {
                        key: "ISBN".into(),
                        value: imported.isbn,
                        description: None,
                    }],
                    ..Default::default()
                };
                metadata_summary = merge_two_summaries(summary, metadata_summary);
            }
            if let Some(sidecar) = libation_sidecar_for_group_in(
                &input_root,
                &group_key,
                &grouped_files,
                &mut listings,
            ) {
                if let Some(sidecar_title) = sidecar.title {
                    title = clean_imported_title(&sidecar_title);
                }
                metadata_summary = merge_two_summaries(sidecar.summary, metadata_summary);
                if let Some(subtitle) = sidecar.subtitle {
                    metadata_summary.subtitle = Some(subtitle);
                }
                if let Some(author) = sidecar.author {
                    metadata[0].author = Some(author);
                }
                if let Some(narrator) = sidecar.narrator {
                    metadata[0].narrator = Some(narrator);
                }
                if let Some(asin) = sidecar.asin {
                    metadata[0].asin = Some(asin);
                }
            }
            let book_chapters = build_book_chapters(&tracks);
            sync_candidates.push((
                book_id.clone(),
                find_sync_sidecar(&group_key, &grouped_files, &title, &mut listings),
            ));

            let mut book = Book {
                id: book_id.clone(),
                title,
                author: metadata.iter().find_map(|item| item.author.clone()),
                narrator: metadata.iter().find_map(|item| item.narrator.clone()),
                duration_seconds,
                track_count: tracks.len(),
                cover_art_url,
                has_cover_override: false,
                cover_art_content_type: None,
                description: metadata_summary.description.clone(),
                genres: metadata_summary.genres.clone(),
                tags: Vec::new(),
                published_date: metadata_summary.published_date.clone(),
                asin: metadata.iter().find_map(|item| item.asin.clone()),
                added_at: rfc3339_utc(
                    added_at_by_book_id
                        .get(book_id.as_str())
                        .copied()
                        .unwrap_or(0),
                ),
                reading_file: None,
                companions: Vec::new(),
                sync_file: None,
                chapters: book_chapters,
                metadata: metadata_summary,
                tracks,
                progress: None,
                shared_progress: Vec::new(),
                volume_gain: BOOK_VOLUME_GAIN_DEFAULT,
                volume_gain_source: VolumeGainSource::Default,
                auto_volume: true,
                audio_analysis: None,
                audio_fingerprint: book_fingerprint,
            };
            if let Some(metadata_override) = metadata_overrides.books.get(&book_id) {
                apply_book_metadata_override(&mut book, metadata_override);
            }
            let mut companion_candidates = discover_candidates(
                &group_key,
                &grouped_files,
                &book.title,
                embedded_cover.as_ref(),
                &mut normalized_covers,
                &mut listings,
            );
            if let Some(name) = metadata_overrides
                .books
                .get(&book_id)
                .and_then(|entry| entry.ebook_file_name.as_deref())
                .filter(|name| sanitize_filename(name) == *name)
            {
                let paired_path = (!group_key.is_dir())
                    .then(|| {
                        let parent = group_key.parent().unwrap_or(&library_root);
                        let requested = Some(std::ffi::OsStr::new(name));
                        // Uploads usually matched the audio stem during discovery.
                        // WalkDir can also match its root if it became a file.
                        if parent.file_name() != requested
                            && companion_candidates.iter().any(|path| {
                                path.file_name() == requested && path.parent() == Some(parent)
                            })
                        {
                            return None;
                        }
                        WalkDir::new(parent)
                            .max_depth(1)
                            .into_iter()
                            .filter_map(Result::ok)
                            .find(|entry| {
                                entry.file_type().is_file()
                                    && entry.file_name().to_str() == Some(name)
                                    && is_document(entry.path())
                            })
                            .map(walkdir::DirEntry::into_path)
                    })
                    .flatten();
                if let Some(paired_path) = paired_path
                    && !companion_candidates.contains(&paired_path)
                {
                    companion_candidates.push(paired_path);
                    companion_candidates.sort_by_key(|path| natural_path_key(path));
                }
            }
            if let Some(cover) = embedded_cover {
                extracted_covers.push((book_id.clone(), cover));
            }
            pending_companions.push((books.len(), companion_candidates));
            books.push(book);
        }
        // Reading a map means hashing all of it. That streams, so a map on
        // every worker costs no memory to speak of.
        let sync = sync_root.as_ref().map(|root| (root, sync_dir.as_path()));
        let sync_files = parallel_map_slice(&sync_candidates, |(book_id, sidecar)| {
            resolve_sync_file(
                &input_root,
                book_id,
                sidecar.as_deref(),
                sync,
                &previous_sync_probes,
            )
        });
        let mut sync_probes = SyncProbeCache::new();
        for (book, (sync_file, probes)) in books.iter_mut().zip(sync_files) {
            sync_probes.extend(probes);
            if let Some(sync_file) = sync_file {
                sync_paths.insert(book.id.clone(), sync_file.path);
                book.sync_file = Some(sync_file.file);
            }
        }
        (
            metadata_overrides,
            books,
            book_paths,
            track_paths,
            sync_paths,
            sync_probes,
            extracted_covers,
            pending_companions,
            normalized_covers,
        )
    })
    .await?;

    let candidate_paths = pending_companions
        .iter()
        .flat_map(|(_, paths)| paths.iter().cloned())
        .collect::<Vec<_>>();
    let companion_analyses = tokio::task::spawn_blocking(move || {
        analyze_all_in(&companion_root, &candidate_paths, &previous_analyses)
    })
    .await?;
    for (book_index, candidates) in pending_companions {
        let book = &mut books[book_index];
        let described = describe(
            &book.id,
            &candidates,
            &companion_analyses,
            book.duration_seconds,
        );
        for (companion, path) in &described {
            reading_paths.insert(companion.id.clone(), path.clone());
        }
        book.companions = described
            .into_iter()
            .map(|(companion, _)| companion)
            .collect();
        if let Some(name) = metadata_overrides
            .books
            .get(&book.id)
            .and_then(|entry| entry.ebook_file_name.as_deref())
            && let Some(index) = book
                .companions
                .iter()
                .position(|file| file.file_name == name && file.extension == "epub")
        {
            book.companions[index].kind = CompanionKind::Book;
            let paired = book.companions.remove(index);
            book.companions.insert(0, paired);
        }
        book.reading_file = primary_reading_file(&book.companions).map(|companion| ReadingFile {
            id: companion.id.clone(),
            file_name: companion.file_name.clone(),
            extension: companion.extension.clone(),
            content_type: companion.content_type.clone(),
            url: format!("/api/books/{}/readalong", book.id),
        });
    }

    identities.pending_shrink.remove(DEFAULT_ROOT_ID);
    identities.manifests.insert(
        DEFAULT_ROOT_ID.to_string(),
        RootManifest {
            book_fingerprints: identities
                .books
                .iter()
                .filter(|book| book.last_seen_scan == identities.scan_counter)
                .map(|book| book.fingerprint.clone())
                .collect(),
            scan: identities.scan_counter,
        },
    );
    write_json_atomic(&state.library_identities_file, &identities)
        .await
        .map_err(|error| anyhow::anyhow!(error.message))?;

    resolve_book_works(state, &books).await?;

    let covers_dir = state.covers_dir.clone();
    let cover_root = state.library_root.clone();
    let cover_paths = book_paths.clone();
    let published_covers = state.library.read().await.embedded_cover_art.clone();
    let (cover_art, embedded_cover_art, stale_covers, normalized_covers) =
        tokio::task::spawn_blocking(move || {
            let scanned = extracted_covers
                .iter()
                .map(|(id, cover)| {
                    (
                        id.clone(),
                        cover.picture.clone(),
                        cover.etag.clone(),
                        cover.len,
                    )
                })
                .collect::<Vec<_>>();
            let (embedded, stale) = write_covers(&covers_dir, extracted_covers, &published_covers)?;
            for (id, picture, etag, len) in scanned {
                if embedded
                    .get(&id)
                    .is_none_or(|cover| cover.etag != etag || cover.len != len)
                {
                    normalized_covers.forget(&picture);
                }
            }
            let mut covers = embedded.clone();
            for (id, metadata) in &metadata_overrides.books {
                if let Some(name) = &metadata.cover_file_name
                    && let Some(path) = cover_paths.get(id)
                    && let Some(cover) = read_cover_override(&cover_root, path, id, name)
                {
                    covers.insert(id.clone(), cover);
                }
            }
            Ok::<_, anyhow::Error>((covers, embedded, stale, normalized_covers))
        })
        .await
        .map_err(|error| anyhow::anyhow!("cover extraction failed: {error}"))??;

    let scan_cache = scan_cache.contents(&sync_probes, &companion_analyses);
    {
        let mut library = state.library.write().await;
        let current_overrides = state.metadata_overrides.read().await;
        for book in &mut books {
            if let Some(metadata_override) = current_overrides.books.get(&book.id) {
                apply_book_metadata_override(book, metadata_override);
            }
            let cover = cover_art.get(&book.id);
            let overridden = cover.is_some_and(|cover| {
                embedded_cover_art
                    .get(&book.id)
                    .is_none_or(|embedded| embedded.path != cover.path)
            });
            set_book_cover(book, cover, overridden);
        }
        drop(current_overrides);
        library.books.replace_if_changed(books);
        library.rebuild_book_indices();
        library.book_paths = book_paths;
        library.track_paths = track_paths;
        library.reading_paths = reading_paths;
        library.companion_analyses = companion_analyses;
        library.sync_probes = sync_probes;
        library.sync_paths = sync_paths;
        library.sync_scan_generation = library.sync_scan_generation.wrapping_add(1);
        library.cover_art = cover_art;
        library.embedded_cover_art = embedded_cover_art;
        library.catalogue_ready = true;
        library.catalogue_error = false;
    }
    remove_stale_covers(&stale_covers);
    normalized_covers.save(&state.covers_dir).await;
    scan_cache.save().await;
    tracing::debug!(
        reused = parsed_tracks.reused,
        parsed = parsed_tracks.parsed,
        "read audio tags"
    );
    parsed_tracks.save(&parsed_tracks_file).await;
    sync_report::schedule_backfill(state);
    schedule_analysis(state);
    crate::covers::schedule_thumb_warming(state);
    Ok(())
}

pub(super) fn build_tracks(
    book_id: &str,
    grouped_files: &[PathBuf],
    track_ids: &[String],
    metadata: &[TrackMetadata],
) -> Vec<Track> {
    grouped_files
        .iter()
        .enumerate()
        .map(|(index, file_path)| {
            let track_id = track_ids[index].clone();
            let chapters = metadata[index]
                .chapters
                .iter()
                .map(|chapter| Chapter {
                    id: stable_id(&format!("{track_id}:{}", chapter.start_seconds)),
                    title: clean_tag_text(&chapter.title),
                    track_id: track_id.clone(),
                    track_index: index,
                    start_seconds: chapter.start_seconds,
                    end_seconds: chapter.end_seconds,
                    source: chapter.source.clone(),
                })
                .collect::<Vec<_>>();
            Track {
                id: track_id.clone(),
                title: metadata[index]
                    .title
                    .as_deref()
                    .map(clean_imported_title)
                    .unwrap_or_else(|| {
                        file_path
                            .file_stem()
                            .and_then(|name| name.to_str())
                            .map(clean_imported_title)
                            .unwrap_or_else(|| "Untitled track".to_string())
                    }),
                file_name: file_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("track")
                    .to_string(),
                index,
                duration_seconds: metadata[index].duration_seconds,
                stream_url: format!("/api/books/{book_id}/tracks/{track_id}/stream"),
                chapters,
                metadata: metadata[index].summary.clone(),
            }
        })
        .collect()
}

pub(super) fn book_title_for_group(
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    metadata: &[TrackMetadata],
) -> String {
    let raw_title = if grouped_files.len() == 1 {
        metadata[0]
            .summary
            .album
            .clone()
            .or(metadata[0].title.clone())
            .unwrap_or_else(|| {
                grouped_files[0]
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Untitled book")
                    .to_string()
            })
    } else {
        group_key
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Untitled book")
            .to_string()
    };
    clean_imported_title(&raw_title)
}

pub(super) async fn resolve_book_works(state: &AppState, books: &[Book]) -> anyhow::Result<()> {
    let editions = books
        .iter()
        .map(|book| EditionCandidate {
            book_id: book.id.clone(),
            title: book.title.clone(),
            author: book.author.clone(),
            asin: book.asin.clone(),
            isbn: None,
            duration_seconds: book.duration_seconds,
        })
        .collect::<Vec<_>>();
    state
        .works
        .mutate_if_changed(move |works| {
            let now = unix_now_millis();
            let resolved_changed = works.resolve_editions(&editions, now, generate_session_token);
            let present = editions
                .iter()
                .map(|edition| edition.book_id.clone())
                .collect::<HashSet<_>>();
            let pruned_changed = works.prune_suggestions(&present);
            Ok(((), resolved_changed || pruned_changed))
        })
        .await
        .map_err(|error| anyhow::anyhow!(error.message))
}

pub(crate) struct DiscoveredSyncFile {
    pub(crate) file: SyncFile,
    pub(crate) path: PathBuf,
}

pub(super) fn find_companion_file(
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    book_title: &str,
    listings: &mut DirectoryFiles,
    is_candidate: impl Fn(&FsPath) -> bool,
    match_stem: impl Fn(&FsPath) -> Option<String>,
) -> Option<PathBuf> {
    let is_folder_book = group_key.is_dir();
    let search_dir = if is_folder_book {
        group_key.to_path_buf()
    } else {
        group_key.parent()?.to_path_buf()
    };
    let mut candidates = listings
        .non_audio_files(&search_dir)
        .iter()
        .filter(|path| is_candidate(path))
        .cloned()
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|a| natural_path_key(a));

    let audio_stems = grouped_files
        .iter()
        .filter_map(|path| path.file_stem().and_then(|name| name.to_str()))
        .map(normalize_match_key)
        .collect::<Vec<_>>();
    let group_stem = group_key
        .file_stem()
        .and_then(|name| name.to_str())
        .map(normalize_match_key);
    let title_key = normalize_match_key(book_title);

    candidates
        .iter()
        .find(|path| {
            let Some(stem) = match_stem(path) else {
                return false;
            };
            let stem_key = normalize_match_key(&stem);
            Some(&stem_key) == group_stem.as_ref()
                || stem_key == title_key
                || audio_stems.iter().any(|audio_stem| audio_stem == &stem_key)
        })
        .or_else(|| is_folder_book.then(|| candidates.first()).flatten())
        .cloned()
}

pub(crate) fn is_plain_file_token(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ProbedSyncMap {
    pub(crate) outdated: bool,
    pub(crate) identity: sync_report::MapIdentity,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct CachedSyncProbe {
    pub(super) version: FileVersion,
    /// Just before the map was opened to read it.
    pub(super) read_at: std::time::SystemTime,
    pub(super) generated: bool,
    pub(super) probe: ProbedSyncMap,
}

pub(crate) type SyncProbeCache = HashMap<PathBuf, CachedSyncProbe>;

#[cfg(test)]
pub(crate) fn probe_sync_map(path: &FsPath, generated: bool) -> Option<ProbedSyncMap> {
    probe_sync_map_in(path, generated, &[path.parent()?.to_path_buf()])
}
pub(crate) fn probe_sync_map_in(
    path: &FsPath,
    generated: bool,
    allowed_roots: &[PathBuf],
) -> Option<ProbedSyncMap> {
    let file = open_scan_file_in(path, allowed_roots).ok()?;
    probe_sync_map_file(file, generated)
}
pub(super) fn probe_sync_map_file(file: std::fs::File, generated: bool) -> Option<ProbedSyncMap> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Probe {
        #[serde(default)]
        precision: Option<String>,
        #[serde(default)]
        generator: Option<String>,
        #[serde(default)]
        mapping_revision: u32,
        #[serde(default)]
        generated_at: Option<String>,
    }
    struct DigestReader {
        file: std::fs::File,
        digest: Sha256,
        size: u64,
    }
    impl Read for DigestReader {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            let count = self.file.read(bytes)?;
            self.digest.update(&bytes[..count]);
            self.size += count as u64;
            Ok(count)
        }
    }
    let mut reader = std::io::BufReader::new(DigestReader {
        file,
        digest: Sha256::new(),
        size: 0,
    });
    let probe = serde_json::from_reader::<_, Probe>(&mut reader).ok()?;
    let reader = reader.into_inner();
    if probe
        .precision
        .as_deref()
        .unwrap_or(alignment::PRECISION_SENTENCE)
        != alignment::PRECISION_SENTENCE
    {
        return None;
    }
    Some(ProbedSyncMap {
        outdated: (generated || probe.generator.as_deref() == Some("echogarden"))
            && probe.mapping_revision < alignment::MAPPING_REVISION,
        identity: sync_report::MapIdentity {
            map_generated_at: probe.generated_at,
            map_size: reader.size,
            map_digest: hex_digest(reader.digest.finalize()),
        },
    })
}

#[cfg(test)]
pub(crate) fn find_sync_file(
    book_id: &str,
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    book_title: &str,
    sync_dir: &FsPath,
    listings: &mut DirectoryFiles,
) -> Option<DiscoveredSyncFile> {
    let root = ScanRoot::new(grouped_files.first()?.parent()?).ok()?;
    let sidecar = find_sync_sidecar(group_key, grouped_files, book_title, listings);
    let sync_root = ScanRoot::new(sync_dir).ok();
    resolve_sync_file(
        &root,
        book_id,
        sidecar.as_deref(),
        sync_root.as_ref().map(|root| (root, sync_dir)),
        &SyncProbeCache::new(),
    )
    .0
}

fn probe_sync_map_cached(
    root: &ScanRoot,
    path: &FsPath,
    generated: bool,
    previous: &SyncProbeCache,
    met: &mut Vec<(PathBuf, CachedSyncProbe)>,
) -> Option<ProbedSyncMap> {
    let now = std::time::SystemTime::now();
    let (file, metadata) = root.open(path).ok()?;
    let Some(version) = FileVersion::from_file(&file, &metadata) else {
        return probe_sync_map_file(file, generated);
    };
    let (probe, read_at) = match previous.get(path) {
        Some(cached) if cached.version == version && cached.generated == generated => {
            (cached.probe.clone(), cached.read_at)
        }
        _ => (probe_sync_map_file(file, generated)?, now),
    };
    met.push((
        path.to_path_buf(),
        CachedSyncProbe {
            version,
            read_at,
            generated,
            probe: probe.clone(),
        },
    ));
    Some(probe)
}

/// The sync map lying beside a book, if there is one.
fn find_sync_sidecar(
    group_key: &FsPath,
    grouped_files: &[PathBuf],
    book_title: &str,
    listings: &mut DirectoryFiles,
) -> Option<PathBuf> {
    find_companion_file(
        group_key,
        grouped_files,
        book_title,
        listings,
        |path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(has_sync_sidecar_suffix)
                .unwrap_or(false)
        },
        |path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name[..name.len() - SYNC_SIDECAR_SUFFIX.len()].to_string())
        },
    )
}

/// Chooses between a book's sidecar and its generated map. Also returns what
/// it learned about each map it met, for the next scan.
fn resolve_sync_file(
    root: &ScanRoot,
    book_id: &str,
    sidecar: Option<&FsPath>,
    sync: Option<(&ScanRoot, &FsPath)>,
    previous_probes: &SyncProbeCache,
) -> (Option<DiscoveredSyncFile>, Vec<(PathBuf, CachedSyncProbe)>) {
    let mut met = Vec::new();
    let found = choose_sync_file(root, book_id, sidecar, sync, previous_probes, &mut met);
    (found, met)
}

fn choose_sync_file(
    root: &ScanRoot,
    book_id: &str,
    sidecar: Option<&FsPath>,
    sync: Option<(&ScanRoot, &FsPath)>,
    previous_probes: &SyncProbeCache,
    met: &mut Vec<(PathBuf, CachedSyncProbe)>,
) -> Option<DiscoveredSyncFile> {
    let sidecar = sidecar.and_then(|path| {
        probe_sync_map_cached(root, path, false, previous_probes, met)
            .map(|probe| (path.to_path_buf(), probe))
    });
    let generated = sync.and_then(|(root, dir)| {
        if !is_plain_file_token(book_id)
            || sidecar.as_ref().is_some_and(|(_, probe)| !probe.outdated)
        {
            return None;
        }
        let path = dir.join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}"));
        probe_sync_map_cached(root, &path, true, previous_probes, met).map(|probe| (path, probe))
    });
    let (path, probe, source) = match (sidecar, generated) {
        (Some((_, sidecar)), Some((path, generated)))
            if sidecar.outdated && !generated.outdated =>
        {
            (path, generated, "generated")
        }
        (Some((path, probe)), _) => (path, probe, "sidecar"),
        (None, Some((path, probe))) => (path, probe, "generated"),
        (None, None) => return None,
    };
    let report =
        sync.and_then(|(_, dir)| sync_report::read_current_report(dir, book_id, &probe.identity));
    Some(DiscoveredSyncFile {
        file: SyncFile {
            readalong_export_url: format!("/api/books/{book_id}/readalong.epub"),
            outdated: probe.outdated,
            file_name: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("sync.json")
                .to_string(),
            source: source.into(),
            url: format!("/api/books/{book_id}/sync"),
            quality: report.as_ref().and_then(sync_report::SyncReport::quality),
            report_current: report.is_some(),
        },
        path,
    })
}

#[derive(Default)]
pub(crate) struct DirectoryFiles {
    non_audio: HashMap<PathBuf, Vec<PathBuf>>,
    /// Filled only for the folder that loose books share.
    pub(crate) libation_sidecars: HashMap<PathBuf, LibationSidecars>,
}

impl DirectoryFiles {
    /// Loose books share the root directory. Exclude audio on the first walk
    /// so each book only checks neighboring files that could accompany it.
    pub(crate) fn non_audio_files(&mut self, directory: &FsPath) -> &[PathBuf] {
        self.non_audio
            .entry(directory.to_path_buf())
            .or_insert_with(|| {
                WalkDir::new(directory)
                    .max_depth(1)
                    .into_iter()
                    .filter_map(Result::ok)
                    .filter(|entry| entry.file_type().is_file())
                    .filter(|entry| !is_supported_audio_file(entry.path()))
                    .filter(|entry| {
                        !is_ignored_library_entry(&entry.file_name().to_string_lossy(), false)
                    })
                    .map(walkdir::DirEntry::into_path)
                    .collect()
            })
    }
}

pub(crate) fn has_sync_sidecar_suffix(name: &str) -> bool {
    name.len() > SYNC_SIDECAR_SUFFIX.len()
        && name.is_char_boundary(name.len() - SYNC_SIDECAR_SUFFIX.len())
        && name[name.len() - SYNC_SIDECAR_SUFFIX.len()..].eq_ignore_ascii_case(SYNC_SIDECAR_SUFFIX)
}

pub(crate) fn is_supported_audio_file(path: &FsPath) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(extension))
        })
        .unwrap_or(false)
}

pub(crate) struct AudioWalk {
    pub(crate) files: Vec<PathBuf>,
    cue_sheets: Vec<PathBuf>,
    pub(crate) errors: Vec<String>,
}

pub(super) const IGNORED_DIRECTORY_NAMES: &[&str] = &[
    "#recycle",
    "@Recycle",
    "@eaDir",
    "$RECYCLE.BIN",
    "System Volume Information",
    "lost+found",
];

pub(crate) fn is_ignored_library_entry(name: &str, is_dir: bool) -> bool {
    (name.starts_with('.') && !name.starts_with(".."))
        || (is_dir
            && IGNORED_DIRECTORY_NAMES
                .iter()
                .any(|ignored| ignored.eq_ignore_ascii_case(name)))
}

pub(crate) fn walk_audio_files_checked(root: &FsPath) -> AudioWalk {
    let mut errors = Vec::new();
    let mut files = Vec::new();
    let mut cue_sheets = Vec::new();
    for path in WalkDir::new(root)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || !is_ignored_library_entry(
                    &entry.file_name().to_string_lossy(),
                    entry.file_type().is_dir(),
                )
        })
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                errors.push(error.to_string());
                None
            }
        })
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .filter(|path| !faststart::is_work_file(path))
    {
        if is_supported_audio_file(&path) {
            files.push(path);
        } else if is_cue_sheet(&path) {
            cue_sheets.push(path);
        }
    }

    files.sort_by_cached_key(|a| natural_path_key(a));
    cue_sheets.sort_unstable();
    AudioWalk {
        files,
        cue_sheets,
        errors,
    }
}

pub(crate) fn group_files_into_books(
    root: &FsPath,
    files: Vec<PathBuf>,
) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let mut groups = Vec::<(PathBuf, Vec<PathBuf>)>::new();
    let mut group_index = HashMap::<PathBuf, usize>::new();

    for file_path in files {
        let parent = file_path.parent().unwrap_or(root);
        let key = if parent == root {
            file_path.clone()
        } else {
            parent.to_path_buf()
        };

        match group_index.get(&key) {
            Some(&index) => groups[index].1.push(file_path),
            None => {
                group_index.insert(key.clone(), groups.len());
                groups.push((key, vec![file_path]));
            }
        }
    }

    groups.sort_by_cached_key(|a| natural_path_key(&a.0));
    groups
}

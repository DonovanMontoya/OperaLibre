//! Streaming audiobook upload into a staged library folder, published by
//! rename only once the whole upload has been validated.

use crate::*;
use std::sync::{
    Weak,
    atomic::{AtomicU64, Ordering::Relaxed},
};

pub(crate) const MAX_UPLOAD_FILES: usize = 1_000;

pub(crate) const UPLOAD_STAGING_PREFIX: &str = ".operalibre-upload-";

/// Remove staging folders an earlier process left in the library: an upload
/// interrupted by a crash or a hard stop never reached its own cleanup. Runs
/// before the listener is up, so nothing can be mid-upload. Returns how many
/// were removed; a library root that does not exist yet has none.
pub(crate) fn sweep_upload_staging_dirs(library_root: &FsPath) -> io::Result<usize> {
    let entries = match std::fs::read_dir(library_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with(UPLOAD_STAGING_PREFIX) || !entry.file_type()?.is_dir() {
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => removed += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(
                    path = %entry.path().display(),
                    "failed to remove leftover upload staging folder: {error}"
                );
            }
        }
    }
    Ok(removed)
}

/// The bytes each arriving upload has still to write. An upload owns its count,
/// so one that ends in any way stops being counted.
pub(crate) type ArrivingUploads = std::sync::Mutex<Vec<Weak<AtomicU64>>>;

/// Refuse an upload that could take the room of those already arriving. One
/// that is alone is always tried: some network drives and pools report their
/// free space wrongly. A volume that cannot report it counts as full, which
/// protects what is already arriving.
async fn reserve_upload_space(
    arriving: &ArrivingUploads,
    size: u64,
    keep_free: u64,
    available: impl FnOnce() -> io::Result<u64> + Send + 'static,
) -> Result<Arc<AtomicU64>, ApiError> {
    let remaining = Arc::new(AtomicU64::new(size));
    let others: Vec<u64> = {
        let mut arriving = arriving.lock().unwrap();
        arriving.retain(|upload| upload.strong_count() > 0);
        let others = arriving.iter().filter_map(Weak::upgrade);
        let others = others.map(|upload| upload.load(Relaxed)).collect();
        arriving.push(Arc::downgrade(&remaining));
        others
    };
    if others.is_empty() {
        return Ok(remaining);
    }
    // Free space is read after this upload is counted, so two that start
    // together cannot both be given the same bytes. A network drive that has
    // gone away may never answer: only this upload waits for it.
    let available = tokio::task::spawn_blocking(available)
        .await
        .map_err(|error| ApiError::internal(format!("Could not check free space: {error}")))?;
    let needed = others
        .iter()
        .fold(size, |sum, left| sum.saturating_add(*left));
    if !download_volume_has_capacity(available.unwrap_or(0), needed, keep_free) {
        return Err(ApiError {
            status: StatusCode::INSUFFICIENT_STORAGE,
            message: "Not enough free space for this upload while another one is still arriving. Try again when that one has finished.".into(),
            retry_after_seconds: RETRY_AFTER_SECONDS,
        });
    }
    Ok(remaining)
}

pub(crate) async fn upload_audiobook(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<Vec<Book>>, ApiError> {
    // Keeps the library where it is until the book is in it. The upload lock
    // waits for the whole body: a slow client must not hold up other changes.
    let _receiving = state.relocation.uploads.read().await;
    let state = state.current_library();
    fs::create_dir_all(&state.library_root).await?;

    // An upload that does not say how large it is may be as large as allowed.
    let size = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse().ok())
        .unwrap_or(u64::MAX)
        .min(state.max_upload_bytes.unwrap_or(u64::MAX));
    let volume = state.library_root.clone();
    let remaining = reserve_upload_space(
        &state.arriving_uploads,
        size,
        state.min_download_free_bytes,
        move || available_space(&volume),
    )
    .await?;

    let staging_name = format!("{UPLOAD_STAGING_PREFIX}{}", generate_session_token());
    let staging_path = state.library_root.join(staging_name);
    fs::create_dir(&staging_path).await?;
    let staging = UploadStaging(Some(staging_path));

    let _upload_guard =
        stage_and_publish_upload(&state, staging, &mut multipart, remaining).await?;

    rescan_library(&state).await?;
    Ok(Json(books_with_progress(&state, &auth).await?))
}

pub(crate) const MAX_EPUB_UPLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Publish one explicitly paired EPUB without replacing existing files.
pub(crate) async fn upload_ebook(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(book_id): Path<String>,
    mut multipart: Multipart,
) -> Result<Json<Vec<Book>>, ApiError> {
    let _upload_guard = state.upload_lock.lock().await;
    let state = state.current_library();
    {
        let library = state.library.read().await;
        let book = library.book(&book_id)?;
        if book
            .reading_file
            .as_ref()
            .is_some_and(|file| file.extension == "epub")
        {
            return Err(ApiError::conflict("This book already has a paired EPUB."));
        }
        if library.sync_paths.contains_key(&book_id) {
            return Err(ApiError::conflict(
                "This book has an existing sync map. Remove it before pairing a different reading copy.",
            ));
        }
    }
    let book_path = state
        .library
        .read()
        .await
        .book_paths
        .get(&book_id)
        .cloned()
        .ok_or(ApiError::not_found("Book not found"))?;

    let library_root = fs::canonicalize(&state.library_root).await?;
    let canonical_book_path = fs::canonicalize(&book_path).await?;
    if canonical_book_path == library_root || !canonical_book_path.starts_with(&library_root) {
        return Err(ApiError::forbidden(
            "The book path is outside the managed library.",
        ));
    }
    let metadata = fs::metadata(&canonical_book_path).await?;
    let (destination_dir, forced_name) = if metadata.is_dir() {
        (canonical_book_path, None)
    } else if metadata.is_file() {
        let parent = canonical_book_path
            .parent()
            .ok_or_else(|| ApiError::bad_request("The audiobook has no folder for its EPUB."))?;
        let stem = canonical_book_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| ApiError::bad_request("The audiobook file has no usable name."))?;
        (parent.to_path_buf(), Some(format!("{stem}.epub")))
    } else {
        return Err(ApiError::bad_request(
            "The book is not a regular file or folder.",
        ));
    };

    // The guard removes partial bytes on errors and request cancellation.
    // Bytes go through the handle tempfile created, never a reopen by path:
    // a reopen still running on the blocking pool when a cancelled request
    // drops the guard would recreate the file after the guard deleted it,
    // stranding it in the book's folder.
    let (staged_file, staged) = tempfile::Builder::new()
        .prefix(".operalibre-ebook-")
        .tempfile_in(&destination_dir)?
        .into_parts();
    let uploaded_name = receive_ebook_upload(
        &staged,
        fs::File::from_std(staged_file),
        &mut multipart,
        state.max_upload_bytes,
    )
    .await?;
    let name = forced_name.unwrap_or(uploaded_name);
    if name.len() > 255 {
        return Err(ApiError::bad_request(
            "The paired EPUB file name is too long.",
        ));
    }
    let destination = destination_dir.join(&name);
    let _rescan_guard = state.rescan_lock.lock().await;
    // Do not pair a root-level companion with a second title sharing its stem
    // or metadata title. The scanner's matching rules apply to every book.
    {
        let library = state.library.read().await;
        if metadata.is_file() {
            let stem = normalize_match_key(
                destination
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
            );
            for other in &library.books {
                if other.id == book_id {
                    continue;
                }
                if let Some(path) = library.book_paths.get(&other.id)
                    && path.parent() == book_path.parent()
                    && (normalize_match_key(&other.title) == stem
                        || normalize_match_key(
                            path.file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or_default(),
                        ) == stem)
                {
                    return Err(ApiError::conflict(
                        "This EPUB name would also match another audiobook. Put the audiobooks in separate folders before pairing.",
                    ));
                }
            }
        }
        let book = library.book(&book_id)?;
        if book
            .reading_file
            .as_ref()
            .is_some_and(|file| file.extension == "epub")
            || library.sync_paths.contains_key(&book_id)
        {
            return Err(ApiError::conflict(
                "This book's reading copy changed during the upload. Refresh and try again.",
            ));
        }
    }
    // persist_noclobber atomically refuses files (including dangling symlinks)
    // created by external importers while the transfer was in flight.
    staged.persist_noclobber(&destination).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            ApiError::conflict(
                "An EPUB with this name already exists. Existing files are never replaced.",
            )
        } else {
            ApiError::from(error.error)
        }
    })?;
    let published = tempfile::TempPath::try_from_path(&destination)?;
    state
        .metadata_overrides
        .mutate(|overrides| {
            overrides
                .books
                .entry(book_id.clone())
                .or_default()
                .ebook_file_name = Some(name.clone());
            Ok(())
        })
        .await?;
    // Once metadata is durable, retain the file even if refreshing fails.
    published
        .keep()
        .map_err(|error| ApiError::from(error.error))?;
    if rescan_library_locked(&state).await.is_err() {
        return Err(ApiError::service_unavailable(
            "The EPUB was saved, but the library could not refresh. Rescan the library to finish pairing.",
        ));
    }
    let library = state.library.read().await;
    if library
        .book(&book_id)?
        .reading_file
        .as_ref()
        .is_none_or(|file| file.file_name != name)
    {
        return Err(ApiError::service_unavailable(
            "The EPUB was saved, but the library has not adopted it yet. Rescan the library to finish pairing.",
        ));
    }
    drop(library);
    Ok(Json(books_with_progress(&state, &auth).await?))
}

async fn receive_ebook_upload(
    staged: &FsPath,
    mut output: fs::File,
    multipart: &mut Multipart,
    max_upload_bytes: Option<u64>,
) -> Result<String, ApiError> {
    let mut uploaded_name = None;
    while let Some(mut field) = multipart.next_field().await.map_err(multipart_error)? {
        if field.name() != Some("file") {
            return Err(ApiError::bad_request("Only one EPUB file is accepted."));
        }
        if uploaded_name.is_some() {
            return Err(ApiError::bad_request("Choose exactly one EPUB file."));
        }
        let original_name = field
            .file_name()
            .ok_or_else(|| ApiError::bad_request("The EPUB needs a file name."))?;
        let file_name = sanitize_filename(original_name);
        if file_name.len() > 255 || !file_name.to_ascii_lowercase().ends_with(".epub") {
            return Err(ApiError::bad_request("Choose an EPUB (.epub) file."));
        }
        let mut bytes = 0u64;
        while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
            bytes = bytes.saturating_add(chunk.len() as u64);
            let limit = max_upload_bytes
                .unwrap_or(MAX_EPUB_UPLOAD_BYTES)
                .min(MAX_EPUB_UPLOAD_BYTES);
            if bytes > limit {
                return Err(ApiError::payload_too_large(format!(
                    "EPUB uploads are limited to {}.",
                    human_bytes(limit)
                )));
            }
            output.write_all(&chunk).await?;
        }
        output.flush().await?;
        if bytes == 0 {
            return Err(ApiError::bad_request("The EPUB is empty."));
        }
        uploaded_name = Some(file_name);
    }
    let name =
        uploaded_name.ok_or_else(|| ApiError::bad_request("Choose one EPUB file to upload."))?;
    // Closed before validation reopens the file by path.
    drop(output);
    let path = staged.to_path_buf();
    tokio::task::spawn_blocking(move || validate_uploaded_epub(&path))
        .await
        .map_err(|error| ApiError::internal(format!("Could not validate the EPUB: {error}")))?
        .map_err(|error| ApiError::bad_request(format!("The EPUB could not be read: {error}")))?;
    Ok(name)
}

fn validate_uploaded_epub(path: &FsPath) -> anyhow::Result<()> {
    // Inspect the archive from disk before allocating its contents. Fully read
    // bounded entries to verify CRCs, encryption, and actual expanded sizes.
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    anyhow::ensure!(archive.len() <= 4096, "The EPUB contains too many files.");
    let mut remaining = 64 * 1024 * 1024u64;
    let mut names = HashSet::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        anyhow::ensure!(
            names.insert(file.name()?.into_owned()),
            "The EPUB contains duplicate file names."
        );
        let limit = remaining.min(8 * 1024 * 1024);
        anyhow::ensure!(
            file.size() <= limit,
            "The EPUB's expanded contents are too large."
        );
        let count = std::io::copy(&mut file.take(limit + 1), &mut std::io::sink())?;
        anyhow::ensure!(
            count <= limit,
            "The EPUB's expanded contents are too large."
        );
        remaining -= count;
    }
    // Parsed from the archive already open, not a copy of the whole file.
    let epub = alignment::parse_epub_archive(&mut archive)?;
    anyhow::ensure!(
        epub.sections
            .iter()
            .any(|section| !section.text.trim().is_empty()),
        "The EPUB has no readable text. Choose an unencrypted ebook with a readable spine."
    );
    Ok(())
}

/// Owns an upload's staging folder and removes it when dropped, so an upload
/// abandoned for any reason (an error, a client that disconnects and has its
/// request future dropped, or a panic) does not leave its bytes in the library
/// until the next startup sweep.
struct UploadStaging(Option<PathBuf>);

impl UploadStaging {
    fn path(&self) -> &FsPath {
        self.0
            .as_deref()
            .expect("the staging folder is held until it is published")
    }

    /// Remove the folder on the blocking pool rather than on the async worker:
    /// a failed upload can be gigabytes of files.
    async fn discard(self) {
        let _ = tokio::task::spawn_blocking(move || drop(self)).await;
    }

    /// A cancelled request drops its join handle. Keep the folder with the
    /// worker until validation closes every file and directory handle.
    async fn validate(
        self,
        check: impl FnOnce(&FsPath) -> Result<(), ApiError> + Send + 'static,
    ) -> Result<Self, ApiError> {
        tokio::task::spawn_blocking(move || {
            check(self.path())?;
            Ok(self)
        })
        .await
        .map_err(|error| ApiError::internal(format!("Could not validate the upload: {error}")))?
    }
}

impl Drop for UploadStaging {
    fn drop(&mut self) {
        if let Some(path) = self.0.take()
            && let Err(error) = std::fs::remove_dir_all(&path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(
                path = %path.display(),
                "failed to remove upload staging folder: {error}"
            );
        }
    }
}

/// Receive the upload into the staging directory and move it into place under
/// its book name. The staging directory is removed unless it was published.
/// Returns the upload lock, taken once the body has arrived, so the caller can
/// add the book to the catalogue before anything else changes the library.
async fn stage_and_publish_upload(
    state: &AppState,
    staging: UploadStaging,
    multipart: &mut Multipart,
    remaining: Arc<AtomicU64>,
) -> Result<OwnedMutexGuard<()>, ApiError> {
    let received = receive_audiobook_upload(
        staging.path(),
        multipart,
        state.max_upload_bytes,
        &state.library_root,
        remaining,
    )
    .await;
    let upload = match received {
        Ok(upload) => upload,
        Err(error) => {
            staging.discard().await;
            return Err(error);
        }
    };
    let upload_guard = state.upload_lock.clone().lock_owned().await;
    let staging = if upload.cue_files.is_empty() {
        staging
    } else {
        staging
            .validate(move |path| {
                prepare_uploaded_cues(path, &upload.cue_files, &upload.audio_names)
            })
            .await?
    };
    // Recheck after validation, immediately before publishing the folder.
    let destination = state.library_root.join(&upload.book_name);
    if fs::try_exists(&destination).await? {
        staging.discard().await;
        return Err(book_name_taken(&upload.book_name));
    }
    // The rename and the decision to keep the folder run together on the
    // blocking pool, where a dropped request cannot split them. Removing the
    // staging path while a rename is in flight could otherwise delete files
    // from the book that rename just published. The lock goes along, so another
    // upload of the same name cannot pass its check before the rename is done.
    tokio::task::spawn_blocking(move || {
        let mut staging = staging;
        #[expect(
            clippy::disallowed_methods,
            reason = "moves a staged upload folder to a destination checked to be free"
        )]
        std::fs::rename(staging.path(), &destination)?;
        staging.0 = None;
        Ok::<_, io::Error>(upload_guard)
    })
    .await
    .map_err(|error| ApiError::internal(format!("Could not publish the upload: {error}")))?
    .map_err(ApiError::from)
}

fn book_name_taken(book_name: &str) -> ApiError {
    ApiError::conflict(format!(
        "A library folder named '{book_name}' already exists. Choose another book name."
    ))
}

struct ReceivedAudiobook {
    book_name: String,
    audio_names: HashMap<String, String>,
    cue_files: Vec<String>,
}

/// Receive the multipart body into `staging_path`. When the book name arrives
/// before the files — the order the web app sends — a name already in use
/// under `library_root` is refused before the audio is transferred.
async fn receive_audiobook_upload(
    staging_path: &FsPath,
    multipart: &mut Multipart,
    max_upload_bytes: Option<u64>,
    library_root: &FsPath,
    remaining: Arc<AtomicU64>,
) -> Result<ReceivedAudiobook, ApiError> {
    let mut book_name = None;
    let mut audio_names = HashMap::new();
    let mut cue_files = Vec::new();
    let mut total_bytes = 0u64;
    let mut uploaded_names = HashSet::new();
    let written = |bytes: usize| {
        let left = remaining.load(Relaxed);
        remaining.store(left.saturating_sub(bytes as u64), Relaxed);
    };

    while let Some(mut field) = multipart.next_field().await.map_err(multipart_error)? {
        match field.name() {
            Some("bookName") => {
                let mut bytes = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
                    if bytes.len().saturating_add(chunk.len()) > 1_024 {
                        return Err(ApiError::bad_request("Book name is too long."));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let value = String::from_utf8(bytes)
                    .map_err(|_| ApiError::bad_request("Book name must be valid UTF-8."))?;
                let trimmed = value.trim();
                if trimmed.is_empty() || trimmed.chars().count() > 200 {
                    return Err(ApiError::bad_request(
                        "Book name must be between 1 and 200 characters.",
                    ));
                }
                let safe_name = sanitize_filename(trimmed);
                if safe_name.len() > 240 {
                    return Err(ApiError::bad_request("Book name is too long."));
                }
                if fs::try_exists(library_root.join(&safe_name)).await? {
                    return Err(book_name_taken(&safe_name));
                }
                book_name = Some(safe_name);
            }
            Some("files") => {
                if uploaded_names.len() >= MAX_UPLOAD_FILES {
                    return Err(ApiError::bad_request(format!(
                        "An audiobook can contain at most {MAX_UPLOAD_FILES} files."
                    )));
                }
                let original_name = field
                    .file_name()
                    .ok_or_else(|| ApiError::bad_request("Every upload must have a file name."))?
                    .to_owned();
                let file_name = sanitize_filename(&original_name);
                if file_name.len() > 255 {
                    return Err(ApiError::bad_request(format!(
                        "The file name '{file_name}' is too long."
                    )));
                }
                let cue = is_cue_sheet(FsPath::new(&file_name));
                if !cue && !is_supported_audio_file(FsPath::new(&file_name)) {
                    return Err(ApiError::bad_request(format!(
                        "'{file_name}' is not a supported audiobook file."
                    )));
                }
                if !uploaded_names.insert(file_name.to_lowercase()) {
                    return Err(ApiError::bad_request(format!(
                        "The upload contains more than one file named '{file_name}'."
                    )));
                }

                let output_path = staging_path.join(&file_name);
                let mut output = fs::File::create(&output_path).await?;
                let mut file_bytes = 0u64;
                let mut unwritten = 0;
                while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
                    total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                    file_bytes = file_bytes.saturating_add(chunk.len() as u64);
                    if cue && file_bytes > MAX_CUE_BYTES {
                        return Err(ApiError::payload_too_large(
                            "CUE sheets are limited to 1 MiB.",
                        ));
                    }
                    if let Some(limit) = max_upload_bytes
                        && total_bytes > limit
                    {
                        return Err(ApiError::payload_too_large(format!(
                            "Audiobook uploads are limited to {} GiB.",
                            limit / GIBIBYTE_BYTES
                        )));
                    }
                    output.write_all(&chunk).await?;
                    // The file is still writing this chunk, but took it only
                    // after finishing the one before. An empty one waits for nothing.
                    if !chunk.is_empty() {
                        written(std::mem::replace(&mut unwritten, chunk.len()));
                    }
                }
                if file_bytes == 0 {
                    return Err(ApiError::bad_request(format!(
                        "'{file_name}' is empty and cannot be added to the library."
                    )));
                }
                output.flush().await?;
                written(unwritten);
                if cue {
                    cue_files.push(file_name);
                } else {
                    audio_names.insert(original_name, file_name);
                }
            }
            _ => {}
        }
    }

    if audio_names.is_empty() {
        return Err(ApiError::bad_request(
            "Choose at least one supported audiobook file to upload.",
        ));
    }

    Ok(ReceivedAudiobook {
        book_name: book_name.ok_or_else(|| ApiError::bad_request("Book name is required."))?,
        audio_names,
        cue_files,
    })
}

pub(crate) fn multipart_error(error: axum::extract::multipart::MultipartError) -> ApiError {
    ApiError::bad_request(format!("The audiobook upload could not be read: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cue_upload_cancelled_during_validation_cleans_up_after_its_handles_close() {
        let library = tempfile::tempdir().unwrap();
        let path = library.path().join("staging");
        std::fs::create_dir(&path).unwrap();
        std::fs::File::create(path.join("Disc.cue")).unwrap();
        let (opened, handles_open) = tokio::sync::oneshot::channel();
        let (release, wait_for_release) = std::sync::mpsc::channel();
        let staging = UploadStaging(Some(path.clone()));
        let request = tokio::spawn(staging.validate(move |path| {
            let root = ScanRoot::new(path)?;
            let file = root.open(&path.join("Disc.cue"))?;
            opened.send(()).unwrap();
            wait_for_release.recv().unwrap();
            drop((file, root));
            Ok(())
        }));
        handles_open.await.unwrap();
        request.abort();
        assert!(matches!(request.await, Err(e) if e.is_cancelled()));
        assert!(path.join("Disc.cue").is_file());
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while path.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn an_upload_is_only_refused_the_space_another_one_was_let_in_for() {
        let arriving = ArrivingUploads::default();
        let offline = || Err(io::Error::other("offline"));
        let fits = async |size, free| {
            reserve_upload_space(&arriving, size, 0, move || Ok(free))
                .await
                .is_ok()
        };
        // Alone, a volume that reports nothing free, or nothing at all, is tried.
        assert!(fits(8, 0).await);
        assert!(reserve_upload_space(&arriving, 8, 0, offline).await.is_ok());

        // Twelve free, eight coming, four of them written: a second try at the
        // same eight does not fit, and a small upload does.
        let first = reserve_upload_space(&arriving, 8, 0, || Ok(12))
            .await
            .unwrap();
        first.store(4, Relaxed);
        assert!(!fits(8, 8).await);
        assert!(!fits(5, 8).await);
        assert!(fits(4, 8).await);
        // The configured reserve stays free.
        assert!(
            reserve_upload_space(&arriving, 4, 1, || Ok(8))
                .await
                .is_err()
        );
        assert!(
            reserve_upload_space(&arriving, 1, 0, offline)
                .await
                .is_err()
        );
        // Of unknown size, with no limit configured.
        assert!(!fits(u64::MAX, u64::MAX - 1).await);

        drop(first);
        assert!(fits(8, 0).await);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn uploads_starting_together_are_not_given_the_same_space() {
        let runtime = tokio::runtime::Handle::current();
        for _ in 0..200 {
            let arriving = ArrivingUploads::default();
            let _first = reserve_upload_space(&arriving, 0, 0, || Ok(0))
                .await
                .unwrap();
            let start = std::sync::Barrier::new(4);
            let admitted = std::thread::scope(|scope| {
                let uploads = [(); 4].map(|()| {
                    scope.spawn(|| {
                        start.wait();
                        runtime
                            .block_on(reserve_upload_space(&arriving, 6, 0, || Ok(10)))
                            .ok()
                    })
                });
                // Kept until all are answered, as arriving uploads are.
                let answers = uploads.map(|upload| upload.join().unwrap());
                answers.iter().flatten().count()
            });
            assert!(admitted <= 1, "{admitted} were given the same space");
        }
    }

    /// On the test's single worker, so a query made there would stop the test.
    #[tokio::test]
    async fn only_the_new_upload_waits_for_a_volume_that_does_not_answer() {
        let arriving = ArrivingUploads::default();
        let first = reserve_upload_space(&arriving, 8, 0, || Ok(8))
            .await
            .unwrap();
        let (asked, was_asked) = tokio::sync::oneshot::channel();
        let (_answer, no_answer) = std::sync::mpsc::channel::<()>();
        {
            let mut second = std::pin::pin!(reserve_upload_space(&arriving, 8, 0, move || {
                asked.send(()).unwrap();
                let _ = no_answer.recv_timeout(Duration::from_secs(5));
                Ok(100)
            }));
            tokio::select! {
                biased;
                _ = &mut second => panic!("the query held up the worker"),
                asked = was_asked => asked.unwrap(),
            }
            // Its client leaves, and its share goes with it.
        }
        assert!(
            reserve_upload_space(&arriving, 4, 0, || Ok(12))
                .await
                .is_ok()
        );
        drop(first);
        assert!(
            reserve_upload_space(&arriving, 8, 0, || Ok(0))
                .await
                .is_ok()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_chunk_is_counted_until_it_is_written() {
        use axum::extract::FromRequest;
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
        let folder = tempfile::tempdir().unwrap();
        // A pipe stands in for a slow disk: it takes 64 KiB until it is read.
        let pipe = folder.path().join("01.wav");
        let name = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` is a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let unread = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&pipe)
            .unwrap();

        const AUDIO: usize = 300_000;
        let (mut client, body) = tokio::io::duplex(1024 * 1024);
        let head = "--b\r\nContent-Disposition: form-data; name=\"bookName\"\r\n\r\nBook\r\n--b\r\nContent-Disposition: form-data; name=\"files\"; filename=\"01.wav\"\r\n\r\n";
        client.write_all(head.as_bytes()).await.unwrap();
        client.write_all(&[7; AUDIO]).await.unwrap();
        let request = Request::builder()
            .header(CONTENT_TYPE, "multipart/form-data; boundary=b")
            .body(Body::from_stream(ReaderStream::with_capacity(
                body,
                1024 * 1024,
            )))
            .unwrap();
        let mut multipart = Multipart::from_request(request, &()).await.unwrap();
        let remaining = Arc::new(AtomicU64::new(1_000_000));
        let library = folder.path().join("library");
        let mut receiving = std::pin::pin!(receive_audiobook_upload(
            folder.path(),
            &mut multipart,
            None,
            &library,
            remaining.clone(),
        ));
        let paused = tokio::time::timeout(Duration::from_millis(300), &mut receiving).await;
        assert!(paused.is_err());
        assert_eq!(remaining.load(Relaxed), 1_000_000, "nothing is written yet");

        client.write_all(b"\r\n--b--\r\n").await.unwrap();
        drop(client);
        let disk = tokio::task::spawn_blocking(move || {
            let mut file = std::fs::File::open(&pipe).unwrap();
            drop(unread);
            std::io::copy(&mut file, &mut io::sink()).unwrap()
        });
        receiving.await.ok().unwrap();
        assert_eq!(disk.await.unwrap(), AUDIO as u64);
        // The last chunk too, before anything else is done with the files.
        assert_eq!(remaining.load(Relaxed), 1_000_000 - AUDIO as u64);
    }
}

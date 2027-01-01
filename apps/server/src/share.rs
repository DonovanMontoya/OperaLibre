//! Bounded, transport-neutral contracts for one-time book sharing.

use crate::*;
pub(crate) use operalibre_sharing::GIFT_MAX_LIFETIME_SECONDS;

pub(crate) const SHARE_MAX_ASSETS: usize = 256;
pub(crate) const SHARE_MAX_MESSAGE_CHARS: usize = 1_000;
pub(crate) const SHARE_MAX_PLANNED_ASSETS: usize = 256;

/// Canonical, non-secret metadata for a shared book. This is generated from
/// the scanned server record; request payloads are never used as its source.
pub(crate) fn canonical_share_metadata(book: &Book) -> anyhow::Result<Vec<u8>> {
    serde_json::to_vec(&serde_json::json!({
        "title": book.title,
        "author": book.author,
        "narrator": book.narrator,
        "description": book.description,
        "genres": book.genres,
        "tags": book.tags,
        "publishedDate": book.published_date,
        "asin": book.asin,
    }))
    .map_err(Into::into)
}
pub(crate) const SHARE_INVITATIONS_DOCUMENT: &str = "share-invitations";
pub(crate) const SHARE_DEFAULT_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;
const SHARE_MAX_INVITATIONS_PER_USER: usize = 16;
const SHARE_MAX_INVITATIONS: usize = 256;

fn share_now() -> Result<i64, ApiError> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ApiError::internal("Invalid system clock."))?
        .as_secs() as i64)
}

fn purge_finished_invitations(invitations: &mut Vec<ShareInvitation>, now: i64) {
    invitations
        .retain(|item| (item.expires_at > now && !item.revoked) || !item.broker_rooms.is_empty());
}

fn ensure_invitation_capacity(
    invitations: &[ShareInvitation],
    user_id: &str,
) -> Result<(), ApiError> {
    if invitations.len() >= SHARE_MAX_INVITATIONS
        || invitations
            .iter()
            .filter(|item| item.sender_user_id == user_id)
            .count()
            >= SHARE_MAX_INVITATIONS_PER_USER
    {
        return Err(ApiError::too_many_requests(
            "Too many retained share invitations. Revoke or clean up existing shares before creating another.",
        ));
    }
    Ok(())
}

fn selected_share_max_bytes(state: &AppState) -> u64 {
    state
        .max_book_download_bytes
        .unwrap_or(DEFAULT_MAX_BOOK_DOWNLOAD_GIB * GIBIBYTE_BYTES)
        .min(DEFAULT_MAX_BOOK_DOWNLOAD_GIB * GIBIBYTE_BYTES)
}

/// Keep admission charged to blocking work even when its HTTP waiter is dropped.
/// Successful preparation transfers the same permit to the sender or stream.
async fn blocking_share_preparation<T: Send + 'static>(
    permit: tokio::sync::OwnedSemaphorePermit,
    prepare: impl FnOnce() -> T + Send + 'static,
) -> Result<(T, tokio::sync::OwnedSemaphorePermit), tokio::task::JoinError> {
    tokio::task::spawn_blocking(move || (prepare(), permit)).await
}

/// Serializes invitation-store updates and sender registration in this process.
/// No sender survives a server restart. The key includes the server identity so
/// independent test servers and installations do not cancel one another.
struct ActiveSender {
    cancel: tokio::sync::watch::Sender<bool>,
    broker: crate::share_broker::BrokerClient,
    owner_secret: String,
    room: String,
    expires_at: u64,
    reservation_id: String,
}
static INVITATION_GATE: LazyLock<Mutex<HashMap<String, Vec<ActiveSender>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(test)]
tokio::task_local! {
    /// Lets a test that runs a revocation inside this scope learn when that
    /// revocation holds INVITATION_GATE and has detached its work, which a
    /// global `try_lock` cannot tell apart from parallel tests holding the gate.
    static REVOCATION_ADMITTED: Arc<tokio::sync::Notify>;
}

fn invitation_key(state: &AppState, digest: &str) -> String {
    format!("{}:{digest}", state.server_id)
}

#[cfg(test)]
pub(crate) async fn forget_invitation_runtime_for_test(state: &AppState, token: &str) {
    if let Some(senders) = INVITATION_GATE
        .lock()
        .await
        .remove(&invitation_key(state, &share_digest_string(token)))
    {
        for sender in senders {
            let _ = sender.cancel.send(true);
        }
    }
}

/// Whether each sender registered for this invitation has been cancelled.
#[cfg(test)]
pub(crate) async fn sender_cancellations_for_test(state: &AppState, token: &str) -> Vec<bool> {
    INVITATION_GATE
        .lock()
        .await
        .get(&invitation_key(state, &share_digest_string(token)))
        .map_or_else(Vec::new, |senders| {
            senders
                .iter()
                .map(|sender| *sender.cancel.borrow())
                .collect()
        })
}

#[cfg(unix)]
fn open_share_file(path: &FsPath, root: &FsPath) -> anyhow::Result<std::fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let relative = path
        .strip_prefix(root)
        .map_err(|_| anyhow::anyhow!("asset is outside root"))?;
    let components = relative
        .components()
        .map(|component| match component {
            std::path::Component::Normal(name) => {
                CString::new(name.as_encoded_bytes()).map_err(Into::into)
            }
            _ => anyhow::bail!("invalid asset path component"),
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    anyhow::ensure!(!components.is_empty(), "asset path is empty");
    let root_name = CString::new(root.as_os_str().as_encoded_bytes())?;
    let root_fd = unsafe {
        libc::open(
            root_name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if root_fd < 0 {
        anyhow::bail!("cannot open share root")
    }
    let mut dirfd = unsafe { OwnedFd::from_raw_fd(root_fd) };
    for component in &components[..components.len() - 1] {
        let next = unsafe {
            libc::openat(
                dirfd.as_raw_fd(),
                component.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if next < 0 {
            anyhow::bail!("asset ancestor is unavailable or symlinked")
        }
        dirfd = unsafe { OwnedFd::from_raw_fd(next) };
    }
    let fd = unsafe {
        libc::openat(
            dirfd.as_raw_fd(),
            components.last().unwrap().as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        anyhow::bail!("asset is unavailable or symlinked")
    }
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    anyhow::ensure!(
        file.metadata()?.is_file(),
        "share asset is not a regular file"
    );
    Ok(file)
}

#[cfg(windows)]
#[path = "share_open_windows.rs"]
mod windows_open;

#[cfg(windows)]
fn open_share_file(path: &FsPath, root: &FsPath) -> anyhow::Result<std::fs::File> {
    windows_open::open(path, root)
}

#[cfg(not(any(unix, windows)))]
fn open_share_file(_path: &FsPath, _root: &FsPath) -> anyhow::Result<std::fs::File> {
    anyhow::bail!("selected-asset sharing is unavailable on this platform")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ShareAssetKind {
    Audio,
    Ebook,
    Metadata,
    Cover,
    Alignment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareAsset {
    pub(crate) id: String,
    pub(crate) kind: ShareAssetKind,
    pub(crate) file_name: String,
    pub(crate) size_bytes: u64,
    pub(crate) sha256: String,
}

/// A file resolved by the server scanner. Callers must construct this from
/// `LibraryState` path maps; clients never provide paths to the planner.
#[derive(Debug, Clone)]
pub(crate) struct TrustedShareFile {
    pub(crate) id: String,
    pub(crate) kind: ShareAssetKind,
    pub(crate) file_name: String,
    pub(crate) path: PathBuf,
    pub(crate) size_bytes: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct PlannedShareFile {
    pub(crate) kind: ShareAssetKind,
    pub(crate) archive_name: String,
    pub(crate) path: PathBuf,
    pub(crate) size_bytes: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct GeneratedArchiveEntry {
    pub(crate) archive_name: String,
    pub(crate) contents: Vec<u8>,
}

/// Resolve only trusted candidates and reject traversal, symlinks escaping an
/// allowed root, duplicates, and oversized selections.
pub(crate) fn plan_selected_assets(
    candidates: &[TrustedShareFile],
    selected_ids: &[String],
    allowed_roots: &[&FsPath],
    max_bytes: u64,
) -> anyhow::Result<Vec<PlannedShareFile>> {
    if selected_ids.is_empty() || selected_ids.len() > SHARE_MAX_PLANNED_ASSETS {
        anyhow::bail!("invalid selected asset count")
    }
    let mut planned = Vec::with_capacity(selected_ids.len());
    let mut seen = HashSet::new();
    let mut total = 0_u64;
    for id in selected_ids {
        if !seen.insert(id) {
            anyhow::bail!("an asset was selected more than once")
        }
        let candidate = candidates
            .iter()
            .find(|candidate| candidate.id == *id)
            .ok_or_else(|| anyhow::anyhow!("selected asset is not available"))?;
        let canonical = candidate.path.canonicalize()?;
        let contained = allowed_roots.iter().any(|root| {
            root.canonicalize()
                .ok()
                .is_some_and(|root| canonical.starts_with(root))
        });
        if !contained || !canonical.is_file() {
            anyhow::bail!("selected asset is outside the library roots")
        }
        let actual_size = std::fs::metadata(&canonical)?.len();
        if actual_size != candidate.size_bytes {
            anyhow::bail!("selected asset changed during sharing")
        }
        total = total
            .checked_add(actual_size)
            .ok_or_else(|| anyhow::anyhow!("share size overflow"))?;
        if total > max_bytes {
            anyhow::bail!("selected assets exceed the configured size limit")
        }
        planned.push(PlannedShareFile {
            kind: candidate.kind,
            archive_name: candidate.file_name.clone(),
            path: canonical,
            size_bytes: actual_size,
        });
    }
    Ok(planned)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VerifiedArchiveAsset {
    pub(crate) name: String,
    pub(crate) kind: ShareAssetKind,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Debug, Clone)]
pub(crate) struct VerifiedArchive {
    pub(crate) assets: Vec<VerifiedArchiveAsset>,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

fn safe_archive_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 255
        && !name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control())
}

#[cfg(test)]
pub(crate) fn write_archive_fixture(
    output: &FsPath,
    planned: &[PlannedShareFile],
    generated: &[GeneratedArchiveEntry],
    root: &FsPath,
) -> anyhow::Result<()> {
    std::fs::File::create(output)?;
    write_verified_archive(output, planned, generated, root, u64::MAX)?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn write_verified_archive(
    output: &FsPath,
    files: &[PlannedShareFile],
    generated: &[GeneratedArchiveEntry],
    root: &FsPath,
    max_bytes: u64,
) -> anyhow::Result<VerifiedArchive> {
    write_verified_archive_roots(output, files, generated, &[root], max_bytes)
}

/// Hash the exact bytes while writing the selected archive, then hash the
/// resulting ZIP. Nothing from a client-supplied digest is used here.
fn write_verified_archive_roots(
    output: &FsPath,
    files: &[PlannedShareFile],
    generated: &[GeneratedArchiveEntry],
    roots: &[&FsPath],
    max_bytes: u64,
) -> anyhow::Result<VerifiedArchive> {
    use std::io::Seek;
    anyhow::ensure!(
        !files.is_empty() && files.len() + generated.len() <= SHARE_MAX_ASSETS,
        "invalid asset count"
    );
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .truncate(true)
        .open(output)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut assets = Vec::new();
    let mut names = HashSet::new();
    let mut total = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    for item in files {
        anyhow::ensure!(
            safe_archive_name(&item.archive_name) && names.insert(item.archive_name.to_lowercase()),
            "invalid or duplicate archive name"
        );
        let mut source = open_selected_source(&item.path, roots)?;
        anyhow::ensure!(
            source.metadata()?.len() == item.size_bytes,
            "selected asset size changed"
        );
        writer.start_file(&item.archive_name, options)?;
        let mut hash = Sha256::new();
        let mut written = 0_u64;
        loop {
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            written = written
                .checked_add(read as u64)
                .ok_or_else(|| anyhow::anyhow!("asset size overflow"))?;
            anyhow::ensure!(
                written <= item.size_bytes && (read as u64) <= max_bytes.saturating_sub(total),
                "selected assets exceed size limit"
            );
            total += read as u64;
            hash.update(&buffer[..read]);
            writer.write_all(&buffer[..read])?;
        }
        anyhow::ensure!(
            written == item.size_bytes,
            "selected asset changed during archive creation"
        );
        assets.push(VerifiedArchiveAsset {
            name: item.archive_name.clone(),
            kind: item.kind,
            size: written,
            sha256: hex_digest(hash.finalize()),
        });
    }
    for entry in generated {
        anyhow::ensure!(
            entry.archive_name == "metadata.json"
                && names.insert(entry.archive_name.to_lowercase()),
            "invalid generated archive name"
        );
        let size = entry.contents.len() as u64;
        anyhow::ensure!(
            size <= max_bytes.saturating_sub(total),
            "selected assets exceed size limit"
        );
        total += size;
        writer.start_file(&entry.archive_name, options)?;
        writer.write_all(&entry.contents)?;
        assets.push(VerifiedArchiveAsset {
            name: entry.archive_name.clone(),
            kind: ShareAssetKind::Metadata,
            size,
            sha256: hex_digest(Sha256::digest(&entry.contents)),
        });
    }
    let mut archive = writer.finish()?;
    let size = archive.seek(SeekFrom::End(0))?;
    anyhow::ensure!(size <= max_bytes, "archive exceeds size limit");
    archive.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    loop {
        let read = archive.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(VerifiedArchive {
        assets,
        size,
        sha256: hex_digest(hash.finalize()),
    })
}

struct PreparedArchive {
    archive: fs::File,
    receipt: VerifiedArchive,
    temp: tempfile::TempPath,
    permit: tokio::sync::OwnedSemaphorePermit,
}

async fn prepare_invitation_archive<T>(
    state: &AppState,
    invitation: &ShareInvitation,
    slots: &Arc<Semaphore>,
    capacity_message: &'static str,
    snapshot: impl FnOnce(&Book) -> T,
) -> Result<(PreparedArchive, T), ApiError> {
    let library = state.library.read().await;
    let candidates = trusted_candidates_for_book(&library, &invitation.manifest.book_id)?;
    let planned = plan_selected_assets(
        &candidates,
        &invitation.selected_asset_ids,
        &[
            state.library_root.as_path(),
            state.covers_dir.as_path(),
            state.sync_dir.as_path(),
        ],
        state.max_book_download_bytes.unwrap_or(u64::MAX),
    )
    .map_err(|error| ApiError::conflict(format!("Share contents changed: {error}")))?;
    let book = library.book(&invitation.manifest.book_id)?;
    let alignment = invitation_alignment(&library, invitation)?;
    let generated = if invitation.include_metadata {
        vec![GeneratedArchiveEntry {
            archive_name: "metadata.json".into(),
            contents: invitation_metadata(book, invitation, alignment.as_ref())?,
        }]
    } else {
        Vec::new()
    };
    let snapshot = snapshot(book);
    drop(library);
    let limit = share_archive_limit(state, &planned, &generated)?;
    let permit = slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::too_many_requests(capacity_message))?;
    let output = tempfile::NamedTempFile::new_in(&state.download_temp_dir)?;
    let temp = output.into_temp_path();
    let archive_path = temp.to_path_buf();
    let root = state.library_root.clone();
    let covers_root = state.covers_dir.clone();
    let sync_root = state.sync_dir.clone();
    let temp_root = state.download_temp_dir.clone();
    let (receipt, permit) = blocking_share_preparation(permit, move || {
        let receipt = write_verified_archive_roots(
            &archive_path,
            &planned,
            &generated,
            &[root.as_path(), covers_root.as_path(), sync_root.as_path()],
            limit,
        )?;
        verify_alignment_archive(&archive_path, &temp_root, alignment, &receipt)?;
        Ok::<_, anyhow::Error>(receipt)
    })
    .await
    .map_err(|error| ApiError::internal(error.to_string()))?;
    let receipt =
        receipt.map_err(|error| ApiError::conflict(format!("Share contents changed: {error}")))?;
    verify_invitation_receipt(invitation, &receipt)?;
    let archive = fs::File::open(&temp).await?;
    if archive.metadata().await?.len() != receipt.size {
        return Err(ApiError::conflict(
            "Share archive changed during preparation.",
        ));
    }
    Ok((
        PreparedArchive {
            archive,
            receipt,
            temp,
            permit,
        },
        snapshot,
    ))
}

fn share_archive_limit(
    state: &AppState,
    planned: &[PlannedShareFile],
    generated: &[GeneratedArchiveEntry],
) -> Result<u64, ApiError> {
    let limit = selected_share_max_bytes(state);
    let estimated = planned
        .iter()
        .try_fold(0_u64, |sum, asset| sum.checked_add(asset.size_bytes))
        .and_then(|sum| {
            generated.iter().try_fold(sum, |total, entry| {
                total.checked_add(entry.contents.len() as u64)
            })
        })
        .and_then(|sum| sum.checked_add(1024 * 1024))
        .ok_or_else(|| ApiError::payload_too_large("Share archive is too large."))?;
    if estimated > limit {
        return Err(ApiError::payload_too_large(
            "Share archive exceeds the configured limit.",
        ));
    }
    let available = available_space(&state.download_temp_dir)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    if !download_volume_has_capacity(available, estimated, state.min_download_free_bytes) {
        return Err(ApiError {
            status: StatusCode::INSUFFICIENT_STORAGE,
            message: "Not enough space to prepare this share.".into(),
            retry_after_seconds: RETRY_AFTER_SECONDS,
        });
    }
    Ok(limit)
}

fn trusted_candidates_for_book(
    state: &LibraryState,
    book_id: &str,
) -> Result<Vec<TrustedShareFile>, ApiError> {
    let book = state.book(book_id)?;
    let mut candidates = Vec::new();
    for track in &book.tracks {
        if let Some(path) = state.track_paths.get(&track.id) {
            let Ok(metadata) = std::fs::metadata(path) else {
                continue;
            };
            let size = metadata.len();
            candidates.push(TrustedShareFile {
                id: track.id.clone(),
                kind: ShareAssetKind::Audio,
                file_name: track.file_name.clone(),
                path: path.clone(),
                size_bytes: size,
            });
        }
    }
    if let Some(reading) = &book.reading_file
        && let Some(path) = state.reading_paths.get(&reading.id)
        && let Ok(metadata) = std::fs::metadata(path)
    {
        let size = metadata.len();
        candidates.push(TrustedShareFile {
            id: reading.id.clone(),
            kind: ShareAssetKind::Ebook,
            file_name: reading.file_name.clone(),
            path: path.clone(),
            size_bytes: size,
        });
    }
    if book.sync_file.is_some()
        && let Some(path) = state.sync_paths.get(book_id)
        && let Ok(metadata) = std::fs::metadata(path)
    {
        let size = metadata.len();
        candidates.push(TrustedShareFile {
            id: format!("sync:{book_id}"),
            kind: ShareAssetKind::Alignment,
            file_name: "alignment.sync.json".into(),
            path: path.clone(),
            size_bytes: size,
        });
    }
    if let Some(cover) = state.cover_art.get(book_id) {
        candidates.push(TrustedShareFile {
            id: format!("cover:{book_id}"),
            kind: ShareAssetKind::Cover,
            file_name: format!(
                "cover.{}",
                match cover.mime_type.as_str() {
                    "image/jpeg" => "jpg",
                    "image/png" => "png",
                    "image/webp" => "webp",
                    _ => "bin",
                }
            ),
            path: cover.path.clone(),
            size_bytes: cover.len,
        });
    }
    Ok(candidates)
}

fn open_selected_source(path: &FsPath, roots: &[&FsPath]) -> anyhow::Result<std::fs::File> {
    for root in roots {
        // The walk refuses to follow links, so a root reached through one
        // (a NAS mount point, macOS /var) is opened by its resolved path. The
        // scanner may have recorded the file under either spelling.
        let Ok(resolved) = root.canonicalize() else {
            continue;
        };
        if path.starts_with(&resolved) {
            return open_share_file(path, &resolved);
        }
        if let Ok(relative) = path.strip_prefix(root) {
            return open_share_file(&resolved.join(relative), &resolved);
        }
    }
    anyhow::bail!("asset is outside trusted share roots")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareInventoryAsset {
    pub(crate) id: String,
    pub(crate) kind: ShareAssetKind,
    pub(crate) file_name: String,
    pub(crate) size_bytes: u64,
    pub(crate) available: bool,
    pub(crate) required: bool,
    pub(crate) default_selected: bool,
    pub(crate) requires_asset_ids: Vec<String>,
    pub(crate) disabled_reason: Option<String>,
    pub(crate) unsupported_reason: Option<String>,
    pub(crate) unavailable_reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareInventory {
    pub(crate) book_id: String,
    pub(crate) title: String,
    pub(crate) max_bytes: u64,
    pub(crate) assets: Vec<ShareInventoryAsset>,
    pub(crate) default_selected_asset_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    relay_configured: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending_gifts: Vec<PendingGift>,
}

/// An account-scoped reference, unrelated to the link and its capabilities.
/// Never include a broker room, gift contents, note or management token.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingGift {
    id: String,
    title: String,
    expires_at: i64,
}

fn pending_gift_id(invitation: &ShareInvitation) -> String {
    share_digest_string(&format!("pending-gift-v1:{}", invitation.token_digest))
}

struct SelectionInventory {
    book: Book,
    inventory: ShareInventory,
    candidates: Vec<TrustedShareFile>,
    alignment: Option<crate::share_alignment::AlignmentPlan>,
}

fn selection_inventory(
    library: &LibraryState,
    book_id: &str,
    roots: &[&FsPath],
    max_bytes: u64,
) -> Result<SelectionInventory, ApiError> {
    let book = library.book(book_id)?.clone();
    let alignment = book
        .sync_file
        .as_ref()
        .and_then(|_| crate::share_alignment::AlignmentPlan::from_library(library, book_id).ok());
    let metadata = crate::share_metadata::selected(&book, &[])
        .map_err(|_| ApiError::internal("Cannot prepare share metadata."))?;
    let mut assets = vec![ShareInventoryAsset {
        id: format!("metadata:{book_id}"),
        kind: ShareAssetKind::Metadata,
        file_name: "metadata.json".into(),
        size_bytes: metadata.len() as u64,
        available: true,
        required: true,
        default_selected: true,
        requires_asset_ids: Vec::new(),
        disabled_reason: None,
        unsupported_reason: None,
        unavailable_reason: None,
    }];
    let mut candidates = Vec::new();
    let mut add = |id: String,
                   kind: ShareAssetKind,
                   file_name: String,
                   path: Option<&PathBuf>,
                   supported: bool,
                   depends_on: Vec<String>| {
        let opened = path.and_then(|path| open_selected_source(path, roots).ok());
        let size = opened
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|meta| meta.len());
        let unsupported_reason = if kind == ShareAssetKind::Alignment && !supported {
            Some("Read-along requires a readable primary EPUB, its served sentence map and every audio track in known playback order with durations.".into())
        } else if !supported {
            Some("This file format is not supported by the recipient.".into())
        } else {
            None
        };
        let unavailable_reason = if size.is_none() {
            Some("The scanned asset is unavailable or outside trusted roots.".into())
        } else if !safe_archive_name(&file_name) || file_name.eq_ignore_ascii_case("metadata.json")
        {
            Some("The asset filename is not safe for a gift archive.".into())
        } else {
            None
        };
        let available = unsupported_reason.is_none() && unavailable_reason.is_none();
        if let (Some(path), Some(size)) = (path, size) {
            candidates.push(TrustedShareFile {
                id: id.clone(),
                kind,
                file_name: file_name.clone(),
                path: path.clone(),
                size_bytes: size,
            });
        }
        assets.push(ShareInventoryAsset {
            id,
            kind,
            file_name,
            size_bytes: size.unwrap_or(0),
            available,
            required: false,
            default_selected: available
                && matches!(kind, ShareAssetKind::Ebook | ShareAssetKind::Cover),
            requires_asset_ids: depends_on,
            disabled_reason: unsupported_reason
                .clone()
                .or_else(|| unavailable_reason.clone()),
            unsupported_reason,
            unavailable_reason,
        });
    };
    if let Some(reading) = &book.reading_file {
        add(
            reading.id.clone(),
            ShareAssetKind::Ebook,
            reading.file_name.clone(),
            library.reading_paths.get(&reading.id),
            reading.extension.eq_ignore_ascii_case("epub"),
            Vec::new(),
        );
    }
    if let Some(cover) = library.cover_art.get(book_id) {
        let extension = match cover.mime_type.as_str() {
            "image/jpeg" => "jpg",
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "bin",
        };
        add(
            format!("cover:{book_id}"),
            ShareAssetKind::Cover,
            format!("cover.{extension}"),
            Some(&cover.path),
            extension != "bin",
            Vec::new(),
        );
    }
    for track in &book.tracks {
        let extension = FsPath::new(&track.file_name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        add(
            track.id.clone(),
            ShareAssetKind::Audio,
            track.file_name.clone(),
            library.track_paths.get(&track.id),
            matches!(
                extension.as_str(),
                "mp3" | "m4a" | "m4b" | "mp4" | "aac" | "aiff" | "flac" | "ogg" | "opus" | "wav"
            ),
            Vec::new(),
        );
    }
    if book.sync_file.is_some() {
        let mut dependencies: Vec<String> = book
            .reading_file
            .iter()
            .map(|reading| reading.id.clone())
            .collect();
        dependencies.extend(book.tracks.iter().map(|track| track.id.clone()));
        add(
            format!("sync:{book_id}"),
            ShareAssetKind::Alignment,
            "alignment.sync.json".into(),
            library.sync_paths.get(book_id),
            alignment.is_some(),
            dependencies,
        );
    }
    let default_selected_asset_ids = assets
        .iter()
        .filter(|asset| asset.default_selected)
        .map(|asset| asset.id.clone())
        .collect();
    let title = book.title.clone();
    Ok(SelectionInventory {
        book,
        inventory: ShareInventory {
            book_id: book_id.into(),
            title,
            max_bytes,
            assets,
            default_selected_asset_ids,
            relay_configured: None,
            pending_gifts: Vec::new(),
        },
        candidates,
        alignment,
    })
}

pub(crate) async fn gift_inventory(
    // `.0` instead of a `State(state)` pattern keeps CodeQL from treating the
    // data directory as request input; see `install_update`.
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(book_id): Path<String>,
) -> Result<Json<ShareInventory>, ApiError> {
    let state = state.0;
    require_book_access(&auth, &book_id)?;
    let relay_configured = crate::share_setup::relay_configured(&state).await?;
    let now = share_now()?;
    // Slots are shared across books. A sender may need to cancel an earlier
    // link even after the original sheet was dismissed or the app restarted.
    let pending_gifts = read_invitations(&state.database)
        .await?
        .into_iter()
        .filter(|item| {
            item.sender_user_id == auth.id
                && !item.revoked
                && item.expires_at > now
                && !item.broker_rooms.is_empty()
                && require_book_access(&auth, &item.manifest.book_id).is_ok()
        })
        .map(|item| PendingGift {
            id: pending_gift_id(&item),
            title: item.manifest.title,
            expires_at: item.expires_at,
        })
        .collect();
    let library = state.library.read().await;
    let mut inventory = selection_inventory(
        &library,
        &book_id,
        &[
            state.library_root.as_path(),
            state.covers_dir.as_path(),
            state.sync_dir.as_path(),
        ],
        selected_share_max_bytes(&state),
    )?
    .inventory;
    inventory.relay_configured = relay_configured;
    inventory.pending_gifts = pending_gifts;
    Ok(Json(inventory))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateSelectedShareRequest {
    pub(crate) book_id: String,
    pub(crate) selected_asset_ids: Vec<String>,
    pub(crate) personal_message: Option<String>,
    pub(crate) expires_in_seconds: Option<i64>,
}

/// Only the authorized scanner inventory and opened source bytes supply the manifest.
pub(crate) async fn create_selected_share_for_user(
    state: &AppState,
    auth: &AuthUser,
    input: CreateSelectedShareRequest,
) -> Result<ShareLinkResponse, ApiError> {
    require_book_access(auth, &input.book_id)?;
    if input
        .personal_message
        .as_ref()
        .is_some_and(|value| value.chars().count() > SHARE_MAX_MESSAGE_CHARS)
    {
        return Err(ApiError::bad_request("Share message is too long."));
    }
    if input.selected_asset_ids.is_empty() || input.selected_asset_ids.len() > SHARE_MAX_ASSETS {
        return Err(ApiError::bad_request("Invalid selected asset count."));
    }
    {
        let _gate = INVITATION_GATE.lock().await;
        let mut invitations = read_invitations(&state.database).await?;
        purge_finished_invitations(&mut invitations, share_now()?);
        ensure_invitation_capacity(&invitations, &auth.id)?;
    }
    let selection = {
        let library = state.library.read().await;
        selection_inventory(
            &library,
            &input.book_id,
            &[
                state.library_root.as_path(),
                state.covers_dir.as_path(),
                state.sync_dir.as_path(),
            ],
            selected_share_max_bytes(state),
        )?
    };
    let mut seen = HashSet::new();
    for id in &input.selected_asset_ids {
        if !seen.insert(id.clone()) {
            return Err(ApiError::bad_request(
                "An asset was selected more than once.",
            ));
        }
        let asset = selection
            .inventory
            .assets
            .iter()
            .find(|asset| asset.id == *id)
            .ok_or_else(|| ApiError::bad_request("Unknown selected asset."))?;
        if !asset.available {
            return Err(ApiError::bad_request(
                "Selected asset is unavailable or unsupported.",
            ));
        }
        if asset
            .requires_asset_ids
            .iter()
            .any(|dependency| !input.selected_asset_ids.contains(dependency))
        {
            return Err(ApiError::bad_request(
                "Selected asset dependencies are missing.",
            ));
        }
    }
    let selected: Vec<TrustedShareFile> = selection
        .candidates
        .into_iter()
        .filter(|candidate| seen.contains(&candidate.id))
        .collect();
    let selected_alignment = if selected
        .iter()
        .any(|asset| asset.kind == ShareAssetKind::Alignment)
    {
        let alignment = selection.alignment.as_ref().ok_or_else(|| {
            ApiError::bad_request("Matching read-along contents are unavailable.")
        })?;
        alignment
            .ensure_selected(&input.selected_asset_ids)
            .map_err(|_| {
                ApiError::bad_request(
                    "Read-along requires the matching EPUB and complete audio set.",
                )
            })?;
        Some(alignment.metadata_projection())
    } else {
        None
    };
    if !selected.iter().any(|candidate| {
        matches!(
            candidate.kind,
            ShareAssetKind::Ebook | ShareAssetKind::Audio
        )
    }) {
        return Err(ApiError::bad_request("Select an ebook or audio to share."));
    }
    if selected.len() + 1 > SHARE_MAX_ASSETS {
        return Err(ApiError::bad_request("Too many selected assets."));
    }
    let limit = selected_share_max_bytes(state);
    let library_root = state.library_root.clone();
    let covers_root = state.covers_dir.clone();
    let metadata_book = selection.book.clone();
    let sync_root = state.sync_dir.clone();
    let metadata_selected_ids = input.selected_asset_ids.clone();
    let book_id = input.book_id.clone();
    let permit = state
        .download_task_slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::too_many_requests("Share preparation capacity is full."))?;
    let assets = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let metadata = crate::share_metadata::with_alignment(
            crate::share_metadata::selected(&metadata_book, &metadata_selected_ids)?,
            selected_alignment.as_ref(),
        )?;
        let mut assets = Vec::new();
        let mut total = metadata.len() as u64;
        let mut names = HashSet::from(["metadata.json".to_string()]);
        for candidate in selected {
            anyhow::ensure!(
                total
                    .checked_add(candidate.size_bytes)
                    .is_some_and(|size| size <= limit),
                "selected share exceeds size limit"
            );
            anyhow::ensure!(
                safe_archive_name(&candidate.file_name)
                    && names.insert(candidate.file_name.to_lowercase()),
                "duplicate or invalid archive filename"
            );
            let mut file = open_selected_source(
                &candidate.path,
                &[
                    library_root.as_path(),
                    covers_root.as_path(),
                    sync_root.as_path(),
                ],
            )?;
            anyhow::ensure!(
                file.metadata()?.len() == candidate.size_bytes,
                "selected asset size changed"
            );
            let mut hash = Sha256::new();
            let mut size = 0_u64;
            let mut buffer = [0_u8; 64 * 1024];
            loop {
                let count = file.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                size = size
                    .checked_add(count as u64)
                    .ok_or_else(|| anyhow::anyhow!("asset size overflow"))?;
                total = total
                    .checked_add(count as u64)
                    .ok_or_else(|| anyhow::anyhow!("share size overflow"))?;
                anyhow::ensure!(
                    size <= candidate.size_bytes && total <= limit,
                    "selected share exceeds size limit"
                );
                hash.update(&buffer[..count]);
            }
            anyhow::ensure!(size == candidate.size_bytes, "selected asset size changed");
            assets.push(ShareAsset {
                id: candidate.id,
                kind: candidate.kind,
                file_name: candidate.file_name,
                size_bytes: size,
                sha256: hex_digest(hash.finalize()),
            });
        }
        anyhow::ensure!(total <= limit, "selected share exceeds size limit");
        assets.push(ShareAsset {
            id: format!("metadata:{book_id}"),
            kind: ShareAssetKind::Metadata,
            file_name: "metadata.json".into(),
            size_bytes: metadata.len() as u64,
            sha256: hex_digest(Sha256::digest(&metadata)),
        });
        Ok::<_, anyhow::Error>(assets)
    })
    .await
    .map_err(|_| ApiError::internal("Share preparation failed."))?
    .map_err(|_| ApiError::conflict("Selected assets changed or exceed the configured limit."))?;
    let manifest = ShareManifest {
        version: 1,
        book_id: input.book_id,
        title: selection.book.title,
        author: selection.book.author,
        description: selection.book.description,
        sender_display_name: auth.username.clone(),
        personal_message: input.personal_message,
        total_bytes: assets.iter().map(|asset| asset.size_bytes).sum(),
        assets,
    };
    manifest
        .validate(limit)
        .map_err(|_| ApiError::bad_request("Invalid share selection."))?;
    let _gate = INVITATION_GATE.lock().await;
    let now = share_now()?;
    let expires_at = now
        + input
            .expires_in_seconds
            .unwrap_or(SHARE_DEFAULT_TTL_SECONDS)
            .clamp(60, 30 * 24 * 60 * 60);
    let token = generate_session_token();
    let mut invitations = read_invitations(&state.database).await?;
    purge_finished_invitations(&mut invitations, now);
    ensure_invitation_capacity(&invitations, &auth.id)?;
    invitations.push(ShareInvitation {
        token_digest: share_digest_string(&token),
        selected_asset_ids: manifest
            .assets
            .iter()
            .filter(|asset| asset.kind != ShareAssetKind::Metadata)
            .map(|asset| asset.id.clone())
            .collect(),
        manifest: manifest.clone(),
        sender_user_id: auth.id.clone(),
        created_at: now,
        expires_at,
        revoked: false,
        include_metadata: true,
        trusted_selection: true,
        metadata_version: crate::share_metadata::VERSION,
        broker_rooms: Vec::new(),
    });
    write_invitations(&state.database, invitations).await?;
    Ok(ShareLinkResponse {
        token,
        preview: manifest,
        expires_at,
    })
}

pub(crate) async fn create_selected_share(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<CreateSelectedShareRequest>,
) -> Result<Json<ShareLinkResponse>, ApiError> {
    let state = state.0;
    let book_id = input.book_id.clone();
    let link = create_selected_share_for_user(&state, &auth, input).await?;
    note_listening_event(
        &state,
        &auth.id,
        Some(book_id),
        ListeningEventDetail::GiftSent,
    )
    .await;
    Ok(Json(link))
}

pub(crate) async fn ensure_no_pending_broker_rooms(state: &AppState) -> Result<(), ApiError> {
    let _gate = INVITATION_GATE.lock().await;
    if read_invitations(&state.database)
        .await?
        .iter()
        .any(|invitation| !invitation.broker_rooms.is_empty())
    {
        return Err(ApiError::conflict(
            "Existing share sessions require broker cleanup before changing setup.",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareManifest {
    pub(crate) version: u8,
    pub(crate) book_id: String,
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) sender_display_name: String,
    /// Plain text only; never place this in link metadata or HTML previews.
    pub(crate) personal_message: Option<String>,
    pub(crate) assets: Vec<ShareAsset>,
    pub(crate) total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareInvitation {
    pub(crate) token_digest: String,
    pub(crate) manifest: ShareManifest,
    pub(crate) sender_user_id: String,
    pub(crate) created_at: i64,
    pub(crate) expires_at: i64,
    pub(crate) revoked: bool,
    #[serde(default)]
    pub(crate) selected_asset_ids: Vec<String>,
    #[serde(default)]
    pub(crate) include_metadata: bool,
    #[serde(default)]
    trusted_selection: bool,
    #[serde(default)]
    metadata_version: u8,
    #[serde(default)]
    broker_rooms: Vec<PendingBrokerRoom>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingBrokerRoom {
    origin: String,
    room: String,
    expires_at: u64,
    #[serde(default)]
    reservation_version: u8,
    #[serde(default)]
    cleanup_pending: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    last_cleanup_attempt: u64,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

fn invitation_metadata(
    book: &Book,
    invitation: &ShareInvitation,
    alignment: Option<&crate::share_alignment::AlignmentPlan>,
) -> anyhow::Result<Vec<u8>> {
    match invitation.metadata_version {
        0 => canonical_share_metadata(book),
        crate::share_metadata::VERSION => crate::share_metadata::with_alignment(
            crate::share_metadata::selected(book, &invitation.selected_asset_ids)?,
            alignment.map(|plan| plan.metadata_projection()).as_ref(),
        ),
        _ => anyhow::bail!("unsupported gift metadata version"),
    }
}

fn invitation_alignment(
    library: &LibraryState,
    invitation: &ShareInvitation,
) -> Result<Option<crate::share_alignment::AlignmentPlan>, ApiError> {
    if !invitation
        .manifest
        .assets
        .iter()
        .any(|asset| asset.kind == ShareAssetKind::Alignment)
    {
        return Ok(None);
    }
    if invitation.metadata_version != crate::share_metadata::VERSION {
        return Err(ApiError::conflict(
            "This invitation has no verified alignment metadata.",
        ));
    }
    let plan =
        crate::share_alignment::AlignmentPlan::from_library(library, &invitation.manifest.book_id)
            .map_err(|_| {
                ApiError::conflict("Read-along inputs no longer match the selected book.")
            })?;
    plan.ensure_selected(&invitation.selected_asset_ids)
        .map_err(|_| ApiError::conflict("Read-along requires matching text and complete audio."))?;
    Ok(Some(plan))
}

fn verify_alignment_archive(
    path: &FsPath,
    temp_root: &FsPath,
    alignment: Option<crate::share_alignment::AlignmentPlan>,
    receipt: &VerifiedArchive,
) -> anyhow::Result<()> {
    if let Some(plan) = alignment {
        let mut file = open_selected_source(path, &[temp_root])?;
        plan.validate_archive(&mut file, receipt)?;
    }
    Ok(())
}

fn reservation_id(owner_secret: &str, token_digest: &str, room: &str) -> String {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let key = hmac::Key::new(hmac::HMAC_SHA256, owner_secret.as_bytes());
    let mut mac = hmac::Context::with_key(&key);
    mac.update(b"operalibre-reservation-v1\0");
    mac.update(token_digest.as_bytes());
    mac.update(b"\0");
    mac.update(room.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.sign().as_ref())
}

async fn cleanup_reserved_room(
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
    token_digest: &str,
    entry: &PendingBrokerRoom,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        entry.reservation_version == 1,
        "unreserved legacy room requires manual recovery"
    );
    let id = reservation_id(owner_secret, token_digest, &entry.room);
    if broker
        .cleanup(owner_secret, &entry.room, &id, entry.expires_at)
        .await
        .is_ok()
    {
        return Ok(());
    }
    // If reservation's response was lost before it committed, reserve first.
    // A differently owned room rejects this operation and is never revoked.
    broker
        .reserve(owner_secret, &entry.room, &id, entry.expires_at)
        .await?;
    broker
        .cleanup(owner_secret, &entry.room, &id, entry.expires_at)
        .await
}

/// Remove the durable cleanup record only after the matching reservation has
/// been confirmed cleaned. The caller holds INVITATION_GATE.
async fn cleanup_failed_preparation(
    state: &AppState,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
    token_digest: &str,
    entry: &PendingBrokerRoom,
) -> Result<(), ApiError> {
    if cleanup_reserved_room(broker, owner_secret, token_digest, entry)
        .await
        .is_err()
    {
        return Ok(()); // Keep the durable record for owner retry.
    }
    forget_pending_room(state, token_digest, entry).await
}

/// Only after confirmed cleanup or an explicit refusal of the initial
/// reservation, before either peer was issued a capability.
async fn forget_pending_room(
    state: &AppState,
    token_digest: &str,
    entry: &PendingBrokerRoom,
) -> Result<(), ApiError> {
    let mut invitations = read_invitations(&state.database).await?;
    let invitation = invitations
        .iter_mut()
        .find(|item| item.token_digest == token_digest)
        .ok_or_else(|| ApiError::not_found("Share link not found."))?;
    invitation.broker_rooms.retain(|item| {
        item.origin != entry.origin
            || item.room != entry.room
            || item.expires_at != entry.expires_at
    });
    write_invitations(&state.database, invitations).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg(test)]
pub(crate) struct CreateShareRequest {
    pub(crate) manifest: ShareManifest,
    pub(crate) expires_in_seconds: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareLinkResponse {
    pub(crate) token: String,
    pub(crate) preview: ShareManifest,
    pub(crate) expires_at: i64,
}

fn share_digest_string(token: &str) -> String {
    general_purpose::URL_SAFE_NO_PAD.encode(share_token_digest(token.as_bytes()))
}

async fn read_invitations(database: &Database) -> Result<Vec<ShareInvitation>, ApiError> {
    database
        .read(
            |connection| match read_document(connection, SHARE_INVITATIONS_DOCUMENT)? {
                Some(payload) => serde_json::from_str(&payload).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                }),
                None => Ok(Vec::new()),
            },
        )
        .await
}

async fn write_invitations(
    database: &Database,
    invitations: Vec<ShareInvitation>,
) -> Result<(), ApiError> {
    let payload = serde_json::to_string(&invitations)?;
    database
        .transaction(move |transaction| {
            write_document(transaction, SHARE_INVITATIONS_DOCUMENT, &payload)
        })
        .await
}

fn verify_invitation_receipt(
    invitation: &ShareInvitation,
    receipt: &VerifiedArchive,
) -> Result<(), ApiError> {
    if invitation.trusted_selection
        && (receipt.assets.len() != invitation.manifest.assets.len()
            || invitation.manifest.assets.iter().any(|expected| {
                !receipt.assets.iter().any(|actual| {
                    actual.name == expected.file_name
                        && actual.kind == expected.kind
                        && actual.size == expected.size_bytes
                        && actual.sha256 == expected.sha256
                })
            }))
    {
        return Err(ApiError::conflict(
            "Selected contents changed after the invitation was created.",
        ));
    }
    Ok(())
}

/// Thumbnail only receipt-verified selected ZIP bytes. The helper's cloned file
/// shares our cursor, so restore it before any sender can consume the archive.
async fn selected_archive_cover_preview(
    archive: &mut fs::File,
    receipt: &VerifiedArchive,
) -> Result<Option<crate::share_cover_preview::GiftCoverPreview>, ApiError> {
    let Some(selected) = receipt
        .assets
        .iter()
        .find(|asset| asset.kind == ShareAssetKind::Cover)
        .cloned()
    else {
        return Ok(None);
    };
    let opened = archive
        .try_clone()
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?
        .into_std()
        .await;
    let cover =
        crate::share_cover_preview::create_selected_cover_preview(opened, Some(selected)).await;
    archive
        .seek(SeekFrom::Start(0))
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;
    cover.map_err(|_| ApiError::conflict("Selected cover no longer matches the archive receipt."))
}

fn omit_cover_if_preview_exceeds_payload_limit(
    preview: &mut serde_json::Value,
) -> Result<(), ApiError> {
    // The encrypted preview permits 64 KiB of raw JSON (half its 128 KiB
    // envelope bound). An optional thumbnail must not displace valid metadata.
    // Encryption still independently enforces its own authoritative bound.
    if preview.get("cover").is_some()
        && serde_json::to_vec(preview)
            .map_err(|_| ApiError::internal("Cannot serialize share preview."))?
            .len()
            > 64 * 1024
        && let Some(fields) = preview.as_object_mut()
    {
        fields.remove("cover");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) async fn create_share(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<CreateShareRequest>,
) -> Result<Json<ShareLinkResponse>, ApiError> {
    let state = state.0;
    let _gate = INVITATION_GATE.lock().await;
    require_book_access(&auth, &input.manifest.book_id)?;
    let now = share_now()?;
    let mut invitations = read_invitations(&state.database).await?;
    purge_finished_invitations(&mut invitations, now);
    ensure_invitation_capacity(&invitations, &auth.id)?;
    let canonical_book = state
        .library
        .read()
        .await
        .book(&input.manifest.book_id)?
        .clone();
    if canonical_book.title != input.manifest.title {
        return Err(ApiError::bad_request(
            "Share metadata no longer matches the selected book.",
        ));
    }
    let canonical_metadata = canonical_share_metadata(&canonical_book)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    if let Some(metadata) = input
        .manifest
        .assets
        .iter()
        .find(|asset| matches!(asset.kind, ShareAssetKind::Metadata))
        && (metadata.id != format!("metadata:{}", input.manifest.book_id)
            || metadata.size_bytes != canonical_metadata.len() as u64)
    {
        return Err(ApiError::bad_request(
            "Share metadata does not match the server record.",
        ));
    }
    input
        .manifest
        .validate(state.max_book_download_bytes.unwrap_or(u64::MAX))
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let library = state.library.read().await;
    let candidates = trusted_candidates_for_book(&library, &input.manifest.book_id)?;
    let selected_ids = input
        .manifest
        .assets
        .iter()
        .filter(|asset| !matches!(asset.kind, ShareAssetKind::Metadata))
        .map(|asset| asset.id.clone())
        .collect::<Vec<_>>();
    plan_selected_assets(
        &candidates,
        &selected_ids,
        &[state.library_root.as_path(), state.covers_dir.as_path()],
        state.max_book_download_bytes.unwrap_or(u64::MAX),
    )
    .map_err(|error| ApiError::bad_request(error.to_string()))?;
    for asset in &input.manifest.assets {
        if matches!(asset.kind, ShareAssetKind::Metadata) {
            continue;
        }
        let candidate = candidates
            .iter()
            .find(|candidate| candidate.id == asset.id)
            .ok_or_else(|| ApiError::bad_request("Share contains an unknown asset."))?;
        if asset.kind != candidate.kind || asset.size_bytes != candidate.size_bytes {
            return Err(ApiError::bad_request(
                "Share asset metadata does not match the server.",
            ));
        }
    }
    let token = generate_session_token();
    let expires_at = now
        + input
            .expires_in_seconds
            .unwrap_or(SHARE_DEFAULT_TTL_SECONDS)
            .clamp(60, 30 * 24 * 60 * 60);
    let invitation = ShareInvitation {
        token_digest: share_digest_string(&token),
        manifest: input.manifest.clone(),
        sender_user_id: auth.id.clone(),
        created_at: now,
        expires_at,
        revoked: false,
        selected_asset_ids: selected_ids,
        include_metadata: input
            .manifest
            .assets
            .iter()
            .any(|asset| matches!(asset.kind, ShareAssetKind::Metadata)),
        trusted_selection: false,
        metadata_version: 0,
        broker_rooms: Vec::new(),
    };
    invitations.push(invitation);
    write_invitations(&state.database, invitations).await?;
    note_listening_event(
        &state,
        &auth.id,
        Some(input.manifest.book_id.clone()),
        ListeningEventDetail::GiftSent,
    )
    .await;
    Ok(Json(ShareLinkResponse {
        token,
        preview: input.manifest,
        expires_at,
    }))
}

#[cfg(test)]
pub(crate) async fn share_preview(
    state: State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<ShareManifest>, ApiError> {
    let state = state.0;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ApiError::internal("System clock is before Unix epoch."))?
        .as_secs() as i64;
    let digest = share_digest_string(&token);
    read_invitations(&state.database)
        .await?
        .into_iter()
        .find(|item| item.token_digest == digest && !item.revoked && item.expires_at > now)
        .map(|item| Json(item.manifest))
        .ok_or_else(|| ApiError::not_found("This share link is expired or revoked."))
}

pub(crate) async fn revoke_share(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(token): Path<String>,
) -> Result<StatusCode, ApiError> {
    revoke_target(
        state.0,
        auth,
        RevocationTarget::Digest(share_digest_string(&token)),
    )
    .await
}

pub(crate) async fn revoke_pending_gift(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    revoke_target(state.0, auth, RevocationTarget::PendingGift(id)).await
}

enum RevocationTarget {
    Digest(String),
    PendingGift(String),
}

async fn revoke_target(
    state: AppState,
    auth: AuthUser,
    target: RevocationTarget,
) -> Result<StatusCode, ApiError> {
    // Admit before detaching: an abandoned HTTP waiter cannot leave a committed
    // database revocation without cancellation, or queue unbounded workers.
    let gate = INVITATION_GATE.lock().await;
    let worker = tokio::spawn(async move { revoke_owned(state, auth, target, gate).await });
    #[cfg(test)]
    let _ = REVOCATION_ADMITTED.try_with(|admitted| admitted.notify_one());
    worker
        .await
        .map_err(|_| ApiError::internal("Share revocation worker failed."))?
}

async fn revoke_owned(
    state: AppState,
    auth: AuthUser,
    target: RevocationTarget,
    mut gate: tokio::sync::MutexGuard<'static, HashMap<String, Vec<ActiveSender>>>,
) -> Result<StatusCode, ApiError> {
    let mut invitations = read_invitations(&state.database).await?;
    let invitation = invitations.iter_mut().find(|item| match &target {
        RevocationTarget::Digest(digest) => item.token_digest == *digest,
        RevocationTarget::PendingGift(id) => {
            item.sender_user_id == auth.id && pending_gift_id(item) == *id
        }
    });
    let digest = match invitation {
        Some(item) if item.sender_user_id == auth.id => {
            item.revoked = true;
            item.token_digest.clone()
        }
        Some(_) => {
            return Err(ApiError::forbidden(
                "You can only revoke your own share links.",
            ));
        }
        None => return Err(ApiError::not_found("Share link not found.")),
    };
    write_invitations(&state.database, invitations).await?;
    if release_revoked_senders(&state, &mut gate, std::slice::from_ref(&digest)).await? {
        return Err(ApiError::service_unavailable(
            "Share revoked locally, but broker revocation is pending; retry with the owner broker configuration.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Cancel the live senders of invitations already persisted as revoked, then
/// clean up their broker rooms. Every sender is cancelled before the first
/// broker call. A room whose cleanup fails stays in `broker_rooms`, and its
/// sender in the gate, for the owner's cleanup retry. The caller holds
/// INVITATION_GATE. Returns whether broker cleanup remains pending.
async fn release_revoked_senders(
    state: &AppState,
    gate: &mut HashMap<String, Vec<ActiveSender>>,
    digests: &[String],
) -> Result<bool, ApiError> {
    for digest in digests {
        if let Some(senders) = gate.get(&invitation_key(state, digest)) {
            for sender in senders {
                let _ = sender.cancel.send(true);
            }
        }
    }
    let mut succeeded = Vec::new();
    for digest in digests {
        let Some(senders) = gate.get_mut(&invitation_key(state, digest)) else {
            continue;
        };
        let mut failed = Vec::new();
        for sender in senders.drain(..) {
            if sender
                .broker
                .cleanup(
                    &sender.owner_secret,
                    &sender.room,
                    &sender.reservation_id,
                    sender.expires_at,
                )
                .await
                .is_err()
            {
                failed.push(sender);
            } else {
                succeeded.push((
                    digest.as_str(),
                    sender.broker.origin().origin().ascii_serialization(),
                    sender.room,
                ));
            }
        }
        *senders = failed;
    }
    let mut invitations = read_invitations(&state.database).await?;
    let mut pending = false;
    let mut released = Vec::new();
    for record in invitations
        .iter_mut()
        .filter(|item| digests.contains(&item.token_digest))
    {
        let digest = &record.token_digest;
        record.broker_rooms.retain(|entry| {
            !succeeded.iter().any(|(cleaned, origin, room)| {
                cleaned == digest && origin == &entry.origin && room == &entry.room
            })
        });
        if record.broker_rooms.is_empty() {
            released.push(invitation_key(state, digest));
        } else {
            pending = true;
        }
    }
    write_invitations(&state.database, invitations).await?;
    for key in released {
        gate.remove(&key);
    }
    Ok(pending)
}

/// Revoke the gifts a sender may no longer send after an account change has
/// been committed: every unrevoked invitation of `sender_user_id` whose book
/// `lost` matches. Call it after the users store is released; the recovery
/// path takes INVITATION_GATE before the users store. A no-op while the gifts
/// experiment is off, when every sender is paused and starting or recovering
/// one rechecks the account. Failures are logged, not returned: the account
/// change stands, and broker cleanup that fails stays queued for the owner's
/// cleanup retry exactly as for `revoke_share`.
pub(crate) async fn revoke_sender_gifts(
    state: &AppState,
    sender_user_id: &str,
    lost: impl Fn(&str) -> bool + Send + 'static,
) {
    if !crate::share_setup::experiment_enabled(state).await {
        return;
    }
    // Admit before detaching, as `revoke_share` does, so a dropped HTTP waiter
    // cannot leave a committed revocation with its senders still running.
    let gate = INVITATION_GATE.lock().await;
    let state = state.clone();
    let sender_user_id = sender_user_id.to_owned();
    let worker =
        tokio::spawn(async move { revoke_lost_gifts(&state, &sender_user_id, lost, gate).await });
    match worker.await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(
            "could not revoke gifts after an account change: {}",
            error.message
        ),
        Err(_) => tracing::warn!("gift revocation worker failed after an account change"),
    }
}

async fn revoke_lost_gifts(
    state: &AppState,
    sender_user_id: &str,
    lost: impl Fn(&str) -> bool,
    mut gate: tokio::sync::MutexGuard<'static, HashMap<String, Vec<ActiveSender>>>,
) -> Result<(), ApiError> {
    let mut invitations = read_invitations(&state.database).await?;
    let mut digests = Vec::new();
    for invitation in invitations.iter_mut().filter(|item| {
        item.sender_user_id == sender_user_id && !item.revoked && lost(&item.manifest.book_id)
    }) {
        invitation.revoked = true;
        digests.push(invitation.token_digest.clone());
    }
    if digests.is_empty() {
        return Ok(());
    }
    write_invitations(&state.database, invitations).await?;
    if release_revoked_senders(state, &mut gate, &digests).await? {
        tracing::warn!(
            "gifts were revoked after an account change, but broker cleanup is pending until the owner retries it"
        );
    }
    Ok(())
}

/// Retry persisted revocations after restart with explicitly supplied owner
/// credentials. Stored origins are compared, never fetched as arbitrary URLs.
#[cfg(test)]
pub(crate) async fn retry_share_broker_revocation(
    state: &AppState,
    auth: &AuthUser,
    token: &str,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
) -> Result<(), ApiError> {
    let _gate = INVITATION_GATE.lock().await;
    let digest = share_digest_string(token);
    let mut invitations = read_invitations(&state.database).await?;
    let record = invitations
        .iter_mut()
        .find(|item| item.token_digest == digest)
        .ok_or_else(|| ApiError::not_found("Share link not found."))?;
    if record.sender_user_id != auth.id || !record.revoked {
        return Err(ApiError::not_found("Revoked share link not found."));
    }
    let origin = broker.origin().origin().ascii_serialization();
    let mut pending = Vec::new();
    for entry in record.broker_rooms.drain(..) {
        if entry.origin != origin
            || cleanup_reserved_room(broker, owner_secret, &digest, &entry)
                .await
                .is_err()
        {
            pending.push(entry);
        }
    }
    let incomplete = !pending.is_empty();
    record.broker_rooms = pending;
    write_invitations(&state.database, invitations).await?;
    if incomplete {
        return Err(ApiError::service_unavailable(
            "Broker revocation remains pending.",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg(test)]
pub(crate) struct RetryBrokerRevocationsRequest {
    broker_origin: String,
    owner_secret: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RetryBrokerRevocationsResponse {
    pub(crate) completed: usize,
    pub(crate) pending: usize,
}

/// Owner-only experimental setup action. The supplied origin is used only to
/// match previously persisted targets, never to fetch an arbitrary stored URL.
#[cfg(test)]
pub(crate) async fn retry_owner_broker_revocations(
    state: State<AppState>,
    Extension(auth): Extension<AuthUser>,
    Json(input): Json<RetryBrokerRevocationsRequest>,
) -> Result<Json<RetryBrokerRevocationsResponse>, ApiError> {
    let state = state.0;
    require_owner(&auth)?;
    if input.owner_secret.is_empty() || input.owner_secret.len() > 1024 {
        return Err(ApiError::bad_request("Invalid broker credential."));
    }
    let broker = crate::share_broker::BrokerClient::new(&input.broker_origin)
        .map_err(|_| ApiError::bad_request("Broker must be an HTTPS origin."))?;
    let result = retry_revocations_for_owner(&state, &broker, &input.owner_secret).await?;
    Ok(Json(result))
}

pub(crate) async fn retry_revocations_for_owner(
    state: &AppState,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
) -> Result<RetryBrokerRevocationsResponse, ApiError> {
    retry_room_cleanup(state, broker, owner_secret, None).await
}

/// At the sender's limit, try one of their own expired or revoked gifts.
/// The normal capacity check still runs and an unconfirmed cleanup still
/// counts against the limit. Only the owner can run a full cleanup pass.
pub(crate) async fn reclaim_sender_slot(
    state: &AppState,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
    user_id: &str,
) -> Result<(), ApiError> {
    let mut invitations = read_invitations(&state.database).await?;
    purge_finished_invitations(&mut invitations, share_now()?);
    if ensure_invitation_capacity(&invitations, user_id).is_err() {
        retry_room_cleanup(state, broker, owner_secret, Some(user_id)).await?;
    }
    Ok(())
}

async fn retry_room_cleanup(
    state: &AppState,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
    sender: Option<&str>,
) -> Result<RetryBrokerRevocationsResponse, ApiError> {
    let mut gate = INVITATION_GATE.lock().await;
    let recoverable = recovery::recoverable_rooms(state).await?;
    let origin = broker.origin().origin().ascii_serialization();
    let mut invitations = read_invitations(&state.database).await?;
    let mut attempt_order = invitations
        .iter()
        .flat_map(|item| &item.broker_rooms)
        .map(|entry| entry.last_cleanup_attempt)
        .max()
        .unwrap_or(0);
    invitations.sort_by_key(|item| {
        item.broker_rooms
            .iter()
            .filter(|entry| {
                entry.origin == origin
                    && (item.revoked
                        || entry.cleanup_pending
                        || !gate
                            .get(&invitation_key(state, &item.token_digest))
                            .is_some_and(|senders| {
                                senders.iter().any(|sender| {
                                    sender.room == entry.room && sender.cancel.receiver_count() > 0
                                })
                            }))
            })
            .map(|entry| entry.last_cleanup_attempt)
            .min()
            .unwrap_or(u64::MAX)
    });
    let mut completed = 0;
    let mut pending = 0;
    let mut attempted = 0;
    let limit = if sender.is_some() { 1 } else { 16 };
    let now = share_now()?;
    for invitation in invitations.iter_mut() {
        if let Some(user_id) = sender
            && (invitation.sender_user_id != user_id
                || (!invitation.revoked && invitation.expires_at > now))
        {
            continue;
        }
        let mut remaining = Vec::new();
        invitation
            .broker_rooms
            .sort_by_key(|entry| entry.last_cleanup_attempt);
        for mut entry in invitation.broker_rooms.drain(..) {
            let has_live_sender = gate
                .get(&invitation_key(state, &invitation.token_digest))
                .is_some_and(|senders| {
                    senders.iter().any(|sender| {
                        sender.room == entry.room && sender.cancel.receiver_count() > 0
                    })
                });
            if !invitation.revoked
                && !entry.cleanup_pending
                && (has_live_sender
                    || recoverable.contains(&(
                        invitation.token_digest.clone(),
                        entry.origin.clone(),
                        entry.room.clone(),
                    )))
            {
                remaining.push(entry);
                continue;
            }
            if entry.origin == origin && attempted < limit {
                attempted += 1;
                attempt_order = attempt_order.saturating_add(1);
                entry.last_cleanup_attempt = attempt_order;
                if cleanup_reserved_room(broker, owner_secret, &invitation.token_digest, &entry)
                    .await
                    .is_ok()
                {
                    if let Some(senders) =
                        gate.get_mut(&invitation_key(state, &invitation.token_digest))
                    {
                        senders.retain(|sender| sender.room != entry.room);
                    }
                    completed += 1;
                    continue;
                }
            }
            pending += 1;
            remaining.push(entry);
        }
        invitation.broker_rooms = remaining;
    }
    write_invitations(&state.database, invitations).await?;
    Ok(RetryBrokerRevocationsResponse { completed, pending })
}

/// A receipt-confirmed transfer has used its one claim. Retire it just as
/// for an explicit revocation, including durable retry if cleanup fails.
/// A failed, interrupted or replaced peer cannot retire a waiting gift.
async fn finish_delivery(
    state: &AppState,
    digest: &str,
    session: crate::share_service::ShareSession,
) -> Result<(), ApiError> {
    let handle = session.cancellation_handle();
    if session.wait().await.is_err() {
        return Ok(());
    }
    let mut gate = INVITATION_GATE.lock().await;
    let Some(senders) = gate.get(&invitation_key(state, digest)) else {
        return Ok(());
    };
    if !senders
        .iter()
        .any(|sender| sender.cancel.same_channel(&handle))
        || senders
            .iter()
            .any(|sender| sender.cancel.receiver_count() > 0)
    {
        return Ok(());
    }
    let mut invitations = read_invitations(&state.database).await?;
    let Some(record) = invitations
        .iter_mut()
        .find(|item| item.token_digest == digest && !item.revoked)
    else {
        return Ok(());
    };
    record.revoked = true;
    write_invitations(&state.database, invitations).await?;
    release_revoked_senders(state, &mut gate, &[digest.to_owned()]).await?;
    Ok(())
}

fn observe_delivery(state: &AppState, digest: String, session: crate::share_service::ShareSession) {
    let state = state.clone();
    tokio::spawn(async move {
        if finish_delivery(&state, &digest, session).await.is_err() {
            tracing::warn!("gift delivery cleanup could not be saved");
        }
    });
}

/// An authenticated invitation bound to a selected archive and sender task.
pub(crate) struct PreparedShareSession {
    pub(crate) gift_url: String,
    pub(crate) expires_at: u64,
    session: crate::share_service::ShareSession,
}

impl PreparedShareSession {
    pub(crate) fn observe_delivery(self, state: &AppState, token: &str) {
        observe_delivery(state, share_digest_string(token), self.session);
    }

    #[cfg(test)]
    pub(crate) async fn wait(self) -> anyhow::Result<()> {
        self.session.wait().await
    }
}

#[cfg(test)]
pub(crate) async fn start_invitation_sender(
    enabled: bool,
    state: &AppState,
    auth: &AuthUser,
    token: &str,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
) -> Result<PreparedShareSession, ApiError> {
    start_invitation_sender_with_connectivity(
        enabled,
        state,
        auth,
        token,
        broker,
        owner_secret,
        &crate::share_connectivity::Connectivity::default(),
    )
    .await
}

#[cfg(test)]
pub(crate) async fn start_invitation_sender_with_connectivity(
    enabled: bool,
    state: &AppState,
    auth: &AuthUser,
    token: &str,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
    connectivity: &crate::share_connectivity::Connectivity,
) -> Result<PreparedShareSession, ApiError> {
    start_invitation_sender_with_recovery(
        enabled,
        state,
        auth,
        token,
        broker,
        owner_secret,
        connectivity,
        false,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "the route passes its feature flag, session, broker, owner secret, connectivity and retention choice explicitly"
)]
pub(crate) async fn start_invitation_sender_with_recovery(
    enabled: bool,
    state: &AppState,
    auth: &AuthUser,
    token: &str,
    broker: &crate::share_broker::BrokerClient,
    owner_secret: &str,
    connectivity: &crate::share_connectivity::Connectivity,
    retain_sender_state: bool,
) -> Result<PreparedShareSession, ApiError> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    if !enabled {
        return Err(ApiError::service_unavailable("Book sharing is disabled."));
    }
    // A caller cannot choose or reuse another invitation's broker room.
    let room = URL_SAFE_NO_PAD.encode(random_bytes::<32>());
    let nonce = URL_SAFE_NO_PAD.encode(random_bytes::<24>());
    let mut gate = INVITATION_GATE.lock().await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ApiError::internal("System clock is invalid."))?
        .as_secs();
    let invitation = read_invitations(&state.database)
        .await?
        .into_iter()
        .find(|item| {
            item.token_digest == share_digest_string(token)
                && !item.revoked
                && item.expires_at > now as i64
        })
        .ok_or_else(|| ApiError::not_found("This share link is expired or revoked."))?;
    if invitation.sender_user_id != auth.id {
        return Err(ApiError::not_found("Share link not found."));
    }
    if invitation
        .broker_rooms
        .iter()
        .any(|room| room.expires_at > now)
    {
        return Err(ApiError::conflict(
            "A share session is already active or requires broker cleanup.",
        ));
    }
    let key = invitation_key(state, &invitation.token_digest);
    if let Some(senders) = gate.get_mut(&key) {
        senders.retain(|sender| sender.expires_at > now);
        if !senders.is_empty() {
            return Err(ApiError::conflict("A share session is already active."));
        }
    }
    require_book_access(auth, &invitation.manifest.book_id)?;
    let (prepared, book) = prepare_invitation_archive(
        state,
        &invitation,
        &state.gift_sender_slots,
        "Share transfer capacity is full.",
        Book::clone,
    )
    .await?;
    let PreparedArchive {
        mut archive,
        receipt,
        temp,
        mut permit,
    } = prepared;
    let size = receipt.size;
    let cover = selected_archive_cover_preview(&mut archive, &receipt).await?;
    let expires_at =
        (invitation.expires_at as u64).min(now.saturating_add(GIFT_MAX_LIFETIME_SECONDS));
    let random_id = || URL_SAFE_NO_PAD.encode(random_bytes::<24>());
    let recipient_nonce = random_id();
    let gift_id = random_id();
    let (connectivity, cloudflare_turn) = connectivity
        .prepare_invitation(&gift_id, expires_at, share_now()? as u64, true).await
        .map_err(|_| ApiError::bad_request("Could not prepare gift connection settings. Check the relay credentials and try again."))?;
    let signing = Ed25519SigningKey::from_bytes(&random_bytes::<32>());
    let preview_key = random_bytes::<32>();
    let mut preview = crate::share_preview_crypto::preview_from_archive(
        &book,
        &invitation.manifest.sender_display_name,
        invitation.manifest.personal_message.as_deref(),
        &gift_id,
        &room,
        expires_at,
        &receipt,
    )
    .map_err(|error| ApiError::internal(format!("Cannot prepare share preview: {error}")))?;
    if let Some(cover) = cover {
        preview["cover"] = serde_json::to_value(cover)
            .map_err(|_| ApiError::internal("Cannot prepare selected cover preview."))?;
    }
    if let Some(recipient) = connectivity.recipient_configuration() {
        preview["connectivity"] = serde_json::to_value(recipient)
            .map_err(|_| ApiError::internal("Cannot prepare recipient connectivity."))?;
    }
    if let Some(credentials) = cloudflare_turn {
        preview["cloudflareTurn"] = serde_json::to_value(credentials)
            .map_err(|_| ApiError::internal("Cannot prepare recipient relay."))?;
    }
    omit_cover_if_preview_exceeds_payload_limit(&mut preview)?;
    let encrypted =
        crate::share_preview_crypto::encrypt_signed_preview(&preview, &signing, &preview_key)
            .map_err(|error| {
                ApiError::internal(format!("Cannot encrypt share preview: {error}"))
            })?;
    // Persist before broker side effects; credentials are not stored here.
    let mut invitations = read_invitations(&state.database).await?;
    let record = invitations
        .iter_mut()
        .find(|item| item.token_digest == invitation.token_digest)
        .ok_or_else(|| ApiError::not_found("Share link not found."))?;
    if record.broker_rooms.len() >= 32 {
        return Err(ApiError::conflict("Too many rooms await owner cleanup."));
    }
    let pending = PendingBrokerRoom {
        origin: broker.origin().origin().ascii_serialization(),
        room: room.to_string(),
        expires_at,
        reservation_version: 1,
        cleanup_pending: true,
        last_cleanup_attempt: 0,
    };
    record.broker_rooms.push(pending.clone());
    write_invitations(&state.database, invitations).await?;
    let retained = if retain_sender_state {
        let store = recovery::recovery_store(state)?;
        let source = archive
            .try_clone()
            .await
            .map_err(|_| ApiError::internal("Cannot retain selected archive."))?
            .into_std()
            .await;
        let snapshot = crate::share_sender_recovery::PersistedSender {
            server_id: state.server_id.to_string(),
            invitation_digest: invitation.token_digest.clone(),
            sender_user_id: auth.id.clone(),
            book_id: book.id.clone(),
            broker_origin: pending.origin.clone(),
            room: room.clone(),
            gift_id: gift_id.clone(),
            expires_at,
            archive_size: size,
            archive_sha256: receipt.sha256.clone(),
            signing_seed: signing.to_bytes(),
            preview_key,
            producer: None,
            pending_producer: None,
            cleanup_only: false,
        };
        let (id, admitted) = store
            .prepare_admitted(snapshot, source, now, permit)
            .await
            .map_err(|_| {
                ApiError::service_unavailable("Private sender retention could not be prepared.")
            })?;
        permit = admitted;
        archive
            .seek(SeekFrom::Start(0))
            .await
            .map_err(|_| ApiError::internal("Cannot rewind retained archive."))?;
        Some((store, id))
    } else {
        None
    };
    let reservation_id = reservation_id(owner_secret, &invitation.token_digest, &room);
    if let Err(error) = broker
        .reserve(owner_secret, &room, &reservation_id, expires_at)
        .await
    {
        if error
            .downcast_ref::<crate::share_broker::BrokerHttpError>()
            .is_some_and(|error| error.0 == StatusCode::CONFLICT)
        {
            // A fresh random room was refused. Never retry a rejected
            // reservation as cleanup, which can create an unwanted room.
            forget_pending_room(state, &invitation.token_digest, &pending).await?;
            return Err(ApiError::conflict(if expires_at > now + 900 {
                "The gift broker rejected this link duration. Try 15 minutes or update the gift broker for longer links."
            } else {
                "The gift broker declined the reservation. No link was created."
            }));
        }
        cleanup_failed_preparation(
            state,
            broker,
            owner_secret,
            &invitation.token_digest,
            &pending,
        )
        .await?;
        return Err(ApiError::service_unavailable(
            "Broker room reservation failed; cleanup may be pending.",
        ));
    }
    let recipient = match broker
        .issue_recipient(owner_secret, &room, &recipient_nonce, expires_at)
        .await
    {
        Ok(value) => value,
        Err(_) => {
            cleanup_failed_preparation(
                state,
                broker,
                owner_secret,
                &invitation.token_digest,
                &pending,
            )
            .await?;
            return Err(ApiError::service_unavailable(
                "Could not issue recipient capability.",
            ));
        }
    };
    if broker
        .publish_preview(owner_secret, &room, expires_at, &encrypted)
        .await
        .is_err()
    {
        cleanup_failed_preparation(
            state,
            broker,
            owner_secret,
            &invitation.token_digest,
            &pending,
        )
        .await?;
        return Err(ApiError::service_unavailable(
            "Could not publish share preview.",
        ));
    }
    let token = URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&recipient).map_err(|error| ApiError::internal(error.to_string()))?,
    );
    let mut gift_url = broker
        .origin()
        .join("/gift")
        .map_err(|error| ApiError::internal(error.to_string()))?;
    gift_url
        .query_pairs_mut()
        .append_pair("gift", &token)
        .append_pair("id", &gift_id)
        .append_pair("broker", &broker.origin().origin().ascii_serialization())
        .append_pair("key", &URL_SAFE_NO_PAD.encode(preview_key))
        .append_pair(
            "signing",
            &URL_SAFE_NO_PAD.encode(signing.verifying_key().to_bytes()),
        );
    let fragment = gift_url.query().unwrap_or_default().to_string();
    gift_url.set_query(None);
    gift_url.set_fragment(Some(&fragment));
    let peer_broker = broker.clone();
    let peer_room = room.to_string();
    let session_result = async {
        let capability = broker
            .issue(owner_secret, &room, &nonce, expires_at)
            .await?;
        let mut temporary = Some(temp);
        let mut lease = None;
        if let Some((store, id)) = &retained {
            store.set_producer(id, capability.clone()).await?;
            store.activate_initial(id, broker).await?;
            let (restored, admitted) = store
                .restore_admitted(
                    id,
                    &crate::share_sender_recovery::RecoveryAuthority {
                        invitation_digest: &invitation.token_digest,
                        sender_user_id: &auth.id,
                        book_id: &book.id,
                        room: &room,
                        broker_origin: &pending.origin,
                        invitation_expires_at: invitation.expires_at as u64,
                        revoked: invitation.revoked,
                        access_allowed: true,
                    },
                    now,
                    permit,
                )
                .await?;
            permit = admitted;
            archive = restored.archive;
            lease = Some(restored.lease);
            drop(temporary.take());
        } else {
            broker.claim(&room, &capability).await?;
        }
        crate::share_service::run_authorized(enabled, expires_at, move |stop| async move {
            let _guards = (temporary, permit, lease);
            let result = crate::share_sender::run_authenticated_sender_with_connectivity(
                peer_broker,
                peer_room,
                capability,
                archive,
                size,
                expires_at,
                crate::share_sender::PeerAuthentication {
                    gift_id,
                    archive_sha256: receipt.sha256,
                    signing,
                    preview_key,
                },
                connectivity,
                stop,
            )
            .await;
            if let Some((store, id)) = retained
                && result.is_ok()
            {
                let _ = store.remove(&id).await;
            }
            result
        })
        .await
    }
    .await;
    let session = match session_result {
        Ok(session) => session,
        Err(_) => {
            cleanup_failed_preparation(
                state,
                broker,
                owner_secret,
                &invitation.token_digest,
                &pending,
            )
            .await?;
            return Err(ApiError::service_unavailable(
                "Share session could not start; owner cleanup may be pending.",
            ));
        }
    };
    let mark_active = async {
        let mut invitations = read_invitations(&state.database).await?;
        let record = invitations
            .iter_mut()
            .find(|item| item.token_digest == invitation.token_digest)
            .ok_or_else(|| ApiError::not_found("Share link not found."))?;
        let entry = record
            .broker_rooms
            .iter_mut()
            .find(|entry| entry.room == room && entry.origin == pending.origin)
            .ok_or_else(|| ApiError::internal("Share reservation record missing."))?;
        entry.cleanup_pending = false;
        write_invitations(&state.database, invitations).await
    }
    .await;
    if let Err(error) = mark_active {
        let _ = session.cancellation_handle().send(true);
        let _ = cleanup_failed_preparation(
            state,
            broker,
            owner_secret,
            &invitation.token_digest,
            &pending,
        )
        .await;
        return Err(error);
    }
    let senders = gate
        .entry(invitation_key(state, &invitation.token_digest))
        .or_default();
    senders.push(ActiveSender {
        cancel: session.cancellation_handle(),
        broker: broker.clone(),
        owner_secret: owner_secret.to_string(),
        room: room.to_string(),
        expires_at,
        reservation_id,
    });
    Ok(PreparedShareSession {
        gift_url: gift_url.to_string(),
        expires_at,
        session,
    })
}

#[path = "share_recovery.rs"]
mod recovery;
pub(crate) use recovery::{
    SenderRecoveryReport, abandon_retained_senders, pause_sender_runtime, prune_confirmed_recovery,
    recover_saved_senders,
};

/// Transfer the server's bounded book archive after the recipient accepts the
/// preview. This is intentionally a one-way bearer route; it never creates a
/// recipient account or exposes the sender's session.
#[cfg(test)]
pub(crate) async fn share_download(
    state: State<AppState>,
    Path(token): Path<String>,
) -> Result<Response, ApiError> {
    let state = state.0;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ApiError::internal("System clock is before Unix epoch."))?
        .as_secs() as i64;
    let digest = share_digest_string(&token);
    let invitation = read_invitations(&state.database)
        .await?
        .into_iter()
        .find(|item| item.token_digest == digest && !item.revoked && item.expires_at > now)
        .ok_or_else(|| ApiError::not_found("This share link is expired or revoked."))?;
    if invitation.selected_asset_ids.is_empty() {
        return Err(ApiError::service_unavailable(
            "This invitation has no safe selected-asset inventory.",
        ));
    }
    let (prepared, ()) = prepare_invitation_archive(
        &state,
        &invitation,
        &state.download_task_slots,
        "The configured number of share transfers are already active.",
        |_| (),
    )
    .await?;
    let size = prepared.receipt.size;
    let stream = ReaderStream::new(RemoveOnDropFile::guarded(
        prepared.archive,
        prepared.temp,
        prepared.permit,
    ));
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/zip")
        .header(
            "content-disposition",
            "attachment; filename=operalibre-share.zip",
        )
        .header(CONTENT_LENGTH, size)
        .body(Body::from_stream(stream))?)
}

impl ShareManifest {
    pub(crate) fn validate(&self, max_bytes: u64) -> anyhow::Result<()> {
        if self.version != 1 {
            anyhow::bail!("unsupported share manifest version")
        }
        if self.book_id.is_empty()
            || self.title.is_empty()
            || self.sender_display_name.trim().is_empty()
        {
            anyhow::bail!("share identity is incomplete")
        }
        if self
            .personal_message
            .as_deref()
            .is_some_and(|message| message.chars().count() > SHARE_MAX_MESSAGE_CHARS)
        {
            anyhow::bail!("share message is too long")
        }
        if self.assets.is_empty() || self.assets.len() > SHARE_MAX_ASSETS {
            anyhow::bail!("invalid share asset count")
        }
        let calculated = self.assets.iter().try_fold(0_u64, |sum, asset| {
            if asset.id.is_empty()
                || asset.file_name.is_empty()
                || asset.sha256.len() != 64
                || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                anyhow::bail!("invalid share asset metadata")
            }
            sum.checked_add(asset.size_bytes)
                .ok_or_else(|| anyhow::anyhow!("share size overflow"))
        })?;
        if calculated != self.total_bytes {
            anyhow::bail!("share size does not match its assets")
        }
        if calculated > max_bytes {
            anyhow::bail!("share exceeds the configured size limit")
        }
        let text = self
            .assets
            .iter()
            .any(|a| matches!(a.kind, ShareAssetKind::Ebook));
        let audio = self
            .assets
            .iter()
            .any(|a| matches!(a.kind, ShareAssetKind::Audio));
        if self
            .assets
            .iter()
            .any(|a| matches!(a.kind, ShareAssetKind::Alignment))
            && (!text || !audio)
        {
            anyhow::bail!("alignment requires both an ebook and audio")
        }
        Ok(())
    }
}

/// Persist only this digest, never the bearer token itself.
pub(crate) fn share_token_digest(token: &[u8]) -> [u8; 32] {
    Sha256::digest(token)
}

#[cfg(test)]
#[path = "share_selection_tests.rs"]
mod selection_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservation_identity_is_scoped_and_does_not_embed_credential() {
        let value = reservation_id("owner-secret", "digest-one", "room-one");
        assert_eq!(value.len(), 43);
        assert!(!value.contains("owner-secret"));
        assert_eq!(
            value,
            reservation_id("owner-secret", "digest-one", "room-one")
        );
        assert_ne!(
            value,
            reservation_id("owner-secret", "digest-two", "room-one")
        );
        assert_ne!(
            value,
            reservation_id("owner-secret", "digest-one", "room-two")
        );
        assert_ne!(
            value,
            reservation_id("other-secret", "digest-one", "room-one")
        );
    }
    use tempfile::tempdir;

    fn asset(kind: ShareAssetKind, size: u64) -> ShareAsset {
        ShareAsset {
            id: format!("{kind:?}"),
            kind,
            file_name: "book.bin".into(),
            size_bytes: size,
            sha256: "a".repeat(64),
        }
    }
    fn manifest(assets: Vec<ShareAsset>) -> ShareManifest {
        ShareManifest {
            version: 1,
            book_id: "book".into(),
            title: "A book".into(),
            author: None,
            description: None,
            sender_display_name: "Donovan".into(),
            personal_message: None,
            total_bytes: assets.iter().map(|a| a.size_bytes).sum(),
            assets,
        }
    }
    #[test]
    fn lightweight_ebook_share_is_valid() {
        assert!(
            manifest(vec![
                asset(ShareAssetKind::Ebook, 12),
                asset(ShareAssetKind::Metadata, 2),
                asset(ShareAssetKind::Cover, 3)
            ])
            .validate(100)
            .is_ok()
        );
    }
    #[test]
    fn alignment_requires_matching_text_and_audio() {
        assert!(
            manifest(vec![
                asset(ShareAssetKind::Alignment, 1),
                asset(ShareAssetKind::Ebook, 1)
            ])
            .validate(100)
            .is_err()
        );
        assert!(
            manifest(vec![
                asset(ShareAssetKind::Alignment, 1),
                asset(ShareAssetKind::Ebook, 1),
                asset(ShareAssetKind::Audio, 1)
            ])
            .validate(100)
            .is_ok()
        );
    }
    #[test]
    fn declared_size_and_limit_are_enforced() {
        let mut value = manifest(vec![asset(ShareAssetKind::Ebook, 12)]);
        value.total_bytes = 11;
        assert!(value.validate(100).is_err());
        value.total_bytes = 12;
        assert!(value.validate(11).is_err());
    }
    #[test]
    fn personal_message_is_bounded() {
        let mut value = manifest(vec![asset(ShareAssetKind::Ebook, 1)]);
        value.personal_message = Some("x".repeat(SHARE_MAX_MESSAGE_CHARS + 1));
        assert!(value.validate(100).is_err());
    }

    #[test]
    fn planner_excludes_unselected_audio_from_ebook_share() {
        let root = tempdir().unwrap();
        let ebook = root.path().join("book.epub");
        let audio = root.path().join("book.m4b");
        std::fs::write(&ebook, b"epub").unwrap();
        std::fs::write(&audio, b"audio").unwrap();
        let candidates = vec![
            TrustedShareFile {
                id: "ebook".into(),
                kind: ShareAssetKind::Ebook,
                file_name: "book.epub".into(),
                path: ebook,
                size_bytes: 4,
            },
            TrustedShareFile {
                id: "audio".into(),
                kind: ShareAssetKind::Audio,
                file_name: "book.m4b".into(),
                path: audio,
                size_bytes: 5,
            },
        ];
        let planned =
            plan_selected_assets(&candidates, &["ebook".into()], &[root.path()], 100).unwrap();
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].kind, ShareAssetKind::Ebook);
    }

    #[test]
    fn planner_rejects_path_escape_and_tampered_size() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let path = outside.path().join("secret.epub");
        std::fs::write(&path, b"secret").unwrap();
        let escaped = TrustedShareFile {
            id: "escape".into(),
            kind: ShareAssetKind::Ebook,
            file_name: "secret.epub".into(),
            path,
            size_bytes: 6,
        };
        assert!(plan_selected_assets(&[escaped], &["escape".into()], &[root.path()], 100).is_err());
        let path = root.path().join("book.epub");
        std::fs::write(&path, b"actual").unwrap();
        let tampered = TrustedShareFile {
            id: "tampered".into(),
            kind: ShareAssetKind::Ebook,
            file_name: "book.epub".into(),
            path,
            size_bytes: 999,
        };
        assert!(
            plan_selected_assets(&[tampered], &["tampered".into()], &[root.path()], 1000).is_err()
        );
    }

    #[test]
    fn archive_contains_only_planned_entries() {
        let root = tempdir().unwrap();
        let ebook = root.path().join("book.epub");
        let audio = root.path().join("book.m4b");
        std::fs::write(&ebook, b"epub").unwrap();
        std::fs::write(&audio, b"audio").unwrap();
        let candidates = vec![
            TrustedShareFile {
                id: "ebook".into(),
                kind: ShareAssetKind::Ebook,
                file_name: "book.epub".into(),
                path: ebook,
                size_bytes: 4,
            },
            TrustedShareFile {
                id: "audio".into(),
                kind: ShareAssetKind::Audio,
                file_name: "book.m4b".into(),
                path: audio,
                size_bytes: 5,
            },
        ];
        let planned =
            plan_selected_assets(&candidates, &["ebook".into()], &[root.path()], 100).unwrap();
        let archive = root.path().join("share.zip");
        write_archive_fixture(&archive, &planned, &[], root.path()).unwrap();
        let file = std::fs::File::open(archive).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        assert_eq!(zip.len(), 1);
        assert_eq!(zip.by_index(0).unwrap().name().unwrap(), "book.epub");
    }

    #[test]
    fn generated_metadata_entry_is_typed_and_bounded() {
        let root = tempdir().unwrap();
        let archive = root.path().join("metadata.zip");
        let ebook = root.path().join("book.epub");
        std::fs::write(&ebook, b"ebook").unwrap();
        let planned = [PlannedShareFile {
            kind: ShareAssetKind::Ebook,
            archive_name: "book.epub".into(),
            path: ebook,
            size_bytes: 5,
        }];
        write_archive_fixture(
            &archive,
            &planned,
            &[GeneratedArchiveEntry {
                archive_name: "metadata.json".into(),
                contents: br#"{"title":"Trusted"}"#.to_vec(),
            }],
            root.path(),
        )
        .unwrap();
        let file = std::fs::File::open(archive).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let mut contents = String::new();
        use std::io::Read;
        zip.by_name("metadata.json")
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        assert_eq!(contents, r#"{"title":"Trusted"}"#);
        assert!(
            write_archive_fixture(
                &root.path().join("bad.zip"),
                &planned,
                &[GeneratedArchiveEntry {
                    archive_name: "../private.json".into(),
                    contents: vec![1],
                }],
                root.path(),
            )
            .is_err()
        );
    }

    #[test]
    fn mixed_archive_has_metadata_and_only_selected_ebook() {
        let root = tempdir().unwrap();
        let ebook = root.path().join("book.epub");
        let audio = root.path().join("book.m4b");
        std::fs::write(&ebook, b"ebook").unwrap();
        std::fs::write(&audio, b"audio").unwrap();
        let planned = plan_selected_assets(
            &[
                TrustedShareFile {
                    id: "ebook".into(),
                    kind: ShareAssetKind::Ebook,
                    file_name: "book.epub".into(),
                    path: ebook,
                    size_bytes: 5,
                },
                TrustedShareFile {
                    id: "audio".into(),
                    kind: ShareAssetKind::Audio,
                    file_name: "book.m4b".into(),
                    path: audio,
                    size_bytes: 5,
                },
            ],
            &["ebook".into()],
            &[root.path()],
            100,
        )
        .unwrap();
        let archive = root.path().join("mixed.zip");
        write_archive_fixture(
            &archive,
            &planned,
            &[GeneratedArchiveEntry {
                archive_name: "metadata.json".into(),
                contents: br#"{"title":"Trusted"}"#.to_vec(),
            }],
            root.path(),
        )
        .unwrap();
        let file = std::fs::File::open(archive).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        assert_eq!(zip.len(), 2);
        assert!(zip.by_name("book.epub").is_ok());
        assert!(zip.by_name("metadata.json").is_ok());
        assert!(zip.by_name("book.m4b").is_err());
    }

    #[test]
    fn verified_archive_hashes_only_written_bytes_and_rejects_unsafe_names() {
        let root = tempdir().unwrap();
        let ebook = root.path().join("book.epub");
        std::fs::write(&ebook, b"selected ebook").unwrap();
        let candidates = vec![TrustedShareFile {
            id: "ebook".into(),
            kind: ShareAssetKind::Ebook,
            file_name: "book.epub".into(),
            path: ebook,
            size_bytes: 14,
        }];
        let mut planned =
            plan_selected_assets(&candidates, &["ebook".into()], &[root.path()], 4096).unwrap();
        let output = tempfile::NamedTempFile::new_in(root.path()).unwrap();
        let generated = vec![GeneratedArchiveEntry {
            archive_name: "metadata.json".into(),
            contents: b"{}".to_vec(),
        }];
        let receipt =
            write_verified_archive(output.path(), &planned, &generated, root.path(), 4096).unwrap();
        assert_eq!(receipt.assets.len(), 2);
        assert_eq!(
            receipt.assets[0].sha256,
            hex_digest(Sha256::digest(b"selected ebook"))
        );
        assert_eq!(receipt.assets[1].sha256, hex_digest(Sha256::digest(b"{}")));
        let bytes = std::fs::read(output.path()).unwrap();
        assert_eq!(receipt.size, bytes.len() as u64);
        assert_eq!(receipt.sha256, hex_digest(Sha256::digest(&bytes)));
        planned[0].archive_name = "../escape".into();
        assert!(write_verified_archive(output.path(), &planned, &[], root.path(), 4096).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_library_root_reached_through_a_symlink_still_opens_its_files() {
        use std::io::Read;
        let real = tempfile::tempdir().unwrap();
        std::fs::write(real.path().join("book.epub"), b"epub").unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            real.path().join("link.epub"),
        )
        .unwrap();
        let links = tempfile::tempdir().unwrap();
        let root = links.path().join("library");
        std::os::unix::fs::symlink(real.path(), &root).unwrap();

        // The scanner records files under the configured, unresolved root.
        let mut opened = open_selected_source(&root.join("book.epub"), &[&root]).unwrap();
        let mut contents = String::new();
        opened.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "epub");
        // Resolving the root does not relax the check on what is inside it.
        assert!(open_selected_source(&root.join("link.epub"), &[&root]).is_err());
        assert!(open_selected_source(&outside.path().join("secret.txt"), &[&root]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn archive_writer_rejects_symlinked_asset_at_open_time() {
        let root = tempdir().unwrap();
        let target = root.path().join("real.epub");
        let link = root.path().join("book.epub");
        std::fs::write(&target, b"ebook").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let planned = PlannedShareFile {
            kind: ShareAssetKind::Ebook,
            archive_name: "book.epub".into(),
            path: link,
            size_bytes: 5,
        };
        assert!(
            write_archive_fixture(&root.path().join("race.zip"), &[planned], &[], root.path())
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn archive_writer_rejects_symlinked_ancestor_at_open_time() {
        let root = tempdir().unwrap();
        let real = root.path().join("real");
        let outside = tempdir().unwrap();
        std::fs::create_dir_all(&real).unwrap();
        let target = outside.path().join("book.epub");
        std::fs::write(&target, b"ebook").unwrap();
        let ancestor = real.join("chapter");
        std::os::unix::fs::symlink(outside.path(), &ancestor).unwrap();
        let planned = PlannedShareFile {
            kind: ShareAssetKind::Ebook,
            archive_name: "book.epub".into(),
            path: ancestor.join("book.epub"),
            size_bytes: 5,
        };
        assert!(
            write_archive_fixture(
                &root.path().join("race-ancestor.zip"),
                &[planned],
                &[],
                root.path(),
            )
            .is_err()
        );
    }
}

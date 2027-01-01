//! Verified library relocation. Publish the new root only after every file is verified.
use crate::{ScanRoot, ServerConfig, parse_server_config, read_sample, server_config_path};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Seek, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use walkdir::WalkDir;

pub(super) fn destination_arg() -> Result<Option<PathBuf>> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|arg| arg != "--migrate-library") {
        return Ok(None);
    }
    let usage = "Usage: operalibre-server --migrate-library <destination-folder>";
    let path = args.next().filter(|path| !path.is_empty()).context(usage)?;
    ensure!(args.next().is_none(), usage);
    Ok(Some(path.into()))
}

pub(super) fn locked_config(migrating: bool) -> Result<(File, ServerConfig)> {
    let data_dir = ServerConfig::load()?.data_dir;
    crate::create_private_directory(&data_dir)?;
    let lock = lock(&data_dir, migrating)?;
    // A migration may have committed after the first read and before the lock.
    let config = ServerConfig::load()?;
    ensure!(
        data_dir == config.data_dir,
        "Configuration changed during startup. Retry the command."
    );
    Ok((lock, config))
}

fn lock(data_dir: &Path, migrating: bool) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_dir.join("library-migration.lock"))?;
    if migrating {
        file.try_lock()
            .context("Stop OperaLibre and any other library migration before trying again")?;
    } else {
        file.try_lock_shared()
            .context("A library migration is in progress")?;
    }
    Ok(file)
}

#[derive(PartialEq, Eq)]
enum Entry {
    Directory,
    File {
        size: u64,
        modified: std::time::SystemTime,
    },
}

impl Entry {
    fn file(metadata: fs::Metadata) -> Result<Self> {
        Ok(Self::File {
            size: metadata.len(),
            modified: metadata.modified()?,
        })
    }
}

fn directory_entries(root: &Path) -> Result<BTreeMap<PathBuf, Entry>> {
    let mut entries = BTreeMap::new();
    for entry in WalkDir::new(root).min_depth(1) {
        let entry = entry?;
        let kind = entry.file_type();
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            ensure!(
                fs::symlink_metadata(entry.path())?.file_attributes()
                    & FILE_ATTRIBUTE_REPARSE_POINT
                    == 0,
                "Cannot migrate a reparse point: {}",
                entry.path().display()
            );
        }
        ensure!(
            kind.is_dir() || kind.is_file(),
            "Cannot migrate a link or special file: {}",
            entry.path().display()
        );
        let value = if kind.is_dir() {
            Entry::Directory
        } else {
            Entry::file(entry.metadata()?)?
        };
        entries.insert(entry.path().strip_prefix(root)?.to_owned(), value);
    }
    Ok(entries)
}

fn verify(source: &mut File, copy: &mut File, mut advance: impl FnMut(usize)) -> Result<()> {
    source.rewind()?;
    copy.rewind()?;
    let mut original = [0; 64 * 1024];
    let mut copied = [0; 64 * 1024];
    loop {
        let count = read_sample(source, &mut original)?;
        ensure!(
            read_sample(copy, &mut copied)? == count && original[..count] == copied[..count],
            "File contents differ"
        );
        advance(count);
        if count == 0 {
            return Ok(());
        }
    }
}

fn create_copy_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

fn copy_library(
    source: &Path,
    destination: &Path,
    progress: impl FnMut(u64, u64),
) -> Result<RevisionMap> {
    // Not knowing is no reason to stop; the copy reports a full disk itself.
    let available = crate::storage::available_space(destination).unwrap_or(0);
    copy_library_into(source, destination, available, progress)
}

fn copy_library_into(
    source: &Path,
    destination: &Path,
    available: u64,
    mut progress: impl FnMut(u64, u64),
) -> Result<RevisionMap> {
    let mut revisions = RevisionMap::new();
    #[cfg(unix)]
    let mut created_directories = Vec::new();
    let entries = directory_entries(source)?;
    let mut copied = directory_entries(destination)?;
    // Permit resuming a partial copy, but never absorb extra books or overwrite files.
    for (relative, entry) in &copied {
        ensure!(
            entries.get(relative).is_some_and(|source| (*source == Entry::Directory) == (*entry == Entry::Directory)),
            "Unexpected entry in destination: {}",
            relative.display()
        );
    }
    // Say so now, not after hours of copying. Some network drives report no
    // free space at all when they don't know, so there the copy finds out.
    let missing = entries
        .iter()
        .filter(|(relative, _)| !copied.contains_key(*relative))
        .map(|(_, entry)| match entry {
            Entry::File { size, .. } => *size,
            Entry::Directory => 0,
        })
        .sum::<u64>();
    ensure!(
        available == 0 || missing <= available,
        "The destination has too little free space: the library needs {:.1} GB more and {:.1} GB is free.",
        missing as f64 / 1e9,
        available as f64 / 1e9
    );
    let total = entries
        .values()
        .map(|entry| match entry {
            Entry::File { size, .. } => *size,
            Entry::Directory => 0,
        })
        .sum::<u64>()
        .saturating_mul(2);
    let mut done = 0u64;
    let mut advance = |count: usize| {
        done = done.saturating_add(count as u64);
        progress(done, total);
    };
    advance(0);
    let input = ScanRoot::new(source)?;
    let output = ScanRoot::new(destination)?;
    for (relative, entry) in &entries {
        let target = destination.join(relative);
        if *entry == Entry::Directory {
            if !copied.contains_key(relative) {
                create_copy_directory(&target)
                    .with_context(|| format!("Creating {}", target.display()))?;
                #[cfg(unix)]
                created_directories.push(relative);
                copied.insert(relative.clone(), Entry::Directory);
            }
            continue;
        }
        let (mut original, metadata) = input.open(&source.join(relative))?;
        let copy_metadata = if copied.contains_key(relative) {
            let (mut copy, copy_metadata) = output.open(&target)?;
            verify(&mut original, &mut copy, |count| advance(count * 2))
                .with_context(|| format!("Verifying {}", target.display()))?;
            copy_metadata
        } else {
            let mut staged = NamedTempFile::new_in(target.parent().unwrap())?;
            let mut buffer = [0u8; 128 * 1024];
            loop {
                let count = read_sample(&mut original, &mut buffer)?;
                if count == 0 {
                    break;
                }
                staged
                    .write_all(&buffer[..count])
                    .with_context(|| format!("Copying {}", relative.display()))?;
                advance(count);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                staged
                    .as_file()
                    .set_permissions(fs::Permissions::from_mode(
                        metadata.permissions().mode() & 0o777,
                    ))?;
            }
            staged.as_file().set_modified(metadata.modified()?)?;
            staged.as_file().sync_all()?;
            verify(&mut original, staged.as_file_mut(), &mut advance)
                .with_context(|| format!("Verifying {}", target.display()))?;
            let verified = staged
                .persist_noclobber(&target)
                .with_context(|| format!("Saving {}", target.display()))?;
            let copy_metadata = verified.metadata()?;
            copied.insert(relative.clone(), Entry::file(copy_metadata.clone())?);
            copy_metadata
        };
        if crate::is_supported_audio_file(relative)
            && let (Some(old), Some(new)) = (
                crate::packet_audio::file_revision(&metadata),
                crate::packet_audio::file_revision(&copy_metadata),
            )
        {
            revisions.insert(new, old);
        }
    }
    ensure!(
        directory_entries(source)? == entries && directory_entries(destination)? == copied,
        "Library contents changed during migration"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for relative in created_directories.into_iter().rev() {
            let mode = fs::metadata(source.join(relative))?.permissions().mode() & 0o777;
            fs::set_permissions(destination.join(relative), fs::Permissions::from_mode(mode))?;
        }
        for (relative, _) in entries
            .iter()
            .rev()
            .filter(|(_, entry)| **entry == Entry::Directory)
        {
            File::open(destination.join(relative))?.sync_all()?;
        }
        File::open(destination)?.sync_all()?;
        if let Some(parent) = destination.parent() {
            File::open(parent)?.sync_all()?;
        }
    }
    Ok(revisions)
}

type RevisionMap = std::collections::HashMap<u64, u64>;

fn config_with_root(contents: &str, destination: &Path) -> Result<String> {
    let path = destination
        .to_str()
        .context("The destination path must be valid UTF-8 for server.config")?;
    ensure!(
        !path.contains(['\n', '\r']) && path.trim() == path,
        "The destination path cannot be represented in server.config"
    );
    let newline = if contents.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut result = String::new();
    let mut replaced = false;
    for line in contents.split_inclusive('\n') {
        if line.split_once('=').is_some_and(|(key, _)| {
            matches!(
                key.trim().to_ascii_lowercase().replace('-', "_").as_str(),
                "library_root" | "audiobook_library"
            )
        }) {
            if !replaced {
                result.push_str(&format!("library_root = {path}{newline}"));
                replaced = true;
            }
        } else {
            result.push_str(line);
        }
    }
    if !replaced {
        if !result.is_empty() && !result.ends_with('\n') {
            result.push_str(newline);
        }
        result.push_str(&format!("library_root = {path}{newline}"));
    }
    ensure!(
        parse_server_config(&result)?
            .get("library_root")
            .is_some_and(|value| value == path),
        "The destination cannot be represented in server.config"
    );
    Ok(result)
}

fn checked_paths(
    config: &ServerConfig,
    config_path: &Path,
    destination: &Path,
) -> Result<(PathBuf, PathBuf)> {
    let source =
        fs::canonicalize(&config.library_root).context("Opening the configured library folder")?;
    let data = fs::canonicalize(&config.data_dir)?;
    let requested = std::path::absolute(destination)?;
    let dest = match fs::symlink_metadata(&requested) {
        Ok(meta) => {
            ensure!(meta.is_dir(), "The destination must be a directory");
            fs::canonicalize(&requested)?
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let parent = requested
                .parent()
                .context("Choose a folder on the destination drive")?;
            fs::canonicalize(parent)
                .context("The destination parent folder must exist")?
                .join(
                    requested
                        .file_name()
                        .context("Missing destination folder name")?,
                )
        }
        Err(err) => return Err(err.into()),
    };
    ensure!(
        !dest.starts_with(&source) && !source.starts_with(&dest),
        "The source and destination folders must be separate"
    );
    ensure!(
        !data.starts_with(&source)
            && !data.starts_with(&dest)
            && !dest.starts_with(&data)
            && !config_path.starts_with(&source)
            && !config_path.starts_with(&dest),
        "Keep server.config and the server data directory separate from the library migration"
    );
    if let Some(web) = &config.web_dist_dir {
        // An offline move can create the configured web directory before the
        // next startup. Resolve its existing ancestors even if it is absent.
        let absolute = std::path::absolute(web)?;
        let existing = absolute
            .ancestors()
            .find(|p| p.exists())
            .context("Cannot resolve the server's web folder")?;
        let web = fs::canonicalize(existing)?.join(absolute.strip_prefix(existing)?);
        ensure!(
            !dest.starts_with(&web) && !web.starts_with(&dest),
            "Choose a folder outside the server's web files."
        );
    }
    Ok((source, dest))
}

pub(super) fn migrate(
    config: &ServerConfig,
    destination: &Path,
    progress: impl FnMut(u64, u64),
) -> Result<RevisionMap> {
    let config_path = std::path::absolute(server_config_path(&std::env::current_dir()?))?;
    let (config_path, original) = match fs::canonicalize(&config_path) {
        Ok(path) => {
            let contents = fs::read_to_string(&path)?;
            (path, Some(contents))
        }
        Err(err)
            if err.kind() == io::ErrorKind::NotFound
                && fs::symlink_metadata(&config_path).is_err() =>
        {
            (config_path, None)
        }
        Err(err) => return Err(err.into()),
    };
    let (source, dest) = checked_paths(config, &config_path, destination)?;
    let updated = config_with_root(original.as_deref().unwrap_or(""), &dest)?;
    let mut staged = NamedTempFile::new_in(
        config_path
            .parent()
            .context("Missing configuration directory")?,
    )?;
    staged.write_all(updated.as_bytes())?;
    if original.is_some() {
        staged
            .as_file()
            .set_permissions(fs::metadata(&config_path)?.permissions())?;
    }
    staged.as_file().sync_all()?;

    eprintln!(
        "Copying and verifying {} in {}",
        source.display(),
        dest.display()
    );
    let new_destination = !dest.try_exists()?;
    if new_destination {
        create_copy_directory(&dest)?;
    }
    ensure!(
        !crate::storage::is_same_file(&source, &dest)?,
        "The destination is the source library"
    );
    let revisions = copy_library(&source, &dest, progress)?;
    #[cfg(unix)]
    if new_destination {
        use std::os::unix::fs::PermissionsExt;
        let directory = File::open(&dest)?;
        directory.set_permissions(fs::Permissions::from_mode(
            fs::metadata(&source)?.permissions().mode() & 0o777,
        ))?;
        directory.sync_all()?;
    }
    let current = ServerConfig::load()?;
    ensure!(
        current.library_root == config.library_root && current.data_dir == config.data_dir,
        "Library configuration changed during migration. Retry with the current configuration."
    );
    publish_config(staged, &config_path, original, |parent| {
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        #[cfg(not(unix))]
        let _ = parent;
        Ok(())
    })?;
    tracing::info!(
        "Library migrated to {}. Check your books before removing the original folder at {}.",
        dest.display(),
        source.display()
    );
    Ok(revisions)
}

fn publish_config(
    staged: NamedTempFile,
    config_path: &Path,
    original: Option<String>,
    sync_directory: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<()> {
    if let Some(contents) = original {
        ensure!(
            fs::read_to_string(config_path)? == contents,
            "server.config changed during migration. Retry with the current configuration."
        );
        staged.persist(config_path)?;
    } else {
        staged.persist_noclobber(config_path)?;
    }
    if let Err(error) = sync_directory(config_path.parent().unwrap()) {
        // The config rename already committed. Keep the live root in step with the one on disk.
        tracing::warn!(%error, "Library configuration published, but syncing its parent directory failed");
    }
    Ok(())
}

use crate::{ApiError, AppState, Json, OwnerUser, State, StatusCode};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum MoveStatus {
    #[default]
    Idle,
    Moving {
        destination: PathBuf,
        #[serde(rename = "completedBytes")]
        completed_bytes: u64,
        #[serde(rename = "totalBytes")]
        total_bytes: u64,
    },
    Complete {
        destination: PathBuf,
    },
    Failed {
        message: String,
    },
}

impl MoveStatus {
    pub(crate) fn pending_destination(&self) -> Option<&Path> {
        match self {
            Self::Moving { destination, .. } => Some(destination),
            _ => None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MoveInfo {
    library_root: PathBuf,
    #[serde(flatten)]
    status: MoveStatus,
}

pub(crate) async fn status(State(state): State<AppState>, _: OwnerUser) -> Json<MoveInfo> {
    let lifecycle = state.backup_lock.lock().await;
    Json(MoveInfo {
        library_root: state.current_library().library_root,
        status: lifecycle.library_move.clone(),
    })
}

#[derive(Deserialize)]
pub(crate) struct MoveRequest {
    destination: PathBuf,
    #[serde(default)]
    confirmed: bool,
}

#[derive(Serialize)]
pub(crate) struct ValidatedPath {
    destination: PathBuf,
}

async fn validate_path(state: &AppState, destination: PathBuf) -> Result<PathBuf, ApiError> {
    if !destination.is_absolute() {
        return Err(ApiError::bad_request(
            "Enter an absolute folder path on the server.",
        ));
    }
    let library = state.library_root.clone();
    let db_path = state.database_path.clone();
    let served_web_dir = state.update_manager.web_dist_dir.clone();
    tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        let cfg = ServerConfig::load()?;
        ensure!(
            cfg.library_root == library
                && cfg.data_dir.join("operalibre.db") == db_path
                && cfg.web_dist_dir == served_web_dir,
            "The server configuration has changed. Restart before moving the library."
        );
        let config_path = std::path::absolute(server_config_path(&std::env::current_dir()?))?;
        let (_, dest) = checked_paths(&cfg, &config_path, &destination)?;
        let parent = if dest.exists() {
            dest.as_path()
        } else {
            dest.parent().context("Missing parent folder")?
        };
        NamedTempFile::new_in(parent).context("The destination folder must be writable")?;
        if dest.exists() {
            for (relative, entry) in directory_entries(&dest)? {
                let metadata = fs::symlink_metadata(library.join(&relative)).ok();
                ensure!(
                    metadata.is_some_and(|m| match entry {
                        Entry::Directory => m.is_dir(),
                        Entry::File { size, .. } => m.is_file() && size == m.len(),
                    }),
                    "Unexpected entry in destination: {}",
                    relative.display()
                );
            }
        }
        config_with_root("", &dest)?;
        Ok(dest)
    })
    .await
    .map_err(|err| ApiError::internal(err.to_string()))?
    .map_err(|err| ApiError::bad_request(format!("{err:#}")))
}

pub(crate) async fn validate(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(request): Json<MoveRequest>,
) -> Result<Json<ValidatedPath>, ApiError> {
    Ok(Json(ValidatedPath {
        destination: validate_path(&state, request.destination).await?,
    }))
}

pub(crate) async fn start(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(request): Json<MoveRequest>,
) -> Result<(StatusCode, Json<MoveInfo>), ApiError> {
    if !request.confirmed {
        return Err(ApiError::bad_request("Confirm the library move first."));
    }
    let mut lifecycle = state
        .backup_lock
        .try_lock()
        .map_err(|_| ApiError::conflict("Another server maintenance operation is in progress."))?;
    lifecycle.ensure_available()?;
    let state = state.current_library();
    let dest = validate_path(&state, request.destination).await?;
    let initial = MoveStatus::Moving {
        destination: dest.clone(),
        completed_bytes: 0,
        total_bytes: 0,
    };
    lifecycle.library_move = initial.clone();
    let info = MoveInfo {
        library_root: state.library_root.clone(),
        status: initial,
    };
    drop(lifecycle);
    tokio::spawn(async move {
        let outcome = relocate(&state, &dest).await;
        state.backup_lock.lock().await.library_move = match outcome {
            Ok(()) => MoveStatus::Complete { destination: dest },
            Err(error) => MoveStatus::Failed {
                message: format!("{error:#}"),
            },
        };
    });
    Ok((StatusCode::ACCEPTED, Json(info)))
}

// Each request pins a matching root and catalogue. An open response keeps its
// handles while the next range request takes the newly published snapshot.
#[derive(Default)]
pub(crate) struct Relocation {
    active: std::sync::RwLock<Option<ActiveLibrary>>,
    pub(crate) writers: crate::RwLock<()>,
    /// Held by the one upload being received, which can take hours. Apart from
    /// `writers`, so a move still waiting there for a job does not stop uploads.
    pub(crate) uploads: std::sync::Arc<crate::Mutex<()>>,
    /// Held only while an upload that has arrived is published. A stop waits for
    /// this one, not for a move or for an upload still being received.
    pub(crate) publishing: std::sync::Arc<crate::Mutex<()>>,
}

struct ActiveLibrary {
    root: PathBuf,
    catalog: std::sync::Arc<crate::RwLock<crate::LibraryState>>,
}

#[derive(Clone)]
pub(crate) struct LiveServer(AppState);

impl LiveServer {
    /// Long-lived services keep only the current catalogue. Requests pin a
    /// snapshot until their work completes, including across a root switch.
    pub(crate) fn new(mut state: AppState) -> Self {
        let catalog = std::mem::take(&mut state.library);
        state
            .relocation
            .active
            .write()
            .unwrap()
            .get_or_insert_with(|| ActiveLibrary {
                root: state.library_root.clone(),
                catalog,
            });
        Self(state)
    }

    pub(crate) fn snapshot(&self) -> AppState {
        self.0.current_library()
    }
}

impl axum::extract::FromRef<LiveServer> for AppState {
    fn from_ref(server: &LiveServer) -> Self {
        server.snapshot()
    }
}

impl AppState {
    pub(crate) fn current_library(&self) -> Self {
        let mut state = self.clone();
        if let Some(active) = self.relocation.active.read().unwrap().as_ref() {
            state.library_root.clone_from(&active.root);
            state.libation_config.library_root.clone_from(&active.root);
            state.library.clone_from(&active.catalog);
        }
        state
    }
}

fn rebase(path: &mut PathBuf, source: &Path, canonical_source: &Path, dest: &Path) {
    if let Ok(relative) = path
        .strip_prefix(source)
        .or_else(|_| path.strip_prefix(canonical_source))
    {
        *path = dest.join(relative);
    }
}

async fn relocate(state: &AppState, dest: &Path) -> Result<()> {
    // Background imports and uploads can stage outside the upload mutex. Wait
    // for both first, then the same upload -> scan lock order used by
    // cover/EPUB writes.
    let _jobs = state.relocation.writers.write().await;
    let _uploads = state.relocation.uploads.lock().await;
    let _upload = state.upload_lock.lock().await;
    let _scan = state.rescan_lock.lock().await;
    let config = ServerConfig::load()?;
    ensure!(
        config.library_root == state.library_root
            && config.data_dir.join("operalibre.db") == state.database_path
            && config.web_dist_dir == state.update_manager.web_dist_dir,
        "Library configuration changed before the move."
    );
    let canonical_source = fs::canonicalize(&config.library_root)?;
    let target = dest.to_owned();
    let lifecycle = state.backup_lock.clone();
    let revisions = tokio::task::spawn_blocking(move || {
        let mut last = std::time::Instant::now();
        migrate(&config, &target, |done, total| {
            if done == 0 || done == total || last.elapsed() >= std::time::Duration::from_millis(200)
            {
                if let MoveStatus::Moving {
                    completed_bytes,
                    total_bytes,
                    ..
                } = &mut lifecycle.blocking_lock().library_move
                {
                    *completed_bytes = done;
                    *total_bytes = total;
                }
                last = std::time::Instant::now();
            }
        })
    })
    .await??;
    publish_catalogue(state, &canonical_source, dest, revisions).await;
    crate::schedule_analysis(&state.current_library());
    Ok(())
}

async fn publish_catalogue(
    state: &AppState,
    canonical_source: &Path,
    dest: &Path,
    mut revisions: RevisionMap,
) {
    let mut catalogue = state.library.read().await.clone();
    for old in revisions.values_mut() {
        if let Some(previous) = catalogue.packet_revisions.get(old) {
            *old = *previous;
        }
    }
    catalogue.packet_revisions = std::sync::Arc::new(revisions);
    for path in catalogue
        .book_paths
        .values_mut()
        .chain(catalogue.track_paths.values_mut())
        .chain(catalogue.reading_paths.values_mut())
        .chain(catalogue.sync_paths.values_mut())
    {
        rebase(path, &state.library_root, canonical_source, dest);
    }
    for cover in catalogue
        .cover_art
        .values_mut()
        .chain(catalogue.embedded_cover_art.values_mut())
    {
        rebase(&mut cover.path, &state.library_root, canonical_source, dest);
    }
    catalogue.companion_analyses = catalogue
        .companion_analyses
        .into_iter()
        .map(|(mut path, analysis)| {
            rebase(&mut path, &state.library_root, canonical_source, dest);
            (path, analysis)
        })
        .collect();
    catalogue.sync_probes = catalogue
        .sync_probes
        .into_iter()
        .map(|(mut path, probe)| {
            rebase(&mut path, &state.library_root, canonical_source, dest);
            (path, probe)
        })
        .collect();
    *state.relocation.active.write().unwrap() = Some(ActiveLibrary {
        root: dest.to_owned(),
        catalog: std::sync::Arc::new(crate::RwLock::new(catalogue)),
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_does_not_fit_is_refused_before_any_file_is_copied() {
        let directory = tempfile::tempdir().unwrap();
        let (source, dest) = (directory.path().join("from"), directory.path().join("to"));
        fs::create_dir_all(source.join("Book")).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(source.join("Book/01.mp3"), [0; 1000]).unwrap();
        fs::write(source.join("Book/02.mp3"), [0; 500]).unwrap();
        let error = copy_library_into(&source, &dest, 1499, |_, _| {}).unwrap_err();
        assert!(
            error.to_string().contains("too little free space"),
            "{error}"
        );
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);

        copy_library_into(&source, &dest, 1500, |_, _| {}).unwrap();
        // What an interrupted move already copied needs no more room.
        copy_library_into(&source, &dest, 1, |_, _| {}).unwrap();

        let unknown = directory.path().join("unknown");
        fs::create_dir(&unknown).unwrap();
        copy_library_into(&source, &unknown, 0, |_, _| {}).unwrap();
    }

    #[test]
    fn published_config_stands_when_directory_sync_fails() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.config");
        let mut staged = NamedTempFile::new_in(directory.path()).unwrap();
        staged.write_all(b"library_root = moved").unwrap();
        publish_config(staged, &path, None, |_| {
            Err(io::Error::other("sync failure"))
        })
        .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "library_root = moved");
    }

    #[tokio::test]
    async fn loudness_retries_a_missing_source_in_the_new_catalogue() {
        let directory = tempfile::tempdir().unwrap();
        let (mut state, _) = crate::unit_tests::fake_libation_state(directory.path());
        let template = directory.path().join("template.wav");
        let track = "Audio.wav";
        fs::copy(&template, state.library_root.join(track)).unwrap();
        crate::rescan_library(&state).await.unwrap();
        // A failed decode of a present file is cacheable. The same exit for
        // a missing file must leave its fingerprint eligible for another pass.
        state.faststart_tools = Some(crate::faststart::Tools {
            // From PATH: macOS has no /bin/false, and a binary that cannot
            // start stops the pass instead of failing the decode.
            ffmpeg: "false".into(),
            ffprobe: None,
        });
        async fn rows(state: &AppState) -> i64 {
            state
                .database
                .call(|db| {
                    db.query_row("SELECT COUNT(*) FROM audio_analysis", [], |row| row.get(0))
                })
                .await
                .unwrap()
        }
        let server = LiveServer::new(state);
        let old = server.snapshot();
        let moved = directory.path().join("moved");
        fs::rename(&old.library_root, &moved).unwrap();
        publish_catalogue(&old, &old.library_root, &moved, RevisionMap::new()).await;
        crate::run_pass(&old).await;
        assert_eq!(rows(&old).await, 0);

        let current = server.snapshot();
        fs::remove_file(moved.join(track)).unwrap();
        crate::run_pass(&current).await;
        assert_eq!(rows(&current).await, 0);
        fs::copy(template, moved.join(track)).unwrap();
        crate::run_pass(&current).await;
        assert_eq!(rows(&current).await, 1);
    }

    #[tokio::test]
    async fn old_catalogue_drops_after_the_last_request() {
        let directory = tempfile::tempdir().unwrap();
        let (state, _) = crate::unit_tests::fake_libation_state(directory.path());
        let old = std::sync::Arc::downgrade(&state.library);
        let server = LiveServer::new(state);
        let reader = server.snapshot();
        let destination = directory.path().join("moved");
        publish_catalogue(
            &reader,
            &reader.library_root,
            &destination,
            RevisionMap::new(),
        )
        .await;
        assert_eq!(server.snapshot().library_root, destination);
        assert!(old.upgrade().is_some());
        drop(reader);
        assert!(old.upgrade().is_none());
    }
}

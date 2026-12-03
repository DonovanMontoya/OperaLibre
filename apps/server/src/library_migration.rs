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

fn copy_library(
    source: &Path,
    destination: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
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
                fs::create_dir(&target)
                    .with_context(|| format!("Creating {}", target.display()))?;
                copied.insert(relative.clone(), Entry::Directory);
            }
            continue;
        }
        let (mut original, metadata) = input.open(&source.join(relative))?;
        if copied.contains_key(relative) {
            let (mut copy, _) = output.open(&target)?;
            verify(&mut original, &mut copy, |count| advance(count * 2))
                .with_context(|| format!("Verifying {}", target.display()))?;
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
            staged.as_file().set_modified(metadata.modified()?)?;
            staged.as_file().sync_all()?;
            verify(&mut original, staged.as_file_mut(), &mut advance)
                .with_context(|| format!("Verifying {}", target.display()))?;
            let verified = staged
                .persist_noclobber(&target)
                .with_context(|| format!("Saving {}", target.display()))?;
            copied.insert(relative.clone(), Entry::file(verified.metadata()?)?);
        }
    }
    ensure!(
        directory_entries(source)? == entries && directory_entries(destination)? == copied,
        "Library contents changed during migration"
    );
    #[cfg(unix)]
    {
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
    Ok(())
}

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

pub(super) fn checked_paths(
    library: &Path,
    data_dir: &Path,
    config_path: &Path,
    destination: &Path,
) -> Result<(PathBuf, PathBuf)> {
    let source = fs::canonicalize(library).context("Opening the configured library folder")?;
    let data = fs::canonicalize(data_dir)?;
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
    Ok((source, dest))
}

pub(super) fn migrate(
    config: &ServerConfig,
    destination: &Path,
    progress: impl FnMut(u64, u64),
) -> Result<()> {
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
    let (source, dest) = checked_paths(
        &config.library_root,
        &config.data_dir,
        &config_path,
        destination,
    )?;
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
    if !dest.try_exists()? {
        fs::create_dir(&dest)?;
    }
    ensure!(
        !same_file::is_same_file(&source, &dest)?,
        "The destination is the source library"
    );
    copy_library(&source, &dest, progress)?;
    let current = ServerConfig::load()?;
    ensure!(
        current.library_root == config.library_root && current.data_dir == config.data_dir,
        "Library configuration changed during migration. Retry with the current configuration."
    );
    if let Some(contents) = original {
        ensure!(
            fs::read_to_string(&config_path)? == contents,
            "server.config changed during migration. Retry with the current configuration."
        );
        staged.persist(&config_path)?;
    } else {
        staged.persist_noclobber(&config_path)?;
    }
    #[cfg(unix)]
    File::open(config_path.parent().unwrap())?.sync_all()?;
    println!(
        "Library migrated to {}. Check your books before removing the original folder at {}.",
        dest.display(),
        source.display()
    );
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
    tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        let cfg = ServerConfig::load()?;
        ensure!(
            cfg.library_root == library && cfg.data_dir.join("operalibre.db") == db_path,
            "The server configuration has changed. Restart before moving the library."
        );
        let config_path = std::path::absolute(server_config_path(&std::env::current_dir()?))?;
        let (_, dest) = checked_paths(&library, &cfg.data_dir, &config_path, &destination)?;
        if let Some(web) = cfg.web_dist_dir.as_ref().filter(|path| path.exists()) {
            let web = fs::canonicalize(web)?;
            ensure!(
                !dest.starts_with(&web) && !web.starts_with(&dest),
                "Choose a folder outside the server's web files."
            );
        }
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
}

struct ActiveLibrary {
    root: PathBuf,
    catalog: std::sync::Arc<crate::RwLock<crate::LibraryState>>,
}

#[derive(Clone)]
pub(crate) struct LiveServer(pub(crate) AppState);

impl axum::extract::FromRef<LiveServer> for AppState {
    fn from_ref(server: &LiveServer) -> Self {
        server.0.current_library()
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

fn rebase(path: &mut PathBuf, source: &Path, dest: &Path) {
    if let Ok(relative) = path.strip_prefix(source) {
        *path = dest.join(relative);
    }
}

async fn relocate(state: &AppState, dest: &Path) -> Result<()> {
    // Background imports can stage outside the upload mutex. Take their lease
    // first, then the same upload -> scan lock order used by cover/EPUB writes.
    let _jobs = state.relocation.writers.write().await;
    let _upload = state.upload_lock.lock().await;
    let _scan = state.rescan_lock.lock().await;
    let config = ServerConfig::load()?;
    ensure!(
        config.library_root == state.library_root
            && config.data_dir.join("operalibre.db") == state.database_path,
        "Library configuration changed before the move."
    );
    let target = dest.to_owned();
    let lifecycle = state.backup_lock.clone();
    tokio::task::spawn_blocking(move || {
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
    let mut catalogue = state.library.read().await.clone();
    for path in catalogue
        .book_paths
        .values_mut()
        .chain(catalogue.track_paths.values_mut())
        .chain(catalogue.reading_paths.values_mut())
        .chain(catalogue.sync_paths.values_mut())
    {
        rebase(path, &state.library_root, dest);
    }
    for cover in catalogue
        .cover_art
        .values_mut()
        .chain(catalogue.embedded_cover_art.values_mut())
    {
        rebase(&mut cover.path, &state.library_root, dest);
    }
    catalogue.companion_analyses = catalogue
        .companion_analyses
        .into_iter()
        .map(|(mut path, analysis)| {
            rebase(&mut path, &state.library_root, dest);
            (path, analysis)
        })
        .collect();
    *state.relocation.active.write().unwrap() = Some(ActiveLibrary {
        root: dest.to_owned(),
        catalog: std::sync::Arc::new(crate::RwLock::new(catalogue)),
    });
    Ok(())
}

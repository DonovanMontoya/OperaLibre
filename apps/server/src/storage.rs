use crate::*;

pub(crate) fn record_server_pid(data_dir: &std::path::Path) -> std::io::Result<()> {
    create_private_directory(data_dir)?;
    let pid_path = data_dir.join("operalibre-server.pid");
    #[expect(
        clippy::disallowed_methods,
        reason = "the pid file is rewritten on every start and is not a store"
    )]
    std::fs::write(&pid_path, std::process::id().to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(pid_path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub(crate) fn create_private_directory(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(crate) async fn secure_existing_state_files(config: &ServerConfig) -> io::Result<()> {
    for path in [
        &config.progress_file,
        &config.users_file,
        &config.sessions_file,
        &config.activity_file,
        &config.metadata_overrides_file,
        &config.libation_requests_file,
    ] {
        if fs::try_exists(path).await? {
            secure_file_permissions(path).await?;
        }
    }
    for path in [
        config.data_dir.join("library-identities.json"),
        config.data_dir.join("libation-refreshes.json"),
        config.data_dir.join("book-settings.json"),
    ] {
        if fs::try_exists(&path).await? {
            secure_file_permissions(&path).await?;
        }
    }
    Ok(())
}

pub(crate) async fn load_or_create_server_id(data_dir: &FsPath) -> anyhow::Result<String> {
    let path = data_dir.join("server-id");
    match fs::read_to_string(&path).await {
        Ok(stored) => {
            let stored = stored.trim();
            let well_formed = (16..=64).contains(&stored.len())
                && stored
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
            if well_formed {
                return Ok(stored.to_string());
            }
            tracing::warn!("replacing unreadable server identity at {}", path.display());
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let mut bytes = [0u8; 16];
    fill_random(&mut bytes);
    let server_id = general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    write_bytes_atomic(&path, server_id.as_bytes())
        .await
        .map_err(|error| anyhow::anyhow!(error.message))?;
    Ok(server_id)
}

pub(crate) async fn write_json_atomic<T: Serialize>(
    path: &FsPath,
    value: &T,
) -> Result<(), ApiError> {
    write_bytes_atomic(path, &serde_json::to_vec_pretty(value)?).await
}

pub(crate) async fn write_bytes_atomic(path: &FsPath, contents: &[u8]) -> Result<(), ApiError> {
    let created_directories = ensure_parent_directory(path).await?;
    let mut suffix = [0u8; 8];
    fill_random(&mut suffix);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("store");
    let temp_path = path.with_file_name(format!(
        "{file_name}.{:016x}.tmp",
        u64::from_le_bytes(suffix)
    ));
    if let Err(error) = write_and_publish(&temp_path, path, contents).await {
        let _ = fs::remove_file(&temp_path).await;
        return Err(error.into());
    }
    secure_file_permissions(path).await?;
    sync_parent_directories(path, &created_directories).await?;
    Ok(())
}

async fn write_and_publish(temp_path: &FsPath, path: &FsPath, contents: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut temp_file = options.open(temp_path).await?;
    temp_file.write_all(contents).await?;
    temp_file.sync_all().await?;
    drop(temp_file);
    secure_file_permissions(temp_path).await?;
    replace_file(temp_path, path).await
}

async fn ensure_parent_directory(path: &FsPath) -> io::Result<Vec<PathBuf>> {
    let Some(parent) = path.parent() else {
        return Ok(Vec::new());
    };

    let mut created = Vec::new();
    let mut candidate = parent;
    while !candidate.exists() {
        created.push(candidate.to_path_buf());
        let Some(next) = candidate.parent() else {
            break;
        };
        candidate = next;
    }
    fs::create_dir_all(parent).await?;
    Ok(created)
}

#[expect(clippy::disallowed_methods, reason = "this is the atomic publish step")]
#[cfg(unix)]
async fn replace_file(temp_path: &FsPath, path: &FsPath) -> io::Result<()> {
    fs::rename(temp_path, path).await
}

#[cfg(windows)]
async fn replace_file(temp_path: &FsPath, path: &FsPath) -> io::Result<()> {
    let temp_path = temp_path.to_path_buf();
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || replace_file_blocking(&temp_path, &path))
        .await
        .map_err(io::Error::other)?
}

#[expect(clippy::disallowed_methods, reason = "this is the atomic publish step")]
#[cfg(unix)]
pub(crate) fn replace_file_blocking(temp_path: &FsPath, path: &FsPath) -> io::Result<()> {
    std::fs::rename(temp_path, path)
}

#[cfg(windows)]
pub(crate) fn replace_file_blocking(temp_path: &FsPath, path: &FsPath) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let from = temp_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let to = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
async fn sync_parent_directories(path: &FsPath, created_directories: &[PathBuf]) -> io::Result<()> {
    let mut directories = Vec::with_capacity(created_directories.len() + 1);
    if let Some(parent) = path.parent() {
        directories.push(parent.to_path_buf());
    }
    directories.extend(
        created_directories
            .iter()
            .filter_map(|directory| directory.parent().map(|parent| parent.to_path_buf())),
    );
    directories.sort();
    directories.dedup();

    tokio::task::spawn_blocking(move || -> io::Result<()> {
        for directory in directories {
            std::fs::File::open(directory)?.sync_all()?;
        }
        Ok(())
    })
    .await
    .map_err(io::Error::other)?
}

#[cfg(not(unix))]
async fn sync_parent_directories(
    _path: &FsPath,
    _created_directories: &[PathBuf],
) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub(crate) async fn secure_file_permissions(path: &FsPath) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await
}

#[cfg(not(unix))]
pub(crate) async fn secure_file_permissions(_path: &FsPath) -> io::Result<()> {
    Ok(())
}

/// Available disk space in bytes for an unprivileged caller on the volume
/// containing `path`.
#[cfg(unix)]
pub(crate) fn available_space(path: &FsPath) -> io::Result<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    fn widen<T>(value: T) -> u64
    where
        u64: TryFrom<T>,
    {
        u64::try_from(value).unwrap_or(0)
    }

    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL byte"))?;
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c_path` is NUL-terminated and `stats` is a valid writable `statvfs` struct.
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stats) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let frsize = widen(stats.f_frsize);
    let unit = if frsize > 0 {
        frsize
    } else {
        widen(stats.f_bsize)
    };
    Ok(widen(stats.f_bavail).saturating_mul(unit))
}

#[cfg(windows)]
pub(crate) fn available_space(path: &FsPath) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_DIRECTORY;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    fn query(target: &FsPath) -> io::Result<u64> {
        let wide: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_bytes: u64 = 0;
        // SAFETY: `wide` is NUL-terminated UTF-16 and `free_bytes` is a valid out pointer.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_bytes,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(free_bytes)
        }
    }

    match query(path) {
        Err(error) if error.raw_os_error() == Some(ERROR_DIRECTORY as i32) => {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                query(parent)
            } else {
                Err(error)
            }
        }
        other => other,
    }
}

#[cfg(unix)]
#[derive(PartialEq, Eq)]
struct FileIdentity {
    dev: u64,
    ino: u64,
}

#[cfg(windows)]
#[derive(PartialEq, Eq)]
struct FileIdentity {
    volume: u32,
    index_high: u32,
    index_low: u32,
}

/// An open handle pinning a filesystem object's identity so the OS cannot
/// recycle its inode / file index while comparisons are in flight.
pub(crate) struct FileHandle {
    _file: std::fs::File,
    identity: FileIdentity,
}

impl FileHandle {
    pub(crate) fn from_path(path: &FsPath) -> io::Result<Self> {
        #[cfg(unix)]
        let file = std::fs::File::open(path)?;
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
            std::fs::OpenOptions::new()
                .access_mode(0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)?
        };
        Self::from_file(file)
    }

    pub(crate) fn from_file(file: std::fs::File) -> io::Result<Self> {
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            let metadata = file.metadata()?;
            FileIdentity {
                dev: metadata.dev(),
                ino: metadata.ino(),
            }
        };
        #[cfg(windows)]
        let identity = {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
            };
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: `file` is a valid open handle and `info` is a valid writable struct.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
                return Err(io::Error::last_os_error());
            }
            FileIdentity {
                volume: info.dwVolumeSerialNumber,
                index_high: info.nFileIndexHigh,
                index_low: info.nFileIndexLow,
            }
        };
        Ok(Self {
            _file: file,
            identity,
        })
    }
}

impl PartialEq for FileHandle {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

impl Eq for FileHandle {}

pub(crate) fn is_same_file(a: &FsPath, b: &FsPath) -> io::Result<bool> {
    Ok(FileHandle::from_path(a)? == FileHandle::from_path(b)?)
}

/// One entry yielded by [`WalkDir`]. Never follows symbolic links.
pub(crate) struct WalkEntry {
    path: PathBuf,
    file_type: std::fs::FileType,
    depth: usize,
}

impl WalkEntry {
    pub(crate) fn path(&self) -> &FsPath {
        &self.path
    }

    pub(crate) fn into_path(self) -> PathBuf {
        self.path
    }

    pub(crate) fn file_name(&self) -> &std::ffi::OsStr {
        self.path
            .file_name()
            .unwrap_or_else(|| self.path.as_os_str())
    }

    pub(crate) fn file_type(&self) -> std::fs::FileType {
        self.file_type
    }

    pub(crate) fn depth(&self) -> usize {
        self.depth
    }

    pub(crate) fn metadata(&self) -> io::Result<std::fs::Metadata> {
        if self.depth == 0 {
            std::fs::metadata(&self.path)
        } else {
            std::fs::symlink_metadata(&self.path)
        }
    }
}

/// Cap on simultaneously open `ReadDir` handles per walker. When a deep tree
/// reaches this limit, the shallowest open handle is drained into memory and
/// closed before opening the next directory.
const MAX_OPEN_DIRS: usize = 16;

enum DirFrame {
    Open(std::fs::ReadDir),
    Buffered(std::vec::IntoIter<io::Result<(PathBuf, std::fs::FileType)>>),
}

impl DirFrame {
    fn next_entry(&mut self) -> Option<io::Result<(PathBuf, std::fs::FileType)>> {
        match self {
            Self::Open(read_dir) => read_dir.next().map(|result| {
                let entry = result?;
                let file_type = entry.file_type()?;
                Ok((entry.path(), file_type))
            }),
            Self::Buffered(iter) => iter.next(),
        }
    }

    fn drain_to_buffered(&mut self) {
        if let Self::Open(read_dir) = self {
            let entries: Vec<_> = read_dir
                .map(|result| {
                    let entry = result?;
                    let file_type = entry.file_type()?;
                    Ok((entry.path(), file_type))
                })
                .collect();
            *self = Self::Buffered(entries.into_iter());
        }
    }
}

/// Non-symlink-following recursive directory walker with depth bounds,
/// directory-pruning entry filtering, and bounded open directory descriptors.
/// Like `walkdir::WalkDir`, follows a symlink on the root path itself while
/// never following symlinks on descendants.
pub(crate) struct WalkDir {
    root: PathBuf,
    min_depth: usize,
    max_depth: usize,
}

impl WalkDir {
    pub(crate) fn new(root: impl AsRef<FsPath>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            min_depth: 0,
            max_depth: usize::MAX,
        }
    }

    pub(crate) fn min_depth(mut self, depth: usize) -> Self {
        self.min_depth = depth;
        self
    }

    pub(crate) fn max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    pub(crate) fn filter_entry<P>(self, predicate: P) -> WalkDirIter<P>
    where
        P: FnMut(&WalkEntry) -> bool,
    {
        WalkDirIter {
            root: Some(self.root),
            min_depth: self.min_depth,
            max_depth: self.max_depth,
            pending_dir: None,
            stack: Vec::new(),
            predicate,
        }
    }
}

impl IntoIterator for WalkDir {
    type Item = io::Result<WalkEntry>;
    type IntoIter = WalkDirIter<fn(&WalkEntry) -> bool>;

    fn into_iter(self) -> Self::IntoIter {
        fn accept_all(_: &WalkEntry) -> bool {
            true
        }
        self.filter_entry(accept_all)
    }
}

pub(crate) struct WalkDirIter<P> {
    root: Option<PathBuf>,
    min_depth: usize,
    max_depth: usize,
    pending_dir: Option<(usize, PathBuf)>,
    stack: Vec<(usize, DirFrame)>,
    predicate: P,
}

impl<P> WalkDirIter<P> {
    fn open_and_push(&mut self, depth: usize, path: &FsPath) -> io::Result<()> {
        let open_count = self
            .stack
            .iter()
            .filter(|(_, frame)| matches!(frame, DirFrame::Open(_)))
            .count();
        if open_count >= MAX_OPEN_DIRS
            && let Some((_, oldest)) = self
                .stack
                .iter_mut()
                .find(|(_, frame)| matches!(frame, DirFrame::Open(_)))
        {
            oldest.drain_to_buffered();
        }
        let read_dir = std::fs::read_dir(path)?;
        self.stack.push((depth, DirFrame::Open(read_dir)));
        Ok(())
    }
}

impl<P> Iterator for WalkDirIter<P>
where
    P: FnMut(&WalkEntry) -> bool,
{
    type Item = io::Result<WalkEntry>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some((child_depth, dir_path)) = self.pending_dir.take()
            && let Err(error) = self.open_and_push(child_depth, &dir_path)
        {
            return Some(Err(error));
        }

        if let Some(root) = self.root.take() {
            // Follow a symlink on the root path itself (matching walkdir's
            // `follow_root_links(true)` default) so symlinked library roots scan.
            let metadata = match std::fs::metadata(&root) {
                Ok(metadata) => metadata,
                Err(error) => return Some(Err(error)),
            };
            let entry = WalkEntry {
                path: root,
                file_type: metadata.file_type(),
                depth: 0,
            };
            if !(self.predicate)(&entry) {
                return None;
            }
            let descend = entry.file_type.is_dir() && self.max_depth > 0;
            if self.min_depth == 0 {
                if descend {
                    self.pending_dir = Some((1, entry.path.clone()));
                }
                return Some(Ok(entry));
            }
            if descend && let Err(error) = self.open_and_push(1, &entry.path) {
                return Some(Err(error));
            }
        }

        while let Some((depth, frame)) = self.stack.last_mut() {
            let depth = *depth;
            let Some(next_entry) = frame.next_entry() else {
                self.stack.pop();
                continue;
            };
            let (path, file_type) = match next_entry {
                Ok(pair) => pair,
                Err(error) => return Some(Err(error)),
            };
            let entry = WalkEntry {
                path,
                file_type,
                depth,
            };
            if !(self.predicate)(&entry) {
                continue;
            }
            let descend =
                entry.file_type.is_dir() && !entry.file_type.is_symlink() && depth < self.max_depth;
            if depth >= self.min_depth {
                if descend {
                    self.pending_dir = Some((depth + 1, entry.path.clone()));
                }
                return Some(Ok(entry));
            }
            if descend && let Err(error) = self.open_and_push(depth + 1, &entry.path) {
                return Some(Err(error));
            }
        }
        None
    }
}

use rusqlite::{OptionalExtension, params};

pub(crate) fn progress_from_row(
    row: &rusqlite::Row<'_>,
    book_id: String,
) -> rusqlite::Result<Progress> {
    Ok(Progress {
        book_id,
        track_id: row.get("track_id")?,
        position_seconds: row.get("position_seconds")?,
        book_position_seconds: row.get("book_position_seconds")?,
        duration_seconds: row.get("duration_seconds")?,
        updated_at: row.get("updated_at")?,
        finished_override: row
            .get::<_, Option<i64>>("finished_override")?
            .map(|value| value != 0),
        recording: row
            .get::<_, Option<String>>("recording")?
            .map(|value| {
                serde_json::from_str(&value).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })
            })
            .transpose()?,
    })
}

fn upsert_progress(
    connection: &rusqlite::Connection,
    user_id: &str,
    book_id: &str,
    progress: &Progress,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO progress (
             user_id, book_id, track_id, position_seconds,
             book_position_seconds, duration_seconds, updated_at, finished_override, recording
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (user_id, book_id) DO UPDATE SET
             track_id              = excluded.track_id,
             position_seconds      = excluded.position_seconds,
             book_position_seconds = excluded.book_position_seconds,
             duration_seconds      = excluded.duration_seconds,
             updated_at            = excluded.updated_at,
             finished_override     = excluded.finished_override,
             recording             = excluded.recording",
        params![
            user_id,
            book_id,
            progress.track_id,
            progress.position_seconds,
            progress.book_position_seconds,
            progress.duration_seconds,
            progress.updated_at,
            progress.finished_override.map(i64::from),
            progress
                .recording
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?,
        ],
    )?;
    Ok(())
}

#[derive(Debug)]
pub(crate) struct ProgressStore {
    db: Database,
}

impl ProgressStore {
    pub(crate) fn new(db: Database) -> Self {
        Self { db }
    }

    pub(crate) async fn get(
        &self,
        user_id: &str,
        book_id: &str,
    ) -> Result<Option<Progress>, ApiError> {
        let (user_id, book_id) = (user_id.to_string(), book_id.to_string());
        self.db
            .call(move |connection| {
                connection
                    .query_row(
                        "SELECT * FROM progress WHERE user_id = ?1 AND book_id = ?2",
                        params![user_id, book_id],
                        |row| progress_from_row(row, book_id.clone()),
                    )
                    .optional()
            })
            .await
    }

    pub(crate) async fn list_for_user(
        &self,
        user_id: &str,
    ) -> Result<HashMap<String, Progress>, ApiError> {
        let user_id = user_id.to_string();
        self.db
            .call(move |connection| {
                let mut statement =
                    connection.prepare("SELECT * FROM progress WHERE user_id = ?1")?;
                let rows = statement.query_map(params![user_id], |row| {
                    let book_id: String = row.get("book_id")?;
                    Ok((book_id.clone(), progress_from_row(row, book_id)?))
                })?;
                rows.collect()
            })
            .await
    }

    pub(crate) async fn list_for_users(
        &self,
        user_ids: &HashSet<String>,
    ) -> Result<HashMap<String, Progress>, ApiError> {
        if user_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let user_ids: Vec<String> = user_ids.iter().cloned().collect();
        self.db
            .call(move |connection| {
                let mut found = HashMap::new();
                let mut statement =
                    connection.prepare("SELECT * FROM progress WHERE user_id = ?1")?;
                for user_id in user_ids {
                    let rows = statement.query_map(params![user_id], |row| {
                        let book_id: String = row.get("book_id")?;
                        Ok((book_id.clone(), progress_from_row(row, book_id)?))
                    })?;
                    for row in rows {
                        let (book_id, progress) = row?;
                        found.insert(progress_key(&user_id, &book_id), progress);
                    }
                }
                Ok(found)
            })
            .await
    }

    pub(crate) async fn book_ids_active_within(
        &self,
        window_ms: u64,
    ) -> Result<HashSet<String>, ApiError> {
        self.active_ids_within("SELECT book_id, updated_at FROM progress", window_ms)
            .await
    }

    pub(crate) async fn listener_ids_active_within(
        &self,
        window_ms: u64,
    ) -> Result<HashSet<String>, ApiError> {
        self.active_ids_within("SELECT user_id, updated_at FROM progress", window_ms)
            .await
    }

    async fn active_ids_within(
        &self,
        query: &'static str,
        window_ms: u64,
    ) -> Result<HashSet<String>, ApiError> {
        let now_ms = unix_now_millis();
        self.db
            .call(move |connection| {
                let mut statement = connection.prepare(query)?;
                let rows = statement.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                let mut active = HashSet::new();
                for row in rows {
                    let (value, updated_at) = row?;
                    if now_ms.saturating_sub(progress_timestamp_millis(&updated_at)) <= window_ms {
                        active.insert(value);
                    }
                }
                Ok(active)
            })
            .await
    }

    pub(crate) async fn update_book<F>(
        &self,
        user_id: &str,
        book_id: &str,
        decide: F,
    ) -> Result<(Progress, Option<Progress>), ApiError>
    where
        F: FnOnce(Option<&Progress>) -> ProgressDecision + Send + 'static,
    {
        let listener = user_id.to_string();
        let (user_id, book_id) = (user_id.to_string(), book_id.to_string());
        self.db
            .transaction_for_listener(&listener, move |transaction| {
                let previous = transaction
                    .query_row(
                        "SELECT * FROM progress WHERE user_id = ?1 AND book_id = ?2",
                        params![user_id, book_id],
                        |row| progress_from_row(row, book_id.clone()),
                    )
                    .optional()?;
                match decide(previous.as_ref()) {
                    ProgressDecision::Keep => {
                        let kept = previous.clone().ok_or_else(|| {
                            rusqlite::Error::InvalidParameterName(
                                "progress was kept without a stored position".to_string(),
                            )
                        })?;
                        Ok((kept, previous))
                    }
                    ProgressDecision::Store {
                        saved,
                        backup_previous,
                    } => {
                        if previous.as_ref().is_some_and(|row| progress_timestamp_millis(&row.updated_at) == u64::MAX) {
                            return Err(rusqlite::Error::InvalidParameterName(
                                "Stored playback revision exceeds the supported clock range".into()
                            ));
                        }
                        if backup_previous
                            && let Some(previous) = &previous
                        {
                            transaction.execute(
                                "INSERT INTO progress_backups (user_id, book_id, backed_up_at, payload)
                                 VALUES (?1, ?2, ?3, ?4)",
                                params![
                                    user_id,
                                    book_id,
                                    now_unix_string(),
                                    serde_json::to_string(previous).unwrap_or_default(),
                                ],
                            )?;
                            transaction.execute(
                                "DELETE FROM progress_backups
                                 WHERE user_id = ?1 AND book_id = ?2 AND rowid NOT IN (
                                     SELECT rowid FROM progress_backups
                                     WHERE user_id = ?1 AND book_id = ?2
                                     ORDER BY rowid DESC LIMIT ?3
                                 )",
                                params![user_id, book_id, PROGRESS_BACKUPS_PER_BOOK as i64],
                            )?;
                        }
                        upsert_progress(transaction, &user_id, &book_id, &saved)?;
                        Ok((saved, previous))
                    }
                }
            })
            .await
    }

    #[cfg(test)]
    pub(crate) async fn set(
        &self,
        user_id: &str,
        book_id: &str,
        progress: Progress,
    ) -> Result<(), ApiError> {
        let listener = user_id.to_string();
        let (user_id, book_id) = (user_id.to_string(), book_id.to_string());
        self.db
            .call_for_listener(&listener, move |connection| {
                upsert_progress(connection, &user_id, &book_id, &progress)
            })
            .await
    }

    pub(crate) async fn remove_user(&self, user_id: &str) -> Result<(), ApiError> {
        let listener = user_id.to_string();
        let user_id = user_id.to_string();
        self.db
            .transaction_for_listener(&listener, move |transaction| {
                transaction.execute("DELETE FROM progress WHERE user_id = ?1", params![user_id])?;
                transaction.execute(
                    "DELETE FROM progress_backups WHERE user_id = ?1",
                    params![user_id],
                )?;
                Ok(())
            })
            .await
    }
}

fn volume_setting_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BookVolumeSetting> {
    Ok(BookVolumeSetting {
        manual_gain: (row.get::<_, i64>(1)? != 0)
            .then(|| row.get(0).map(clamp_book_volume_gain))
            .transpose()?,
        auto_volume: row.get::<_, i64>(2)? != 0,
    })
}

#[derive(Debug)]
pub(crate) struct BookSettingsStore {
    db: Database,
}

impl BookSettingsStore {
    pub(crate) fn new(db: Database) -> Self {
        Self { db }
    }

    pub(crate) async fn get(
        &self,
        user_id: &str,
        book_id: &str,
    ) -> Result<BookVolumeSetting, ApiError> {
        let (user_id, book_id) = (user_id.to_string(), book_id.to_string());
        Ok(self
            .db
            .call(move |connection| {
                connection
                    .query_row(
                        "SELECT volume_gain, manual, auto_volume FROM book_settings
                         WHERE user_id = ?1 AND book_id = ?2",
                        params![user_id, book_id],
                        volume_setting_from_row,
                    )
                    .optional()
            })
            .await?
            .unwrap_or_default())
    }

    pub(crate) async fn list_for_user(
        &self,
        user_id: &str,
    ) -> Result<HashMap<String, BookVolumeSetting>, ApiError> {
        let user_id = user_id.to_string();
        self.db
            .call(move |connection| {
                let mut statement = connection.prepare(
                    "SELECT volume_gain, manual, auto_volume, book_id FROM book_settings
                     WHERE user_id = ?1",
                )?;
                let rows = statement.query_map(params![user_id], |row| {
                    Ok((row.get(3)?, volume_setting_from_row(row)?))
                })?;
                rows.collect()
            })
            .await
    }

    pub(crate) async fn set_gain(
        &self,
        user_id: &str,
        book_id: &str,
        gain: f64,
    ) -> Result<(), ApiError> {
        let listener = user_id.to_string();
        let (user_id, book_id) = (user_id.to_string(), book_id.to_string());
        self.db
            .call_for_listener(&listener, move |connection| {
                connection.execute(
                    "INSERT INTO book_settings (user_id, book_id, volume_gain, manual)
                     VALUES (?1, ?2, ?3, 1)
                     ON CONFLICT (user_id, book_id) DO UPDATE SET
                         volume_gain = excluded.volume_gain,
                         manual = 1",
                    params![user_id, book_id, gain],
                )?;
                Ok(())
            })
            .await
    }

    pub(crate) async fn set_auto_volume(
        &self,
        user_id: &str,
        book_id: &str,
        enabled: bool,
    ) -> Result<(), ApiError> {
        let listener = user_id.to_string();
        let (user_id, book_id) = (user_id.to_string(), book_id.to_string());
        self.db
            .call_for_listener(&listener, move |connection| {
                if enabled {
                    connection.execute(
                        "DELETE FROM book_settings WHERE user_id = ?1 AND book_id = ?2",
                        params![user_id, book_id],
                    )?;
                } else {
                    connection.execute(
                        "INSERT INTO book_settings (user_id, book_id, volume_gain, manual, auto_volume)
                         VALUES (?1, ?2, ?3, 0, 0)
                         ON CONFLICT (user_id, book_id) DO UPDATE SET auto_volume = 0",
                        params![user_id, book_id, BOOK_VOLUME_GAIN_DEFAULT],
                    )?;
                }
                Ok(())
            })
            .await
    }

    pub(crate) async fn remove_user(&self, user_id: &str) -> Result<(), ApiError> {
        let listener = user_id.to_string();
        let user_id = user_id.to_string();
        self.db
            .call_for_listener(&listener, move |connection| {
                connection.execute(
                    "DELETE FROM book_settings WHERE user_id = ?1",
                    params![user_id],
                )?;
                Ok(())
            })
            .await
    }
}

#[derive(Debug)]
pub(crate) struct CachedStore<T> {
    db: Database,
    persist: StoreShape,
    value: Arc<RwLock<T>>,
    stamp: Arc<StoreStamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreShape {
    Users,
    Sessions,
    Activity,
    Document(&'static str),
}

impl<T: Serialize + Clone + Send + Sync + 'static> CachedStore<T> {
    pub(crate) fn new(db: Database, persist: StoreShape, value: T) -> Self {
        Self {
            db,
            persist,
            value: Arc::new(RwLock::new(value)),
            stamp: Arc::default(),
        }
    }

    pub(crate) async fn read(&self) -> tokio::sync::RwLockReadGuard<'_, T> {
        self.value.read().await
    }

    /// Changes whenever a mutation or restore publishes a new value.
    pub(crate) fn stamp(&self) -> u64 {
        self.stamp.get()
    }

    pub(crate) async fn adopt_restored(&self, restored: T) {
        let mut value = self.value.write().await;
        *value = restored;
        self.stamp.touch();
    }

    pub(crate) async fn mutate<R, F>(&self, change: F) -> Result<R, ApiError>
    where
        F: FnOnce(&mut T) -> Result<R, ApiError>,
    {
        let state_guard = self.db.state_read_guard().await;
        self.mutate_while_guarded(state_guard, change, |_| {}).await
    }

    async fn mutate_while_guarded<R>(
        &self,
        state_guard: tokio::sync::OwnedRwLockReadGuard<()>,
        change: impl FnOnce(&mut T) -> Result<R, ApiError>,
        after_commit: impl FnOnce(&T) + Send + 'static,
    ) -> Result<R, ApiError> {
        let mut value = self.value.clone().write_owned().await;
        let mut draft = value.clone();
        let outcome = change(&mut draft)?;
        let payload = serde_json::to_string(&draft)?;
        let shape = self.persist;
        let stamp = self.stamp.clone();
        // Once submitted, the worker owns both guards through commit and cache
        // publication, even if a request timeout drops the waiting future.
        self.db
            .call_while_guarded(move |connection| {
                let _state_guard = state_guard;
                let transaction = connection.transaction()?;
                match shape {
                    StoreShape::Document(name) => write_document(&transaction, name, &payload)?,
                    StoreShape::Users => {
                        write_users_rows(&transaction, &payload)?;
                    }
                    StoreShape::Sessions => {
                        write_sessions_rows(&transaction, &payload)?;
                    }
                    StoreShape::Activity => {
                        write_activity_rows(&transaction, &payload)?;
                    }
                }
                transaction.commit()?;
                *value = draft;
                stamp.touch();
                after_commit(&value);
                Ok(())
            })
            .await?;
        Ok(outcome)
    }
}

pub(crate) const METADATA_OVERRIDES_DOCUMENT: &str = "metadata-overrides";
pub(crate) const LIBATION_REQUESTS_DOCUMENT: &str = "libation-requests";
pub(crate) const LIBATION_REFRESHES_DOCUMENT: &str = "libation-refreshes";
pub(crate) const LIBATION_ACCOUNTS_DOCUMENT: &str = "libation-accounts";
pub(crate) const READING_HISTORY_DOCUMENT: &str = "reading-history";
pub(crate) const WORKS_DOCUMENT: &str = "works";
pub(crate) const USERS_PERMISSIONS_VERSION_DOCUMENT: &str = "users-permissions-version";
pub(crate) const USERS_AVATARS_DOCUMENT: &str = "users-avatars";

pub(crate) fn write_users_rows(
    transaction: &rusqlite::Transaction<'_>,
    payload: &str,
) -> rusqlite::Result<usize> {
    let store: UsersStore = serde_json::from_str(payload)
        .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))?;
    transaction.execute("DELETE FROM book_access", [])?;
    transaction.execute("DELETE FROM users", [])?;
    db::write_document(
        transaction,
        USERS_PERMISSIONS_VERSION_DOCUMENT,
        &store.permissions_version.to_string(),
    )?;
    let avatars: HashMap<&str, &str> = store
        .users
        .iter()
        .filter_map(|user| Some((user.id.as_str(), user.avatar.as_deref()?)))
        .collect();
    db::write_document(
        transaction,
        USERS_AVATARS_DOCUMENT,
        &serde_json::to_string(&avatars).unwrap_or_default(),
    )?;
    for user in &store.users {
        transaction.execute(
            "INSERT INTO users (
                 id, username, password_hash, is_admin, is_owner,
                 can_approve_libation_requests, libation_access, share_progress,
                 announce_finishes, notify_finishes, created_at, restricted
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                user.id,
                user.username,
                user.password_hash,
                user.is_admin,
                user.is_owner,
                user.can_approve_libation_requests,
                serde_json::to_string(&user.libation_access)
                    .unwrap_or_default()
                    .trim_matches('"'),
                user.share_progress,
                user.announce_finishes,
                user.notify_finishes,
                user.created_at,
                user.allowed_book_ids.is_some(),
            ],
        )?;
        for book_id in user.allowed_book_ids.iter().flatten() {
            transaction.execute(
                "INSERT OR IGNORE INTO book_access (user_id, book_id) VALUES (?1, ?2)",
                params![user.id, book_id],
            )?;
        }
    }
    Ok(store.users.len())
}

pub(crate) fn write_sessions_rows(
    transaction: &rusqlite::Transaction<'_>,
    payload: &str,
) -> rusqlite::Result<usize> {
    let sessions: HashMap<String, Session> = serde_json::from_str(payload)
        .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))?;
    transaction.execute("DELETE FROM sessions", [])?;
    for (session_id, session) in &sessions {
        let media_key = if session.media_token_hash.is_empty() {
            session_id
        } else {
            &session.media_token_hash
        };
        transaction.execute(
            "INSERT INTO sessions (token, user_id, created_at, media_token)
             VALUES (?1, ?2, ?3, ?4)",
            params![session_id, session.user_id, session.created_at, media_key],
        )?;
    }
    Ok(sessions.len())
}

pub(crate) fn write_activity_rows(
    transaction: &rusqlite::Transaction<'_>,
    payload: &str,
) -> rusqlite::Result<usize> {
    let store: ActivityStore = serde_json::from_str(payload)
        .map_err(|error| rusqlite::Error::InvalidParameterName(error.to_string()))?;
    transaction.execute("DELETE FROM activity", [])?;
    let mut written = 0;
    for (user_id, days) in &store.by_user {
        for (day, seconds) in days {
            transaction.execute(
                "INSERT INTO activity (user_id, day, seconds) VALUES (?1, ?2, ?3)",
                params![user_id, day, seconds],
            )?;
            written += 1;
        }
    }
    Ok(written)
}

pub(crate) type UserStore = CachedStore<UsersStore>;
#[derive(Debug)]
pub(crate) struct SessionStore {
    inner: CachedStore<HashMap<String, Session>>,
    by_media_token: Arc<RwLock<HashMap<String, String>>>,
}

fn media_token_index(sessions: &HashMap<String, Session>) -> HashMap<String, String> {
    sessions
        .iter()
        .filter(|(_, session)| !session.media_token_hash.is_empty())
        .map(|(session_id, session)| (session.media_token_hash.clone(), session_id.clone()))
        .collect()
}

impl SessionStore {
    pub(crate) fn new(
        db: Database,
        persist: StoreShape,
        sessions: HashMap<String, Session>,
    ) -> Self {
        let by_media_token = Arc::new(RwLock::new(media_token_index(&sessions)));
        Self {
            inner: CachedStore::new(db, persist, sessions),
            by_media_token,
        }
    }

    pub(crate) async fn read(&self) -> tokio::sync::RwLockReadGuard<'_, HashMap<String, Session>> {
        self.inner.read().await
    }

    pub(crate) async fn mutate<R, F>(&self, change: F) -> Result<R, ApiError>
    where
        F: FnOnce(&mut HashMap<String, Session>) -> Result<R, ApiError>,
    {
        let state_guard = self.inner.db.state_read_guard().await;
        let mut index = self.by_media_token.clone().write_owned().await;
        self.inner
            .mutate_while_guarded(state_guard, change, move |sessions| {
                *index = media_token_index(sessions);
            })
            .await
    }

    pub(crate) async fn session_for_media_token(&self, media_token: &str) -> Option<String> {
        let index = self.by_media_token.read().await;
        index.get(&media_token_lookup_key(media_token)).cloned()
    }

    pub(crate) async fn adopt_restored(&self, restored: HashMap<String, Session>) {
        let mut index = self.by_media_token.write().await;
        let mut sessions = self.inner.value.write().await;
        *index = media_token_index(&restored);
        *sessions = restored;
    }
}
pub(crate) type ActivityLog = CachedStore<ActivityStore>;

impl ActivityLog {
    pub(crate) async fn add_seconds(
        &self,
        user_id: &str,
        day: &str,
        delta_seconds: f64,
    ) -> Result<f64, ApiError> {
        let state_guard = self.db.state_read_guard().await;
        let mut value = self.value.clone().write_owned().await;
        let total = value
            .by_user
            .get(user_id)
            .and_then(|days| days.get(day))
            .copied()
            .unwrap_or(0.0)
            + delta_seconds;
        let (row_user_id, row_day) = (user_id.to_string(), day.to_string());
        self.db
            .call_while_guarded(move |connection| {
                let _state_guard = state_guard;
                let written = connection.execute(
                    "INSERT INTO activity (user_id, day, seconds)
                     SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM users WHERE id = ?1)
                     ON CONFLICT (user_id, day) DO UPDATE SET seconds = excluded.seconds",
                    params![row_user_id, row_day, total],
                )?;
                if written == 0 {
                    return Ok(0.0);
                }
                value
                    .by_user
                    .entry(row_user_id)
                    .or_default()
                    .insert(row_day, total);
                Ok(total)
            })
            .await
    }
}
pub(crate) type MetadataOverrides = CachedStore<MetadataOverrideStore>;
pub(crate) type LibationRequests = CachedStore<LibationRequestStore>;
pub(crate) type LibationRefreshes = CachedStore<LibationRefreshStore>;
pub(crate) type LibationAccounts = CachedStore<ManagedLibationAccountStore>;
pub(crate) type ReadingHistoryStore = CachedStore<ReadingHistory>;
pub(crate) type WorksStore = CachedStore<WorkStore>;

pub(crate) fn read_document_store<T: serde::de::DeserializeOwned + Default>(
    connection: &rusqlite::Connection,
    name: &str,
) -> anyhow::Result<T> {
    match db::read_document(connection, name)? {
        Some(payload) => Ok(serde_json::from_str(&payload)?),
        None => Ok(T::default()),
    }
}

pub(crate) fn read_users_rows(connection: &rusqlite::Connection) -> anyhow::Result<UsersStore> {
    let mut grants: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut statement = connection.prepare("SELECT user_id, book_id FROM book_access")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (user_id, book_id) = row?;
            grants.entry(user_id).or_default().push(book_id);
        }
    }

    let mut avatars: HashMap<String, String> =
        db::read_document(connection, USERS_AVATARS_DOCUMENT)?
            .and_then(|payload| serde_json::from_str(&payload).ok())
            .unwrap_or_default();
    let mut statement = connection.prepare("SELECT * FROM users")?;
    let rows = statement.query_map([], |row| {
        let id: String = row.get("id")?;
        let restricted: bool = row.get("restricted")?;
        let libation_access: String = row.get("libation_access")?;
        let avatar = avatars.remove(&id);
        Ok(User {
            allowed_book_ids: restricted.then(|| grants.get(&id).cloned().unwrap_or_default()),
            id,
            username: row.get("username")?,
            password_hash: row.get("password_hash")?,
            is_admin: row.get("is_admin")?,
            is_owner: row.get("is_owner")?,
            can_approve_libation_requests: row.get("can_approve_libation_requests")?,
            libation_access: serde_json::from_str(&format!("\"{libation_access}\""))
                .unwrap_or_default(),
            share_progress: row.get("share_progress")?,
            announce_finishes: row.get("announce_finishes")?,
            notify_finishes: row.get("notify_finishes")?,
            avatar,
            created_at: row.get("created_at")?,
        })
    })?;
    let mut users = Vec::new();
    for row in rows {
        users.push(row?);
    }
    users.sort_by(|left, right| left.created_at.cmp(&right.created_at));
    let permissions_version =
        match db::read_document(connection, USERS_PERMISSIONS_VERSION_DOCUMENT)? {
            None => 0,
            Some(payload) => payload.parse().map_err(|_| {
                anyhow::anyhow!("The stored account permissions version {payload:?} is unreadable")
            })?,
        };
    Ok(UsersStore {
        users,
        permissions_version,
    })
}

pub(crate) fn read_sessions_rows(
    connection: &rusqlite::Connection,
) -> anyhow::Result<HashMap<String, Session>> {
    let mut statement =
        connection.prepare("SELECT token, user_id, created_at, media_token FROM sessions")?;
    let rows = statement.query_map([], |row| {
        let session_id: String = row.get(0)?;
        let media_key: String = row.get(3)?;
        Ok((
            session_id.clone(),
            Session {
                user_id: row.get(1)?,
                created_at: row.get(2)?,
                media_token_hash: if media_key == session_id {
                    String::new()
                } else {
                    media_key
                },
            },
        ))
    })?;
    let mut sessions = HashMap::new();
    for row in rows {
        let (token, session) = row?;
        sessions.insert(token, session);
    }
    Ok(sessions)
}

pub(crate) fn read_activity_rows(
    connection: &rusqlite::Connection,
) -> anyhow::Result<ActivityStore> {
    let mut statement = connection.prepare("SELECT user_id, day, seconds FROM activity")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, f64>(2)?,
        ))
    })?;
    let mut store = ActivityStore::default();
    for row in rows {
        let (user_id, day, seconds) = row?;
        store
            .by_user
            .entry(user_id)
            .or_default()
            .insert(day, seconds);
    }
    Ok(store)
}

#[cfg_attr(test, derive(Default))]
pub(crate) struct CachedSnapshot {
    pub(crate) users: UsersStore,
    pub(crate) sessions: HashMap<String, Session>,
    pub(crate) activity: ActivityStore,
    pub(crate) metadata_overrides: MetadataOverrideStore,
    pub(crate) libation_requests: LibationRequestStore,
    pub(crate) libation_refreshes: LibationRefreshStore,
    pub(crate) libation_accounts: ManagedLibationAccountStore,
    pub(crate) reading_history: ReadingHistory,
    pub(crate) works: WorkStore,
    pub(crate) agent_tokens: AgentTokenStore,
}

pub(crate) fn read_cached_snapshot(
    connection: &rusqlite::Connection,
) -> anyhow::Result<CachedSnapshot> {
    Ok(CachedSnapshot {
        users: read_users_rows(connection)?,
        sessions: read_sessions_rows(connection)?,
        activity: read_activity_rows(connection)?,
        metadata_overrides: read_document_store(connection, METADATA_OVERRIDES_DOCUMENT)?,
        libation_requests: read_document_store(connection, LIBATION_REQUESTS_DOCUMENT)?,
        libation_refreshes: read_document_store(connection, LIBATION_REFRESHES_DOCUMENT)?,
        libation_accounts: read_document_store(connection, LIBATION_ACCOUNTS_DOCUMENT)?,
        reading_history: read_document_store(connection, READING_HISTORY_DOCUMENT)?,
        works: read_document_store(connection, WORKS_DOCUMENT)?,
        agent_tokens: read_document_store(connection, AGENT_TOKENS_DOCUMENT)?,
    })
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[tokio::test]
    async fn cancelled_waiter_cannot_separate_a_cache_update_from_its_commit() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("scratch.db")).unwrap();
        let key = "counter-fixture";
        let store = CachedStore::new(db.clone(), StoreShape::Document(key), 0_u64);
        store
            .mutate(|draft| {
                *draft = 0;
                Ok(())
            })
            .await
            .unwrap();

        // Hold the connection so the new draft must suspend on its blocking task.
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let held = db.clone();
        let holder = tokio::spawn(async move {
            held.call(move |_| {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            })
            .await
            .unwrap()
        });
        entered_rx.await.unwrap();
        let drafted = std::cell::Cell::new(false);
        let mut update = Box::pin(store.mutate(|draft| {
            *draft = 1;
            drafted.set(true);
            Ok(())
        }));
        let waker = std::task::Waker::noop();
        assert!(
            std::future::Future::poll(update.as_mut(), &mut std::task::Context::from_waker(waker))
                .is_pending()
        );
        assert!(drafted.get());
        drop(update);
        release_tx.send(()).unwrap();
        holder.await.unwrap();

        assert_eq!(*store.read().await, 1);
        let persisted = db
            .call(move |connection| db::read_document(connection, key))
            .await
            .unwrap();
        assert_eq!(persisted.as_deref(), Some("1"));
    }
}

#[cfg(test)]
mod fs_identity_tests {
    use super::*;

    #[test]
    fn available_space_reports_free_bytes_and_errors_on_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.txt");
        std::fs::write(&file, b"ok").unwrap();
        assert!(available_space(dir.path()).unwrap() > 0);
        assert!(available_space(&file).unwrap() > 0);
        assert!(available_space(&dir.path().join("does-not-exist")).is_err());
    }

    #[test]
    fn file_handle_distinguishes_same_hardlink_replaced_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        let second = dir.path().join("second.txt");
        let link = dir.path().join("link.txt");
        std::fs::write(&first, b"a").unwrap();
        std::fs::write(&second, b"b").unwrap();
        std::fs::hard_link(&first, &link).unwrap();

        assert!(is_same_file(&first, &first).unwrap());
        assert!(is_same_file(&first, &link).unwrap());
        assert!(!is_same_file(&first, &second).unwrap());
        assert!(is_same_file(dir.path(), dir.path()).unwrap());

        let pinned = FileHandle::from_path(&first).unwrap();
        let opened = FileHandle::from_file(std::fs::File::open(&link).unwrap()).unwrap();
        assert!(pinned == opened);

        // Replacing the path with a new file must not match the pinned handle.
        std::fs::remove_file(&first).unwrap();
        std::fs::write(&first, b"replacement").unwrap();
        let replaced = FileHandle::from_path(&first).unwrap();
        assert!(pinned != replaced);
    }

    #[test]
    fn walk_dir_respects_depths_prunes_directories_and_never_follows_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let keep = dir.path().join("keep");
        let skip = dir.path().join("skip");
        let deep = keep.join("nested");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(&skip).unwrap();
        std::fs::write(keep.join("a.txt"), b"a").unwrap();
        std::fs::write(deep.join("b.txt"), b"b").unwrap();
        std::fs::write(skip.join("hidden.txt"), b"x").unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&keep, dir.path().join("loop_link")).unwrap();

        let filtered: Vec<PathBuf> = WalkDir::new(dir.path())
            .min_depth(1)
            .filter_entry(|entry| entry.file_name() != "skip")
            .map(|entry| entry.unwrap().into_path())
            .collect();
        assert!(filtered.contains(&keep.join("a.txt")));
        assert!(filtered.contains(&deep.join("b.txt")));
        assert!(!filtered.contains(&skip.join("hidden.txt")));
        #[cfg(unix)]
        {
            assert!(filtered.contains(&dir.path().join("loop_link")));
            assert!(!filtered.contains(&dir.path().join("loop_link").join("a.txt")));
        }

        let shallow: Vec<PathBuf> = WalkDir::new(dir.path())
            .max_depth(1)
            .into_iter()
            .map(|entry| entry.unwrap().into_path())
            .collect();
        assert!(shallow.contains(&dir.path().to_path_buf()));
        assert!(shallow.contains(&keep));
        assert!(!shallow.contains(&keep.join("a.txt")));

        // A symlinked root directory is followed, while descendant symlinks stay unfollowed.
        #[cfg(unix)]
        {
            let root_link = dir.path().join("linked-root");
            std::os::unix::fs::symlink(&keep, &root_link).unwrap();
            std::os::unix::fs::symlink(&skip, keep.join("inner-link")).unwrap();
            let linked_walk: Vec<PathBuf> = WalkDir::new(&root_link)
                .into_iter()
                .map(|entry| entry.unwrap().into_path())
                .collect();
            assert!(linked_walk.contains(&root_link.join("a.txt")));
            assert!(linked_walk.contains(&root_link.join("nested").join("b.txt")));
            assert!(linked_walk.contains(&root_link.join("inner-link")));
            assert!(!linked_walk.contains(&root_link.join("inner-link").join("hidden.txt")));
        }

        // Deep trees beyond MAX_OPEN_DIRS drain older handles and complete cleanly.
        let mut deep_path = dir.path().join("deep-chain");
        for level in 0..(MAX_OPEN_DIRS + 12) {
            deep_path = deep_path.join(format!("d{level}"));
        }
        std::fs::create_dir_all(&deep_path).unwrap();
        let leaf = deep_path.join("leaf.txt");
        std::fs::write(&leaf, b"ok").unwrap();
        let deep_walk: Vec<PathBuf> = WalkDir::new(dir.path().join("deep-chain"))
            .into_iter()
            .map(|entry| entry.unwrap().into_path())
            .collect();
        assert!(deep_walk.contains(&leaf));
    }
}

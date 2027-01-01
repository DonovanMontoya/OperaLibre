//! Freeze the input bytes once. External tools accept paths and may reopen
//! them many times, including during chapter retries and cloud prefetch.
use super::SyncTrackInput;
use crate::*;
use operalibre_audio::storage::FileIdentity;
use std::io::Seek as _;
use tokio::sync::oneshot;

const JOB_PREFIX: &str = "operalibre-sync-";
const JOB_LOCK: &str = ".sync-job";
const JOB_SUFFIX_LEN: usize = 16;

pub(crate) fn sweep_input_copies(scratch: &FsPath) -> io::Result<()> {
    for entry in std::fs::read_dir(scratch)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(suffix) = name.to_str().and_then(|name| name.strip_prefix(JOB_PREFIX)) else {
            continue;
        };
        if suffix.len() != JOB_SUFFIX_LEN
            || !suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            || !entry.file_type()?.is_dir()
        {
            continue;
        }
        let marker = entry.path().join(JOB_LOCK);
        // Only our marked directories, and never a job still running in
        // another installation that shares the staging volume.
        let Ok((lease, _)) = ScanRoot::new(scratch).and_then(|root| root.open(&marker)) else {
            continue;
        };
        if lease.try_lock().is_ok() {
            drop(lease);
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

type Active = oneshot::Sender<()>;

async fn blocking<T: Send + 'static>(
    work: impl FnOnce(&Active) -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    // A pause, cancellation or timeout drops the receiver. The blocking
    // worker stops between chunks even if its join handle is already gone.
    let (active, guard) = oneshot::channel();
    let task = tokio::task::spawn_blocking(move || work(&active));
    let result = tokio::time::timeout(PREPARATION_LIMIT, task)
        .await
        .map_err(|_| anyhow::anyhow!("Checking sync inputs timed out."))??;
    drop(guard);
    result
}

pub(super) const PREPARATION_LIMIT: Duration = Duration::from_secs(60 * 60);
pub(super) const MAX_INPUT_BYTES: u64 = 128 * GIBIBYTE_BYTES;

#[cfg(not(windows))]
fn input_revision(_: &std::fs::File, meta: &std::fs::Metadata) -> io::Result<Option<u64>> {
    Ok(packet_audio::file_revision(meta))
}

#[cfg(windows)]
fn input_revision(file: &std::fs::File, _: &std::fs::Metadata) -> io::Result<Option<u64>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
    };
    // ChangeTime also advances when someone restores LastWriteTime. Query
    // the checked handle, including on the short pass before publication.
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: the borrowed file stays open, and the buffer matches FileBasicInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            std::ptr::from_mut(&mut info).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(info.ChangeTime as u64))
}

struct Source {
    path: PathBuf,
    identity: FileIdentity,
    length: u64,
    modified: std::time::SystemTime,
    revision: Option<u64>,
}

impl Source {
    fn inspect(root: &ScanRoot, path: &FsPath) -> anyhow::Result<Self> {
        let (file, meta) = root.open(path)?;
        Ok(Self {
            path: path.to_owned(),
            identity: FileIdentity::from_file(&file)?,
            length: meta.len(),
            modified: meta.modified()?,
            revision: input_revision(&file, &meta)?,
        })
    }

    fn open(&self, root: &ScanRoot) -> anyhow::Result<std::fs::File> {
        let (file, meta) = root.open(&self.path)?;
        anyhow::ensure!(
            self.identity == FileIdentity::from_file(&file)?
                && self.length == meta.len()
                && self.modified == meta.modified()?
                && self.revision == input_revision(&file, &meta)?,
            "A sync input changed. Rescan the book and try again."
        );
        Ok(file)
    }

    fn hash_into(
        &self,
        root: &ScanRoot,
        active: &Active,
        hash: &mut Sha256,
        buffer: &mut [u8],
        mut output: impl Write,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(!active.is_closed(), "Sync cancelled");
        let mut input = self.open(root)?;
        hash.update(format!(
            "{:?}:{}:{:?}",
            self.path, self.length, self.modified
        ));
        let mut remaining = self.length;
        while remaining != 0 {
            anyhow::ensure!(!active.is_closed(), "Sync cancelled");
            let count = remaining.min(buffer.len() as u64) as usize;
            input.read_exact(&mut buffer[..count])?;
            output.write_all(&buffer[..count])?;
            hash.update(&buffer[..count]);
            remaining -= count as u64;
        }
        self.open(root)?;
        Ok(())
    }
}

pub(super) struct PreparedInputs {
    pub(super) epub: alignment::EpubDocument,
    pub(super) tracks: Vec<SyncTrackInput>,
    pub(super) fingerprint: String,
    _lease: std::fs::File,
    pub(super) directory: tempfile::TempDir,
    sources: Arc<Vec<Source>>,
}

impl PreparedInputs {
    pub(super) async fn verify(&self, root: &FsPath) -> anyhow::Result<()> {
        let sources = self.sources.clone();
        let root = root.to_owned();
        let expected = self.fingerprint.clone();
        blocking(move |active| {
            // An in-place edit can preserve both the length and mtime.
            // Recheck content as well as identity before publishing.
            let root = ScanRoot::new(&root)?;
            let mut hash = Sha256::new();
            let mut buffer = vec![0; 256 * 1024];
            for source in sources.iter() {
                source.hash_into(&root, active, &mut hash, &mut buffer, io::sink())?;
            }
            anyhow::ensure!(
                hex_digest(hash.finalize()) == expected,
                "A sync input changed. Rescan the book and try again."
            );
            Ok(())
        })
        .await
    }

    // Recheck all entries after the last track has been hashed and the map
    // has been assembled and flushed, just before replacing the old map.
    pub(super) async fn check_revisions(&self, root: &FsPath) -> anyhow::Result<()> {
        let sources = self.sources.clone();
        let root = root.to_owned();
        blocking(move |active| {
            let root = ScanRoot::new(&root)?;
            for source in sources.iter() {
                anyhow::ensure!(!active.is_closed(), "Sync cancelled");
                source.open(&root)?;
            }
            Ok(())
        })
        .await
    }
}

pub(super) async fn prepare(
    root: &FsPath,
    scratch: &FsPath,
    reserve: u64,
    epub: &FsPath,
    tracks: &[SyncTrackInput],
) -> anyhow::Result<PreparedInputs> {
    let root_path = root.to_owned();
    let scratch = scratch.to_owned();
    let epub = epub.to_owned();
    let mut tracks = tracks.to_vec();
    blocking(move |active| {
        let root = ScanRoot::new(&root_path)?;
        let mut total = 0u64;
        let mut sources = Vec::with_capacity(tracks.len() + 1);
        for path in std::iter::once(&epub).chain(tracks.iter().map(|track| &track.path)) {
            anyhow::ensure!(!active.is_closed(), "Sync cancelled");
            let source = Source::inspect(&root, path)?;
            total = total
                .checked_add(source.length)
                .filter(|&bytes| bytes <= MAX_INPUT_BYTES)
                .ok_or_else(|| anyhow::anyhow!("Sync inputs exceed the 128 GiB limit."))?;
            sources.push(source);
        }

        // Only the current file needs a descriptor, even for a book with
        // thousands of tracks. The snapshots live until the job finishes.
        std::fs::create_dir_all(&scratch)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(JOB_PREFIX).rand_bytes(JOB_SUFFIX_LEN);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir_in(&scratch)?;
        let lease = std::fs::File::create_new(directory.path().join(JOB_LOCK))?;
        lease.try_lock()?;
        anyhow::ensure!(
            available_space(directory.path())?.saturating_sub(reserve) >= total,
            "Not enough free space for the sync input copies."
        );
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 256 * 1024];
        let mut file = tempfile::tempfile_in(directory.path())?;
        sources[0].hash_into(&root, active, &mut hash, &mut buffer, &mut file)?;
        file.rewind()?;
        let epub = alignment::parse_epub_archive(&mut alignment::open_zip_file(file)?)?;
        anyhow::ensure!(
            !epub.sections.is_empty(),
            "No readable text sections were found in the EPUB."
        );
        for (number, track) in tracks.iter_mut().enumerate() {
            let source = &sources[number + 1];
            let mut path = directory.path().join((number + 1).to_string());
            if let Some(extension) = source.path.extension().and_then(|s| s.to_str())
                && extension.len() <= 12
                && extension.bytes().all(|c| c.is_ascii_alphanumeric())
            {
                path.set_extension(extension);
            }
            source.hash_into(
                &root,
                active,
                &mut hash,
                &mut buffer,
                std::fs::File::create_new(&path)?,
            )?;
            track.path = path;
        }
        for source in &sources {
            anyhow::ensure!(!active.is_closed(), "Sync cancelled");
            source.open(&root)?;
        }
        Ok(PreparedInputs {
            _lease: lease,
            epub,
            tracks,
            fingerprint: hex_digest(hash.finalize()),
            directory,
            sources: Arc::new(sources),
        })
    })
    .await
}

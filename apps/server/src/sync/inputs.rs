//! Freeze the input bytes once. External tools accept paths and may reopen
//! them many times, including during chapter retries and cloud prefetch.
use super::SyncTrackInput;
use crate::*;
use operalibre_audio::storage::FileIdentity;
use std::io::Seek as _;

pub(super) const PREPARATION_LIMIT: Duration = Duration::from_secs(60 * 60);
pub(super) const MAX_INPUT_BYTES: u64 = 128 * GIBIBYTE_BYTES;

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
            revision: packet_audio::file_revision(&meta),
        })
    }

    fn open(&self, root: &ScanRoot) -> anyhow::Result<std::fs::File> {
        let (file, meta) = root.open(&self.path)?;
        anyhow::ensure!(
            self.identity == FileIdentity::from_file(&file)?
                && self.length == meta.len()
                && self.modified == meta.modified()?
                && self.revision == packet_audio::file_revision(&meta),
            "A sync input changed. Rescan the book and try again."
        );
        Ok(file)
    }
}

pub(super) struct PreparedInputs {
    pub(super) epub: alignment::EpubDocument,
    pub(super) tracks: Vec<SyncTrackInput>,
    pub(super) fingerprint: String,
    pub(super) directory: tempfile::TempDir,
    sources: Arc<Vec<Source>>,
}

impl PreparedInputs {
    pub(super) async fn verify(&self, root: &FsPath) -> anyhow::Result<()> {
        let sources = self.sources.clone();
        let root = root.to_owned();
        tokio::task::spawn_blocking(move || {
            let root = ScanRoot::new(&root)?;
            for source in sources.iter() {
                source.open(&root)?;
            }
            Ok(())
        })
        .await?
    }
}

pub(super) fn parse_epub(root: &FsPath, path: &FsPath) -> anyhow::Result<alignment::EpubDocument> {
    let (file, _) = ScanRoot::new(root)?.open(path)?;
    alignment::parse_epub_archive(&mut alignment::open_zip_file(file)?)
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
    // Dropping this future on pause, update or cancellation closes the
    // receiver. A blocking file copy then stops at its next chunk.
    let (active, guard) = tokio::sync::oneshot::channel::<()>();
    let work = tokio::task::spawn_blocking(move || {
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
        builder.prefix("operalibre-sync-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir_in(&scratch)?;
        anyhow::ensure!(
            available_space(directory.path())?.saturating_sub(reserve) >= total,
            "Not enough free space for the sync input copies."
        );
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 256 * 1024];
        let mut snapshot = |source: &Source, mut output: std::fs::File| -> anyhow::Result<_> {
            let mut input = source.open(&root)?;
            hash.update(format!(
                "{:?}:{}:{:?}",
                source.path, source.length, source.modified
            ));
            let mut remaining = source.length;
            while remaining != 0 {
                anyhow::ensure!(!active.is_closed(), "Sync cancelled");
                let count = remaining.min(buffer.len() as u64) as usize;
                input.read_exact(&mut buffer[..count])?;
                output.write_all(&buffer[..count])?;
                hash.update(&buffer[..count]);
                remaining -= count as u64;
            }
            source.open(&root)?;
            Ok(output)
        };
        let mut file = snapshot(&sources[0], tempfile::tempfile_in(directory.path())?)?;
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
            snapshot(source, std::fs::File::create_new(&path)?)?;
            track.path = path;
        }
        Ok::<_, anyhow::Error>(PreparedInputs {
            epub,
            tracks,
            fingerprint: hex_digest(hash.finalize()),
            directory,
            sources: Arc::new(sources),
        })
    });
    let prepared = tokio::time::timeout(PREPARATION_LIMIT, work)
        .await
        .map_err(|_| anyhow::anyhow!("Preparing sync inputs timed out."))???;
    drop(guard);
    prepared.verify(root).await?;
    Ok(prepared)
}

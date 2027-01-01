//! Whole-book ZIP downloads, written straight to the client.
//!
//! The entries are stored uncompressed, so the archive's length and every
//! offset in it follow from the names and sizes alone. The only thing that
//! needs the audio first is the CRC-32 in each entry's header. ZIP can also
//! carry it after the data, but some readers refuse a stored entry written
//! that way (`java.util.zip.ZipInputStream` does), so each file is read once
//! for its checksum and then again to send it. The result is byte for byte
//! what `zip::ZipWriter` writes for the same files.

use crate::*;
use anyhow::Context as _;
use axum::body::Bytes;
use flate2::Crc;
use operalibre_audio::storage::FileIdentity;
use std::io::Seek as _;
use tokio::sync::mpsc::{Sender, WeakSender};

const STORED: u16 = 0;
/// ZIP64, which every entry uses whatever its size.
const VERSION_NEEDED: u16 = 45;
const UTF8_NAME: u16 = 1 << 11;
/// 1 January 1980, the earliest date a ZIP can hold: it is the same for every
/// entry, so the archive depends only on the book.
const MODIFIED_DATE: u16 = 0x21;
const MADE_BY_SYSTEM: u16 = if cfg!(windows) { 0 } else { 3 };
const REGULAR_FILE_ATTRIBUTES: u32 = 0o100_644 << 16;
/// What a 32-bit field holds when the real value is in a ZIP64 record.
const IN_ZIP64: u32 = u32::MAX;

struct Entry {
    name: String,
    size: u64,
    offset: u64,
}

/// The layout of an archive of stored files.
pub(crate) struct StoredZip {
    entries: Vec<Entry>,
    directory_offset: u64,
}

impl StoredZip {
    /// Lay out files, given as names and sizes, in the order they will appear.
    pub(crate) fn new(files: impl IntoIterator<Item = (String, u64)>) -> anyhow::Result<Self> {
        let mut entries = Vec::new();
        let mut offset = 0_u64;
        for (name, size) in files {
            anyhow::ensure!(
                u16::try_from(name.len()).is_ok(),
                "A file name is too long to archive."
            );
            let next = offset
                .checked_add(50 + name.len() as u64)
                .and_then(|start| start.checked_add(size))
                .context("The book is too large to archive.")?;
            entries.push(Entry { name, size, offset });
            offset = next;
        }
        Ok(Self {
            entries,
            directory_offset: offset,
        })
    }

    /// The length of the whole archive.
    pub(crate) fn size(&self) -> u64 {
        // The checksums do not change the directory's length.
        self.directory_offset + self.directory(&vec![0; self.entries.len()]).len() as u64
    }

    /// What precedes an entry's data.
    fn local_header(&self, index: usize, crc: u32) -> Vec<u8> {
        let entry = &self.entries[index];
        let mut out = Vec::with_capacity(50 + entry.name.len());
        out.extend(b"PK\x03\x04");
        push_common_fields(&mut out, entry, crc, 20);
        out.extend(entry.name.as_bytes());
        push_zip64_sizes(&mut out, entry, 16);
        out
    }

    /// The central directory and end records, which follow the last entry.
    fn directory(&self, crcs: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        for (entry, crc) in self.entries.iter().zip(crcs) {
            let far = entry.offset >= u64::from(u32::MAX);
            let zip64_length = if far { 24 } else { 16 };
            out.extend(b"PK\x01\x02");
            out.extend(((MADE_BY_SYSTEM << 8) | VERSION_NEEDED).to_le_bytes());
            push_common_fields(&mut out, entry, *crc, zip64_length + 4);
            // Comment length, disk number and internal attributes.
            out.extend([0; 6]);
            out.extend(REGULAR_FILE_ATTRIBUTES.to_le_bytes());
            out.extend(clamp_to_u32(entry.offset).to_le_bytes());
            out.extend(entry.name.as_bytes());
            push_zip64_sizes(&mut out, entry, zip64_length);
            if far {
                out.extend(entry.offset.to_le_bytes());
            }
        }

        let count = self.entries.len() as u64;
        let size = out.len() as u64;
        let zip64 =
            count > u64::from(u16::MAX) || size.max(self.directory_offset) > u64::from(u32::MAX);
        if zip64 {
            out.extend(b"PK\x06\x06");
            out.extend(44_u64.to_le_bytes());
            out.extend(VERSION_NEEDED.to_le_bytes());
            out.extend(VERSION_NEEDED.to_le_bytes());
            // This disk, and the one the directory starts on.
            out.extend([0; 8]);
            out.extend(count.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend(self.directory_offset.to_le_bytes());

            out.extend(b"PK\x06\x07");
            out.extend(0_u32.to_le_bytes());
            out.extend((self.directory_offset + size).to_le_bytes());
            out.extend(1_u32.to_le_bytes());
        }
        let short_count = u16::try_from(count).unwrap_or(u16::MAX);
        out.extend(b"PK\x05\x06");
        out.extend([0; 4]);
        out.extend(short_count.to_le_bytes());
        out.extend(short_count.to_le_bytes());
        let short_size = if zip64 { IN_ZIP64 } else { clamp_to_u32(size) };
        out.extend(short_size.to_le_bytes());
        out.extend(clamp_to_u32(self.directory_offset).to_le_bytes());
        // Comment length.
        out.extend([0; 2]);
        out
    }
}

fn clamp_to_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(IN_ZIP64)
}

/// The run of fields a local header and a directory record share.
fn push_common_fields(out: &mut Vec<u8>, entry: &Entry, crc: u32, extra_length: u16) {
    let flags = if entry.name.is_ascii() { 0 } else { UTF8_NAME };
    out.extend(VERSION_NEEDED.to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(STORED.to_le_bytes());
    out.extend(0_u16.to_le_bytes());
    out.extend(MODIFIED_DATE.to_le_bytes());
    out.extend(crc.to_le_bytes());
    out.extend(IN_ZIP64.to_le_bytes());
    out.extend(IN_ZIP64.to_le_bytes());
    // `StoredZip::new` refuses a name longer than this field can say.
    out.extend((entry.name.len() as u16).to_le_bytes());
    out.extend(extra_length.to_le_bytes());
}

fn push_zip64_sizes(out: &mut Vec<u8>, entry: &Entry, length: u16) {
    out.extend(1_u16.to_le_bytes());
    out.extend(length.to_le_bytes());
    out.extend(entry.size.to_le_bytes());
    out.extend(entry.size.to_le_bytes());
}

/// Send the archive of `paths`, laid out as `zip`, a chunk at a time. The caller
/// sends the last chunk after releasing the download slot. An error
/// leaves the client short of the length it was promised, and short of the
/// directory without which no reader opens the archive. Stops without one when
/// the client has gone, or has taken nothing for `DOWNLOAD_STALL`.
pub(crate) async fn send_stored_zip(
    zip: StoredZip,
    paths: Vec<TrackSource>,
    root: PathBuf,
    chunks: &Sender<Bytes>,
) -> anyhow::Result<Option<Bytes>> {
    let mut crcs = Vec::with_capacity(paths.len());
    let mut out = ChunkWriter::new(chunks);
    for (index, source) in paths.into_iter().enumerate() {
        let size = zip.entries[index].size;
        // A checksum task can outlive the producer if its deadline expires.
        // It must neither keep the body open nor keep reading the track.
        let (root, client) = (root.clone(), chunks.downgrade());
        let checked =
            tokio::task::spawn_blocking(move || CheckedFile::open(&source, root, size, &client))
                .await??;
        let Some(mut file) = checked else {
            return Ok(None);
        };
        crcs.push(file.expected);
        if !out.write(&zip.local_header(index, file.expected)).await {
            return Ok(None);
        }
        loop {
            let mut chunk = std::mem::take(&mut out.chunk);
            let finished;
            (file, chunk, finished) = tokio::task::spawn_blocking(move || {
                let finished = file.fill(&mut chunk)?;
                anyhow::Ok((file, chunk, finished))
            })
            .await??;
            out.chunk = chunk;
            if !out.send_if_full().await {
                return Ok(None);
            }
            if finished {
                break;
            }
        }
    }
    Ok(out
        .write(&zip.directory(&crcs))
        .await
        .then(|| Bytes::from(out.chunk)))
}

/// Gathers the archive into chunks of exactly `MEDIA_STREAM_BUFFER_CAPACITY`,
/// the piece a client has `DOWNLOAD_STALL` to take. Headers sent on their own
/// would leave the pieces the client takes out of step with the chunks here,
/// and a slow one would need two takes for each.
struct ChunkWriter<'a> {
    chunks: &'a Sender<Bytes>,
    chunk: Vec<u8>,
}

impl<'a> ChunkWriter<'a> {
    fn new(chunks: &'a Sender<Bytes>) -> Self {
        Self {
            chunks,
            chunk: Vec::with_capacity(MEDIA_STREAM_BUFFER_CAPACITY),
        }
    }

    /// Like the methods below, returns false once the client has gone.
    async fn write(&mut self, mut bytes: &[u8]) -> bool {
        while !bytes.is_empty() {
            if !self.send_if_full().await {
                return false;
            }
            let space = MEDIA_STREAM_BUFFER_CAPACITY - self.chunk.len();
            let (now, later) = bytes.split_at(space.min(bytes.len()));
            self.chunk.extend(now);
            bytes = later;
        }
        true
    }

    async fn send_if_full(&mut self) -> bool {
        self.chunk.len() < MEDIA_STREAM_BUFFER_CAPACITY || self.send().await
    }

    async fn send(&mut self) -> bool {
        let next = Vec::with_capacity(MEDIA_STREAM_BUFFER_CAPACITY);
        let chunk = std::mem::replace(&mut self.chunk, next);
        self.chunks
            .send_timeout(Bytes::from(chunk), DOWNLOAD_STALL)
            .await
            .is_ok()
    }
}

pub(crate) struct TrackSource {
    path: PathBuf,
    metadata: std::fs::Metadata,
    identity: FileIdentity,
}

impl TrackSource {
    pub(crate) fn new(
        path: PathBuf,
        file: &std::fs::File,
        metadata: std::fs::Metadata,
    ) -> io::Result<Self> {
        Ok(Self {
            path,
            metadata,
            identity: FileIdentity::from_file(file)?,
        })
    }

    pub(crate) fn size(&self) -> u64 {
        self.metadata.len()
    }
}

fn same_file_version(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    before.len() == after.len()
        && before.modified().ok() == after.modified().ok()
        && before.created().ok() == after.created().ok()
        && packet_audio::file_revision(before) == packet_audio::file_revision(after)
}

/// A file whose checksum is known, being read a second time to send it.
struct CheckedFile {
    file: std::fs::File,
    metadata: std::fs::Metadata,
    expected: u32,
    sent: Crc,
    remaining: u64,
}

impl CheckedFile {
    /// Read the file through for its checksum, unless `client` goes away.
    fn open(
        source: &TrackSource,
        root: PathBuf,
        size: u64,
        client: &WeakSender<Bytes>,
    ) -> anyhow::Result<Option<Self>> {
        let (mut file, metadata) = open_contained_file(&source.path, std::slice::from_ref(&root))?;
        anyhow::ensure!(
            metadata.len() == size
                && FileIdentity::from_file(&file)? == source.identity
                && same_file_version(&source.metadata, &metadata),
            "a track changed before it could be sent"
        );
        let mut crc = Crc::new();
        let mut buffer = vec![0; MEDIA_STREAM_BUFFER_CAPACITY];
        loop {
            if client.upgrade().is_none_or(|sender| sender.is_closed()) {
                return Ok(None);
            }
            match file.read(&mut buffer)? {
                0 => break,
                read => crc.update(&buffer[..read]),
            }
        }
        file.rewind()?;
        Ok(Some(Self {
            file,
            metadata,
            expected: crc.sum(),
            sent: Crc::new(),
            remaining: size,
        }))
    }

    /// Fill the rest of `chunk`. Returns true once the whole file has been read
    /// and found to be what its header says it is.
    fn fill(&mut self, chunk: &mut Vec<u8>) -> anyhow::Result<bool> {
        let start = chunk.len();
        let space = (MEDIA_STREAM_BUFFER_CAPACITY - start) as u64;
        let length = self.remaining.min(space);
        let read = Read::by_ref(&mut self.file)
            .take(length)
            .read_to_end(chunk)? as u64;
        self.sent.update(&chunk[start..]);
        self.remaining -= read;
        if read == length && self.remaining > 0 {
            return Ok(false);
        }
        let metadata = self.file.metadata()?;
        anyhow::ensure!(
            read == length
                && self.sent.sum() == self.expected
                && same_file_version(&self.metadata, &metadata),
            "a track changed during the download"
        );
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit_tests::property_tests::property_config;
    use proptest::prelude::*;

    fn zip_options() -> zip::write::SimpleFileOptions {
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true)
    }

    /// The archive the `zip` crate writes, which is what downloads were built
    /// with before they were streamed.
    fn reference(files: &[(String, Vec<u8>)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, contents) in files {
            writer.start_file(name, zip_options()).unwrap();
            writer.write_all(contents).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    async fn streamed(files: &[(String, Vec<u8>)]) -> (u64, Vec<u8>) {
        let root = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        for (index, (_, contents)) in files.iter().enumerate() {
            let path = root.path().join(index.to_string());
            std::fs::write(&path, contents).unwrap();
            paths.push(test_source(path));
        }
        let zip = StoredZip::new(
            files
                .iter()
                .map(|(name, contents)| (name.clone(), contents.len() as u64)),
        )
        .unwrap();
        let size = zip.size();
        let (chunks, mut receiver) = tokio::sync::mpsc::channel(1);
        let root = root.path().to_path_buf();
        let sending = tokio::spawn(async move {
            if let Some(last) = send_stored_zip(zip, paths, root, &chunks).await.unwrap() {
                chunks.send(last).await.unwrap();
            }
        });
        let mut archive = Vec::new();
        while let Some(chunk) = receiver.recv().await {
            // Only the last chunk may be short, or a slow client loses time.
            assert_eq!(archive.len() % MEDIA_STREAM_BUFFER_CAPACITY, 0);
            archive.extend(chunk);
        }
        sending.await.unwrap();
        (size, archive)
    }

    fn test_source(path: PathBuf) -> TrackSource {
        let file = std::fs::File::open(&path).unwrap();
        TrackSource::new(path, &file, file.metadata().unwrap()).unwrap()
    }

    proptest! {
        #![proptest_config(property_config())]
        #[test]
        fn a_streamed_archive_is_the_one_the_zip_crate_writes(
            files in proptest::collection::btree_map(
                "[a-zA-Z0-9 ._()/éß日本語한국עבرعربी🎧]{1,40}[a-z語🎧]",
                proptest::collection::vec(proptest::num::u8::ANY, 0..600),
                0..12,
            )
        ) {
            let files: Vec<_> = files.into_iter().collect();
            let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
            let (size, archive) = runtime.block_on(streamed(&files));
            prop_assert_eq!(size, archive.len() as u64);
            prop_assert_eq!(archive, reference(&files));
        }
    }

    #[tokio::test]
    async fn files_of_whole_chunks_arrive_whole() {
        let chunk = MEDIA_STREAM_BUFFER_CAPACITY;
        let files: Vec<_> = [0, 1, chunk - 1, chunk, chunk + 1, 3 * chunk]
            .into_iter()
            .map(|size| {
                let contents = (0..size).map(|at| (at % 251) as u8).collect();
                (format!("{size}.mp3"), contents)
            })
            .collect();
        let (size, archive) = streamed(&files).await;
        assert_eq!(size, archive.len() as u64);
        assert!(archive == reference(&files), "the archives differ");
    }

    /// An offset moves to the ZIP64 field once it reaches the 32-bit limit, and
    /// the end records gain their ZIP64 forms once the directory lies past it.
    #[test]
    fn offsets_past_four_gigabytes_move_to_the_zip64_fields() {
        const RECORD: usize = 46 + "0.m4b".len() + 20;
        let limit = u64::from(u32::MAX);
        // Put the second entry, and then the directory, either side of it.
        for second_offset in [limit - 1, limit, 5 << 30] {
            let first_size = second_offset - 55;
            let files = [("0.m4b".into(), first_size), ("1.m4b".into(), 3)];
            let zip = StoredZip::new(files).unwrap();
            let directory_offset = second_offset + 55 + 3;
            assert_eq!(zip.directory_offset, directory_offset);

            let header = zip.local_header(0, 1);
            assert_eq!(header.len(), 55);
            assert_eq!(header[39..47], first_size.to_le_bytes());
            assert_eq!(header[47..], first_size.to_le_bytes());

            let directory = zip.directory(&[1, 2]);
            assert_eq!(zip.size(), directory_offset + directory.len() as u64);
            let second = &directory[RECORD..];
            let far = second_offset >= limit;
            let extra: u16 = if far { 28 } else { 20 };
            assert_eq!(second[30..32], extra.to_le_bytes());
            assert_eq!(second[42..46], clamp_to_u32(second_offset).to_le_bytes());
            let mut end = &second[RECORD..];
            if far {
                assert_eq!(end[..8], second_offset.to_le_bytes());
                end = &end[8..];
            }
            assert!(end.starts_with(b"PK\x06\x06"));
            assert_eq!(end[48..56], directory_offset.to_le_bytes());
            assert!(end[56..].starts_with(b"PK\x06\x07"));
            let end_offset = directory_offset + (directory.len() - end.len()) as u64;
            assert_eq!(end[64..72], end_offset.to_le_bytes());
            assert!(end[76..].starts_with(b"PK\x05\x06"));
        }
        let small = StoredZip::new([("0.m4b".into(), limit - 55)]).unwrap();
        assert_eq!(small.directory(&[1]).len(), RECORD + 22);
    }

    #[tokio::test]
    async fn a_client_that_has_gone_stops_the_checksum_pass() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("01.mp3");
        std::fs::write(&path, b"audio").unwrap();
        let root = root.path().to_path_buf();
        let (chunks, receiver) = tokio::sync::mpsc::channel(1);
        let source = test_source(path);
        let client = chunks.downgrade();
        let open = || CheckedFile::open(&source, root.clone(), 5, &client).unwrap();
        assert!(open().is_some());
        drop(receiver);
        assert!(open().is_none());
        let (producer, mut receiver) = tokio::sync::mpsc::channel(1);
        let client = producer.downgrade();
        drop(producer);
        assert!(receiver.is_closed());
        assert!(
            CheckedFile::open(&source, root, 5, &client)
                .unwrap()
                .is_none()
        );
        assert!(receiver.recv().await.is_none());
    }

    #[test]
    fn more_entries_than_a_plain_zip_can_count_match_the_zip_crate() {
        for count in [65_535, 65_536] {
            let files: Vec<_> = (0..count).map(|at| (at.to_string(), Vec::new())).collect();
            let expected = reference(&files);
            let zip = StoredZip::new(files.into_iter().map(|(name, _)| (name, 0))).unwrap();
            assert_eq!(zip.size(), expected.len() as u64);
            let directory = zip.directory(&vec![0; count]);
            assert!(expected.ends_with(&directory), "{count} entries differ");
        }
    }

    #[test]
    fn a_name_too_long_for_a_zip_is_refused() {
        assert!(StoredZip::new([("x".repeat(65_535), 0)]).is_ok());
        assert!(StoredZip::new([("x".repeat(65_536), 0)]).is_err());
    }
}

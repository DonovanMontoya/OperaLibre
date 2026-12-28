//! What each audio file's tags and chapters parsed to, remembered between scans.
//!
//! Parsing reads a long book's whole packet table, several megabytes, to learn
//! what the previous scan already knew. A file is only taken as unchanged when
//! its device, inode, size and nanosecond modification and change times all match;
//! any doubt means parsing it again. This is derived data, kept apart from the
//! identities: a missing, damaged or foreign file costs one full read.

use super::*;

const MAX_SAVED_BYTES: u64 = 64 * 1024 * 1024;
const DIGEST_LEN: usize = 64;
/// Timestamps only tell two writes apart once the clock has moved on, so a
/// file touched this recently is parsed again by the next scan. Tests write
/// their files moments before scanning them.
const SETTLES_AFTER: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });
/// Everything that decides what a file parses to. Builds that share a version
/// but not this source do not read each other's results.
const PARSER_SOURCES: [&[u8]; 6] = [
    include_bytes!("parsed_tracks.rs"),
    include_bytes!("metadata.rs"),
    include_bytes!("mod.rs"),
    include_bytes!("../metadata_input.rs"),
    include_bytes!("../../../../crates/m4b-chapters/src/lib.rs"),
    include_bytes!("../../Cargo.lock"),
];

type Timestamp = (i64, i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: Timestamp,
    /// Moves on every write, retag and replacement, and cannot be set back.
    changed: Timestamp,
}

impl FileStamp {
    #[cfg(unix)]
    fn of(metadata: &std::fs::Metadata) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    /// The standard library offers no change time here, so always parse.
    #[cfg(not(unix))]
    fn of(_: &std::fs::Metadata) -> Option<Self> {
        None
    }
}

/// Whether the file's filesystem keeps change times, if that is known.
#[cfg(target_os = "linux")]
pub(super) fn keeps_change_times(file: &std::fs::File) -> Option<bool> {
    use std::os::fd::AsRawFd;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::fstatfs(file.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    match unsafe { stat.assume_init() }.f_type as u64 & 0xffff_ffff {
        // ext, XFS, Btrfs, ZFS, F2FS, bcachefs, tmpfs, overlayfs
        0xef53 | 0x5846_5342 | 0x9123_683e | 0x2fc1_2fc1 | 0xf2f5_2010 | 0xca45_1a4e
        | 0x0102_1994 | 0x794c_7630 => Some(true),
        // FAT and exFAT may synthesize change time. NFS and SMB can cache it.
        0x4d44 | 0x2011_bab0 | 0x6969 | 0xff53_4d42 | 0xfe53_4d42 => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn keeps_change_times(file: &std::fs::File) -> Option<bool> {
    use std::os::fd::AsRawFd;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::fstatfs(file.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    let stat = unsafe { stat.assume_init() };
    let kind: Vec<u8> = stat
        .f_fstypename
        .into_iter()
        .take_while(|&byte| byte != 0)
        .map(|byte| byte as u8)
        .collect();
    match kind.as_slice() {
        b"apfs" | b"hfs" => Some(true),
        b"msdos" | b"exfat" | b"nfs" | b"smbfs" => Some(false),
        _ => None,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn keeps_change_times(_: &std::fs::File) -> Option<bool> {
    None
}

/// Filesystems without change times repeat the modification time instead,
/// which a tag editor can restore. Two equal times prove nothing there.
fn change_time_counts(keeps_change_times: Option<bool>, stamp: &FileStamp) -> bool {
    keeps_change_times.unwrap_or(stamp.changed != stamp.modified)
}

#[derive(Serialize)]
struct NewEntry<'a> {
    stamp: FileStamp,
    picture: Option<&'a str>,
    metadata: &'a TrackMetadata,
}

#[derive(Deserialize)]
struct SavedEntry {
    stamp: FileStamp,
    /// The embedded picture, as `NormalizedCovers` knows it.
    picture: Option<String>,
    metadata: TrackMetadata,
}

/// The saved file is a digest of the parser and of everything below it, then
/// a line per track: its path as a JSON string, a tab, and its entry.
pub(super) struct ParsedTracks {
    saved: Vec<u8>,
    /// Saved entries this scan has not met. Leftovers are dropped.
    previous: HashMap<String, std::ops::Range<usize>>,
    kept: Vec<std::ops::Range<usize>>,
    added: Vec<u8>,
    settled_before: Timestamp,
    read_every_file: bool,
    pub(super) reused: usize,
    pub(super) parsed: usize,
}

impl ParsedTracks {
    /// `read_every_file` parses even unchanged files and refreshes their entries.
    pub(super) fn load(path: &FsPath, read_every_file: bool) -> Self {
        let settled_before = std::time::SystemTime::now()
            .checked_sub(SETTLES_AFTER)
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or((0, 0), |time| {
                (time.as_secs() as i64, i64::from(time.subsec_nanos()))
            });
        let saved = match read_saved(path) {
            Ok(saved) => saved,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("reading every audio file, {}: {error}", path.display());
                }
                Vec::new()
            }
        };
        let previous = index_lines(&saved).unwrap_or_default();
        Self {
            saved,
            previous,
            kept: Vec::new(),
            added: Vec::new(),
            settled_before,
            read_every_file,
            reused: 0,
            parsed: 0,
        }
    }

    pub(super) fn read(
        &mut self,
        scanned: ScannedFile<'_>,
        covers: &mut NormalizedCovers,
    ) -> TrackMetadata {
        let stamp = FileStamp::of(scanned.metadata).filter(|stamp| {
            stamp.modified.max(stamp.changed) < self.settled_before
                && change_time_counts(keeps_change_times(&scanned.file), stamp)
        });
        if scanned.fingerprint_known
            && !self.read_every_file
            && let Some(stamp) = stamp
            && let Some(metadata) = self.reuse(scanned.alias, stamp, covers)
        {
            self.reused += 1;
            return metadata;
        }
        self.parsed += 1;
        let after = stamp.and_then(|_| scanned.file.try_clone().ok());
        let metadata = read_track_metadata_file(scanned.file, scanned.path, covers);
        if metadata.complete
            && let Some(stamp) = stamp
            && let Some(after) = after
            && after.metadata().ok().as_ref().and_then(FileStamp::of) == Some(stamp)
        {
            self.remember(scanned.alias, stamp, &metadata);
        }
        metadata
    }

    fn reuse(
        &mut self,
        alias: &str,
        stamp: FileStamp,
        covers: &mut NormalizedCovers,
    ) -> Option<TrackMetadata> {
        let range = self.previous.get(alias)?;
        let entry: SavedEntry =
            serde_json::from_slice(entry_of(&self.saved[range.clone()])?).ok()?;
        if entry.stamp != stamp {
            return None;
        }
        let cover_art = match entry.picture {
            Some(picture) => Some(covers.known(&picture)?),
            None => None,
        };
        self.kept.extend(self.previous.remove(alias));
        Some(TrackMetadata {
            cover_art,
            ..entry.metadata
        })
    }

    fn remember(&mut self, alias: &str, stamp: FileStamp, metadata: &TrackMetadata) {
        let Some(line) = entry_line(alias, stamp, metadata) else {
            return;
        };
        if self
            .previous
            .get(alias)
            .is_some_and(|range| self.saved[range.clone()] == line)
        {
            self.kept.extend(self.previous.remove(alias));
        } else if reads_back_the_same(&line)
            && (self.saved.len() + self.added.len() + line.len()) as u64 <= MAX_SAVED_BYTES
        {
            self.added.extend(line);
        }
    }

    /// Failing to save costs the next scan its shortcut, never this scan.
    pub(super) async fn save(self, path: &FsPath) {
        if self.added.is_empty() && self.previous.is_empty() {
            return;
        }
        let mut contents = vec![b'\n'; DIGEST_LEN + 1];
        for range in self.kept {
            contents.extend_from_slice(&self.saved[range]);
        }
        contents.extend(self.added);
        let digest = digest_of(&contents[DIGEST_LEN..]);
        contents[..DIGEST_LEN].copy_from_slice(digest.as_bytes());
        if let Err(error) = write_bytes_atomic(path, &contents).await {
            tracing::warn!("could not save {}: {}", path.display(), error.message);
        }
    }
}

fn read_saved(path: &FsPath) -> io::Result<Vec<u8>> {
    let mut saved = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_SAVED_BYTES + DIGEST_LEN as u64 + 2)
        .read_to_end(&mut saved)?;
    let intact = saved.len() > DIGEST_LEN
        && saved[..DIGEST_LEN] == *digest_of(&saved[DIGEST_LEN..]).as_bytes();
    if !intact {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "saved by another version, or damaged",
        ));
    }
    Ok(saved)
}

fn digest_of(contents: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(updates::current_version().as_bytes());
    for source in PARSER_SOURCES {
        digest.update((source.len() as u64).to_le_bytes());
        digest.update(source);
    }
    digest.update(contents);
    hex_digest(digest.finalize())
}

fn index_lines(saved: &[u8]) -> Option<HashMap<String, std::ops::Range<usize>>> {
    let mut lines = HashMap::new();
    let mut start = DIGEST_LEN + 1;
    for line in saved.get(start..)?.split_inclusive(|byte| *byte == b'\n') {
        let tab = line.iter().position(|byte| *byte == b'\t')?;
        let end = start + line.len();
        lines.insert(serde_json::from_slice(&line[..tab]).ok()?, start..end);
        start = end;
    }
    Some(lines)
}

fn entry_of(line: &[u8]) -> Option<&[u8]> {
    let tab = line.iter().position(|byte| *byte == b'\t')?;
    Some(&line[tab + 1..])
}

fn entry_line(alias: &str, stamp: FileStamp, metadata: &TrackMetadata) -> Option<Vec<u8>> {
    let mut line = serde_json::to_vec(alias).ok()?;
    line.push(b'\t');
    serde_json::to_writer(
        &mut line,
        &NewEntry {
            stamp,
            picture: metadata
                .cover_art
                .as_ref()
                .map(|cover| cover.picture.as_str()),
            metadata,
        },
    )
    .ok()?;
    line.push(b'\n');
    Some(line)
}

/// JSON cannot hold every float, and a changed chapter start would change the
/// chapter's id. Such a track is parsed every time instead.
fn reads_back_the_same(line: &[u8]) -> bool {
    let Some(entry) = entry_of(line) else {
        return false;
    };
    serde_json::from_slice::<SavedEntry>(entry)
        .and_then(|read| {
            serde_json::to_vec(&NewEntry {
                stamp: read.stamp,
                picture: read.picture.as_deref(),
                metadata: &read.metadata,
            })
        })
        .is_ok_and(|again| Some(again.as_slice()) == entry.strip_suffix(b"\n"))
}

/// Change what the saved file claims without breaking its digest, to tell a
/// remembered answer from a parsed one.
#[cfg(all(test, unix))]
pub(crate) fn plant_parsed_tracks(path: &FsPath, from: &str, to: &str) {
    let saved = std::fs::read_to_string(path).unwrap();
    assert!(saved.contains(from), "{from} is not in {}", path.display());
    let body = saved[DIGEST_LEN..].replace(from, to);
    std::fs::write(path, digest_of(body.as_bytes()) + &body).unwrap();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use lofty::tag::{TagExt, TagType};

    struct Library {
        root: tempfile::TempDir,
        fingerprints: BTreeMap<String, CachedFingerprint>,
    }

    struct Scan {
        tracks: BTreeMap<String, String>,
        reused: usize,
        parsed: usize,
    }

    impl Library {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            std::fs::create_dir(root.path().join("audio")).unwrap();
            Self {
                root,
                fingerprints: BTreeMap::new(),
            }
        }

        fn audio(&self, name: &str) -> PathBuf {
            self.root.path().join("audio").join(name)
        }

        fn saved(&self) -> PathBuf {
            self.root.path().join("parsed-tracks.cache")
        }

        async fn scan(&mut self) -> Scan {
            self.scan_as(false, None).await
        }

        async fn scan_as(&mut self, read_every_file: bool, now: Option<Timestamp>) -> Scan {
            let audio = self.root.path().join("audio");
            let mut files = std::fs::read_dir(&audio)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect::<Vec<_>>();
            files.sort();
            let mut covers = NormalizedCovers::load(self.root.path());
            let mut parsed = ParsedTracks::load(&self.saved(), read_every_file);
            if let Some(now) = now {
                parsed.settled_before = now;
            }
            let mut tracks = BTreeMap::new();
            self.fingerprints = fingerprint_tracks_in(
                &ScanRoot::new(&audio).unwrap(),
                &audio,
                &files,
                std::mem::take(&mut self.fingerprints),
                |scanned| {
                    let alias = scanned.alias.to_string();
                    let metadata = parsed.read(scanned, &mut covers);
                    let described = format!(
                        "{} {:?}",
                        serde_json::to_string(&metadata)?,
                        metadata.cover_art
                    );
                    tracks.insert(alias, described);
                    Ok(())
                },
            )
            .unwrap()
            .1;
            let (reused, count) = (parsed.reused, parsed.parsed);
            covers.save(self.root.path()).await;
            parsed.save(&self.saved()).await;
            Scan {
                tracks,
                reused,
                parsed: count,
            }
        }
    }

    fn cover(shade: u8) -> Vec<u8> {
        let mut bytes = io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3])))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn write_audio(path: &FsPath, title: &str, picture: Option<Vec<u8>>) {
        let samples = [0_u8; 16_000];
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8_000_u32.to_le_bytes());
        wav.extend(16_000_u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(path, wav).unwrap();
        let mut tag = Tag::new(TagType::Id3v2);
        tag.insert_text(ItemKey::TrackTitle, title.into());
        tag.insert_text(ItemKey::Comment, "tabs\tand \"quotes\"\nand lines".into());
        if let Some(picture) = picture {
            tag.push_picture(
                lofty::picture::Picture::unchecked(picture)
                    .pic_type(PictureType::CoverFront)
                    .mime_type(lofty::picture::MimeType::Png)
                    .build(),
            );
        }
        tag.save_to_path(path, lofty::config::WriteOptions::default())
            .unwrap();
    }

    fn replace_text(path: &FsPath, from: &str, to: &str) {
        assert_eq!(from.len(), to.len());
        let mut bytes = std::fs::read(path).unwrap();
        let at = bytes
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .unwrap();
        bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
        std::fs::write(path, bytes).unwrap();
    }

    fn set_modified(path: &FsPath, modified: std::time::SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    #[tokio::test]
    async fn unchanged_files_are_not_parsed_again_and_read_the_same() {
        let mut library = Library::new();
        write_audio(&library.audio("one\t\"1\".wav"), "One", Some(cover(1)));
        write_audio(&library.audio("two B012345678.wav"), "Two", None);
        let first = library.scan().await;
        assert_eq!((first.reused, first.parsed), (0, 2));
        assert!(first.tracks["two B012345678.wav"].contains("B012345678"));
        assert!(first.tracks["one\t\"1\".wav"].contains("etag"));

        let written = std::fs::metadata(library.saved()).unwrap();
        let second = library.scan().await;
        assert_eq!((second.reused, second.parsed), (2, 0));
        assert_eq!(second.tracks, first.tracks);
        assert_eq!(
            FileStamp::of(&std::fs::metadata(library.saved()).unwrap()),
            FileStamp::of(&written),
            "an unchanged library writes nothing"
        );

        // Files that are gone are dropped, and a new name is read again: the
        // name itself can supply the ASIN and decides the parser.
        std::fs::remove_file(library.audio("one\t\"1\".wav")).unwrap();
        #[expect(clippy::disallowed_methods, reason = "moves a test fixture")]
        std::fs::rename(
            library.audio("two B012345678.wav"),
            library.audio("two B087654321.wav"),
        )
        .unwrap();
        let moved = library.scan().await;
        assert_eq!((moved.reused, moved.parsed), (0, 1));
        assert!(moved.tracks["two B087654321.wav"].contains("B087654321"));
        let saved = std::fs::read_to_string(library.saved()).unwrap();
        assert_eq!(saved.lines().count(), 2);
        assert!(!saved.contains("One") && !saved.contains("B012345678"));
    }

    #[tokio::test]
    async fn edits_that_keep_size_and_modification_time_are_parsed() {
        let mut library = Library::new();
        let (path, other) = (library.audio("book.wav"), library.root.path().join("other"));
        write_audio(&path, "Before", None);
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        library.scan().await;
        assert_eq!(library.scan().await.reused, 1);

        // Longer than a tick of the clock that stamps files.
        std::thread::sleep(Duration::from_millis(20));
        replace_text(&path, "Before", "Edited");
        set_modified(&path, modified);
        let edited = library.scan().await;
        assert_eq!((edited.reused, edited.parsed), (0, 1));
        assert!(edited.tracks["book.wav"].contains("Edited"));

        std::fs::copy(&path, &other).unwrap();
        replace_text(&other, "Edited", "Swaped");
        set_modified(&other, modified);
        replace_file_blocking(&other, &path).unwrap();
        let swapped = library.scan().await;
        assert_eq!((swapped.reused, swapped.parsed), (0, 1));
        assert!(swapped.tracks["book.wav"].contains("Swaped"));
        assert_eq!(library.scan().await.reused, 1);
    }

    #[tokio::test]
    async fn files_touched_around_the_scan_are_not_trusted() {
        let mut library = Library::new();
        let path = library.audio("book.wav");
        write_audio(&path, "Book", None);
        let changed = FileStamp::of(&std::fs::metadata(&path).unwrap())
            .unwrap()
            .changed;
        for _ in 0..2 {
            let scan = library.scan_as(false, Some(changed)).await;
            assert_eq!((scan.reused, scan.parsed), (0, 1));
            assert!(!library.saved().exists());
        }
        // Nor is a file dated ahead of the clock.
        set_modified(
            &path,
            std::time::SystemTime::now() + Duration::from_secs(3600),
        );
        library.scan().await;
        assert!(!library.saved().exists());
    }

    #[test]
    fn change_times_only_count_where_the_filesystem_keeps_them() {
        let stamp = |modified, changed| FileStamp {
            device: 1,
            inode: 1,
            size: 1,
            modified,
            changed,
        };
        let (same, apart) = (stamp((5, 0), (5, 0)), stamp((5, 0), (9, 0)));
        assert!(change_time_counts(Some(true), &same));
        assert!(!change_time_counts(Some(false), &apart));
        assert!(!change_time_counts(None, &same));
        assert!(change_time_counts(None, &apart));
    }

    #[tokio::test]
    async fn a_prior_parse_is_not_reused_inside_the_current_settle_window() {
        let mut library = Library::new();
        let path = library.audio("book.wav");
        write_audio(&path, "Book", None);
        let changed = FileStamp::of(&std::fs::metadata(&path).unwrap())
            .unwrap()
            .changed;
        library
            .scan_as(false, Some((changed.0 + 60, changed.1)))
            .await;
        assert_eq!(library.scan().await.reused, 1);

        let scan = library.scan_as(false, Some(changed)).await;
        assert_eq!((scan.reused, scan.parsed), (0, 1));
    }

    #[tokio::test]
    async fn a_missing_damaged_or_foreign_file_is_parsed_again() {
        let mut library = Library::new();
        write_audio(&library.audio("book.wav"), "Book", Some(cover(3)));
        let expected = library.scan().await.tracks;
        let saved = std::fs::read(library.saved()).unwrap();
        let mut flipped = saved.clone();
        let title = saved.windows(4).position(|part| part == b"Book").unwrap();
        flipped[title] = b'L';
        // What a build with another parser would have written.
        let mut foreign = saved.clone();
        foreign[..DIGEST_LEN]
            .copy_from_slice(hex_digest(Sha256::digest(&saved[DIGEST_LEN..])).as_bytes());
        for contents in [
            Vec::new(),
            b"\0\0\0".to_vec(),
            saved[..DIGEST_LEN].to_vec(),
            saved[..saved.len() / 2].to_vec(),
            [&saved[..], b"x"].concat(),
            flipped,
            foreign,
        ] {
            std::fs::write(library.saved(), contents).unwrap();
            let scan = library.scan().await;
            assert_eq!((scan.reused, scan.parsed), (0, 1));
            assert_eq!(scan.tracks, expected);
            assert_eq!(std::fs::read(library.saved()).unwrap(), saved);
        }
        std::fs::remove_file(library.saved()).unwrap();
        assert_eq!(library.scan().await.tracks, expected);
        std::fs::remove_file(library.saved()).unwrap();
        std::fs::create_dir(library.saved()).unwrap();
        assert_eq!(library.scan().await.tracks, expected);
    }

    #[tokio::test]
    async fn an_entry_is_only_used_with_its_picture_and_a_full_read_repairs_it() {
        let mut library = Library::new();
        write_audio(&library.audio("book.wav"), "Book", Some(cover(4)));
        let expected = library.scan().await.tracks;
        std::fs::remove_file(library.root.path().join("normalized.json")).unwrap();
        let scan = library.scan().await;
        assert_eq!((scan.reused, scan.parsed), (0, 1));
        assert_eq!(scan.tracks, expected);
        assert_eq!(library.scan().await.reused, 1);

        plant_parsed_tracks(&library.saved(), "\"Book\"", "\"Lie\"");
        assert!(library.scan().await.tracks["book.wav"].contains("Lie"));
        let full = library.scan_as(true, None).await;
        assert_eq!((full.reused, full.parsed), (0, 1));
        assert_eq!(full.tracks, expected);
        assert_eq!(library.scan().await.tracks, expected);
    }

    #[tokio::test]
    async fn failed_reads_are_not_remembered() {
        let mut library = Library::new();
        std::fs::write(library.audio("broken.mp3"), b"not audio").unwrap();
        write_audio(
            &library.audio("odd art.wav"),
            "Odd",
            Some(b"not a picture".to_vec()),
        );
        for _ in 0..2 {
            let scan = library.scan().await;
            assert_eq!((scan.reused, scan.parsed), (0, 2));
            assert!(!library.saved().exists());
        }
    }
}

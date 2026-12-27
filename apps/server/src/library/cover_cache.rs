//! What each embedded picture normalizes to, remembered between scans.
//!
//! A scan needs only the tag and size of a cover to see that nothing changed,
//! but learning them means decoding the picture and encoding it as PNG. The
//! cache is keyed by the picture's own bytes, so changed art always misses.
//! It is derived data: anything unreadable is dropped and worked out again.

use super::cover_encoder::{CoverEncoder, EncodedCover, encode};
use super::*;
use std::time::SystemTime;

const CACHE_FILE: &str = "normalized.json";
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CACHED_PICTURES: usize = 50_000;
const MAX_CACHED_PATH_BYTES: usize = 512;
/// A file touched this recently is read again next time: a second change could
/// land within the same timestamp step and leave its stamp as it was.
#[cfg(unix)]
const SETTLED_SECONDS: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NormalizedCover {
    /// SHA-256 of the picture as embedded in the audio file.
    #[serde(skip)]
    pub(crate) picture: String,
    pub(crate) etag: String,
    pub(crate) len: u64,
    /// The stored form, written out during this scan.
    #[serde(skip)]
    pub(crate) staged: Option<PathBuf>,
}

/// `None` is a picture that could not be decoded.
type Pictures = BTreeMap<String, Option<NormalizedCover>>;

/// What shows that a file still holds the bytes last read from it. Any write
/// moves the change time, which programs cannot set back as they can the
/// modification time.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    len: u64,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    #[cfg(unix)]
    fn new(metadata: &std::fs::Metadata, now: SystemTime) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let now = now.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        let settled_before = i64::try_from(now).ok()? - SETTLED_SECONDS;
        (metadata.mtime().max(metadata.ctime()) < settled_before).then(|| Self {
            len: metadata.len(),
            inode: metadata.ino(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    /// Without a change time nothing proves a file unchanged, so it is read.
    #[cfg(not(unix))]
    fn new(_: &std::fs::Metadata, _: SystemTime) -> Option<Self> {
        None
    }
}

/// A loose picture beside a book, compared with the book's cover each scan.
#[derive(Debug, Serialize, Deserialize)]
struct SidePicture {
    stamp: FileStamp,
    picture: String,
    /// The tag of the file's own bytes, for an exact copy of a stored cover.
    etag: String,
}

type SidePictures = BTreeMap<String, SidePicture>;

#[derive(Serialize, Deserialize)]
struct SavedCache {
    normalizer: u32,
    /// The server version that wrote this. Another one may read pictures
    /// this one could not, so failures are not carried across versions.
    server: String,
    pictures: Pictures,
    #[serde(default)]
    side_pictures: SidePictures,
}

#[derive(Default)]
pub(crate) struct NormalizedCovers {
    previous: Pictures,
    /// Pictures met by this scan. Only these are saved, which prunes the rest.
    current: Pictures,
    /// Pictures handed to the encoder whose results are not in yet.
    queued: HashSet<String>,
    encoder: CoverEncoder,
    previous_side: SidePictures,
    current_side: SidePictures,
    changed: bool,
}

impl NormalizedCovers {
    /// `books` tells which book each track of the scan belongs to.
    pub(crate) fn load(covers_dir: &FsPath, books: HashMap<PathBuf, usize>) -> Self {
        Self {
            encoder: CoverEncoder::new(covers_dir, books),
            ..Self::load_saved(covers_dir)
        }
    }

    fn load_saved(covers_dir: &FsPath) -> Self {
        let path = covers_dir.join(CACHE_FILE);
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("could not open {}: {error}", path.display());
                }
                return Self::default();
            }
        };
        let mut bytes = Vec::new();
        let saved = file
            .take(MAX_CACHE_BYTES)
            .read_to_end(&mut bytes)
            .map_err(anyhow::Error::from)
            .and_then(|_| Ok(serde_json::from_slice::<SavedCache>(&bytes)?));
        let mut saved = match saved {
            Ok(saved) if saved.normalizer == COVER_NORMALIZER_VERSION => saved,
            Ok(_) => return Self::default(),
            Err(error) => {
                tracing::warn!("ignoring unreadable {}: {error}", path.display());
                return Self::default();
            }
        };
        if saved.server != updates::current_version() {
            saved.pictures.retain(|_, cover| cover.is_some());
        }
        Self {
            previous: saved.pictures,
            previous_side: saved.side_pictures,
            ..Self::default()
        }
    }

    /// Name a track's picture. One not met before is encoded in the background,
    /// so ask `cover` for the result only after `finish`.
    pub(crate) fn queue(&mut self, track: &FsPath, picture: &[u8]) -> String {
        let key = hex_digest(Sha256::digest(picture));
        if self.recall(&key).is_none() && self.queued.insert(key.clone()) {
            self.changed = true;
            self.encoder.encode(track, key.clone(), picture);
        }
        key
    }

    /// Wait for every queued picture.
    pub(crate) fn finish(&mut self) {
        for EncodedCover { picture, cover } in self.encoder.finish() {
            self.queued.remove(&picture);
            self.current.insert(picture, cover);
        }
    }

    /// Normalize a picture right here, for one that is not a track's own.
    fn normalize(&mut self, picture: &[u8]) -> Option<NormalizedCover> {
        let key = hex_digest(Sha256::digest(picture));
        if self.recall(&key).is_none() {
            self.changed = true;
            let cover = encode(picture, None, &HashSet::new());
            self.current.insert(key.clone(), cover);
        }
        self.cover(&key)
    }

    /// What a picture normalizes to, or `None` if it could not be decoded.
    pub(crate) fn cover(&self, picture: &str) -> Option<NormalizedCover> {
        let cover = self.current.get(picture)?.clone()?;
        Some(NormalizedCover {
            picture: picture.to_string(),
            ..cover
        })
    }

    /// What a picture met by an earlier scan normalizes to, without its bytes.
    pub(crate) fn known(&mut self, key: &str) -> Option<NormalizedCover> {
        Some(NormalizedCover {
            picture: key.to_string(),
            ..self.recall(key)??
        })
    }

    fn recall(&mut self, key: &str) -> Option<Option<NormalizedCover>> {
        if let Some(cover) = self.current.get(key) {
            return Some(cover.clone());
        }
        let cover = self.previous.remove(key)?;
        self.current.insert(key.to_string(), cover.clone());
        Some(cover)
    }

    /// Drop a picture whose stored cover turned out different, so the next
    /// scan works it out again instead of replacing the file every time.
    pub(crate) fn forget(&mut self, picture: &str) {
        self.changed |= self.current.remove(picture).is_some();
    }

    /// Failing to save costs the next scan its shortcut, never this scan.
    pub(crate) async fn save(mut self, covers_dir: &FsPath) {
        if !self.changed && self.previous.is_empty() && self.previous_side.is_empty() {
            return;
        }
        while self.current.len() > MAX_CACHED_PICTURES {
            self.current.pop_last();
        }
        let saved = SavedCache {
            normalizer: COVER_NORMALIZER_VERSION,
            server: updates::current_version(),
            pictures: self.current,
            side_pictures: self.current_side,
        };
        let path = covers_dir.join(CACHE_FILE);
        let written = match serde_json::to_vec(&saved) {
            Ok(contents) => write_bytes_atomic(&path, &contents).await,
            Err(error) => Err(error.into()),
        };
        if let Err(error) = written {
            tracing::warn!("could not save {}: {}", path.display(), error.message);
        }
    }

    /// Whether the picture file at `path` is a copy of the cover with this
    /// tag, as stored or before it was normalized. `read` is called only when
    /// the file may have changed since the last scan.
    pub(crate) fn file_is_cover(
        &mut self,
        path: &FsPath,
        metadata: &std::fs::Metadata,
        now: SystemTime,
        cover_etag: &str,
        read: impl FnOnce() -> Option<Vec<u8>>,
    ) -> bool {
        let path = path.to_string_lossy().into_owned();
        let stamp = FileStamp::new(metadata, now);
        let previous = self
            .previous_side
            .remove(&path)
            .or_else(|| self.current_side.remove(&path));
        if let Some(side) = previous {
            if stamp.as_ref() == Some(&side.stamp)
                && let Some(cover) = self.recall(&side.picture)
            {
                let same =
                    side.etag == cover_etag || cover.is_some_and(|cover| cover.etag == cover_etag);
                self.current_side.insert(path, side);
                return same;
            }
            self.changed = true;
        }
        let Some(bytes) = read() else { return false };
        let etag = bytes_etag(&bytes);
        let cover = {
            let _guard = METADATA_PARSE_LOCK
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            self.normalize(&bytes)
        };
        let same = etag == cover_etag || cover.is_some_and(|cover| cover.etag == cover_etag);
        if let Some(stamp) = stamp
            && path.len() <= MAX_CACHED_PATH_BYTES
            && self.current_side.len() < MAX_CACHED_PICTURES
        {
            let picture = hex_digest(Sha256::digest(&bytes));
            self.current_side.insert(
                path,
                SidePicture {
                    stamp,
                    picture,
                    etag,
                },
            );
            self.changed = true;
        }
        same
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(color: [u8; 3]) -> Vec<u8> {
        let mut bytes = io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 40, image::Rgb(color)))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn normalize(covers: &mut NormalizedCovers, picture: &[u8]) -> Option<NormalizedCover> {
        let key = covers.queue(FsPath::new("book.mp3"), picture);
        covers.finish();
        covers.cover(&key)
    }

    fn remembered(covers: &mut NormalizedCovers, picture: &[u8]) -> Option<NormalizedCover> {
        let key = covers.queue(FsPath::new("book.mp3"), picture);
        assert!(
            covers.queued.is_empty(),
            "a known picture was encoded again"
        );
        covers.cover(&key)
    }

    #[tokio::test]
    async fn known_pictures_are_not_normalized_again_and_keep_their_etag() {
        let dir = tempfile::tempdir().unwrap();
        let picture = png([1, 2, 3]);
        let mut first = NormalizedCovers::load_saved(dir.path());
        let cover = normalize(&mut first, &picture).unwrap();
        let data = normalize_cover(&picture).unwrap();
        assert_eq!(cover.etag, bytes_etag(&data));
        assert_eq!(cover.len, data.len() as u64);
        assert!(normalize(&mut first, b"not a picture").is_none());
        assert_eq!(remembered(&mut first, &picture), Some(cover.clone()));
        first.save(dir.path()).await;

        let mut second = NormalizedCovers::load_saved(dir.path());
        assert_eq!(remembered(&mut second, &picture), Some(cover.clone()));
        assert_eq!(remembered(&mut second, b"not a picture"), None);
        assert_ne!(
            normalize(&mut second, &png([9, 9, 9])).unwrap().etag,
            cover.etag
        );
    }

    #[tokio::test]
    async fn only_pictures_met_by_the_last_scan_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (kept, gone) = (png([1, 2, 3]), png([4, 5, 6]));
        let mut covers = NormalizedCovers::load_saved(dir.path());
        normalize(&mut covers, &kept);
        normalize(&mut covers, &gone);
        covers.save(dir.path()).await;

        let mut covers = NormalizedCovers::load_saved(dir.path());
        assert_eq!(covers.previous.len(), 2);
        remembered(&mut covers, &kept);
        covers.save(dir.path()).await;
        assert_eq!(NormalizedCovers::load_saved(dir.path()).previous.len(), 1);

        // Nothing new and nothing gone leaves the file alone.
        let mut covers = NormalizedCovers::load_saved(dir.path());
        std::fs::remove_file(dir.path().join(CACHE_FILE)).unwrap();
        let picture = remembered(&mut covers, &kept).unwrap().picture;
        assert!(!covers.changed);
        covers.save(dir.path()).await;
        assert!(!dir.path().join(CACHE_FILE).exists());

        let mut covers = NormalizedCovers::default();
        normalize(&mut covers, &kept);
        covers.forget(&picture);
        assert!(covers.current.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unchanged_side_pictures_are_not_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let picture = png([1, 2, 3]);
        let stored = normalize_cover(&picture).unwrap();
        let cover = bytes_etag(&stored);
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let files = [
            (write("copy.png", &picture), true),
            (write("stored.png", &stored), true),
            (write("map.png", &png([9, 9, 9])), false),
            (write("broken.png", b"not a picture"), false),
        ];
        let later = SystemTime::now() + Duration::from_secs(3600);
        let check = |covers: &mut NormalizedCovers, path: &FsPath, now, read: bool| {
            let metadata = std::fs::metadata(path).unwrap();
            let mut was_read = false;
            let same = covers.file_is_cover(path, &metadata, now, &cover, || {
                was_read = true;
                std::fs::read(path).ok()
            });
            assert_eq!(was_read, read, "{}", path.display());
            same
        };
        // A file changed moments ago is read each time.
        let mut covers = NormalizedCovers::default();
        for _ in 0..2 {
            for (path, same) in &files {
                assert_eq!(check(&mut covers, path, SystemTime::now(), true), *same);
            }
        }
        for read in [true, false] {
            for (path, same) in &files {
                assert_eq!(check(&mut covers, path, later, read), *same);
            }
            covers.save(dir.path()).await;
            covers = NormalizedCovers::load_saved(dir.path());
        }
        assert_eq!(covers.previous_side.len(), 4);

        // The same size and modification time do not hide a change.
        let (path, _) = &files[2];
        let modified = std::fs::metadata(path).unwrap().modified().unwrap();
        let mut bytes = std::fs::read(path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::thread::sleep(Duration::from_millis(50));
        write("map.png", &bytes);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
        assert!(!check(&mut covers, path, later, true));

        // Files that are gone are forgotten.
        covers.save(dir.path()).await;
        assert_eq!(
            NormalizedCovers::load_saved(dir.path()).previous_side.len(),
            1
        );

        // A record written before side pictures were kept still loads.
        let file = dir.path().join(CACHE_FILE);
        let mut saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        saved.as_object_mut().unwrap().remove("side_pictures");
        std::fs::write(&file, saved.to_string()).unwrap();
        assert_eq!(NormalizedCovers::load_saved(dir.path()).previous.len(), 1);
    }

    #[tokio::test]
    async fn damaged_or_outdated_caches_are_worked_out_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CACHE_FILE);
        let mut covers = NormalizedCovers::default();
        normalize(&mut covers, &png([1, 2, 3]));
        normalize(&mut covers, b"not a picture");
        covers.save(dir.path()).await;
        let saved = std::fs::read_to_string(&path).unwrap();
        let other = |field: &str, value: serde_json::Value| {
            let mut changed: serde_json::Value = serde_json::from_str(&saved).unwrap();
            changed[field] = value;
            changed.to_string()
        };
        for (contents, expected) in [
            (saved.clone(), 2),
            (saved[..saved.len() / 2].to_string(), 0),
            ("\0\0\0".to_string(), 0),
            (String::new(), 0),
            (other("normalizer", 0.into()), 0),
            // Another server version may be able to read the broken picture.
            (other("server", "0.0.1".into()), 1),
        ] {
            std::fs::write(&path, contents).unwrap();
            assert_eq!(
                NormalizedCovers::load_saved(dir.path()).previous.len(),
                expected
            );
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(NormalizedCovers::load_saved(dir.path()).previous.is_empty());
    }
}

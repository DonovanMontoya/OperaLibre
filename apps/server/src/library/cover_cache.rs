//! What each embedded picture normalizes to, remembered between scans.
//!
//! A scan needs only the tag and size of a cover to see that nothing changed,
//! but learning them means decoding the picture and encoding it as PNG. The
//! cache is keyed by the picture's own bytes, so changed art always misses.
//! It is derived data: anything unreadable is dropped and worked out again.

use super::cover_encoder::{CoverEncoder, EncodedCover};
use super::*;

const CACHE_FILE: &str = "normalized.json";
const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CACHED_PICTURES: usize = 50_000;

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

#[derive(Serialize, Deserialize)]
struct SavedCache {
    normalizer: u32,
    /// The server version that wrote this. Another one may read pictures
    /// this one could not, so failures are not carried across versions.
    server: String,
    pictures: Pictures,
}

#[derive(Default)]
pub(crate) struct NormalizedCovers {
    previous: Pictures,
    /// Pictures met by this scan. Only these are saved, which prunes the rest.
    current: Pictures,
    /// Pictures handed to the encoder whose results are not in yet.
    queued: HashSet<String>,
    encoder: CoverEncoder,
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

    /// What a picture normalizes to, or `None` if it could not be decoded.
    pub(crate) fn cover(&self, picture: &str) -> Option<NormalizedCover> {
        let cover = self.current.get(picture)?.clone()?;
        Some(NormalizedCover {
            picture: picture.to_string(),
            ..cover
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
        if !self.changed && self.previous.is_empty() {
            return;
        }
        while self.current.len() > MAX_CACHED_PICTURES {
            self.current.pop_last();
        }
        let saved = SavedCache {
            normalizer: COVER_NORMALIZER_VERSION,
            server: updates::current_version(),
            pictures: self.current,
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

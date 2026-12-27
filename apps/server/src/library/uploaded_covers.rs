//! The tags of covers the owner uploaded, remembered between scans.
//!
//! An uploaded cover is stored beside its book under a name that contains the
//! hash of its bytes. A scan has to read the whole file to check that and to
//! work out its tag, so it keeps the answer for as long as the file is exactly
//! the one it read. It is derived data: anything unreadable is worked out again.

use super::*;
use crate::covers::{open_cover_override, read_open_cover};
use std::time::SystemTime;

const CACHE_FILE: &str = "uploaded.json";
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;
/// A file touched this recently is read again next time: a second change could
/// land within the same timestamp step and leave its stamp as it was.
#[cfg(unix)]
const SETTLED_SECONDS: i64 = 10;

/// What shows that a file still holds the bytes last read from it. Any write
/// moves the change time, which programs cannot set back as they can the
/// modification time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Whether the file's filesystem keeps change times, if that is known.
#[cfg(target_os = "linux")]
fn keeps_change_times(file: &std::fs::File) -> Option<bool> {
    use std::os::fd::AsRawFd;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor is open for the whole call, and `stat` is only
    // read below, after the call reports that it filled it in.
    if unsafe { libc::fstatfs(file.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    match unsafe { stat.assume_init() }.f_type as u64 & 0xffff_ffff {
        // ext, XFS, Btrfs, ZFS, F2FS, bcachefs, tmpfs, overlayfs, NFS
        0xef53 | 0x5846_5342 | 0x9123_683e | 0x2fc1_2fc1 | 0xf2f5_2010 | 0xca45_1a4e
        | 0x0102_1994 | 0x794c_7630 | 0x6969 => Some(true),
        // FAT, which reports the creation time on some kernels
        0x4d44 => Some(false),
        _ => None,
    }
}
#[cfg(not(target_os = "linux"))]
fn keeps_change_times(_: &std::fs::File) -> Option<bool> {
    None
}

/// Filesystems without change times repeat the modification time instead,
/// which a program can set back. Two equal times prove nothing there, but are
/// common elsewhere: a small cover is written within one tick of the clock.
fn change_time_counts(keeps_change_times: Option<bool>, stamp: &FileStamp) -> bool {
    keeps_change_times.unwrap_or(stamp.changed != stamp.modified)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UploadedCover {
    stamp: FileStamp,
    etag: String,
}

/// By file name, which names both the book and the contents.
type Covers = BTreeMap<String, UploadedCover>;

#[derive(Serialize, Deserialize)]
struct SavedCache {
    /// Another server version may check or tag a cover differently.
    server: String,
    covers: Covers,
}

#[derive(Default)]
pub(super) struct UploadedCovers {
    previous: Covers,
    /// Covers met by this scan. Only these are saved, which prunes the rest.
    current: Covers,
    changed: bool,
}

impl UploadedCovers {
    pub(super) fn load(covers_dir: &FsPath) -> Self {
        let path = covers_dir.join(CACHE_FILE);
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&path)
            .and_then(|file| file.take(MAX_CACHE_BYTES).read_to_end(&mut bytes));
        let saved = match read {
            Ok(_) => serde_json::from_slice::<SavedCache>(&bytes).map_err(anyhow::Error::from),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(error) => Err(error.into()),
        };
        match saved {
            Ok(saved) if saved.server == updates::current_version() => Self {
                previous: saved.covers,
                ..Self::default()
            },
            Ok(_) => Self::default(),
            Err(error) => {
                tracing::warn!("ignoring unreadable {}: {error}", path.display());
                Self::default()
            }
        }
    }

    /// `read_cover_override`, reading the file only if it may have changed
    /// since the last scan.
    pub(super) fn read(
        &mut self,
        root: &FsPath,
        book_path: &FsPath,
        book_id: &str,
        name: &str,
        now: SystemTime,
    ) -> Option<CachedCover> {
        let (file, metadata, path) = open_cover_override(root, book_path, book_id, name)?;
        let stamp = FileStamp::new(&metadata, now)
            .filter(|stamp| change_time_counts(keeps_change_times(&file), stamp));
        if let Some(known) = self.previous.remove(name) {
            if stamp.as_ref() == Some(&known.stamp) {
                let cover = CachedCover {
                    mime_type: "image/png".into(),
                    etag: known.etag.clone(),
                    path,
                    len: known.stamp.len,
                };
                self.current.insert(name.to_string(), known);
                return Some(cover);
            }
            self.changed = true;
        }
        let cover = read_open_cover(file, path, book_id, name)?;
        if let Some(stamp) = stamp.filter(|stamp| stamp.len == cover.len) {
            let etag = cover.etag.clone();
            self.current
                .insert(name.to_string(), UploadedCover { stamp, etag });
            self.changed = true;
        }
        Some(cover)
    }

    /// Failing to save costs the next scan its shortcut, never this scan.
    pub(super) async fn save(self, covers_dir: &FsPath) {
        if !self.changed && self.previous.is_empty() {
            return;
        }
        let saved = SavedCache {
            server: updates::current_version(),
            covers: self.current,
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::covers::{publish_cover, read_cover_override};

    struct Library {
        root: tempfile::TempDir,
        book: PathBuf,
        data: tempfile::TempDir,
    }

    impl Library {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let book = root.path().join("book");
            std::fs::create_dir(&book).unwrap();
            let data = tempfile::tempdir().unwrap();
            Self { root, book, data }
        }

        fn upload(&self, shade: u8) -> (String, CachedCover) {
            let mut bytes = io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                9,
                9,
                image::Rgb([shade; 3]),
            ))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
            let png = normalize_cover(&bytes.into_inner()).unwrap();
            let (name, cover, published) =
                publish_cover(self.root.path(), &self.book, "book", &png).unwrap();
            if let Some(published) = published {
                published.keep().unwrap();
            }
            // Only a filesystem known to keep change times may leave the two
            // times equal, which happens when the clock has not ticked.
            let file = std::fs::File::open(&cover.path).unwrap();
            if keeps_change_times(&file) != Some(true) {
                set_modified(&cover.path, SystemTime::now() - Duration::from_secs(60));
            }
            (name, cover)
        }

        /// One scan: the cover's tag, and whether the tag was remembered.
        async fn scan(&self, name: &str, now: SystemTime) -> (Option<String>, bool) {
            let mut covers = UploadedCovers::load(self.data.path());
            // Mark what was remembered, to tell it from what was read.
            for cover in covers.previous.values_mut() {
                cover.etag.push_str("remembered");
            }
            let cover = covers.read(self.root.path(), &self.book, "book", name, now);
            for cover in covers.current.values_mut() {
                cover.etag = cover.etag.replace("remembered", "");
            }
            covers.save(self.data.path()).await;
            let etag = cover.map(|cover| cover.etag);
            let remembered = etag
                .as_ref()
                .is_some_and(|etag| etag.contains("remembered"));
            (etag.map(|etag| etag.replace("remembered", "")), remembered)
        }

        fn saved(&self) -> usize {
            UploadedCovers::load(self.data.path()).previous.len()
        }
    }

    fn set_modified(path: &FsPath, modified: SystemTime) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
    }

    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(3600)
    }

    #[tokio::test]
    async fn an_unchanged_upload_is_read_once() {
        let library = Library::new();
        let (name, cover) = library.upload(1);
        let etag = Some(cover.etag.clone());
        // Uploaded moments ago: read every time, and not remembered.
        for _ in 0..2 {
            let scan = library.scan(&name, SystemTime::now()).await;
            assert_eq!(scan, (etag.clone(), false));
        }
        assert_eq!(library.saved(), 0);
        for remembered in [false, true, true] {
            let scan = library.scan(&name, later()).await;
            assert_eq!(scan, (etag.clone(), remembered));
        }
        let mut covers = UploadedCovers::load(library.data.path());
        let known = covers
            .read(library.root.path(), &library.book, "book", &name, later())
            .unwrap();
        let read = read_cover_override(library.root.path(), &library.book, "book", &name).unwrap();
        assert_eq!(
            (known.etag, known.len, known.path, known.mime_type),
            (read.etag, read.len, read.path, read.mime_type)
        );
        assert!(!covers.changed);
    }

    #[tokio::test]
    async fn edited_restored_replaced_and_deleted_files_are_noticed() {
        let library = Library::new();
        let (name, cover) = library.upload(1);
        let etag = Some(cover.etag.clone());
        let original = std::fs::read(&cover.path).unwrap();
        library.scan(&name, later()).await;
        assert_eq!(library.saved(), 1);

        // Same size and modification time, other bytes: no longer the upload.
        let modified = std::fs::metadata(&cover.path).unwrap().modified().unwrap();
        let mut edited = original.clone();
        *edited.last_mut().unwrap() ^= 1;
        let overwrite = |bytes: &[u8]| {
            std::thread::sleep(Duration::from_millis(50));
            std::fs::write(&cover.path, bytes).unwrap();
            set_modified(&cover.path, modified);
        };
        overwrite(&edited);
        assert_eq!(library.scan(&name, later()).await, (None, false));
        assert_eq!(library.saved(), 0);

        // Put back, it is read once more and accepted.
        overwrite(&original);
        assert_eq!(library.scan(&name, later()).await, (etag.clone(), false));
        assert_eq!(library.scan(&name, later()).await, (etag, true));

        // Another upload has another name, and the old entry goes.
        let (second, replaced) = library.upload(2);
        assert_ne!(second, name);
        let scan = library.scan(&second, later()).await;
        assert_eq!(scan, (Some(replaced.etag), false));
        assert_eq!(library.saved(), 1);

        std::fs::remove_file(&replaced.path).unwrap();
        assert_eq!(library.scan(&second, later()).await, (None, false));
        assert_eq!(library.saved(), 0);
    }

    #[tokio::test]
    async fn a_damaged_or_foreign_record_is_worked_out_again() {
        let library = Library::new();
        let (name, cover) = library.upload(1);
        library.scan(&name, later()).await;
        let path = library.data.path().join(CACHE_FILE);
        let saved = std::fs::read_to_string(&path).unwrap();
        let foreign = saved.replace(&updates::current_version(), "0.0.1");
        for contents in [&saved[..saved.len() / 2], "", "\0\0", &foreign] {
            std::fs::write(&path, contents).unwrap();
            let scan = library.scan(&name, later()).await;
            assert_eq!(scan, (Some(cover.etag.clone()), false));
            assert_eq!(library.saved(), 1);
        }
    }

    #[test]
    fn equal_times_only_matter_where_change_times_are_uncertain() {
        let stamp = |changed| FileStamp {
            len: 1,
            inode: 1,
            modified: (5, 100),
            changed,
        };
        let (same, moved) = (stamp((5, 100)), stamp((5, 101)));
        for (keeps, same_counts, moved_counts) in [
            (Some(true), true, true),
            (None, false, true),
            (Some(false), false, false),
        ] {
            assert_eq!(change_time_counts(keeps, &same), same_counts);
            assert_eq!(change_time_counts(keeps, &moved), moved_counts);
        }
    }
}

//! What a scan learned from sync maps and ebooks, kept across restarts.
//!
//! Every scan needs each map's digest and how much text each ebook holds.
//! Both mean reading the whole file, so a restarted server had to read all of
//! them again before it could show the library. Entries are used only while
//! the file is exactly the one they describe. This is derived data: anything
//! missing, unreadable or written by another server version is worked out
//! again.

use super::*;
use std::time::{Duration, SystemTime};

const CACHE_FILE: &str = "scan-cache.json";
const CACHE_FORMAT: u32 = 1;
const MAX_CACHE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CACHED_FILES: usize = 50_000;
/// A file read this soon after a change may change again without its times
/// moving, on a file system that records them coarsely. It is read once more
/// after a restart before it is saved.
const SETTLE_TIME: Duration = Duration::from_secs(5);

/// One exact state of a file. Replacing it, or writing to it, moves the
/// change time even when its size and modification time are put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileVersion {
    size: u64,
    modified: SystemTime,
    change: Option<FileChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileChange {
    device: u64,
    inode: u64,
    seconds: i64,
    nanoseconds: i64,
}

impl FileVersion {
    pub(crate) fn from_file(file: &std::fs::File, metadata: &std::fs::Metadata) -> Option<Self> {
        Self::from_metadata(metadata, super::parsed_tracks::keeps_change_times(file))
    }

    fn from_metadata(
        metadata: &std::fs::Metadata,
        keeps_change_times: Option<bool>,
    ) -> Option<Self> {
        #[cfg(unix)]
        let change = {
            use std::os::unix::fs::MetadataExt;
            let changed = (metadata.ctime(), metadata.ctime_nsec());
            let modified = (metadata.mtime(), metadata.mtime_nsec());
            if !keeps_change_times.unwrap_or(changed != modified) {
                return None;
            }
            Some(FileChange {
                device: metadata.dev(),
                inode: metadata.ino(),
                seconds: changed.0,
                nanoseconds: changed.1,
            })
        };
        #[cfg(not(unix))]
        let change = {
            let _ = keeps_change_times;
            None
        };
        Some(Self {
            size: metadata.len(),
            modified: metadata.modified().ok()?,
            change,
        })
    }

    /// Whether the file was last touched well before it was read. Without a
    /// change time a replaced file can look the same, so it never counts.
    pub(crate) fn settled_before(&self, read_at: SystemTime, settle_time: Duration) -> bool {
        let Some(limit) = read_at.checked_sub(settle_time) else {
            return false;
        };
        let changed = self.change.as_ref().and_then(|change| {
            SystemTime::UNIX_EPOCH.checked_add(Duration::new(
                u64::try_from(change.seconds).ok()?,
                u32::try_from(change.nanoseconds).ok()?,
            ))
        });
        // Times before 1970 cannot be written to the file.
        self.modified >= SystemTime::UNIX_EPOCH
            && self.modified < limit
            && changed.is_some_and(|changed| changed < limit)
    }
}

/// Everything besides the files that decides what the entries hold.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Rules {
    format: u32,
    server: String,
    mapping: u32,
    analysis: u32,
}

impl Rules {
    fn current() -> Self {
        Self {
            format: CACHE_FORMAT,
            server: updates::current_version(),
            mapping: alignment::MAPPING_REVISION,
            analysis: companions::ANALYSIS_REVISION,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SavedScan {
    rules: Rules,
    maps: BTreeMap<PathBuf, CachedSyncProbe>,
    documents: BTreeMap<PathBuf, CachedAnalysis>,
}

pub(crate) fn scan_cache_file(state: &AppState) -> PathBuf {
    state.library_identities_file.with_file_name(CACHE_FILE)
}

pub(crate) struct ScanCache {
    file: PathBuf,
    /// The file as this scan found it, to leave it alone when nothing changed.
    bytes: Vec<u8>,
}

impl ScanCache {
    /// Adds what an earlier run saved to what this one remembers.
    pub(crate) fn load(
        file: PathBuf,
        maps: SyncProbeCache,
        documents: AnalysisCache,
    ) -> (Self, SyncProbeCache, AnalysisCache) {
        let mut cache = Self {
            file,
            bytes: Vec::new(),
        };
        let Some(saved) = cache.read() else {
            return (cache, maps, documents);
        };
        let mut all_maps = SyncProbeCache::from_iter(saved.maps);
        all_maps.extend(maps);
        let mut all_documents = AnalysisCache::from_iter(saved.documents);
        all_documents.extend(documents);
        (cache, all_maps, all_documents)
    }

    fn read(&mut self) -> Option<SavedScan> {
        let read = std::fs::File::open(&self.file)
            .and_then(|file| file.take(MAX_CACHE_BYTES).read_to_end(&mut self.bytes));
        if let Err(error) = read {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!("could not read {}: {error}", self.file.display());
            }
            return None;
        }
        if self.bytes.len() as u64 == MAX_CACHE_BYTES {
            tracing::warn!("ignoring oversized {}", self.file.display());
            return None;
        }
        // Read the rules alone first: another version may shape entries
        // differently, which is expected and not worth a warning.
        #[derive(Deserialize)]
        struct Header {
            rules: Rules,
        }
        let header = serde_json::from_slice::<Header>(&self.bytes);
        if header.is_ok_and(|header| header.rules != Rules::current()) {
            return None;
        }
        match serde_json::from_slice::<SavedScan>(&self.bytes) {
            Ok(mut saved) => {
                saved.maps.retain(|_, probe| whole_map(probe));
                Some(saved)
            }
            Err(error) => {
                tracing::warn!("ignoring unreadable {}: {error}", self.file.display());
                None
            }
        }
    }

    /// The entries met by this scan, which drops those of removed files.
    pub(crate) fn contents(
        self,
        maps: &SyncProbeCache,
        documents: &AnalysisCache,
    ) -> UnsavedScanCache {
        let saved = SavedScan {
            rules: Rules::current(),
            maps: maps
                .iter()
                .filter(|(path, probe)| {
                    path.to_str().is_some()
                        && whole_map(probe)
                        && probe.version.settled_before(probe.read_at, SETTLE_TIME)
                })
                .take(MAX_CACHED_FILES)
                .map(|(path, probe)| (path.clone(), probe.clone()))
                .collect(),
            documents: documents
                .iter()
                .filter(|(path, cached)| {
                    // A document that failed to open is tried again after a
                    // restart, and pictures are never opened.
                    path.to_str().is_some()
                        && !cached.analysis.unreadable
                        && companions::is_document(path)
                        && cached.version.as_ref().is_some_and(|version| {
                            version.settled_before(cached.read_at, SETTLE_TIME)
                        })
                })
                .take(MAX_CACHED_FILES)
                .map(|(path, cached)| (path.clone(), cached.clone()))
                .collect(),
        };
        let nothing_to_save =
            self.bytes.is_empty() && saved.maps.is_empty() && saved.documents.is_empty();
        let bytes = serde_json::to_vec(&saved)
            .inspect_err(|error| {
                tracing::warn!("could not save {}: {error}", self.file.display());
            })
            .ok()
            .filter(|bytes| {
                !nothing_to_save && *bytes != self.bytes && (bytes.len() as u64) < MAX_CACHE_BYTES
            });
        UnsavedScanCache {
            file: self.file,
            bytes,
        }
    }
}

/// The digest covers the size the file had when it was opened, so the map
/// did not grow or shrink while it was read.
fn whole_map(probe: &CachedSyncProbe) -> bool {
    probe.probe.identity.map_size == probe.version.size
}

pub(crate) struct UnsavedScanCache {
    file: PathBuf,
    /// `None` when the file already says all this.
    bytes: Option<Vec<u8>>,
}

impl UnsavedScanCache {
    /// Failing to save costs the next start its shortcut, never this scan.
    pub(crate) async fn save(self) {
        if let Some(bytes) = self.bytes
            && let Err(error) = write_bytes_atomic(&self.file, &bytes).await
        {
            tracing::warn!("could not save {}: {}", self.file.display(), error.message);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::unit_tests::fake_libation_state;

    struct Shelf {
        _root: tempfile::TempDir,
        state: AppState,
        map: PathBuf,
        epub: PathBuf,
    }

    fn map_json(stamp: &str) -> String {
        format!(
            r#"{{"version":2,"generatedAt":"{stamp}","mappingRevision":{},"fragments":[]}}"#,
            alignment::MAPPING_REVISION
        )
    }

    impl Shelf {
        async fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let (state, _) = fake_libation_state(root.path());
            let folder = state.library_root.join("Book");
            std::fs::create_dir(&folder).unwrap();
            std::fs::copy(root.path().join("template.wav"), folder.join("Book.wav")).unwrap();
            let map = folder.join("Book.sync.json");
            std::fs::write(&map, map_json("1")).unwrap();
            let epub = folder.join("Book.epub");
            std::fs::write(&epub, alignment::build_test_epub_with_text("<p>a</p>", "")).unwrap();
            let shelf = Self {
                _root: root,
                state,
                map,
                epub,
            };
            shelf.restart().await;
            shelf
        }

        /// Everything the server only remembers is gone; its files are not.
        async fn restart(&self) {
            *self.state.library.write().await = LibraryState::default();
            rescan_library(&self.state).await.unwrap();
        }

        /// Saves the last scan as if it had read files left alone for an hour.
        async fn save_settled(&self) {
            let (cache, _, _) = ScanCache::load(
                scan_cache_file(&self.state),
                SyncProbeCache::new(),
                AnalysisCache::new(),
            );
            let contents = {
                let mut library = self.state.library.write().await;
                let hour = Duration::from_secs(3600);
                for probe in library.sync_probes.values_mut() {
                    probe.read_at += hour;
                }
                for analysis in library.companion_analyses.values_mut() {
                    analysis.read_at += hour;
                }
                cache.contents(&library.sync_probes, &library.companion_analyses)
            };
            contents.save().await;
        }

        fn saved(&self) -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(scan_cache_file(&self.state)).unwrap()).unwrap()
        }

        /// Marks both saved results, so a scan that uses them shows it.
        async fn save_marked(&self) -> serde_json::Value {
            self.save_settled().await;
            let mut saved = self.saved();
            let path = |path: &FsPath| path.to_str().unwrap().to_owned();
            saved["maps"][path(&self.map)]["probe"]["identity"]["mapDigest"] = "marked".into();
            saved["documents"][path(&self.epub)]["analysis"]["text_characters"] = 987_654.into();
            self.write(&saved);
            saved
        }

        fn write(&self, saved: &serde_json::Value) {
            std::fs::write(
                scan_cache_file(&self.state),
                serde_json::to_vec(saved).unwrap(),
            )
            .unwrap();
        }

        /// Whether the last scan used the marked map and the marked ebook.
        async fn used_marks(&self) -> (bool, bool) {
            let library = self.state.library.read().await;
            assert_eq!(library.books.len(), 1);
            assert!(library.books[0].sync_file.is_some());
            assert_eq!(library.books[0].companions.len(), 1);
            (
                library.sync_probes[&self.map].probe.identity.map_digest == "marked",
                library.books[0].companions[0].text_characters == Some(987_654),
            )
        }
    }

    #[tokio::test]
    async fn a_restart_reuses_maps_and_ebooks_that_did_not_change() {
        let shelf = Shelf::new().await;
        shelf.save_marked().await;
        shelf.restart().await;
        assert_eq!(shelf.used_marks().await, (true, true));
    }

    #[tokio::test]
    async fn files_replaced_with_the_same_size_and_time_are_read_again() {
        let shelf = Shelf::new().await;
        shelf.save_marked().await;
        for path in [&shelf.map, &shelf.epub] {
            let before = std::fs::metadata(path).unwrap();
            let copy = path.with_extension("new");
            std::fs::copy(path, &copy).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&copy)
                .unwrap()
                .set_modified(before.modified().unwrap())
                .unwrap();
            replace_file_blocking(&copy, path).unwrap();
            let after = std::fs::metadata(path).unwrap();
            assert_eq!(before.len(), after.len());
            assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        }
        shelf.restart().await;
        assert_eq!(shelf.used_marks().await, (false, false));
        let digest = probe_sync_map(&shelf.map, false)
            .unwrap()
            .identity
            .map_digest;
        let library = shelf.state.library.read().await;
        assert_eq!(
            library.sync_probes[&shelf.map].probe.identity.map_digest,
            digest
        );
    }

    /// Writing over a file in place keeps its inode. Only its times move.
    #[tokio::test]
    async fn a_map_rewritten_in_place_is_read_again() {
        let shelf = Shelf::new().await;
        shelf.save_marked().await;
        let before = std::fs::metadata(&shelf.map).unwrap();
        // The change time only moves once the kernel's clock has ticked.
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&shelf.map, map_json("2")).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&shelf.map)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        assert_eq!(before.len(), std::fs::metadata(&shelf.map).unwrap().len());
        shelf.restart().await;
        assert_eq!(shelf.used_marks().await, (false, true));
    }

    #[tokio::test]
    async fn entries_from_other_rules_are_worked_out_again() {
        let shelf = Shelf::new().await;
        let marked = shelf.save_marked().await;
        for (rule, value) in [
            ("format", serde_json::json!(CACHE_FORMAT + 1)),
            ("server", "0.0.1".into()),
            ("mapping", (alignment::MAPPING_REVISION + 1).into()),
            ("analysis", (companions::ANALYSIS_REVISION + 1).into()),
        ] {
            let mut saved = marked.clone();
            saved["rules"][rule] = value;
            shelf.write(&saved);
            shelf.restart().await;
            assert_eq!(shelf.used_marks().await, (false, false), "{rule}");
        }
    }

    #[tokio::test]
    async fn a_damaged_cache_never_stops_a_scan() {
        let shelf = Shelf::new().await;
        let marked = serde_json::to_vec(&shelf.save_marked().await).unwrap();
        let mut oversized = marked.clone();
        oversized.resize(MAX_CACHE_BYTES as usize + 1, b' ');
        for damaged in [
            &b""[..],
            b"{}",
            b"[]",
            b"\xff\x00",
            &marked[..marked.len() / 2],
            &oversized,
        ] {
            std::fs::write(scan_cache_file(&shelf.state), damaged).unwrap();
            shelf.restart().await;
            assert_eq!(shelf.used_marks().await, (false, false));
        }
        // Something that is not even a file cannot be read or replaced.
        std::fs::remove_file(scan_cache_file(&shelf.state)).unwrap();
        std::fs::create_dir(scan_cache_file(&shelf.state)).unwrap();
        shelf.restart().await;
        assert_eq!(shelf.used_marks().await, (false, false));
    }

    #[tokio::test]
    async fn only_settled_readable_files_still_in_the_library_are_saved() {
        let shelf = Shelf::new().await;
        // Everything was written moments before it was read. Finding it
        // unchanged later does not make that reading any safer.
        assert!(!scan_cache_file(&shelf.state).exists());
        rescan_library(&shelf.state).await.unwrap();
        assert!(!scan_cache_file(&shelf.state).exists());

        let broken = shelf.epub.with_file_name("Broken.epub");
        std::fs::write(&broken, "not an ebook").unwrap();
        shelf.restart().await;
        shelf.save_settled().await;
        let entries = |saved: &serde_json::Value, kind: &str| {
            saved[kind]
                .as_object()
                .unwrap()
                .keys()
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        };
        let saved = shelf.saved();
        assert_eq!(entries(&saved, "maps"), std::slice::from_ref(&shelf.map));
        assert_eq!(
            entries(&saved, "documents"),
            std::slice::from_ref(&shelf.epub)
        );

        // An unchanged library does not rewrite the file.
        let written = std::fs::metadata(scan_cache_file(&shelf.state)).unwrap();
        shelf.restart().await;
        let kept = std::fs::metadata(scan_cache_file(&shelf.state)).unwrap();
        assert_eq!(
            FileVersion::from_metadata(&written, Some(true)),
            FileVersion::from_metadata(&kept, Some(true))
        );

        std::fs::remove_file(&shelf.map).unwrap();
        rescan_library(&shelf.state).await.unwrap();
        let saved = shelf.saved();
        assert!(entries(&saved, "maps").is_empty());
        assert_eq!(
            entries(&saved, "documents"),
            std::slice::from_ref(&shelf.epub)
        );
    }

    #[test]
    fn synthetic_change_times_cannot_identify_unchanged_files() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let metadata = file.as_file().metadata().unwrap();
        assert!(FileVersion::from_metadata(&metadata, Some(true)).is_some());
        assert!(FileVersion::from_metadata(&metadata, Some(false)).is_none());
    }

    /// Saved results outlive the build that made them. If a value below
    /// changes, raise `ANALYSIS_REVISION` (documents) or `CACHE_FORMAT` (maps)
    /// along with it.
    #[test]
    fn saved_results_are_pinned() {
        let root = tempfile::tempdir().unwrap();
        let analyze = |name: &str, bytes: &[u8]| {
            let path = root.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let analysis = companions::analyze_document(&path, u64::MAX / 2).unwrap();
            (
                analysis.text_characters,
                analysis.image_count,
                analysis.page_count,
                analysis.unreadable,
            )
        };
        let page =
            "<h1>One</h1><p>Caf\u{e9} &amp; more<br/>text</p><img src='a.png'/><script>no</script>";
        assert_eq!(
            [
                analyze("a.epub", &alignment::build_test_epub_with_text(page, page)),
                analyze(
                    "a.pdf",
                    &companions::build_test_pdf(&[
                        companions::PdfPage::Text,
                        companions::PdfPage::Image,
                        companions::PdfPage::Text,
                    ]),
                ),
                analyze("a.html", page.as_bytes()),
                analyze("a.txt", page.as_bytes()),
            ],
            [
                (40, 1, None, false),
                (94, 1, Some(3), false),
                (20, 1, None, false),
                (80, 0, None, false),
            ]
        );

        let map = root.path().join("a.sync.json");
        std::fs::write(&map, r#"{"generatedAt":"1","fragments":[1]}"#).unwrap();
        let probe = probe_sync_map(&map, true).unwrap();
        assert!(probe.outdated);
        assert_eq!(
            probe.identity,
            sync_report::MapIdentity {
                map_generated_at: Some("1".into()),
                map_size: 35,
                map_digest: "e989d3b03824dd0c6009983594a8e86e87a44157b9f580f30950d720702ff782"
                    .into(),
            }
        );
    }

    /// The fixtures above cannot show every change to the parsers. If this
    /// fails and the edit can change what any document yields, raise
    /// `ANALYSIS_REVISION`. Then update the digest.
    #[test]
    fn editing_a_document_parser_asks_whether_saved_analyses_still_hold() {
        let mut digest = Sha256::new();
        for source in [
            include_str!("../../crates/alignment/src/epub.rs"),
            include_str!("../../../../crates/pdf-inspect/src/cmap.rs"),
            include_str!("../../../../crates/pdf-inspect/src/content.rs"),
            include_str!("../../../../crates/pdf-inspect/src/document.rs"),
            include_str!("../../../../crates/pdf-inspect/src/filters.rs"),
            include_str!("../../../../crates/pdf-inspect/src/lexer.rs"),
            include_str!("../../../../crates/pdf-inspect/src/lib.rs"),
        ] {
            digest.update(source.replace("\r\n", "\n"));
        }
        assert_eq!(companions::ANALYSIS_REVISION, 1);
        assert_eq!(
            hex_digest(digest.finalize()),
            "e39ad9e9ed706e92e0bce8bb69eedd08ea59583fd295eea52e6be59cda78bd5e"
        );
    }
}

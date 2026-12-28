//! Audiobook library scanning, stable identity resolution, metadata/chapter
//! extraction, cover caching, and catalogue HTTP endpoints.

use crate::*;
pub(crate) use operalibre_audio::FFMPEG_TRACK_INPUT_OPTIONS;

mod api;
mod cover_cache;
mod cue;
mod identity;
mod metadata;
mod parsed_tracks;
mod scan;
mod scan_cache;
#[cfg(test)]
mod tests;

pub(crate) use api::*;
pub(crate) use cover_cache::*;
pub(crate) use cue::{MAX_CUE_BYTES, is_cue_sheet, prepare_uploaded_cues};
pub(crate) use identity::*;
pub(crate) use metadata::*;
#[cfg(all(test, unix))]
pub(crate) use parsed_tracks::plant_parsed_tracks;
pub(crate) use scan::*;
pub(crate) use scan_cache::*;

pub(crate) const AUDIO_EXTENSIONS: &[&str] = &[
    "aac", "aiff", "flac", "m4a", "m4b", "mp3", "mp4", "ogg", "opus", "wav",
];

pub(crate) const SYNC_SIDECAR_SUFFIX: &str = ".sync.json";
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct MetadataOverrideStore {
    pub(crate) books: HashMap<String, BookMetadataOverride>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookMetadataOverride {
    pub(crate) ebook_file_name: Option<String>,
    pub(crate) cover_file_name: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) narrator: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) genres: Option<Vec<String>>,
    pub(crate) published_date: Option<String>,
    pub(crate) publisher: Option<String>,
    pub(crate) series: Option<String>,
    pub(crate) series_position: Option<String>,
    pub(crate) tags: Option<Vec<BookTag>>,
    pub(crate) asin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sync_language: Option<String>,
}

pub(crate) type PlaybackBooks = Arc<std::sync::Mutex<Vec<(u64, Arc<Book>)>>>;

#[derive(Default, Clone)]
pub(crate) struct LibraryState {
    /// Verified copies keep the packet revision already held by connected players.
    pub(crate) packet_revisions: Arc<HashMap<u64, u64>>,
    /// Stamped so the library listing can tell an unchanged catalogue apart
    /// without serializing it.
    pub(crate) books: Versioned<Vec<Book>>,
    /// O(1) index from `book.id` to position in `books`.
    pub(crate) book_indices: HashMap<String, usize>,
    pub(crate) playback_books: PlaybackBooks,
    pub(crate) book_paths: HashMap<String, PathBuf>,
    pub(crate) track_paths: HashMap<String, PathBuf>,
    pub(crate) reading_paths: HashMap<String, PathBuf>,
    pub(crate) companion_analyses: AnalysisCache,
    pub(crate) sync_probes: SyncProbeCache,
    pub(crate) sync_paths: HashMap<String, PathBuf>,
    /// Advances when a scan publishes maps, even if the visible books are unchanged.
    pub(crate) sync_scan_generation: u64,
    pub(crate) cover_art: HashMap<String, CachedCover>,
    pub(crate) embedded_cover_art: HashMap<String, CachedCover>,
    pub(crate) startup_scan_pending: bool,
    pub(crate) catalogue_ready: bool,
    pub(crate) catalogue_error: bool,
}

impl LibraryState {
    pub(crate) fn rebuild_book_indices(&mut self) {
        self.book_indices.clear();
        self.book_indices.reserve(self.books.len());
        for (index, book) in self.books.iter().enumerate() {
            self.book_indices.entry(book.id.clone()).or_insert(index);
        }
    }

    pub(crate) fn book_index(&self, book_id: &str) -> Option<usize> {
        if self.book_indices.len() == self.books.len() {
            return self
                .book_indices
                .get(book_id)
                .copied()
                .filter(|&index| self.books.get(index).is_some_and(|book| book.id == book_id));
        }
        self.books
            .iter()
            .position(|candidate| candidate.id == book_id)
    }

    pub(crate) fn book(&self, book_id: &str) -> Result<&Book, ApiError> {
        self.book_index(book_id)
            .and_then(|index| self.books.get(index))
            .ok_or(ApiError::not_found("Book not found"))
    }

    /// Share immutable snapshots across checkpoints until the catalogue changes.
    pub(crate) fn playback_book(&self, id: &str) -> Result<Arc<Book>, ApiError> {
        let stamp = self.books.stamp();
        let mut recent = self.playback_books.lock().unwrap();
        recent.retain(|(version, _)| *version == stamp);
        if let Some((_, book)) = recent.iter().find(|(_, book)| book.id == id) {
            return Ok(Arc::clone(book));
        }
        let book = Arc::new(self.book(id)?.clone());
        if recent.len() == 8 {
            recent.remove(0);
        }
        recent.push((stamp, Arc::clone(&book)));
        Ok(book)
    }

    pub(crate) fn book_mut(&mut self, book_id: &str) -> Result<&mut Book, ApiError> {
        let index = self
            .book_index(book_id)
            .ok_or(ApiError::not_found("Book not found"))?;
        self.books
            .get_mut(index)
            .ok_or(ApiError::not_found("Book not found"))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CachedCover {
    pub(crate) mime_type: String,
    pub(crate) etag: String,
    pub(crate) path: PathBuf,
    pub(crate) len: u64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibraryIdentityStore {
    #[serde(default)]
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) books: Vec<BookIdentity>,
    #[serde(default)]
    pub(crate) fingerprint_cache: BTreeMap<String, BTreeMap<String, CachedFingerprint>>,
    #[serde(default)]
    pub(crate) scan_counter: u64,
    #[serde(default)]
    pub(crate) manifests: BTreeMap<String, RootManifest>,
    #[serde(default)]
    pub(crate) pending_shrink: BTreeMap<String, PendingShrink>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingShrink {
    pub(crate) book_count: usize,
    #[serde(default)]
    pub(crate) signature: String,
    pub(crate) observations: u32,
}

pub(crate) const SHRINK_CONFIRMATIONS: u32 = 3;

pub(crate) const DEFAULT_ROOT_ID: &str = "default";

pub(crate) const IDENTITY_FORMAT_VERSION: u32 = 1;

pub(super) const MAX_FINGERPRINT_HISTORY: usize = 8;
pub(super) const LAYOUT_DURATION_TOLERANCE: f64 = 0.01;
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RootManifest {
    #[serde(default)]
    pub(crate) book_fingerprints: Vec<String>,
    #[serde(default)]
    pub(crate) scan: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityPath {
    pub(crate) root_id: String,
    pub(crate) relative_path: String,
}

impl IdentityPath {
    pub(crate) fn new(root_id: &str, relative_path: &str) -> Self {
        Self {
            root_id: root_id.to_string(),
            relative_path: relative_path.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CachedFingerprint {
    pub(crate) fingerprint: String,
    pub(crate) size: u64,
    pub(crate) modified_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookIdentity {
    pub(crate) fingerprint: String,
    #[serde(default)]
    pub(crate) fingerprint_history: Vec<String>,
    pub(crate) book_id: String,
    #[serde(default)]
    pub(crate) paths: Vec<IdentityPath>,
    #[serde(default)]
    pub(crate) tracks: Vec<TrackIdentity>,
    #[serde(default)]
    pub(crate) last_seen_scan: u64,
    #[serde(default)]
    pub(crate) track_count: usize,
    #[serde(default)]
    pub(crate) duration_seconds: Option<f64>,
    #[serde(default)]
    pub(crate) added_at: u64,
}

impl BookIdentity {
    pub(crate) fn matches_fingerprint(&self, fingerprint: &str) -> bool {
        self.fingerprint == fingerprint
            || self
                .fingerprint_history
                .iter()
                .any(|candidate| candidate == fingerprint)
    }

    pub(crate) fn record_fingerprint(&mut self, fingerprint: &str) {
        if self.fingerprint == fingerprint {
            return;
        }
        let previous = std::mem::replace(&mut self.fingerprint, fingerprint.to_string());
        self.fingerprint_history
            .retain(|candidate| candidate != &previous && candidate != fingerprint);
        self.fingerprint_history.push(previous);
        let excess = self
            .fingerprint_history
            .len()
            .saturating_sub(MAX_FINGERPRINT_HISTORY);
        self.fingerprint_history.drain(..excess);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrackIdentity {
    pub(crate) fingerprint: String,
    pub(crate) track_id: String,
    #[serde(default)]
    pub(crate) paths: Vec<IdentityPath>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Track {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) file_name: String,
    pub(crate) index: usize,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) stream_url: String,
    pub(crate) chapters: Vec<Chapter>,
    pub(crate) metadata: MetadataSummary,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Book {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) narrator: Option<String>,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) track_count: usize,
    pub(crate) cover_art_url: Option<String>,
    pub(crate) has_cover_override: bool,
    pub(crate) cover_art_content_type: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) tags: Vec<BookTag>,
    pub(crate) published_date: Option<String>,
    pub(crate) asin: Option<String>,
    pub(crate) added_at: String,
    pub(crate) reading_file: Option<ReadingFile>,
    pub(crate) companions: Vec<CompanionFile>,
    pub(crate) sync_file: Option<SyncFile>,
    pub(crate) chapters: Vec<Chapter>,
    pub(crate) metadata: MetadataSummary,
    pub(crate) tracks: Vec<Track>,
    pub(crate) progress: Option<BookProgress>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) shared_progress: Vec<SharedProgress>,
    pub(crate) volume_gain: f64,
    pub(crate) volume_gain_source: VolumeGainSource,
    pub(crate) auto_volume: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) audio_analysis: Option<AudioAnalysis>,
    #[serde(skip)]
    pub(crate) audio_fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookTag {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) position: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadingFile {
    pub(crate) id: String,
    pub(crate) file_name: String,
    pub(crate) extension: String,
    pub(crate) content_type: String,
    pub(crate) url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncFile {
    pub(crate) readalong_export_url: String,
    pub(crate) outdated: bool,
    pub(crate) file_name: String,
    pub(crate) source: String,
    pub(crate) url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) quality: Option<sync_report::SyncQuality>,
    #[serde(skip)]
    pub(crate) report_current: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Chapter {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) track_id: String,
    pub(crate) track_index: usize,
    pub(crate) start_seconds: f64,
    pub(crate) end_seconds: Option<f64>,
    pub(crate) source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[derive(PartialEq)]
pub(crate) struct MetadataSummary {
    pub(crate) album: Option<String>,
    pub(crate) subtitle: Option<String>,
    pub(crate) publisher: Option<String>,
    pub(crate) published_date: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) language: Option<String>,
    pub(crate) series: Option<String>,
    pub(crate) series_position: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) raw_fields: Vec<MetadataField>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(PartialEq)]
pub(crate) struct MetadataField {
    pub(crate) key: String,
    pub(crate) value: String,
    pub(crate) description: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct EmbeddedImage {
    pub(crate) mime_type: String,
    pub(crate) data: Vec<u8>,
    pub(crate) etag: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookMetadataUpdate {
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) narrator: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) published_date: Option<String>,
    pub(crate) publisher: Option<String>,
    pub(crate) series: Option<String>,
    pub(crate) series_position: Option<String>,
    #[serde(default)]
    pub(crate) tags: Option<Vec<BookTag>>,
    pub(crate) asin: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct TrackMetadata {
    pub(crate) title: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) narrator: Option<String>,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) asin: Option<String>,
    pub(crate) chapters: Vec<ParsedChapter>,
    #[serde(skip)]
    pub(crate) cover_art: Option<NormalizedCover>,
    /// The whole file was read, so parsing it again would find the same.
    #[serde(skip)]
    pub(crate) complete: bool,
    pub(crate) summary: MetadataSummary,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct ParsedChapter {
    pub(crate) title: String,
    pub(crate) start_seconds: f64,
    pub(crate) end_seconds: Option<f64>,
    pub(crate) source: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListBooksQuery {
    pub(crate) limit: Option<usize>,
    pub(crate) cursor: Option<String>,
}

//! EPUB parsing, transcript construction, speech-recognition reconciliation,
//! and chapter/track scope matching for follow-along sync maps.

use serde::{Deserialize, Serialize};

mod epub;
mod labels;
mod recognition;
mod scopes;
#[cfg(test)]
mod tests;
mod timeline;
mod transcript;

#[cfg(test)]
pub use epub::parse_epub;
pub(crate) use epub::{EPUB_TEXT_BYTES, parse_epub_archive_within};
pub use epub::{
    EpubDocument, SpineSection, TocEntry, html_to_text, parse_epub_archive, parse_epub_file,
};
#[cfg(test)]
pub(crate) use epub::{
    build_test_epub, build_test_epub_in_language, build_test_epub_with_chapters,
    build_test_epub_with_text,
};

#[cfg(test)]
pub use labels::{label_match_score, parse_label};
pub use recognition::{
    RecognizedWord, find_recovery_anchor, find_window_anchor, interrupted_passages,
    recognition_anchor_count, recognition_misses_ending, recognition_misses_opening,
    recognition_needs_retry, recognized_runs_in_text, recognized_words, reconcile_sentence_starts,
    reconcile_word_clocks, recovery_clock_retry_start, splice_recognition,
    unheard_interruption_endings,
};
#[cfg(test)]
pub use scopes::{
    ChapterScope, LABEL_MATCH_THRESHOLD, TrackScope, align_labels, build_chapter_scopes,
    match_in_order,
};
pub use scopes::{build_chapter_scopes_with_sections, build_track_scopes};
pub use timeline::{
    TimelineEntry, fragments_from_timeline, parse_timeline, recover_zero_duration_sentences,
};
pub use transcript::{Transcript, build_transcript, skip_whitespace_utf16, utf16_to_byte_index};

/// Source files hashed into sync checkpoints so any alignment change
/// invalidates stale checkpoint state.
pub(crate) const SOURCE_FINGERPRINT_PARTS: &[&str] = &[
    include_str!("mod.rs"),
    include_str!("epub.rs"),
    include_str!("../../../../crates/epub-text/src/lib.rs"),
    include_str!("transcript.rs"),
    include_str!("timeline.rs"),
    include_str!("recognition.rs"),
    include_str!("scopes.rs"),
    include_str!("labels.rs"),
];

pub const SYNC_MAP_VERSION: u32 = 2;

pub const MAPPING_REVISION: u32 = 1;

pub const PRECISION_SENTENCE: &str = "sentence";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMap {
    pub version: u32,
    #[serde(default)]
    pub mapping_revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<String>,
    pub fragments: Vec<SyncFragment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovery_gaps: Vec<RecoveryGap>,
}

impl SyncMap {
    pub(crate) async fn read(path: std::path::PathBuf) -> anyhow::Result<Self> {
        tokio::task::spawn_blocking(move || {
            Ok(serde_json::from_slice(
                &crate::sync_report::read_sync_map_file(&path)?,
            )?)
        })
        .await?
    }

    pub(crate) fn is_sentence_precise(&self) -> bool {
        self.precision
            .as_deref()
            .is_none_or(|precision| precision == PRECISION_SENTENCE)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryGap {
    pub start_seconds: f64,
    pub end_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFragment {
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub href: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTiming>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordTiming(pub f64, pub f64, pub u32, pub u32);

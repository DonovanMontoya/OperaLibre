use serde::{Deserialize, Deserializer, Serialize};

fn deserialize_description<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Ok(
        Option::<String>::deserialize(deserializer)?.and_then(|value| {
            let text = if value.contains(['<', '&']) {
                let has_markup = value.match_indices('<').any(|(index, _)| {
                    value.as_bytes().get(index + 1).is_some_and(|byte| {
                        byte.is_ascii_alphabetic() || matches!(byte, b'/' | b'!')
                    })
                });
                let fragment = dom_query::Document::fragment(value);
                if has_markup {
                    fragment
                        .select("script, style, template, noscript")
                        .remove();
                    fragment.formatted_text().to_string()
                } else {
                    fragment.text().to_string()
                }
            } else {
                value
            };
            let text = text
                .replace(['\u{a0}', '\u{202f}'], " ")
                .replace("&nbsp;", " ");
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }),
    )
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataField {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSummary {
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub published_date: Option<String>,
    #[serde(default, deserialize_with = "deserialize_description")]
    pub description: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub series: Option<String>,
    #[serde(default)]
    pub series_position: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub raw_fields: Vec<MetadataField>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub id: String,
    pub title: String,
    pub track_id: String,
    pub track_index: usize,
    pub start_seconds: f64,
    #[serde(default)]
    pub end_seconds: Option<f64>,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub title: String,
    pub file_name: String,
    pub index: usize,
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    pub stream_url: String,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub metadata: MetadataSummary,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookTag {
    pub name: String,
    #[serde(default)]
    pub position: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingFile {
    pub id: String,
    pub file_name: String,
    pub extension: String,
    pub content_type: String,
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionFile {
    pub id: String,
    pub file_name: String,
    pub extension: String,
    pub content_type: String,
    pub url: String,
    pub kind: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub page_count: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncQuality {
    pub grade: String,
    #[serde(default)]
    pub flagged: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFile {
    pub file_name: String,
    #[serde(default)]
    pub source: String,
    pub url: String,
    #[serde(default)]
    pub outdated: Option<bool>,
    #[serde(default)]
    pub quality: Option<SyncQuality>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookProgress {
    pub status: String,
    #[serde(default)]
    pub finished_override: Option<bool>,
    #[serde(default)]
    pub book_position_seconds: f64,
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub remaining_seconds: Option<f64>,
    #[serde(default)]
    pub percent_complete: Option<f64>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedProgress {
    pub user_id: String,
    pub username: String,
    pub status: String,
    #[serde(default)]
    pub percent_complete: Option<f64>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioAnalysis {
    pub integrated_lufs: f64,
    pub true_peak_dbtp: f64,
    #[serde(default)]
    pub track_spread_lu: Option<f64>,
    #[serde(default)]
    pub channel_imbalance_db: Option<f64>,
    #[serde(default)]
    pub louder_channel: Option<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    pub suggested_gain: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub narrator: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub track_count: usize,
    #[serde(default)]
    pub cover_art_url: Option<String>,
    #[serde(default)]
    pub cover_art_content_type: Option<String>,
    #[serde(default, deserialize_with = "deserialize_description")]
    pub description: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub tags: Vec<BookTag>,
    #[serde(default)]
    pub published_date: Option<String>,
    #[serde(default)]
    pub asin: Option<String>,
    #[serde(default)]
    pub added_at: String,
    #[serde(default)]
    pub reading_file: Option<ReadingFile>,
    #[serde(default)]
    pub companions: Vec<CompanionFile>,
    #[serde(default)]
    pub sync_file: Option<SyncFile>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub metadata: MetadataSummary,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub progress: Option<BookProgress>,
    #[serde(default)]
    pub shared_progress: Vec<SharedProgress>,
    #[serde(default)]
    pub volume_gain: Option<f64>,
    #[serde(default)]
    pub volume_gain_source: Option<String>,
    #[serde(default)]
    pub auto_volume: Option<bool>,
    #[serde(default)]
    pub audio_analysis: Option<AudioAnalysis>,
}

impl Book {
    pub fn total_duration(&self) -> f64 {
        if let Some(d) = self.duration_seconds.filter(|d| d.is_finite() && *d > 0.0) {
            return d;
        }
        let sum: f64 = self
            .tracks
            .iter()
            .filter_map(|t| t.duration_seconds)
            .filter(|d| d.is_finite() && *d > 0.0)
            .sum();
        if sum > 0.0 {
            return sum;
        }
        self.chapters
            .last()
            .and_then(|c| c.end_seconds)
            .unwrap_or(0.0)
    }

    pub fn progress_fraction(&self) -> f32 {
        let Some(p) = &self.progress else {
            return 0.0;
        };
        if p.status == "finished" {
            return 1.0;
        }
        if let Some(pct) = p.percent_complete {
            return (pct as f32 / 100.0).clamp(0.0, 1.0);
        }
        let total = self.total_duration();
        if total > 0.0 {
            (p.book_position_seconds / total).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }

    pub fn is_finished(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|p| p.status == "finished")
    }

    pub fn is_in_progress(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|p| p.status == "inProgress")
    }

    pub fn position_seconds(&self) -> f64 {
        self.progress
            .as_ref()
            .map_or(0.0, |p| p.book_position_seconds.max(0.0))
    }

    pub fn remaining_seconds(&self) -> f64 {
        if let Some(r) = self.progress.as_ref().and_then(|p| p.remaining_seconds) {
            return r.max(0.0);
        }
        (self.total_duration() - self.position_seconds()).max(0.0)
    }

    pub fn series_name(&self) -> Option<&str> {
        self.metadata
            .series
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn series_label(&self) -> Option<String> {
        let name = self.series_name()?;
        match self
            .metadata
            .series_position
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(pos) => Some(format!("{name} · Book {pos}")),
            None => Some(name.to_owned()),
        }
    }

    pub fn display_author(&self) -> &str {
        self.author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown Author")
    }

    pub fn display_description(&self) -> Option<&str> {
        [
            self.description.as_deref(),
            self.metadata.description.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .find(|text| {
            let normalized = text.to_lowercase();
            let echoes = |label: &str| label.trim().to_lowercase() == normalized;
            !echoes(&self.title)
                && !self.tracks.iter().any(|track| echoes(&track.title))
                && !self.chapters.iter().any(|chapter| echoes(&chapter.title))
        })
    }

    /// Cumulative start time of each track inside the whole book.
    pub fn track_start_offset(&self, track_index: usize) -> f64 {
        self.tracks
            .iter()
            .take(track_index)
            .filter_map(|t| t.duration_seconds)
            .filter(|d| d.is_finite() && *d > 0.0)
            .sum()
    }

    /// Map a whole-book position (in seconds) to `(track_index, track_position_seconds)`.
    pub fn locate_track(&self, book_seconds: f64) -> (usize, f64) {
        if self.tracks.is_empty() {
            return (0, 0.0);
        }
        let target = book_seconds.max(0.0);
        let mut cursor = 0.0;
        for (i, track) in self.tracks.iter().enumerate() {
            let dur = track.duration_seconds.unwrap_or(0.0).max(0.0);
            if i + 1 == self.tracks.len() || dur <= 0.0 || target < cursor + dur {
                return (i, (target - cursor).max(0.0));
            }
            cursor += dur;
        }
        (self.tracks.len() - 1, 0.0)
    }

    /// Index of the chapter active at `book_seconds`.
    pub fn chapter_index_at(&self, book_seconds: f64) -> Option<usize> {
        if self.chapters.is_empty() {
            return None;
        }
        let pos = book_seconds.max(0.0) + 0.25;
        let mut found = 0;
        for (i, ch) in self.chapters.iter().enumerate() {
            if ch.start_seconds <= pos {
                found = i;
            } else {
                break;
            }
        }
        Some(found)
    }

    pub fn chapter_at(&self, book_seconds: f64) -> Option<&Chapter> {
        self.chapter_index_at(book_seconds)
            .and_then(|i| self.chapters.get(i))
    }

    pub fn chapter_end(&self, chapter_index: usize) -> f64 {
        if let Some(end) = self
            .chapters
            .get(chapter_index)
            .and_then(|c| c.end_seconds)
            .filter(|e| e.is_finite() && *e > 0.0)
        {
            return end;
        }
        if let Some(next) = self.chapters.get(chapter_index + 1) {
            return next.start_seconds;
        }
        self.total_duration()
    }

    pub fn effective_gain(&self) -> f32 {
        if let Some(g) = self.volume_gain.filter(|v| v.is_finite() && *v > 0.0) {
            return g as f32;
        }
        if self.auto_volume.unwrap_or(false)
            && let Some(a) = &self.audio_analysis
            && a.suggested_gain.is_finite()
            && a.suggested_gain > 0.0
        {
            return a.suggested_gain as f32;
        }
        1.0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub is_admin: bool,
    #[serde(default)]
    pub is_owner: bool,
    #[serde(default)]
    pub share_progress: Option<bool>,
    #[serde(default)]
    pub announce_finishes: Option<bool>,
    #[serde(default)]
    pub notify_finishes: Option<bool>,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub setup_required: bool,
    #[serde(default)]
    pub setup_token_required: bool,
    #[serde(default)]
    pub setup_local_only: bool,
    #[serde(default)]
    pub user: Option<AuthUser>,
    #[serde(default)]
    pub media_token: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub token: String,
    #[serde(default)]
    pub media_token: Option<String>,
    pub user: AuthUser,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub server_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub book_id: String,
    pub track_id: String,
    pub position_seconds: f64,
    pub book_position_seconds: f64,
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub accepted: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressWritePayload {
    pub track_id: String,
    pub position_seconds: f64,
    pub book_position_seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    pub sent_at_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub intentional_seek: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub intentional_regression: bool,
    pub tz_offset_minutes: i32,
    pub speed: f64,
    pub client: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionWritePayload {
    pub finished: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_position_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tz_offset_minutes: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub book_id: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipList {
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub can_export_audio: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterNote {
    pub index: usize,
    pub title: String,
    pub start_seconds: f64,
    #[serde(default)]
    pub end_seconds: Option<f64>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub synopsis: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub people: Vec<String>,
    #[serde(default)]
    pub terms: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookChapterNotes {
    pub book_id: String,
    #[serde(default)]
    pub chapters: Vec<ChapterNote>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreakDay {
    pub date: String,
    pub minutes: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRecentBook {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub cover_art_url: Option<String>,
    pub hours_read: f64,
    pub finished: bool,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileStats {
    #[serde(default)]
    pub total_hours_read: f64,
    #[serde(default)]
    pub books_finished: u64,
    #[serde(default)]
    pub total_tracks_completed: u64,
    #[serde(default)]
    pub current_streak_days: u64,
    #[serde(default)]
    pub longest_streak_days: u64,
    #[serde(default)]
    pub avg_daily_minutes: f64,
    #[serde(default)]
    pub last_listened_at: Option<String>,
    #[serde(default)]
    pub favorite_narrator: Option<String>,
    #[serde(default)]
    pub favorite_genre: Option<String>,
    #[serde(default)]
    pub days_active: u64,
    #[serde(default)]
    pub member_since: String,
    #[serde(default)]
    pub streak_calendar: Vec<StreakDay>,
    #[serde(default)]
    pub recent_books: Vec<ProfileRecentBook>,
    #[serde(default)]
    pub measuring_since: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishEvent {
    pub id: String,
    pub user_id: String,
    pub username: String,
    pub book_id: String,
    pub book_title: String,
    pub finished_at: String,
    #[serde(default)]
    pub unseen: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishFeed {
    #[serde(default)]
    pub entries: Vec<FinishEvent>,
    #[serde(default)]
    pub unseen_count: usize,
    #[serde(default)]
    pub latest_id: Option<String>,
}

/// Format seconds as `H:MM:SS` or `MM:SS` for transport readouts and chapter timestamps.
pub fn format_clock(seconds: f64) -> String {
    let secs = seconds.max(0.0).floor() as u64;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Format seconds as human-readable length like `12h 34m` or `42m`.
pub fn format_duration_human(seconds: f64) -> String {
    let mins = (seconds.max(0.0) / 60.0).round() as u64;
    let h = mins / 60;
    let m = mins % 60;
    if h > 0 && m > 0 {
        format!("{h}h {m}m")
    } else if h > 0 {
        format!("{h}h")
    } else if mins > 0 {
        format!("{m}m")
    } else {
        "< 1m".to_owned()
    }
}

/// OperaLibre canonical playback speed presets (kept in parity with web & iOS CarPlay).
pub const SPEED_PRESETS: [f32; 6] = [0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
pub const SPEED_MIN: f32 = 0.75;
pub const SPEED_MAX: f32 = 2.0;
pub const SPEED_STEP: f32 = 0.05;

pub fn normalize_speed(value: f32) -> f32 {
    if !value.is_finite() {
        return 1.0;
    }
    let clamped = value.clamp(SPEED_MIN, SPEED_MAX);
    let steps = ((clamped - SPEED_MIN) / SPEED_STEP).round();
    ((SPEED_MIN + steps * SPEED_STEP) * 100.0).round() / 100.0
}

pub fn format_speed(speed: f32) -> String {
    let s = normalize_speed(speed);
    let formatted = format!("{s:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}×")
}

#[cfg(test)]
mod description_tests {
    use super::Book;
    use serde_json::json;

    #[test]
    fn imported_descriptions_render_paragraphs_and_entities_as_text() {
        let book: Book = serde_json::from_value(json!({
            "id": "fixture",
            "title": "The Library",
            "description": "<p><b>Maps &amp; legends.</b></p><p>Who&#39;s there?<br />Wait&hellip;</p><script>discard me</script>"
        }))
        .unwrap();

        assert_eq!(
            book.display_description(),
            Some("Maps & legends.\n\nWho's there?\nWait…")
        );
    }

    #[test]
    fn a_blank_or_track_title_description_can_use_metadata_instead() {
        for description in ["<p>&nbsp;</p>", "&amp;nbsp;", "<b>Opening Credits</b>"] {
            let book: Book = serde_json::from_value(json!({
                "id": "fixture",
                "title": "The Library",
                "description": description,
                "tracks": [{"id": "one", "title": "Opening Credits", "fileName": "one.m4b", "index": 0, "streamUrl": "/audio/one"}],
                "metadata": {"description": "First paragraph.\n\nThen &quot;second&quot;."}
            }))
            .unwrap();

            assert_eq!(
                book.display_description(),
                Some("First paragraph.\n\nThen \"second\".")
            );
        }
    }
}

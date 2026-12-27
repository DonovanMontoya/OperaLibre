//! A quick listen before a long run: a book paired with an unrelated EPUB
//! would otherwise be worked through to the end, for hours, and then fail.

use crate::*;

use super::*;

/// A shorter book fails soon enough on its own.
const MIN_SECONDS: f64 = 30.0 * 60.0;
const SAMPLES: usize = 12;
const SAMPLE_SECONDS: f64 = 20.0;
/// Fewer words than this in a sample is music, a pause or noise.
const CLEAR_WORDS: usize = 25;
/// Samples that may be unclear before nothing is concluded.
const UNCLEAR_SAMPLES: usize = 3;
/// One sample with this share of its four-word runs in the EPUB settles that
/// the two belong together. Twenty seconds of another book reach it about once
/// in a hundred samples, and a recording with a quarter of its words misheard
/// reaches it nearly always.
const RELATED_RUNS: f64 = 0.15;
/// So do two of the EPUB's names of people or places. Another translation or
/// a retelling has the names without the wording.
const RELATED_NAMES: usize = 2;

pub(super) const WRONG_TEXT: &str = "The narration does not match this EPUB. Short samples from all over the audiobook have almost nothing in common with the EPUB’s text, so it looks like a different book. Check the EPUB, or start the sync again to go ahead with this one anyway.";

impl Aligner<'_> {
    /// Whether the narration is clearly not of `epub`, from a few seconds of
    /// it in many places. Any doubt, or any trouble finding out, is a no.
    pub(super) async fn hears_another_book(
        &self,
        epub: &alignment::EpubDocument,
        tracks: &[SyncTrackInput],
    ) -> bool {
        // Only the add-on's recognizer mishears few enough words to judge by.
        let (Some(ffmpeg), true, Some(language)) = (
            self.ffmpeg_path,
            self.recognizer.is_some() && parakeet_model(self.recognition.model).is_some(),
            self.recognition.language.as_deref(),
        ) else {
            return false;
        };
        let Some(total) = tracks
            .iter()
            .map(|track| track.duration_seconds)
            .sum::<Option<f64>>()
            .filter(|seconds| *seconds >= MIN_SECONDS)
        else {
            return false;
        };
        let book =
            alignment::BookWords::new(epub.sections.iter().map(|section| section.text.as_str()));
        let mut names = HashSet::new();
        let mut unclear = 0;
        // Five apart visits all twelve, starting in the middle, where a book
        // that does match is known after one sample.
        for sample in (0..SAMPLES).map(|turn| (SAMPLES / 2 + turn * 5) % SAMPLES) {
            let mut at = total * (sample as f64 + 0.5) / SAMPLES as f64;
            let Some((track, seconds)) = tracks.iter().find_map(|track| {
                let seconds = track.duration_seconds?;
                if at < seconds {
                    return Some((track, seconds));
                }
                at -= seconds;
                None
            }) else {
                return false;
            };
            let start = at.min((seconds - SAMPLE_SECONDS).max(0.0));
            let Ok(audio) = self
                .slice(
                    ffmpeg,
                    &track.path,
                    start,
                    (start + SAMPLE_SECONDS).min(seconds),
                    0,
                    sample,
                    "sample",
                )
                .await
            else {
                return false;
            };
            let heard = self
                .transcribe(
                    &audio,
                    0,
                    &format!("{sample}-sample"),
                    self.recognition.model,
                )
                .await;
            let _ = fs::remove_file(audio).await;
            let Ok(heard) = heard else {
                return false;
            };
            names.extend(book.names_in(&heard));
            if names.len() >= RELATED_NAMES {
                return false;
            }
            if heard.len() < CLEAR_WORDS {
                unclear += 1;
                if unclear > UNCLEAR_SAMPLES {
                    return false;
                }
            } else if book.share_of_runs(&heard) >= RELATED_RUNS {
                return false;
            }
        }
        // Words heard in the wrong language are in no text, yet the languages
        // may be all that differs.
        let track = &tracks[tracks.len() / 2];
        let scope = SyncAlignmentScope {
            track_index: tracks.len() / 2,
            section_range: 0..0,
            audio_range: None,
            time_offset_seconds: 0.0,
            label: String::new(),
        };
        matches!(
            self.detect_language(&scope, track, 0).await,
            Ok(Some((heard, _))) if sync_report::same_language(&heard, language)
        )
    }
}

/// Whether the owner has already been told that this book's EPUB does not
/// match, and is syncing it all the same.
pub(super) async fn already_told(state: &AppState, book_id: &str) -> bool {
    state.jobs.read().await.values().any(|job| {
        job.kind == SYNC_GENERATE_JOB_KIND
            && job.target_id.as_deref() == Some(book_id)
            && finished_sync_result(job)
            && job.cause == Some(sync_report::Cause::EditionMismatch)
    })
}

use crate::updates::SyncAddonRuntime;
use crate::*;

use super::*;

pub(crate) fn scope_transcript(
    epub: &alignment::EpubDocument,
    scope: &SyncAlignmentScope,
) -> alignment::Transcript {
    alignment::build_transcript(&epub.sections[scope.section_range.clone()])
}

pub(crate) struct ScopePlan {
    pub(crate) scopes: Vec<SyncAlignmentScope>,
    pub(crate) note: Option<String>,
}

pub(crate) fn plan_scopes(
    epub: &alignment::EpubDocument,
    tracks: &[SyncTrackInput],
    chapter_slicing: bool,
) -> anyhow::Result<ScopePlan> {
    if tracks.len() == 1 {
        return Ok(
            match chapter_alignment_scopes(&tracks[0], &epub.toc, &epub.sections, chapter_slicing) {
                Ok(scopes) => ScopePlan {
                    note: Some(format!(
                        "Matched {} embedded audio chapters; aligning each independently.",
                        scopes.len()
                    )),
                    scopes,
                },
                Err(reason) => ScopePlan {
                    note: Some(format!("Using whole-track alignment: {reason}")),
                    scopes: vec![SyncAlignmentScope {
                        track_index: 0,
                        section_range: 0..epub.sections.len(),
                        audio_range: None,
                        time_offset_seconds: 0.0,
                        label: tracks[0].title.clone(),
                    }],
                },
            },
        );
    }
    let mut track_start_seconds = vec![0.0f64; tracks.len()];
    for index in 1..tracks.len() {
        let previous_duration = tracks[index - 1].duration_seconds.ok_or_else(|| {
            anyhow::anyhow!(
                "Track `{}` has no known duration; cannot compute book positions.",
                tracks[index - 1].title
            )
        })?;
        track_start_seconds[index] = track_start_seconds[index - 1] + previous_duration;
    }
    let titles = tracks
        .iter()
        .map(|track| track.title.clone())
        .collect::<Vec<_>>();
    let scopes = alignment::build_track_scopes(&titles, &epub.toc, epub.sections.len())
        .map_err(|message| anyhow::anyhow!(message))?
        .into_iter()
        .map(|scope| SyncAlignmentScope {
            track_index: scope.track_index,
            section_range: scope.section_range,
            audio_range: None,
            time_offset_seconds: track_start_seconds[scope.track_index],
            label: tracks[scope.track_index].title.clone(),
        })
        .collect();
    Ok(ScopePlan { scopes, note: None })
}

pub(super) fn chapter_alignment_scopes(
    track: &SyncTrackInput,
    toc: &[alignment::TocEntry],
    sections: &[alignment::SpineSection],
    ffmpeg_available: bool,
) -> Result<Vec<SyncAlignmentScope>, String> {
    if !ffmpeg_available {
        return Err("ffmpeg is unavailable for embedded-chapter slicing.".to_string());
    }
    let titles = track
        .chapters
        .iter()
        .map(|chapter| chapter.title.clone())
        .collect::<Vec<_>>();
    let matched = alignment::build_chapter_scopes_with_sections(&titles, toc, sections)?;

    matched
        .into_iter()
        .map(|scope| {
            let chapter = &track.chapters[scope.chapter_index];
            let last_chapter = &track.chapters[scope.chapter_end_index - 1];
            let start_seconds = chapter.start_seconds;
            let end_seconds = last_chapter
                .end_seconds
                .or_else(|| {
                    track
                        .chapters
                        .get(scope.chapter_end_index)
                        .map(|next| next.start_seconds)
                })
                .or(track.duration_seconds)
                .ok_or_else(|| format!("Chapter `{}` has no usable end time.", chapter.title))?;
            if !start_seconds.is_finite()
                || !end_seconds.is_finite()
                || start_seconds < 0.0
                || end_seconds <= start_seconds
            {
                return Err(format!(
                    "Chapter `{}` has an invalid audio time range.",
                    chapter.title
                ));
            }
            Ok(SyncAlignmentScope {
                track_index: 0,
                section_range: scope.section_range,
                audio_range: Some((start_seconds, end_seconds)),
                time_offset_seconds: start_seconds,
                label: chapter.title.clone(),
            })
        })
        .collect()
}

pub(super) fn unscoped_audio_gaps(
    track: &SyncTrackInput,
    scopes: &[SyncAlignmentScope],
) -> Vec<alignment::RecoveryGap> {
    let Some(mut ranges) = scopes
        .iter()
        .map(|s| s.audio_range)
        .collect::<Option<Vec<_>>>()
    else {
        return Vec::new();
    };
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cursor: f64 = 0.0;
    let mut gaps = Vec::new();
    for (start, end) in ranges {
        if start > cursor {
            gaps.push(alignment::RecoveryGap {
                start_seconds: cursor,
                end_seconds: start,
            });
        }
        cursor = cursor.max(end);
    }
    if let Some(end) = track
        .duration_seconds
        .filter(|end| end.is_finite() && *end > cursor)
    {
        gaps.push(alignment::RecoveryGap {
            start_seconds: cursor,
            end_seconds: end,
        });
    }
    gaps
}

pub(super) const WINDOW_SECONDS: f64 = 240.0;
pub(super) const WINDOW_MARGIN_SECONDS: f64 = 30.0;
pub(super) const MAX_SINGLE_PASS_SECONDS: f64 = WINDOW_SECONDS * 1.5;
pub(super) const WINDOW_TEXT_LOOKAHEAD: f64 = 1.8;
pub(super) const RECOVERY_SCAN_SECONDS: f64 = 60.0;
pub(super) const RECOVERY_OVERLAP_SECONDS: f64 = 15.0;
pub(super) const PREFETCH_PIECE_SECONDS: f64 = 240.0;
pub(super) const PREFETCH_OVERLAP_SECONDS: f64 = 15.0;
pub(super) const PREFETCH_AHEAD: usize = 6;
/// The add-on's recognizer keeps one core free for playback and uses up to
/// four of the rest. Hearing the next window while the aligner places the
/// current one needs a core beyond those.
pub(super) const HEAR_AHEAD_MIN_CORES: usize = 6;
/// The first window the walk asks for from `position`.
pub(super) fn opening_window(position: f64, scope_end: f64) -> (f64, f64) {
    if scope_end - position <= MAX_SINGLE_PASS_SECONDS {
        (position, scope_end)
    } else {
        (position, (position + WINDOW_SECONDS).min(scope_end))
    }
}

/// A window the add-on's recognizer heard while the window before it was
/// being aligned. It holds what the walk's own first pass over that audio
/// would have returned, and the audio for any retry.
pub(super) struct HeardAhead {
    pub(super) range: (f64, f64),
    pub(super) audio: PathBuf,
    pub(super) words: Vec<alignment::RecognizedWord>,
}

pub(super) struct CloudPrefetch {
    pub(super) state: AppState,
    pub(super) cloud: Arc<cloud_recognition::CloudRecognizer>,
    pub(super) language: Option<String>,
    pub(super) ffmpeg: PathBuf,
    pub(super) source: PathBuf,
    pub(super) temp_dir: PathBuf,
    pub(super) scope_number: usize,
    pub(super) pass: &'static str,
    pub(super) cores: Vec<(f64, f64)>,
    pub(super) scope_range: (f64, f64),
    pub(super) pieces: Vec<PrefetchPiece>,
}

#[derive(Clone, Copy)]
pub(super) enum WindowAudio<'a> {
    Sliced(&'a FsPath),
    Track { path: &'a FsPath, start: f64 },
}

pub(super) enum PrefetchPiece {
    Pending(tokio::task::JoinHandle<anyhow::Result<Vec<alignment::RecognizedWord>>>),
    Ready(Vec<alignment::RecognizedWord>),
    Skipped,
}

impl CloudPrefetch {
    #[expect(
        clippy::too_many_arguments,
        reason = "the prefetcher needs app state, recognizer, language, tool and temp paths, and the scope bounds"
    )]
    pub(super) fn new(
        state: &AppState,
        cloud: Arc<cloud_recognition::CloudRecognizer>,
        language: Option<String>,
        ffmpeg: &FsPath,
        source: &FsPath,
        temp_dir: &FsPath,
        scope_number: usize,
        scope_start: f64,
        scope_end: f64,
    ) -> Self {
        let length = (scope_end - scope_start).max(0.0);
        let count = (length / PREFETCH_PIECE_SECONDS).ceil().max(1.0) as usize;
        let piece = length / count as f64;
        let cores = (0..count)
            .map(|index| {
                let start = scope_start + piece * index as f64;
                let end = if index + 1 == count {
                    scope_end
                } else {
                    start + piece
                };
                (start, end)
            })
            .collect();
        Self {
            state: state.clone(),
            cloud,
            language,
            ffmpeg: ffmpeg.to_path_buf(),
            source: source.to_path_buf(),
            temp_dir: temp_dir.to_path_buf(),
            scope_number,
            pass: "prefetch",
            cores,
            scope_range: (scope_start, scope_end),
            pieces: Vec::new(),
        }
    }

    pub(super) fn piece_at(&self, seconds: f64) -> usize {
        self.cores
            .iter()
            .position(|&(_, end)| seconds < end)
            .unwrap_or(self.cores.len() - 1)
    }

    pub(super) fn span(&self, start: f64, end: f64) -> (usize, usize) {
        (
            self.piece_at(start),
            self.piece_at((end - 0.001).max(start)),
        )
    }

    pub(super) fn finish(&mut self) {
        for piece in self.pieces.drain(..) {
            if let PrefetchPiece::Pending(task) = piece {
                task.abort();
            }
        }
    }

    pub(super) fn request(&mut self, first: usize, last: usize) {
        for piece in self.pieces.iter_mut().take(first) {
            if let PrefetchPiece::Pending(task) = piece {
                task.abort();
            }
            *piece = PrefetchPiece::Skipped;
        }
        for index in first..=last.min(self.cores.len() - 1) {
            while self.pieces.len() <= index {
                self.pieces.push(PrefetchPiece::Skipped);
            }
            if matches!(self.pieces[index], PrefetchPiece::Skipped) {
                self.pieces[index] = self.spawn(index);
            }
        }
    }

    pub(super) fn spawn(&self, index: usize) -> PrefetchPiece {
        let (core_start, core_end) = self.cores[index];
        let start = (core_start - PREFETCH_OVERLAP_SECONDS).max(self.scope_range.0);
        let end = (core_end + PREFETCH_OVERLAP_SECONDS).min(self.scope_range.1);
        let state = self.state.clone();
        let cloud = self.cloud.clone();
        let language = self.language.clone();
        let ffmpeg = self.ffmpeg.clone();
        let source = self.source.clone();
        let audio = self.temp_dir.join(format!(
            "audio-{}-{index}-{}.wav",
            self.scope_number, self.pass
        ));
        let last_piece = index + 1 == self.cores.len();
        PrefetchPiece::Pending(tokio::spawn(async move {
            extract_alignment_audio(&ffmpeg, &source, &audio, start, end).await?;
            if !cloud_recognition::still_enabled(&state).await {
                let _ = fs::remove_file(&audio).await;
                anyhow::bail!(
                    "OpenAI transcription was turned off while this book was syncing. Sync it again to use on-device recognition."
                );
            }
            let entries = cloud.transcribe(&audio, language.as_deref()).await;
            let _ = fs::remove_file(&audio).await;
            let mut words = alignment::recognized_words(&entries?);
            words.retain(|word| {
                let middle = start + (word.start_time + word.end_time) / 2.0;
                middle >= core_start && (middle < core_end || last_piece)
            });
            for word in &mut words {
                word.start_time += start;
                word.end_time += start;
            }
            Ok(words)
        }))
    }

    pub(super) async fn words(
        &mut self,
        start: f64,
        end: f64,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        let (first, last) = self.span(start, end);
        self.request(first, last);
        let mut words = Vec::new();
        for piece in &mut self.pieces[first..=last] {
            if let PrefetchPiece::Pending(task) = piece {
                let heard = task
                    .await
                    .map_err(|error| anyhow::anyhow!("OpenAI transcription stopped: {error}"))??;
                *piece = PrefetchPiece::Ready(heard);
            }
            let PrefetchPiece::Ready(heard) = piece else {
                unreachable!("pieces from `first` on are requested and awaited above");
            };
            words.extend(
                heard
                    .iter()
                    .filter(|word| {
                        let middle = (word.start_time + word.end_time) / 2.0;
                        (start..end).contains(&middle)
                    })
                    .cloned()
                    .map(|mut word| {
                        word.start_time -= start;
                        word.end_time -= start;
                        word
                    }),
            );
        }
        Ok(words)
    }
}

impl Drop for CloudPrefetch {
    fn drop(&mut self) {
        for piece in &self.pieces {
            if let PrefetchPiece::Pending(task) = piece {
                task.abort();
            }
        }
    }
}

pub(super) struct BookPrefetch {
    pub(super) scopes: Vec<(usize, CloudPrefetch)>,
}

impl BookPrefetch {
    pub(super) fn has(&self, scope_number: usize, source: &FsPath, start: f64, end: f64) -> bool {
        self.scopes.iter().any(|(number, prefetch)| {
            *number == scope_number
                && prefetch.source == source
                && prefetch.scope_range == (start, end)
        })
    }

    pub(super) async fn words(
        &mut self,
        scope_number: usize,
        start: f64,
        end: f64,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        let at = self
            .scopes
            .iter()
            .position(|(number, _)| *number == scope_number)
            .expect("callers check `has` first");
        for (_, earlier) in &mut self.scopes[..at] {
            earlier.finish();
        }
        let (first, last) = self.scopes[at].1.span(start, end);
        let (mut from, mut to) = (first, last + PREFETCH_AHEAD);
        for (_, prefetch) in &mut self.scopes[at..] {
            let count = prefetch.cores.len();
            prefetch.request(from, to);
            if to < count {
                break;
            }
            (from, to) = (0, to - count);
        }
        self.scopes[at].1.words(start, end).await
    }
}

/// The Parakeet models of the add-on's recognizer; see
/// `addons/readalong-sync/recognize.mjs`. Any other model name is a whisper
/// model, run by the aligner itself.
pub(super) const PARAKEET_FAST: &str = "parakeet-tdt-110m";
pub(super) const PARAKEET_ACCURATE: &str = "parakeet-tdt-0.6b-v2";
/// The larger model on a graphics card, planned only when the owner has turned
/// the card on in Administration and it passed the add-on's trial run.
pub(super) const PARAKEET_ACCURATE_GPU: &str = "parakeet-tdt-0.6b-v2-gpu";
pub(super) fn parakeet_model(name: &str) -> Option<&'static str> {
    [PARAKEET_FAST, PARAKEET_ACCURATE, PARAKEET_ACCURATE_GPU]
        .into_iter()
        .find(|known| *known == name)
}

pub(super) fn model_label(model: &str) -> String {
    if parakeet_model(model).is_some() {
        model.to_string()
    } else {
        format!("whisper {model}")
    }
}

/// The models the add-on's recognizer chose for a book on this machine. No
/// model means it has none for the book's language, or cannot run here.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecognizerPlan {
    #[serde(default)]
    pub(super) model: Option<String>,
    #[serde(default)]
    pub(super) retry_model: Option<String>,
    #[serde(default)]
    pub(super) note: Option<String>,
}

/// Asks the add-on's recognizer which of its models suit this machine. The
/// first book on a machine with room for the larger model downloads it here,
/// and with `gpu` the first book downloads what the graphics card needs.
pub(super) async fn recognizer_plan(
    runtime: &SyncAddonRuntime,
    recognizer: &FsPath,
    language: Option<&str>,
    gpu: bool,
    temp_dir: &FsPath,
) -> anyhow::Result<RecognizerPlan> {
    let script = [recognizer.to_string_lossy().into_owned()];
    let output_path = temp_dir.join("recognizer-plan.json");
    let mut args: Vec<std::ffi::OsString> = vec!["plan".into(), output_path.as_os_str().into()];
    if let Some(language) = language {
        args.push(format!("--language={language}").into());
    }
    if gpu {
        args.push("--gpu".into());
    }
    run_alignment_cli(
        &runtime.cli_path,
        &script,
        runtime.ffmpeg_path.as_deref(),
        &args,
        "Choosing a speech model",
    )
    .await?;
    let json = read_cli_output(&output_path, "Choosing a speech model").await?;
    let _ = fs::remove_file(&output_path).await;
    Ok(serde_json::from_str(&json)?)
}

#[derive(Clone)]
pub(super) struct RecognitionSettings {
    pub(super) model: &'static str,
    pub(super) retry_model: &'static str,
    pub(super) language: Option<String>,
    pub(super) cloud: Option<Arc<cloud_recognition::CloudRecognizer>>,
}

impl RecognitionSettings {
    pub(super) fn for_language(language: Option<&str>) -> Self {
        let code = language
            .map(sync_report::two_letter_language)
            .filter(|value| !value.is_empty());
        let english = code.as_deref() == Some("en");
        Self {
            model: if english { "tiny.en" } else { "tiny" },
            retry_model: if english { "base.en" } else { "base" },
            language: code,
            cloud: None,
        }
    }

    pub(super) fn with_cloud(self, cloud: Option<Arc<cloud_recognition::CloudRecognizer>>) -> Self {
        match cloud {
            Some(cloud) => Self {
                model: cloud_recognition::OPENAI_MODEL,
                retry_model: cloud_recognition::OPENAI_MODEL,
                cloud: Some(cloud),
                ..self
            },
            None => self,
        }
    }

    /// Leads with the add-on's Parakeet recognizer where it chose a model.
    /// When it chose only one, whisper's retry model stays the second opinion.
    pub(super) fn with_plan(self, plan: &RecognizerPlan) -> Self {
        let Some(model) = plan.model.as_deref().and_then(parakeet_model) else {
            return self;
        };
        Self {
            model,
            retry_model: plan
                .retry_model
                .as_deref()
                .and_then(parakeet_model)
                .unwrap_or(self.retry_model),
            ..self
        }
    }

    pub(super) fn describe(&self) -> String {
        let model = if self.cloud.is_some() {
            format!("OpenAI {}", self.model)
        } else {
            model_label(self.model)
        };
        match &self.language {
            Some(language) => format!("{model}, language {language}"),
            None => format!("{model}, language detected"),
        }
    }

    pub(super) fn swapped(&self) -> Self {
        Self {
            model: self.retry_model,
            retry_model: self.model,
            ..self.clone()
        }
    }

    pub(super) fn has_retry_model(&self) -> bool {
        self.retry_model != self.model
    }

    pub(super) fn larger(&self) -> Option<Self> {
        if self.cloud.is_some() {
            return None;
        }
        let model = match parakeet_model(self.model) {
            Some(PARAKEET_ACCURATE | PARAKEET_ACCURATE_GPU) => return None,
            Some(_) if self.retry_model == PARAKEET_ACCURATE => PARAKEET_ACCURATE,
            _ if self.language.as_deref() == Some("en") => "small.en",
            _ => "small",
        };
        Some(Self {
            model,
            retry_model: model,
            ..self.clone()
        })
    }
}

pub(super) async fn book_recognition(
    state: &AppState,
    book_id: &str,
    epub: &alignment::EpubDocument,
) -> RecognitionSettings {
    let chosen = sync_report::language_override(state, book_id).await;
    RecognitionSettings::for_language(chosen.as_deref().or(epub.language.as_deref()))
        .with_cloud(cloud_recognition::configured(state).await)
}

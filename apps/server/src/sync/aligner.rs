use crate::updates::SyncAddonRuntime;
use crate::*;

use super::*;

pub(super) struct Aligner<'a> {
    pub(super) state: &'a AppState,
    pub(super) job_id: &'a str,
    pub(super) cli_path: &'a FsPath,
    pub(super) cli_args: &'a [String],
    pub(super) ffmpeg_path: Option<&'a FsPath>,
    pub(super) recognizer: Option<&'a FsPath>,
    pub(super) temp_dir: &'a FsPath,
    pub(super) recognition: &'a RecognitionSettings,
    pub(super) heard: std::sync::Mutex<Heard>,
    pub(super) prefetch: Option<&'a tokio::sync::Mutex<BookPrefetch>>,
    /// Whether this server has the cores to hear one window ahead.
    pub(super) can_hear_ahead: bool,
    pub(super) workers: Arc<RecognizerWorkers>,
    /// Whether to try each scope by hearing only a little of it first.
    pub(super) quick: bool,
}

#[derive(Default)]
pub(super) struct Heard {
    pub(super) evidence: sync_report::ScopeEvidence,
    pub(super) words: Vec<alignment::RecognizedWord>,
}

pub(super) const OPENING_WORDS: usize = 150;
/// Shorter recordings are heard to a third or more even when only parts are
/// heard, so little is saved.
pub(super) const QUICK_MIN_SECONDS: f64 = 120.0;
/// The share of a scope's text that quick alignment has to place.
pub(super) const QUICK_MIN_COVERAGE: f64 = 0.9;

#[derive(Default)]
pub(super) struct ScopeAlignment {
    pub(super) fragments: Vec<alignment::SyncFragment>,
    pub(super) recovery_gaps: Vec<alignment::RecoveryGap>,
    pub(super) skipped_text: u64,
}

impl<'a> Aligner<'a> {
    pub(super) fn new(
        state: &'a AppState,
        job_id: &'a str,
        runtime: &'a SyncAddonRuntime,
        temp_dir: &'a FsPath,
        recognition: &'a RecognitionSettings,
    ) -> Self {
        Self {
            state,
            job_id,
            cli_path: &runtime.cli_path,
            cli_args: &runtime.cli_args,
            ffmpeg_path: runtime.ffmpeg_path.as_deref(),
            recognizer: runtime.recognizer.as_deref(),
            temp_dir,
            recognition,
            heard: Default::default(),
            prefetch: None,
            can_hear_ahead: std::thread::available_parallelism()
                .is_ok_and(|cores| cores.get() >= HEAR_AHEAD_MIN_CORES),
            workers: Arc::default(),
            quick: runtime.quick_alignment,
        }
    }

    pub(super) fn with_recognition<'b>(&self, recognition: &'b RecognitionSettings) -> Aligner<'b>
    where
        'a: 'b,
    {
        Aligner {
            state: self.state,
            job_id: self.job_id,
            cli_path: self.cli_path,
            cli_args: self.cli_args,
            ffmpeg_path: self.ffmpeg_path,
            recognizer: self.recognizer,
            temp_dir: self.temp_dir,
            recognition,
            heard: Default::default(),
            prefetch: None,
            can_hear_ahead: self.can_hear_ahead,
            workers: self.workers.clone(),
            // A fix is for a chapter that did not go well: it is heard whole.
            quick: false,
        }
    }

    pub(super) fn record(&self, change: impl FnOnce(&mut Heard)) {
        change(&mut self.heard.lock().unwrap_or_else(|error| error.into_inner()));
    }

    pub(super) fn take_evidence(&self, text: &str) -> sync_report::ScopeEvidence {
        let Heard {
            mut evidence,
            words,
        } = std::mem::take(&mut *self.heard.lock().unwrap_or_else(|error| error.into_inner()));
        let (runs, found) = alignment::recognized_runs_in_text(&words, text);
        evidence.recognized_words = words.len() as u32;
        evidence.word_runs = runs as u32;
        evidence.word_runs_in_text = found as u32;
        evidence.opening = words
            .iter()
            .take(OPENING_WORDS)
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        evidence
    }

    pub(super) async fn align_scope(
        &self,
        scope: &SyncAlignmentScope,
        track: &SyncTrackInput,
        transcript: &alignment::Transcript,
        scope_number: usize,
        progress: &ScopeProgress,
    ) -> anyhow::Result<ScopeAlignment> {
        let (scope_start, scope_end) = match scope.audio_range {
            Some((start, end)) => (start, Some(end)),
            None => (0.0, track.duration_seconds),
        };
        let windowed = match (self.ffmpeg_path, scope_end) {
            (Some(ffmpeg), Some(scope_end)) if scope_end - scope_start > 0.5 => {
                Some((ffmpeg, scope_end))
            }
            _ => None,
        };
        if self.quick
            && let Some((_, scope_end)) = windowed
            && let Some(aligned) = self
                .align_quickly(
                    scope,
                    track,
                    transcript,
                    scope_number,
                    (scope_start, scope_end),
                    progress,
                )
                .await
        {
            return Ok(aligned);
        }
        let aligned = match windowed {
            Some((ffmpeg, scope_end)) => {
                self.align_windowed(
                    scope,
                    track,
                    transcript,
                    scope_number,
                    ffmpeg,
                    scope_start,
                    scope_end,
                    progress,
                )
                .await
            }
            None => {
                if progress.total <= 1 {
                    update_job_progress(self.state, self.job_id, progress.indeterminate()).await;
                }
                self.align_single_pass(scope, track, transcript, scope_number)
                    .await
            }
        }?;
        anyhow::ensure!(
            !aligned.fragments.is_empty() || transcript.text.trim().is_empty(),
            "Alignment of `{}` produced no usable sentence fragments.",
            scope.label
        );
        Ok(aligned)
    }

    /// Has the add-on line the scope's text up by hearing only a little of
    /// it. `None`, with a note in the job's output, when that is not possible
    /// or not good enough; the scope is then heard whole, as without the
    /// setting.
    pub(super) async fn align_quickly(
        &self,
        scope: &SyncAlignmentScope,
        track: &SyncTrackInput,
        transcript: &alignment::Transcript,
        scope_number: usize,
        (start, end): (f64, f64),
        progress: &ScopeProgress,
    ) -> Option<ScopeAlignment> {
        if self.recognition.cloud.is_some()
            || self.recognition.language.as_deref() != Some("en")
            || end - start < QUICK_MIN_SECONDS
        {
            return None;
        }
        if progress.total <= 1 {
            update_job_progress(self.state, self.job_id, progress.indeterminate()).await;
        }
        let text = self
            .temp_dir
            .join(format!("transcript-{scope_number}-quick.txt"));
        let output = self
            .temp_dir
            .join(format!("alignment-{scope_number}-quick.json"));
        let result = self
            .quick_fragments(scope, track, transcript, (start, end), &text, &output)
            .await;
        for path in [&text, &output] {
            let _ = fs::remove_file(path).await;
        }
        let note = match result {
            Ok(Ok(aligned)) => {
                update_job_output(
                    self.state,
                    self.job_id,
                    "  Aligned quickly, from parts of the narration.\n",
                )
                .await;
                return Some(aligned);
            }
            Ok(Err(reason)) => {
                format!("  Quick alignment {reason}; listening to all of the narration.\n")
            }
            Err(error) => {
                let detail = format!("{error:#}");
                format!(
                    "  Quick alignment failed ({}); listening to all of the narration.\n",
                    detail.lines().next().unwrap_or_default()
                )
            }
        };
        update_job_output(self.state, self.job_id, &note).await;
        None
    }

    /// The outer error is a failure to run, the inner one why the answer was
    /// not trusted.
    async fn quick_fragments(
        &self,
        scope: &SyncAlignmentScope,
        track: &SyncTrackInput,
        transcript: &alignment::Transcript,
        (start, end): (f64, f64),
        text: &FsPath,
        output: &FsPath,
    ) -> anyhow::Result<Result<ScopeAlignment, &'static str>> {
        #[derive(Deserialize)]
        struct Refusal {
            refused: String,
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "a scratch file in the job's temp dir"
        )]
        fs::write(text, &transcript.text).await?;
        let what = format!("Quick alignment of `{}`", scope.label);
        let mut command = alignment_command(self.cli_path, self.ffmpeg_path)?;
        command
            .args(self.cli_args)
            .arg("sparse")
            .args([track.path.as_path(), text, output])
            .args([format!("--from={start:.3}"), format!("--to={end:.3}")])
            .arg("--or-say-why");
        finish_alignment_command(command, &what).await?;
        let json = read_cli_output(output, &what).await?;
        if let Ok(Refusal { refused }) = serde_json::from_str(&json) {
            return Ok(Err(match refused.as_str() {
                "memory" => "needs more memory for this recording than the server can spare",
                "much" => "would have had to listen to most of it",
                "ends" => "did not find where the text begins or ends",
                _ => "was not sure of its answer",
            }));
        }
        let entries = alignment::parse_timeline(&json)?;
        let fragments =
            alignment::fragments_from_timeline(&entries, transcript, scope.time_offset_seconds);
        let placed: u64 = fragments
            .iter()
            .map(|fragment| sync_report::text_units(&fragment.text))
            .sum();
        let wanted = sync_report::text_units(&transcript.text);
        // The add-on leaves out what nobody read, like a contents page or
        // printed notes. More than that is a sign of a wrong answer.
        if (placed as f64) < wanted as f64 * QUICK_MIN_COVERAGE {
            return Ok(Err("left out too much of the text"));
        }
        Ok(Ok(ScopeAlignment {
            fragments,
            recovery_gaps: Vec::new(),
            skipped_text: wanted.saturating_sub(placed),
        }))
    }

    pub(super) async fn align_single_pass(
        &self,
        scope: &SyncAlignmentScope,
        track: &SyncTrackInput,
        transcript: &alignment::Transcript,
        scope_number: usize,
    ) -> anyhow::Result<ScopeAlignment> {
        let sliced = match scope.audio_range {
            Some((start, end)) => {
                let ffmpeg = self.ffmpeg_path.expect("chapter scopes require ffmpeg");
                Some(
                    self.slice(ffmpeg, &track.path, start, end, scope_number, 0, "scope")
                        .await?,
                )
            }
            None => None,
        };
        let audio_path = sliced.as_deref().unwrap_or(&track.path);
        let mut prepared = transcript.window(0, transcript.len_utf16());
        let duration = scope
            .audio_range
            .map(|(start, end)| end - start)
            .or(track.duration_seconds);
        let mut recognized = Vec::new();
        let mut skipped_text = 0;
        if duration.is_some_and(|seconds| seconds <= MAX_SINGLE_PASS_SECONDS) {
            recognized = self
                .transcribe_checked(
                    audio_path,
                    scope_number,
                    0,
                    &prepared.text,
                    duration.unwrap(),
                )
                .await?;
            skipped_text = self
                .mask_unspoken_sentences(&mut prepared, &recognized, 0..transcript.len_utf16())
                .await;
            prepared.include_unmapped_leading_narration(&recognized);
            self.include_unmapped_narration(&mut prepared, &recognized, true)
                .await;
        }
        let fragments = self
            .align_pass(
                audio_path,
                &prepared,
                scope.time_offset_seconds,
                scope_number,
                0,
                &scope.label,
                &recognized,
            )
            .await;
        if let Some(path) = sliced {
            let _ = fs::remove_file(path).await;
        }
        Ok(ScopeAlignment {
            fragments: fragments?,
            recovery_gaps: Vec::new(),
            skipped_text,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "scope, track, transcript, ffmpeg path, scope bounds and progress are independent per-scope inputs"
    )]
    pub(super) async fn align_windowed(
        &self,
        scope: &SyncAlignmentScope,
        track: &SyncTrackInput,
        transcript: &alignment::Transcript,
        scope_number: usize,
        ffmpeg: &FsPath,
        scope_start: f64,
        scope_end: f64,
        progress: &ScopeProgress,
    ) -> anyhow::Result<ScopeAlignment> {
        let book_offset = scope.time_offset_seconds - scope_start;
        let text_len = transcript.len_utf16();
        let mut transcript = transcript.window(0, text_len);
        let pace = text_len as f64 / (scope_end - scope_start);
        let mut position = scope_start;
        let mut cursor = 0u64;
        let mut fragments = Vec::new();
        let mut windows = 0usize;
        let mut unanchored = 0usize;
        let mut recovering = false;
        let mut recovery_start = None;
        let mut recovery_gaps = Vec::new();
        let mut skipped_text = 0;
        let mut planned = match self.prefetch {
            Some(book) => Some(book.lock().await),
            None => None,
        };
        let mut own = None;
        let mut prefetch = match (&self.recognition.cloud, planned.as_deref_mut()) {
            (Some(_), Some(book))
                if book.has(scope_number, &track.path, scope_start, scope_end) =>
            {
                Some(book)
            }
            (Some(cloud), _) => Some(own.insert(BookPrefetch {
                scopes: vec![(
                    scope_number,
                    CloudPrefetch::new(
                        self.state,
                        cloud.clone(),
                        self.recognition.language.clone(),
                        ffmpeg,
                        &track.path,
                        self.temp_dir,
                        scope_number,
                        scope_start,
                        scope_end,
                    ),
                )],
            })),
            (None, _) => None,
        };
        let hears_ahead = self.can_hear_ahead
            && prefetch.is_none()
            && self.recognizer.is_some()
            && parakeet_model(self.recognition.model).is_some();
        let mut ahead: Option<HeardAhead> = None;

        while position < scope_end - 0.5 && cursor < text_len {
            windows += 1;
            let remaining = scope_end - position;
            if recovering {
                let gap_start = *recovery_start.get_or_insert_with(|| {
                    fragments.last().map_or(
                        book_offset + scope_start,
                        |fragment: &alignment::SyncFragment| fragment.end_seconds,
                    )
                });
                let scan_end = (position + RECOVERY_SCAN_SECONDS).min(scope_end);
                let audio = self
                    .slice(
                        ffmpeg,
                        &track.path,
                        position,
                        scan_end,
                        scope_number,
                        windows,
                        "recovery",
                    )
                    .await?;
                let mut recognized = match self
                    .transcribe(
                        &audio,
                        scope_number,
                        &windows.to_string(),
                        self.recognition.retry_model,
                    )
                    .await
                {
                    Ok(words) => words,
                    Err(error) if self.recognition.has_retry_model() => {
                        self.note_failed_retry(&error).await;
                        self.transcribe(
                            &audio,
                            scope_number,
                            &windows.to_string(),
                            self.recognition.model,
                        )
                        .await?
                    }
                    Err(error) => return Err(error),
                };
                if let Some(retry_start) =
                    alignment::recovery_clock_retry_start(&recognized, &transcript.text)
                    && retry_start > 0.0
                    && retry_start < scan_end - position - 0.5
                {
                    let shorter = self
                        .slice(
                            ffmpeg,
                            &audio,
                            retry_start,
                            scan_end - position,
                            scope_number,
                            windows,
                            "recovery-clock",
                        )
                        .await?;
                    let retry = self
                        .transcribe(
                            &shorter,
                            scope_number,
                            &format!("{windows}-recovery-clock"),
                            self.recognition.retry_model,
                        )
                        .await;
                    let _ = fs::remove_file(shorter).await;
                    if let Ok(mut retry) = retry {
                        for word in &mut retry {
                            word.start_time += retry_start;
                            word.end_time += retry_start;
                        }
                        if alignment::find_recovery_anchor(
                            &retry,
                            &transcript.text,
                            cursor,
                            scan_end - position,
                        )
                        .is_some()
                        {
                            recognized = retry;
                        }
                    }
                }
                let _ = fs::remove_file(audio).await;
                self.record(|heard| {
                    heard.evidence.windows += 1;
                    heard.evidence.recognized_seconds += scan_end - position;
                    heard.words.extend(recognized.iter().cloned());
                });
                if let Some(anchor) = alignment::find_recovery_anchor(
                    &recognized,
                    &transcript.text,
                    cursor,
                    scan_end - position,
                ) {
                    let start = position + anchor.start_seconds;
                    let end = position + anchor.end_seconds;
                    let audio = self
                        .slice(
                            ffmpeg,
                            &track.path,
                            start,
                            end,
                            scope_number,
                            windows,
                            "recovered",
                        )
                        .await?;
                    let chunk = transcript.window(anchor.text_start_utf16, anchor.text_end_utf16);
                    let shifted = recognized
                        .iter()
                        .cloned()
                        .map(|mut word| {
                            word.start_time -= anchor.start_seconds;
                            word.end_time -= anchor.start_seconds;
                            word
                        })
                        .collect::<Vec<_>>();
                    let result = self
                        .align(
                            &audio,
                            &chunk,
                            book_offset + start,
                            scope_number,
                            windows,
                            &scope.label,
                            &shifted,
                            end - start,
                        )
                        .await;
                    let _ = fs::remove_file(audio).await;
                    let recovered = result?;
                    position = end;
                    cursor =
                        alignment::skip_whitespace_utf16(&transcript.text, anchor.text_end_utf16);
                    if let Some(first) = recovered.fragments.first() {
                        if first.start_seconds > gap_start {
                            recovery_gaps.push(alignment::RecoveryGap {
                                start_seconds: gap_start,
                                end_seconds: first.start_seconds,
                            });
                        }
                        recovery_start = None;
                        recovering = false;
                        update_job_output(self.state, self.job_id, &format!("  Recovered at {:.1} s using a unique sentence; uncertain audio was left unmatched.\n", first.start_seconds)).await;
                        recovery_gaps.extend(recovered.recovery_gaps);
                        fragments.extend(recovered.fragments);
                    }
                } else {
                    position = if scan_end >= scope_end {
                        scope_end
                    } else {
                        scan_end - RECOVERY_OVERLAP_SECONDS
                    };
                }
                let done =
                    (position - scope_start) / (scope_end - scope_start).max(f64::MIN_POSITIVE);
                update_job_progress(self.state, self.job_id, progress.at(done)).await;
                continue;
            }
            let (segment_end, text_end, lead_in, recognized) =
                if remaining <= MAX_SINGLE_PASS_SECONDS {
                    let recognition_text = transcript.window(cursor, text_len);
                    let recognized = self
                        .window_words(
                            prefetch.as_deref_mut(),
                            &mut ahead,
                            ffmpeg,
                            track,
                            (position, scope_end),
                            scope_number,
                            windows,
                            &recognition_text.text,
                        )
                        .await?;
                    skipped_text += self
                        .mask_unspoken_sentences(&mut transcript, &recognized, cursor..text_len)
                        .await;
                    let text = transcript.window(cursor, text_len);
                    let anchor = alignment::find_window_anchor(
                        &recognized,
                        &transcript.text,
                        cursor,
                        text_len - cursor,
                        remaining,
                    );
                    if text.text.split_whitespace().count() >= 10
                        && (anchor.end.is_none()
                            || alignment::recognition_misses_opening(&recognized, &text.text))
                    {
                        unanchored += 1;
                        self.record(|heard| heard.evidence.unanchored_windows += 1);
                        recovering = true;
                        continue;
                    }
                    if alignment::recognition_misses_ending(&recognized, &text.text)
                        && let Some(end) = anchor.end
                    {
                        (
                            position + end.seconds,
                            end.text_end_utf16,
                            anchor.lead_in_seconds,
                            recognized,
                        )
                    } else {
                        (scope_end, text_len, 0.0, recognized)
                    }
                } else {
                    let mut window = WINDOW_SECONDS;
                    let (anchor, recognized) = loop {
                        let window_end = (position + window).min(scope_end);
                        let lookahead =
                            ((window_end - position) * pace * WINDOW_TEXT_LOOKAHEAD).ceil() as u64;
                        let recognition_end = (cursor + lookahead).min(text_len);
                        let recognition_text = transcript.window(cursor, recognition_end);
                        let recognized = self
                            .window_words(
                                prefetch.as_deref_mut(),
                                &mut ahead,
                                ffmpeg,
                                track,
                                (position, window_end),
                                scope_number,
                                windows,
                                &recognition_text.text,
                            )
                            .await?;
                        skipped_text += self
                            .mask_unspoken_sentences(
                                &mut transcript,
                                &recognized,
                                cursor..recognition_end,
                            )
                            .await;
                        let anchor = alignment::find_window_anchor(
                            &recognized,
                            &transcript.text,
                            cursor,
                            lookahead,
                            window_end - position - WINDOW_MARGIN_SECONDS,
                        );
                        if anchor.end.is_some() || window >= WINDOW_SECONDS * 2.0 {
                            break (anchor, recognized);
                        }
                        window *= 2.0;
                    };
                    let recognition_text = transcript.window(cursor, text_len);
                    if alignment::recognition_misses_opening(&recognized, &recognition_text.text) {
                        unanchored += 1;
                        self.record(|heard| heard.evidence.unanchored_windows += 1);
                        recovering = true;
                        continue;
                    }
                    let (segment_end, text_end, lead_in) = match anchor.end {
                        Some(end) => (
                            position + end.seconds,
                            end.text_end_utf16,
                            anchor.lead_in_seconds,
                        ),
                        None => {
                            unanchored += 1;
                            self.record(|heard| heard.evidence.unanchored_windows += 1);
                            recovering = true;
                            continue;
                        }
                    };
                    (segment_end, text_end, lead_in, recognized)
                };
            let text_end = text_end.clamp(cursor, text_len);
            anyhow::ensure!(
                text_end > cursor,
                "Windowed alignment of `{}` stalled at {:.0} s.",
                scope.label,
                position
            );
            let segment_start = position + lead_in;
            if segment_end - segment_start > 0.5 {
                let audio = self
                    .slice(
                        ffmpeg,
                        &track.path,
                        segment_start,
                        segment_end,
                        scope_number,
                        windows,
                        "segment",
                    )
                    .await?;
                let mut window_transcript = transcript.window(cursor, text_end);
                if cursor == 0 && lead_in == 0.0 {
                    window_transcript.include_unmapped_leading_narration(&recognized);
                }
                self.include_unmapped_narration(
                    &mut window_transcript,
                    &recognized,
                    text_end == text_len && (segment_end - scope_end).abs() < 0.001,
                )
                .await;
                let segment_recognition = recognized
                    .iter()
                    .cloned()
                    .map(|mut word| {
                        word.start_time -= lead_in;
                        word.end_time -= lead_in;
                        word
                    })
                    .collect::<Vec<_>>();
                let aligning = self.align(
                    &audio,
                    &window_transcript,
                    book_offset + segment_start,
                    scope_number,
                    windows,
                    &scope.label,
                    &segment_recognition,
                    segment_end - segment_start,
                );
                // Where the next window starts is settled, so its speech is
                // recognized while this one is aligned. The two finish in
                // about the time the slower one takes.
                let next_cursor = alignment::skip_whitespace_utf16(&transcript.text, text_end);
                let segment_fragments =
                    if hears_ahead && segment_end < scope_end - 0.5 && next_cursor < text_len {
                        let (aligned, heard) = tokio::join!(
                            aligning,
                            self.hear_ahead(
                                ffmpeg,
                                track,
                                opening_window(segment_end, scope_end),
                                scope_number,
                                windows + 1,
                            )
                        );
                        ahead = heard;
                        aligned
                    } else {
                        aligning.await
                    };
                let _ = fs::remove_file(audio).await;
                let aligned = match segment_fragments {
                    Ok(aligned) => aligned,
                    Err(error) => {
                        if let Some(ahead) = ahead.take() {
                            let _ = fs::remove_file(ahead.audio).await;
                        }
                        return Err(error);
                    }
                };
                fragments.extend(aligned.fragments);
                recovery_gaps.extend(aligned.recovery_gaps);
            }
            position = segment_end;
            cursor = alignment::skip_whitespace_utf16(&transcript.text, text_end);
            let done = (position - scope_start) / (scope_end - scope_start).max(f64::MIN_POSITIVE);
            update_job_progress(self.state, self.job_id, progress.at(done)).await;
        }

        if let Some(start_seconds) = recovery_start
            && book_offset + scope_end > start_seconds
        {
            recovery_gaps.push(alignment::RecoveryGap {
                start_seconds,
                end_seconds: book_offset + scope_end,
            });
        }

        let note = if unanchored > 0 {
            format!(" ({unanchored} without a recognized anchor)")
        } else {
            String::new()
        };
        update_job_output(
            self.state,
            self.job_id,
            &format!("  Aligned in {windows} windows{note}.\n"),
        )
        .await;
        Ok(ScopeAlignment {
            fragments,
            recovery_gaps,
            skipped_text,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "ffmpeg, source, time range and the scope/window/kind parts of the temp file name are all distinct"
    )]
    pub(super) async fn slice(
        &self,
        ffmpeg: &FsPath,
        source: &FsPath,
        start_seconds: f64,
        end_seconds: f64,
        scope_number: usize,
        window: usize,
        kind: &str,
    ) -> anyhow::Result<PathBuf> {
        let path = self
            .temp_dir
            .join(format!("audio-{scope_number}-{window}-{kind}.wav"));
        extract_alignment_audio(ffmpeg, source, &path, start_seconds, end_seconds).await?;
        Ok(path)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "prefetch and heard-ahead state plus the window range, numbering and text are all needed per window"
    )]
    pub(super) async fn window_words(
        &self,
        prefetch: Option<&mut BookPrefetch>,
        ahead: &mut Option<HeardAhead>,
        ffmpeg: &FsPath,
        track: &SyncTrackInput,
        (start, end): (f64, f64),
        scope_number: usize,
        window: usize,
        text: &str,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        if let Some(ahead) = ahead.take() {
            let recognized = if ahead.range == (start, end) {
                Some(
                    self.check_window(
                        WindowAudio::Sliced(&ahead.audio),
                        Some(ahead.words),
                        scope_number,
                        window,
                        text,
                        end - start,
                    )
                    .await,
                )
            } else {
                None
            };
            let _ = fs::remove_file(&ahead.audio).await;
            if let Some(recognized) = recognized {
                return recognized;
            }
        }
        if let Some(prefetch) = prefetch {
            let heard = prefetch.words(scope_number, start, end).await?;
            return self
                .check_window(
                    WindowAudio::Track {
                        path: &track.path,
                        start,
                    },
                    Some(heard),
                    scope_number,
                    window,
                    text,
                    end - start,
                )
                .await;
        }
        let audio = self
            .slice(
                ffmpeg,
                &track.path,
                start,
                end,
                scope_number,
                window,
                "window",
            )
            .await?;
        let recognized = self
            .transcribe_checked(&audio, scope_number, window, text, end - start)
            .await;
        let _ = fs::remove_file(audio).await;
        recognized
    }

    /// Recognizes a window before the walk reaches it. A failure is left for
    /// the walk to meet and report when it recognizes the window itself.
    pub(super) async fn hear_ahead(
        &self,
        ffmpeg: &FsPath,
        track: &SyncTrackInput,
        range: (f64, f64),
        scope_number: usize,
        window: usize,
    ) -> Option<HeardAhead> {
        let audio = self
            .slice(
                ffmpeg,
                &track.path,
                range.0,
                range.1,
                scope_number,
                window,
                "ahead",
            )
            .await
            .ok()?;
        let heard = self
            .transcribe(
                &audio,
                scope_number,
                &format!("{window}-ahead"),
                self.recognition.model,
            )
            .await;
        match heard {
            Ok(words) => Some(HeardAhead {
                range,
                audio,
                words,
            }),
            Err(_) => {
                let _ = fs::remove_file(audio).await;
                None
            }
        }
    }

    pub(super) async fn transcribe_checked(
        &self,
        audio_path: &FsPath,
        scope_number: usize,
        window: usize,
        text: &str,
        duration: f64,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        self.check_window(
            WindowAudio::Sliced(audio_path),
            None,
            scope_number,
            window,
            text,
            duration,
        )
        .await
    }

    pub(super) async fn check_window(
        &self,
        audio: WindowAudio<'_>,
        heard: Option<Vec<alignment::RecognizedWord>>,
        scope_number: usize,
        window: usize,
        text: &str,
        duration: f64,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        let words = self
            .recognize_window(audio, heard, scope_number, window, text, duration)
            .await?;
        self.record(|heard| {
            heard.evidence.windows += 1;
            heard.evidence.recognized_seconds += duration;
            heard.words.extend(words.iter().cloned());
        });
        Ok(words)
    }

    pub(super) async fn recognize_window(
        &self,
        audio: WindowAudio<'_>,
        heard: Option<Vec<alignment::RecognizedWord>>,
        scope_number: usize,
        window: usize,
        text: &str,
        duration: f64,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        let recognized = match heard {
            Some(words) => words,
            None => {
                let WindowAudio::Sliced(audio_path) = audio else {
                    anyhow::bail!("A window without prefetched words needs its own audio.");
                };
                self.transcribe(
                    audio_path,
                    scope_number,
                    &window.to_string(),
                    self.recognition.model,
                )
                .await?
            }
        };
        if !alignment::recognition_needs_retry(&recognized, text) {
            return Ok(recognized);
        }
        let model = self.recognition.retry_model;
        self.record(|heard| heard.evidence.recognition_retries += 1);
        let recognized = if !self.recognition.has_retry_model() {
            recognized
        } else {
            update_job_output(
                self.state,
                self.job_id,
                "  Retrying uncertain speech recognition in this window.\n",
            )
            .await;
            let retried = match audio {
                WindowAudio::Sliced(audio_path) => {
                    self.transcribe(audio_path, scope_number, &window.to_string(), model)
                        .await
                }
                WindowAudio::Track { .. } => Err(anyhow::anyhow!(
                    "A prefetched window has no audio of its own to retry."
                )),
            };
            match retried {
                // The retry model is not always the stronger one. A retry
                // that is still uncertain replaces the first pass only when
                // it places more of the text.
                Ok(retry)
                    if alignment::recognition_needs_retry(&retry, text)
                        && alignment::recognition_anchor_count(&retry, text)
                            <= alignment::recognition_anchor_count(&recognized, text) =>
                {
                    recognized
                }
                Ok(retry) => retry,
                Err(error) => {
                    self.note_failed_retry(&error).await;
                    return Ok(recognized);
                }
            }
        };
        let Some(ffmpeg) = self
            .ffmpeg_path
            .filter(|_| duration > 60.0 && alignment::recognition_needs_retry(&recognized, text))
        else {
            return Ok(recognized);
        };
        update_job_output(
            self.state,
            self.job_id,
            "  Checking uncertain recognition in two shorter windows.\n",
        )
        .await;
        let midpoint = duration / 2.0;
        let mut shorter = Vec::new();
        for (part, start, end) in [
            ("left", 0.0, (midpoint + 10.0).min(duration)),
            ("right", (midpoint - 10.0).max(0.0), duration),
        ] {
            let (source, offset) = match audio {
                WindowAudio::Sliced(audio_path) => (audio_path, 0.0),
                WindowAudio::Track { path, start } => (path, start),
            };
            let half = self
                .slice(
                    ffmpeg,
                    source,
                    offset + start,
                    offset + end,
                    scope_number,
                    window,
                    part,
                )
                .await?;
            let result = self
                .transcribe(&half, scope_number, &format!("{window}-{part}"), model)
                .await;
            let _ = fs::remove_file(half).await;
            let words = match result {
                Ok(words) => words,
                Err(error) => {
                    self.note_failed_retry(&error).await;
                    return Ok(recognized);
                }
            };
            for mut word in words {
                word.start_time += start;
                word.end_time += start;
                if (part == "left" && word.start_time < midpoint)
                    || (part == "right" && word.start_time >= midpoint)
                {
                    shorter.push(word);
                }
            }
        }
        if alignment::recognition_anchor_count(&shorter, text)
            <= alignment::recognition_anchor_count(&recognized, text)
        {
            return Ok(recognized);
        }
        #[cfg(test)]
        if let Some(directory) = std::env::var_os("OPERALIBRE_PROBE_OUTPUT") {
            let entries = shorter.iter().map(|word| serde_json::json!({"type":"word", "text":word.text, "startTime":word.start_time, "endTime":word.end_time})).collect::<Vec<_>>();
            fs::write(
                PathBuf::from(directory).join(format!("recognition-{scope_number}-{window}.json")),
                serde_json::to_vec(&entries)?,
            )
            .await?;
        }
        Ok(shorter)
    }

    pub(super) async fn detect_language(
        &self,
        scope: &SyncAlignmentScope,
        track: &SyncTrackInput,
        scope_number: usize,
    ) -> anyhow::Result<Option<(String, String)>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Detected {
            language: String,
            #[serde(default)]
            language_name: String,
            probability: f64,
        }
        let (Some(ffmpeg), Some((start, end))) = (
            self.ffmpeg_path,
            scope
                .audio_range
                .or(track.duration_seconds.map(|seconds| (0.0, seconds))),
        ) else {
            return Ok(None);
        };
        let from = start + ((end - start) / 3.0).min(LANGUAGE_SAMPLE_OFFSET);
        let audio = self
            .slice(
                ffmpeg,
                &track.path,
                from,
                (from + LANGUAGE_SAMPLE_SECONDS).min(end),
                scope_number,
                0,
                "language",
            )
            .await?;
        let output_path = self.temp_dir.join("language.json");
        let detected = run_alignment_cli(
            self.cli_path,
            self.cli_args,
            self.ffmpeg_path,
            &[
                "detect-speech-language".into(),
                audio.as_os_str().into(),
                output_path.as_os_str().into(),
            ],
            "Language detection",
        )
        .await;
        let _ = fs::remove_file(&audio).await;
        detected?;
        let json = read_cli_output(&output_path, "Language detection").await?;
        let _ = fs::remove_file(&output_path).await;
        Ok(serde_json::from_str::<Vec<Detected>>(&json)?
            .into_iter()
            .max_by(|a, b| a.probability.total_cmp(&b.probability))
            .filter(|best| best.probability >= LANGUAGE_CONFIDENCE)
            .map(|best| (best.language, best.language_name)))
    }

    pub(super) async fn note_failed_retry(&self, error: &anyhow::Error) {
        let reason = error.to_string();
        let reason = reason.lines().next().unwrap_or_default();
        update_job_output(
            self.state,
            self.job_id,
            &format!("  Continuing without a failed recognition retry: {reason}\n"),
        )
        .await;
    }

    pub(super) async fn transcribe(
        &self,
        audio_path: &FsPath,
        scope_number: usize,
        window: &str,
        model: &str,
    ) -> anyhow::Result<Vec<alignment::RecognizedWord>> {
        if let Some(cloud) = &self.recognition.cloud {
            anyhow::ensure!(
                cloud_recognition::still_enabled(self.state).await,
                "OpenAI transcription was turned off while this book was syncing. Sync it again to use on-device recognition."
            );
            let entries = cloud
                .transcribe(audio_path, self.recognition.language.as_deref())
                .await?;
            return Ok(alignment::recognized_words(&entries));
        }
        let output_path = self
            .temp_dir
            .join(format!("recognition-{scope_number}-{window}.json"));
        // A Parakeet model runs in the add-on's recognizer, which writes the
        // same timeline the aligner's whisper does.
        if let Some((model, recognizer)) = parakeet_model(model).zip(self.recognizer) {
            self.recognize_served(recognizer, model, audio_path, &output_path)
                .await?;
        } else {
            let mut args: Vec<std::ffi::OsString> = vec![
                "transcribe".into(),
                audio_path.into(),
                output_path.as_os_str().into(),
                "--engine=whisper".into(),
                format!("--whisper.model={model}").into(),
            ];
            if let Some(language) = &self.recognition.language {
                args.push(format!("--language={language}").into());
            }
            run_alignment_cli(
                self.cli_path,
                self.cli_args,
                self.ffmpeg_path,
                &args,
                "Speech recognition",
            )
            .await?;
        }
        let timeline_json = read_cli_output(&output_path, "Speech recognition").await?;
        #[cfg(test)]
        if let Some(directory) = std::env::var_os("OPERALIBRE_PROBE_OUTPUT") {
            fs::copy(
                &output_path,
                PathBuf::from(directory).join(output_path.file_name().unwrap()),
            )
            .await?;
        }
        let _ = fs::remove_file(&output_path).await;
        let entries = alignment::parse_timeline(&timeline_json)?;
        Ok(alignment::recognized_words(&entries))
    }

    /// Recognizes `audio` with the book's recognizer for `model`, starting
    /// it when this is the model's first window or it has left since its last.
    pub(super) async fn recognize_served(
        &self,
        recognizer: &FsPath,
        model: &'static str,
        audio: &FsPath,
        output: &FsPath,
    ) -> anyhow::Result<()> {
        const WHAT: &str = "Speech recognition";
        // A recognizer that leaves just as a request reaches it ends cleanly
        // without answering. The request goes to a new one, once.
        for _ in 0..2 {
            let mut worker = match self.workers.take(model) {
                Some(worker) => worker,
                None => RecognizerWorker::start(
                    self.cli_path,
                    recognizer,
                    self.ffmpeg_path,
                    self.temp_dir,
                    model,
                    model == self.recognition.model,
                )?,
            };
            // Past the timeout the recognizer is dropped, which stops it.
            let answer =
                tokio::time::timeout(ALIGNMENT_COMMAND_TIMEOUT, worker.recognize(audio, output))
                    .await
                    .map_err(|_| cli_timed_out(WHAT))?;
            match answer {
                Ok(()) => {
                    self.workers.keep(worker);
                    return Ok(());
                }
                Err(RecognizerFailure::Refused(error)) => {
                    self.workers.keep(worker);
                    anyhow::bail!("{WHAT} failed:\n{error}");
                }
                Err(RecognizerFailure::Gone(status)) if status.success() => {}
                Err(RecognizerFailure::Gone(status)) => {
                    let stderr = fs::read(&worker.stderr).await.unwrap_or_default();
                    return Err(cli_failed(WHAT, status, &stderr));
                }
            }
        }
        Err(cli_wrote_nothing(WHAT))
    }

    pub(super) async fn mask_unspoken_sentences(
        &self,
        transcript: &mut alignment::Transcript,
        recognized: &[alignment::RecognizedWord],
        range: std::ops::Range<u64>,
    ) -> u64 {
        let mut window = transcript.window(range.start, range.end);
        let count = window.mask_unspoken_sentences(recognized);
        let mut masked = 0;
        if count > 0 {
            let start = alignment::utf16_to_byte_index(&transcript.text, range.start);
            let end = alignment::utf16_to_byte_index(&transcript.text, range.end);
            masked = sync_report::text_units(&transcript.text[start..end])
                .saturating_sub(sync_report::text_units(&window.text));
            transcript.text.replace_range(start..end, &window.text);
            update_job_output(
                self.state,
                self.job_id,
                &format!("  Left {count} unspoken text passage(s) unmatched.\n"),
            )
            .await;
        }
        masked
    }

    pub(super) async fn include_unmapped_narration(
        &self,
        transcript: &mut alignment::Transcript,
        recognized: &[alignment::RecognizedWord],
        at_scope_end: bool,
    ) {
        let mut count = transcript.include_unmapped_narration(recognized);
        if at_scope_end {
            count += transcript.include_unmapped_trailing_narration(recognized);
        }
        if count > 0 {
            update_job_output(
                self.state,
                self.job_id,
                &format!(
                    "  Kept {count} additional narration passage(s) separate from EPUB text.\n"
                ),
            )
            .await;
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one window alignment needs the audio, transcript, offset, numbering, label, recognized words and duration"
    )]
    pub(super) async fn align(
        &self,
        audio_path: &FsPath,
        transcript: &alignment::Transcript,
        time_offset_seconds: f64,
        scope_number: usize,
        window: usize,
        label: &str,
        recognized: &[alignment::RecognizedWord],
        duration: f64,
    ) -> anyhow::Result<ScopeAlignment> {
        let mut interruptions = alignment::interrupted_passages(transcript, recognized);
        let candidates = interruptions
            .iter()
            .map(|gap| (gap.text_start_utf16, gap.text_end_utf16))
            .collect::<Vec<_>>();
        let confirmation;
        let recognized = if interruptions.is_empty() || !self.recognition.has_retry_model() {
            recognized
        } else {
            update_job_output(
                self.state,
                self.job_id,
                "  Verifying apparently missing narration before splitting alignment.\n",
            )
            .await;
            confirmation = match self
                .transcribe(
                    audio_path,
                    scope_number,
                    &format!("{window}-interruption-check"),
                    self.recognition.retry_model,
                )
                .await
            {
                Ok(words) => words,
                Err(error) => {
                    self.note_failed_retry(&error).await;
                    interruptions.clear();
                    Vec::new()
                }
            };
            let confirmed = alignment::interrupted_passages(transcript, &confirmation);
            interruptions.retain(|gap| {
                confirmed.iter().any(|other| {
                    gap.text_start_utf16 == other.text_start_utf16
                        && gap.text_end_utf16 == other.text_end_utf16
                })
            });
            if alignment::recognition_anchor_count(&confirmation, &transcript.text)
                > alignment::recognition_anchor_count(recognized, &transcript.text)
            {
                &confirmation
            } else {
                recognized
            }
        };
        let unheard = alignment::unheard_interruption_endings(transcript, recognized);
        let spliced;
        let recognized = match self.ffmpeg_path {
            Some(ffmpeg) if !unheard.is_empty() && self.recognition.has_retry_model() => {
                update_job_output(
                    self.state,
                    self.job_id,
                    "  Rechecking where narration resumes after apparently missing narration.\n",
                )
                .await;
                let mut known = candidates;
                known.extend(
                    alignment::interrupted_passages(transcript, recognized)
                        .iter()
                        .map(|gap| (gap.text_start_utf16, gap.text_end_utf16)),
                );
                let mut words = recognized.to_vec();
                for (part, (start, end)) in unheard.into_iter().enumerate() {
                    let audio = self
                        .slice(
                            ffmpeg,
                            audio_path,
                            start,
                            end,
                            scope_number,
                            window,
                            &format!("opening-{part}"),
                        )
                        .await?;
                    let heard = self
                        .transcribe(
                            &audio,
                            scope_number,
                            &format!("{window}-opening-{part}"),
                            self.recognition.retry_model,
                        )
                        .await;
                    let _ = fs::remove_file(audio).await;
                    match heard {
                        Ok(clip) => {
                            words = alignment::splice_recognition(&words, start, end, &clip)
                        }
                        Err(error) => {
                            self.note_failed_retry(&error).await;
                            break;
                        }
                    }
                }
                interruptions.extend(
                    alignment::interrupted_passages(transcript, &words)
                        .into_iter()
                        .filter(|gap| !known.contains(&(gap.text_start_utf16, gap.text_end_utf16))),
                );
                interruptions.sort_by_key(|gap| gap.text_start_utf16);
                spliced = words;
                &spliced
            }
            _ => recognized,
        };
        let mut fragments: Vec<alignment::SyncFragment> = Vec::new();
        let mut recovery_gaps = Vec::new();
        let mut text_start = 0;
        let mut audio_start = 0.0;
        if let Some(ffmpeg) = self.ffmpeg_path
            && !interruptions.is_empty()
        {
            for (part, interruption) in interruptions
                .iter()
                .map(Some)
                .chain(std::iter::once(None))
                .enumerate()
            {
                let text_end = interruption.map_or(transcript.len_utf16(), |g| g.text_start_utf16);
                let audio_end = interruption
                    .map_or(duration, |g| g.start_seconds)
                    .min(duration);
                if audio_end > audio_start + 0.1 {
                    let audio = self
                        .slice(
                            ffmpeg,
                            audio_path,
                            audio_start,
                            audio_end,
                            scope_number,
                            window,
                            &format!("trusted-{part}"),
                        )
                        .await?;
                    let text = transcript.window(text_start, text_end);
                    let speech = recognized
                        .iter()
                        .filter(|w| w.start_time >= audio_start && w.end_time <= audio_end)
                        .cloned()
                        .map(|mut w| {
                            w.start_time -= audio_start;
                            w.end_time -= audio_start;
                            w
                        })
                        .collect::<Vec<_>>();
                    let aligned = self
                        .align_pass(
                            &audio,
                            &text,
                            time_offset_seconds + audio_start,
                            scope_number,
                            window,
                            label,
                            &speech,
                        )
                        .await;
                    let _ = fs::remove_file(audio).await;
                    let aligned = aligned?;
                    fragments.extend(aligned);
                }
                if let Some(gap) = interruption {
                    text_start = gap.text_end_utf16;
                    audio_start = gap.end_seconds;
                }
            }
            for gap in &interruptions {
                let start_seconds = fragments
                    .iter()
                    .rev()
                    .find(|f| f.end_seconds <= time_offset_seconds + gap.start_seconds + 0.001)
                    .map_or(time_offset_seconds, |f| f.end_seconds);
                let end_seconds = fragments
                    .iter()
                    .find(|f| f.start_seconds >= time_offset_seconds + gap.end_seconds - 0.001)
                    .map_or(time_offset_seconds + duration, |f| f.start_seconds);
                if end_seconds > start_seconds {
                    recovery_gaps.push(alignment::RecoveryGap {
                        start_seconds,
                        end_seconds,
                    });
                }
            }
        } else {
            fragments = self
                .align_pass(
                    audio_path,
                    transcript,
                    time_offset_seconds,
                    scope_number,
                    window,
                    label,
                    recognized,
                )
                .await?;
        }
        Ok(ScopeAlignment {
            fragments,
            recovery_gaps,
            skipped_text: 0,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one alignment pass needs the audio, transcript, offset, numbering, label and recognized words"
    )]
    pub(super) async fn align_pass(
        &self,
        audio_path: &FsPath,
        transcript: &alignment::Transcript,
        time_offset_seconds: f64,
        scope_number: usize,
        window: usize,
        label: &str,
        recognized: &[alignment::RecognizedWord],
    ) -> anyhow::Result<Vec<alignment::SyncFragment>> {
        let mapped_end = transcript
            .sections
            .iter()
            .filter(|section| !section.href.is_empty())
            .map(|section| section.end_utf16)
            .max()
            .unwrap_or(0);
        let prose = transcript.window(0, mapped_end);
        let clipped_audio = if mapped_end < transcript.len_utf16()
            && let (Some(ffmpeg), Some(end)) =
                (self.ffmpeg_path, prose.narrated_text_end(recognized))
        {
            Some(
                self.slice(ffmpeg, audio_path, 0.0, end, scope_number, window, "prose")
                    .await?,
            )
        } else {
            None
        };
        let transcript = if clipped_audio.is_some() {
            &prose
        } else {
            transcript
        };
        let audio_path = clipped_audio.as_deref().unwrap_or(audio_path);
        let transcript_path = self
            .temp_dir
            .join(format!("transcript-{scope_number}-{window}.txt"));
        #[expect(
            clippy::disallowed_methods,
            reason = "a scratch file in the job's temp dir"
        )]
        fs::write(&transcript_path, &transcript.text).await?;
        let output_path = self
            .temp_dir
            .join(format!("alignment-{scope_number}-{window}.json"));
        let mut args: Vec<std::ffi::OsString> = vec![
            "align".into(),
            audio_path.into(),
            transcript_path.as_os_str().into(),
            output_path.as_os_str().into(),
        ];
        if let Some(language) = &self.recognition.language {
            args.push(format!("--language={language}").into());
        }
        run_alignment_cli(
            self.cli_path,
            self.cli_args,
            self.ffmpeg_path,
            &args,
            &format!("Alignment of `{label}`"),
        )
        .await?;
        let timeline_json =
            read_cli_output(&output_path, &format!("Alignment of `{label}`")).await?;
        #[cfg(test)]
        if let Some(directory) = std::env::var_os("OPERALIBRE_PROBE_OUTPUT") {
            fs::copy(
                &output_path,
                PathBuf::from(directory).join(output_path.file_name().unwrap()),
            )
            .await?;
        }
        let _ = fs::remove_file(&output_path).await;
        let _ = fs::remove_file(&transcript_path).await;
        if let Some(path) = clipped_audio {
            let _ = fs::remove_file(path).await;
        }
        let mut entries = alignment::parse_timeline(&timeline_json)?;
        alignment::recover_zero_duration_sentences(&mut entries, &transcript.text, recognized);
        alignment::reconcile_sentence_starts(&mut entries, &transcript.text, recognized);
        alignment::reconcile_word_clocks(&mut entries, &transcript.text, recognized);
        Ok(alignment::fragments_from_timeline(
            &entries,
            transcript,
            time_offset_seconds,
        ))
    }
}

use crate::updates::SyncAddonRuntime;
use crate::*;

use super::*;

pub(crate) fn sync_inputs(
    library: &LibraryState,
    book_id: &str,
) -> Result<(PathBuf, Vec<SyncTrackInput>), ApiError> {
    let book = library.book(book_id)?;
    let reading_file = book
        .reading_file
        .as_ref()
        .filter(|reading_file| reading_file.extension == "epub")
        .ok_or(ApiError::bad_request(
            "Sync generation needs an EPUB readalong companion for this book.",
        ))?;
    let epub_path = library
        .reading_paths
        .get(&reading_file.id)
        .cloned()
        .ok_or(ApiError::not_found("Readalong path not found"))?;
    let tracks = book
        .tracks
        .iter()
        .map(|track| {
            library
                .track_paths
                .get(&track.id)
                .cloned()
                .map(|path| SyncTrackInput {
                    path,
                    title: track.title.clone(),
                    duration_seconds: track.duration_seconds,
                    chapters: track
                        .chapters
                        .iter()
                        .map(|chapter| SyncChapterInput {
                            title: chapter.title.clone(),
                            start_seconds: chapter.start_seconds,
                            end_seconds: chapter.end_seconds,
                        })
                        .collect(),
                })
                .ok_or(ApiError::not_found("Track path not found"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((epub_path, tracks))
}

#[derive(Clone)]
pub(crate) struct SyncTrackInput {
    pub(crate) path: PathBuf,
    pub(crate) title: String,
    pub(crate) duration_seconds: Option<f64>,
    pub(crate) chapters: Vec<SyncChapterInput>,
}

#[derive(Clone)]
pub(crate) struct SyncChapterInput {
    pub(crate) title: String,
    pub(crate) start_seconds: f64,
    pub(crate) end_seconds: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct SyncAlignmentScope {
    pub(crate) track_index: usize,
    pub(crate) section_range: std::ops::Range<usize>,
    pub(crate) audio_range: Option<(f64, f64)>,
    pub(crate) time_offset_seconds: f64,
    pub(crate) label: String,
}

pub(super) const ALIGN_PROGRESS_START: f64 = 0.03;
pub(super) const ALIGN_PROGRESS_END: f64 = 0.95;
pub(super) struct ScopeProgress {
    pub(super) base: f64,
    pub(super) span: f64,
    pub(super) step: String,
    pub(super) completed: usize,
    pub(super) total: usize,
}

impl ScopeProgress {
    pub(super) fn at(&self, done: f64) -> JobProgress {
        JobProgress::new(self.step.clone())
            .fraction(self.base + self.span * done.clamp(0.0, 1.0))
            .steps(self.completed, self.total)
    }

    pub(super) fn indeterminate(&self) -> JobProgress {
        JobProgress::new(self.step.clone()).steps(self.completed, self.total)
    }
}

pub(crate) fn scope_audio_seconds(
    scope: &SyncAlignmentScope,
    tracks: &[SyncTrackInput],
) -> Option<f64> {
    match scope.audio_range {
        Some((start, end)) => (end > start).then_some(end - start),
        None => tracks[scope.track_index]
            .duration_seconds
            .filter(|seconds| *seconds > 0.0),
    }
}

pub(super) fn scope_progress_weights(
    scopes: &[SyncAlignmentScope],
    tracks: &[SyncTrackInput],
) -> Vec<f64> {
    scopes
        .iter()
        .map(|scope| scope_audio_seconds(scope, tracks))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_else(|| vec![1.0; scopes.len()])
}

#[derive(Debug)]
pub(crate) struct SyncGenerated {
    pub(crate) fragment_count: usize,
    pub(crate) failed: Vec<JobChapter>,
}

pub(super) const FAIL_FAST_CHAPTERS: usize = 3;
pub(super) fn generated_map_path(state: &AppState, book_id: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(
        is_plain_file_token(book_id),
        "Invalid book ID for sync generation."
    );
    Ok(state
        .sync_dir
        .join(format!("{book_id}{SYNC_SIDECAR_SUFFIX}")))
}

pub(super) async fn read_sync_map(
    path: &FsPath,
) -> anyhow::Result<(alignment::SyncMap, sync_report::MapIdentity)> {
    let path = path.to_path_buf();
    let bytes =
        tokio::task::spawn_blocking(move || sync_report::read_sync_map_file(&path)).await??;
    let map: alignment::SyncMap = serde_json::from_slice(&bytes)?;
    let identity = sync_report::MapIdentity::from_bytes(map.generated_at.clone(), &bytes);
    Ok((map, identity))
}

pub(crate) async fn run_sync_generation(
    state: &AppState,
    job_id: &str,
    book_id: &str,
    runtime: &SyncAddonRuntime,
    epub_path: &FsPath,
    tracks: &[SyncTrackInput],
    chapters: Option<&[usize]>,
) -> anyhow::Result<SyncGenerated> {
    // A persisted job may predate validation at the queue boundary.
    let sync_path = generated_map_path(state, book_id)?;
    let inputs = while_running(
        state,
        job_id,
        inputs::prepare(
            &state.library_root,
            &state.download_temp_dir,
            state.min_download_free_bytes,
            epub_path,
            tracks,
        ),
    )
    .await?;
    let epub = &inputs.epub;
    let tracks = inputs.tracks.as_slice();
    update_job_progress(
        state,
        job_id,
        JobProgress::new("Matching the chapters to the text").fraction(0.01),
    )
    .await;
    update_job_output(
        state,
        job_id,
        &format!(
            "Extracted {} text sections and {} table-of-contents entries from the EPUB.\n",
            epub.sections.len(),
            epub.toc.len()
        ),
    )
    .await;

    let plan = plan_scopes(epub, tracks, runtime.ffmpeg_path.is_some())?;
    if let Some(note) = &plan.note {
        update_job_output(state, job_id, &format!("{note}\n")).await;
    }
    let scopes = plan.scopes;
    let spans = sync_report::chapter_spans(epub, tracks, &scopes);
    let labels = spans
        .iter()
        .map(|span| span.label.clone())
        .collect::<Vec<_>>();
    let map_path = state
        .library
        .read()
        .await
        .sync_paths
        .get(book_id)
        .cloned()
        .unwrap_or_else(|| sync_path.clone());
    let rerun = match chapters {
        Some(chapters) => {
            let (sync_dir, book, path, spans, chapters) = (
                state.sync_dir.clone(),
                book_id.to_string(),
                map_path.clone(),
                spans.clone(),
                chapters.to_vec(),
            );
            let allowed_roots = vec![state.library_root.clone(), state.sync_dir.clone()];
            let base = tokio::task::spawn_blocking(move || {
                sync_report::rerun_base(&sync_dir, &book, &path, &spans, &chapters, &allowed_roots)
            })
            .await?
            .map_err(|message| anyhow::anyhow!(message))?;
            update_job_output(
                state,
                job_id,
                &format!(
                    "Re-running {}; the rest of the map stays as it is.\n",
                    chapter_labels(&base.chapters)
                ),
            )
            .await;
            Some(base)
        }
        None => None,
    };
    let mut selected = chapters.map_or_else(|| (0..scopes.len()).collect(), <[usize]>::to_vec);
    selected.sort_unstable();
    selected.dedup();

    let temp_dir = &inputs.directory;
    let mut recognition = book_recognition(state, book_id, epub).await;
    if recognition.cloud.is_none()
        && let Some(recognizer) = runtime.recognizer.as_deref()
    {
        update_job_progress(
            state,
            job_id,
            JobProgress::new("Preparing speech recognition").fraction(0.02),
        )
        .await;
        match recognizer_plan(
            runtime,
            recognizer,
            recognition.language.as_deref(),
            state.update_manager.recognition_gpu().await,
            temp_dir.path(),
        )
        .await
        {
            Ok(plan) => {
                if let Some(note) = &plan.note {
                    update_job_output(state, job_id, &format!("{note}\n")).await;
                }
                recognition = recognition.with_plan(&plan);
            }
            Err(error) => {
                let reason = format!("{error:#}");
                update_job_output(
                    state,
                    job_id,
                    &format!(
                        "The add-on's Parakeet recognizer could not start, so this book uses whisper: {}\n",
                        reason.lines().next().unwrap_or_default()
                    ),
                )
                .await;
            }
        }
    }
    if runtime.ffmpeg_path.is_some() {
        update_job_output(
            state,
            job_id,
            &format!(
                "Audio longer than {:.0} minutes is aligned in {:.0}-second windows anchored by speech recognition ({}).\n",
                MAX_SINGLE_PASS_SECONDS / 60.0,
                WINDOW_SECONDS,
                recognition.describe()
            ),
        )
        .await;
    }

    let scope_unit = if tracks.len() > 1 {
        "track"
    } else if scopes.len() > 1 {
        "chapter"
    } else {
        "section"
    };
    let scope_weights = scope_progress_weights(&scopes, tracks);
    let total_weight = selected
        .iter()
        .map(|&index| scope_weights[index])
        .sum::<f64>()
        .max(f64::MIN_POSITIVE);
    let mut done_weight = 0.0f64;
    let checkpoint_path = sync_checkpoint_path(state, job_id);
    let fingerprint = checkpoint_fingerprint(&inputs.fingerprint, &scopes, runtime, &recognition);
    let fingerprint = while_running(state, job_id, fingerprint).await?;
    let mut run = SyncCheckpoint {
        fingerprint,
        completed_scopes: 0,
        fragments: Vec::new(),
        recovery_gaps: if tracks.len() == 1 && rerun.is_none() {
            unscoped_audio_gaps(&tracks[0], &scopes)
        } else {
            Vec::new()
        },
        outcomes: Vec::new(),
    };
    if let Some(checkpoint) = read_checkpoint(&checkpoint_path).await?
        && checkpoint.fingerprint == run.fingerprint
        && checkpoint.completed_scopes <= selected.len()
    {
        run = checkpoint;
        done_weight = selected[..run.completed_scopes]
            .iter()
            .map(|&index| scope_weights[index])
            .sum();
    }
    let prefetch = recognition
        .cloud
        .clone()
        .zip(runtime.ffmpeg_path.as_deref())
        .map(|(cloud, ffmpeg)| {
            let scopes = selected[run.completed_scopes..]
                .iter()
                .filter_map(|&number| {
                    let scope = &scopes[number];
                    let track = &tracks[scope.track_index];
                    let (start, end) = match scope.audio_range {
                        Some(range) => range,
                        None => (0.0, track.duration_seconds?),
                    };
                    (end - start > 0.5 && !scope_transcript(epub, scope).text.trim().is_empty())
                        .then(|| {
                            let mut pieces = CloudPrefetch::new(
                                state,
                                cloud.clone(),
                                recognition.language.clone(),
                                ffmpeg,
                                &track.path,
                                temp_dir.path(),
                                number,
                                start,
                                end,
                            );
                            pieces.pass = "planned";
                            (number, pieces)
                        })
                })
                .collect();
            tokio::sync::Mutex::new(BookPrefetch { scopes })
        });
    let mut aligner = Aligner::new(state, job_id, runtime, temp_dir.path(), &recognition);
    aligner.prefetch = prefetch.as_ref();
    // Chapters are picked for another run because their timing was not good.
    aligner.quick &= rerun.is_none();
    let mut attempted = selected[..run.completed_scopes]
        .iter()
        .filter(|&&index| spans[index].text_units > 0)
        .count();
    let systemic_failures = |outcomes: &[sync_report::ScopeOutcome]| {
        outcomes
            .iter()
            .filter(|outcome| {
                outcome.error.as_deref().is_some_and(|error| {
                    sync_report::classify_error(error) != sync_report::Cause::NoisyAudio
                })
            })
            .count()
    };
    let mut gave_up = false;
    let previous_map = tokio::sync::OnceCell::new();
    pause_at_checkpoint(state, job_id).await?;
    for (position, &scope_number) in selected.iter().enumerate().skip(run.completed_scopes) {
        let scope = &scopes[scope_number];
        let track = &tracks[scope.track_index];
        let progress = ScopeProgress {
            base: ALIGN_PROGRESS_START
                + (ALIGN_PROGRESS_END - ALIGN_PROGRESS_START) * (done_weight / total_weight),
            span: (ALIGN_PROGRESS_END - ALIGN_PROGRESS_START)
                * (scope_weights[scope_number] / total_weight),
            step: if rerun.is_some() {
                format!(
                    "Re-running {scope_unit} {} of {}: {}",
                    scope_number + 1,
                    scopes.len(),
                    scope.label
                )
            } else if scopes.len() > 1 {
                format!(
                    "Aligning {scope_unit} {} of {}: {}",
                    scope_number + 1,
                    scopes.len(),
                    scope.label
                )
            } else {
                "Aligning the narration to the text".to_string()
            },
            completed: position,
            total: selected.len(),
        };
        done_weight += scope_weights[scope_number];
        let transcript = scope_transcript(epub, scope);
        if transcript.text.trim().is_empty() {
            continue;
        }
        attempted += 1;
        update_job_progress(state, job_id, progress.at(0.0)).await;
        update_job_output(
            state,
            job_id,
            &format!(
                "Aligning {} of {}: {} (this can take a while)...\n",
                scope_number + 1,
                scopes.len(),
                scope.label
            ),
        )
        .await;

        let Some(aligned) =
            align_unless_paused(&aligner, scope, track, &transcript, scope_number, &progress).await
        else {
            update_job_progress(state, job_id, progress.at(0.0)).await;
            pause_at_checkpoint(state, job_id).await?;
            return Err(SyncPaused.into());
        };
        let evidence = aligner.take_evidence(&transcript.text);
        let outcome = match aligned {
            Ok(aligned) => {
                update_job_output(
                    state,
                    job_id,
                    &format!("  Matched {} sentences.\n", aligned.fragments.len()),
                )
                .await;
                run.fragments.extend(aligned.fragments);
                run.recovery_gaps.extend(aligned.recovery_gaps);
                sync_report::ScopeOutcome {
                    skipped_text: aligned.skipped_text,
                    evidence,
                    ..Default::default()
                }
            }
            Err(error) => {
                let detail = format!("{error:#}");
                update_job_output(state, job_id, &format!("  Could not align: {detail}\n")).await;
                if rerun.is_none() {
                    let range = spans[scope_number].range();
                    let previous = previous_map
                        .get_or_init(|| async {
                            read_sync_map(&map_path).await.ok().map(|(map, _)| map)
                        })
                        .await;
                    let (kept, kept_gaps) = previous
                        .as_ref()
                        .map(|map| sync_report::chapter_timing(map, &range))
                        .unwrap_or_default();
                    if !kept.is_empty() {
                        run.fragments.extend(kept);
                        run.recovery_gaps.extend(kept_gaps);
                    } else if range.end.is_finite() {
                        run.recovery_gaps.push(alignment::RecoveryGap {
                            start_seconds: range.start,
                            end_seconds: range.end,
                        });
                    }
                }
                sync_report::ScopeOutcome {
                    error: Some(detail),
                    evidence,
                    ..Default::default()
                }
            }
        };
        run.outcomes.resize_with(scope_number, Default::default);
        run.outcomes.push(outcome);
        if attempted >= FAIL_FAST_CHAPTERS && systemic_failures(&run.outcomes) == attempted {
            update_job_output(
                state,
                job_id,
                &format!("The first {attempted} chapters all failed; stopping.\n"),
            )
            .await;
            gave_up = true;
            break;
        }
        run.completed_scopes = position + 1;
        save_checkpoint(&checkpoint_path, &run).await?;
        update_job_progress(state, job_id, progress.at(1.0)).await;
        pause_at_checkpoint(state, job_id).await?;
    }

    if let Some(book) = &prefetch {
        for (_, scope) in &mut book.lock().await.scopes {
            scope.finish();
        }
    }

    if !gave_up {
        let fixes = AutomaticFixes {
            aligner: &aligner,
            epub,
            tracks,
            scopes: &scopes,
            spans: &spans,
            labels: &labels,
            checkpoint_path: &checkpoint_path,
        };
        fixes.run(&selected, &mut run).await?;
    }
    let SyncCheckpoint {
        mut fragments,
        mut recovery_gaps,
        outcomes,
        ..
    } = run;
    let language = recognition.language.as_deref();

    let failed = selected
        .iter()
        .filter_map(|&index| {
            let outcome = outcomes.get(index)?;
            let error = outcome.error.as_deref()?;
            let cause = sync_report::diagnose_chapter(&sync_report::ChapterEvidence {
                grade: Some(sync_report::Grade::Failed),
                outcome,
                language,
                labels: &labels,
            })
            .map_or_else(
                || sync_report::classify_error(error),
                |diagnosis| diagnosis.cause,
            );
            Some(JobChapter {
                index,
                label: scopes[index].label.clone(),
                cause: Some(cause),
            })
        })
        .collect::<Vec<_>>();
    let all_failed = !failed.is_empty() && failed.len() == attempted;
    let failure = || {
        let detail = failed
            .last()
            .and_then(|chapter| outcomes[chapter.index].error.clone());
        anyhow::anyhow!(detail.unwrap_or_default())
    };
    if all_failed && rerun.is_none() {
        let mut graded = sync_report::grade_chapters(
            &sync_report::with_outcomes(&spans, &outcomes),
            fragments
                .iter()
                .map(|f| (f.start_seconds, f.end_seconds, f.text.as_str())),
            &recovery_gaps,
        );
        sync_report::diagnose_chapters(&mut graded, &outcomes, &labels, language);
        return Err(sync_report::DiagnosedFailure::from_chapters(
            &graded,
            failure().to_string(),
        ));
    }
    update_job_progress(
        state,
        job_id,
        JobProgress::new("Saving the sync map").fraction(ALIGN_PROGRESS_END),
    )
    .await;

    while_running(state, job_id, inputs.verify(&state.library_root)).await?;
    pause_at_checkpoint(state, job_id).await?;
    let before_publish = async {
        while_running(state, job_id, inputs.check_revisions(&state.library_root)).await?;
        pause_at_checkpoint(state, job_id).await
    };
    let (sync_map, identity) = match &rerun {
        None => {
            if fragments.is_empty() {
                let mut graded = sync_report::grade_chapters(
                    &sync_report::with_outcomes(&spans, &outcomes),
                    std::iter::empty(),
                    &recovery_gaps,
                );
                sync_report::diagnose_chapters(&mut graded, &outcomes, &labels, language);
                return Err(sync_report::DiagnosedFailure::from_chapters(
                    &graded,
                    "Alignment produced no usable sentence fragments.".into(),
                ));
            }
            fragments.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
            let sync_map = alignment::SyncMap {
                version: alignment::SYNC_MAP_VERSION,
                mapping_revision: alignment::MAPPING_REVISION,
                generator: Some("echogarden".to_string()),
                generated_at: Some(now_unix_string()),
                precision: Some(alignment::PRECISION_SENTENCE.to_string()),
                fragments,
                recovery_gaps,
            };
            let identity = write_sync_map(&sync_path, &sync_map, before_publish).await?;
            (sync_map, identity)
        }
        Some(base) => {
            let (mut sync_map, mut identity) = read_sync_map(&map_path).await?;
            anyhow::ensure!(identity == base.map, sync_report::BOOK_CHANGED);
            if !all_failed {
                for &index in &selected {
                    if outcomes.get(index).is_some_and(|o| o.error.is_none()) {
                        sync_report::remove_chapter_timing(
                            &mut sync_map.fragments,
                            &mut sync_map.recovery_gaps,
                            &spans[index].range(),
                        );
                    }
                }
                sync_map.fragments.append(&mut fragments);
                sync_map.recovery_gaps.append(&mut recovery_gaps);
                sync_map
                    .fragments
                    .sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
                sync_map.generated_at = Some(now_unix_string());
                identity = write_sync_map(&sync_path, &sync_map, before_publish).await?;
            } else {
                before_publish.await?;
            }
            (sync_map, identity)
        }
    };
    let mut graded = sync_report::grade_chapters(
        &sync_report::with_outcomes(&spans, &outcomes),
        sync_map
            .fragments
            .iter()
            .map(|f| (f.start_seconds, f.end_seconds, f.text.as_str())),
        &sync_map.recovery_gaps,
    );
    sync_report::diagnose_chapters(&mut graded, &outcomes, &labels, language);
    let report = match rerun {
        None => sync_report::SyncReport::new(identity, sync_report::Graded::Run, graded),
        Some(base) => {
            let mut chapters = base.report.chapters;
            for (chapter, regraded) in chapters.iter_mut().zip(graded) {
                if selected.binary_search(&chapter.index).is_ok()
                    && outcomes.get(chapter.index).is_some()
                {
                    *chapter = regraded;
                }
            }
            sync_report::SyncReport::new(identity, base.report.graded, chapters)
        }
    };
    if let Err(error) = sync_report::publish_report(state, book_id, &report).await {
        update_job_output(
            state,
            job_id,
            &format!("Could not save the chapter grades: {}\n", error.message),
        )
        .await;
    }
    if all_failed {
        return Err(failure());
    }

    let _ = fs::remove_file(checkpoint_path).await;
    Ok(SyncGenerated {
        fragment_count: sync_map.fragments.len(),
        failed,
    })
}

async fn while_running<T>(
    state: &AppState,
    job_id: &str,
    work: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    tokio::pin!(work);
    loop {
        tokio::select! {
            biased;
            _ = wait_for_manual_pause(state, job_id) => pause_at_checkpoint(state, job_id).await?,
            result = &mut work => return result,
        }
    }
}

pub(super) async fn align_unless_paused(
    aligner: &Aligner<'_>,
    scope: &SyncAlignmentScope,
    track: &SyncTrackInput,
    transcript: &alignment::Transcript,
    scope_number: usize,
    progress: &ScopeProgress,
) -> Option<anyhow::Result<ScopeAlignment>> {
    tokio::select! {
        biased;
        _ = wait_for_manual_pause(aligner.state, aligner.job_id) => None,
        result = aligner.align_scope(scope, track, transcript, scope_number, progress) => Some(result),
    }
}

pub(super) async fn read_checkpoint(path: &FsPath) -> anyhow::Result<Option<SyncCheckpoint>> {
    let bytes = match fs::read(path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match serde_json::from_slice(&bytes) {
        Ok(checkpoint) => Ok(Some(checkpoint)),
        Err(error) => {
            tracing::warn!(
                ?error,
                path = %path.display(),
                "discarding a read-along checkpoint that could not be read"
            );
            Ok(None)
        }
    }
}

pub(super) async fn save_checkpoint(
    path: &FsPath,
    checkpoint: &SyncCheckpoint,
) -> anyhow::Result<()> {
    fs::create_dir_all(path.parent().unwrap()).await?;
    write_bytes_atomic(path, &serde_json::to_vec(checkpoint)?)
        .await
        .map_err(|error| anyhow::anyhow!(error.message))
}

pub(super) const REPAIR_MIN_MATCH: f64 = 0.4;
pub(super) const REPAIR_MARGIN: f64 = 0.25;
pub(super) const UNMATCHED_WORDS_IN_TEXT: f64 = 0.35;
pub(super) const LANGUAGE_SAMPLE_SECONDS: f64 = 30.0;
pub(super) const LANGUAGE_SAMPLE_OFFSET: f64 = 60.0;
pub(super) const LANGUAGE_CONFIDENCE: f64 = 0.6;
pub(super) struct AutomaticFixes<'a> {
    pub(super) aligner: &'a Aligner<'a>,
    pub(super) epub: &'a alignment::EpubDocument,
    pub(super) tracks: &'a [SyncTrackInput],
    pub(super) scopes: &'a [SyncAlignmentScope],
    pub(super) spans: &'a [sync_report::ChapterSpan],
    pub(super) labels: &'a [String],
    pub(super) checkpoint_path: &'a FsPath,
}

#[derive(Default)]
pub(super) struct Clues {
    pub(super) heard: Option<String>,
    pub(super) detection_tried: bool,
    pub(super) transcripts: Option<Vec<String>>,
}

impl AutomaticFixes<'_> {
    pub(super) async fn run(
        &self,
        selected: &[usize],
        run: &mut SyncCheckpoint,
    ) -> anyhow::Result<()> {
        let language = self.aligner.recognition.language.as_deref();
        let heard = run
            .outcomes
            .iter()
            .find_map(|outcome| outcome.evidence.heard_language.clone());
        let mut clues = Clues {
            detection_tried: heard.is_some(),
            heard,
            transcripts: None,
        };
        let mut suggested = false;
        for &index in selected {
            while let Some(outcome) = run.outcomes.get(index) {
                let span = sync_report::with_outcome(self.spans, index, outcome);
                let Some(grade) = chapter_grade(&span, &run.fragments, &run.recovery_gaps)
                    .filter(|grade| *grade >= sync_report::Grade::Poor)
                else {
                    break;
                };
                let content_problem = outcome.error.as_deref().is_none_or(|error| {
                    sync_report::classify_error(error) == sync_report::Cause::NoisyAudio
                });
                if content_problem
                    && outcome
                        .evidence
                        .words_in_text()
                        .is_none_or(|share| share < UNMATCHED_WORDS_IN_TEXT)
                {
                    self.look_closer(index, run, &mut clues).await?;
                }
                let Some(diagnosis) =
                    sync_report::diagnose_chapter(&sync_report::ChapterEvidence {
                        grade: Some(grade),
                        outcome: &run.outcomes[index],
                        language,
                        labels: self.labels,
                    })
                else {
                    break;
                };
                if diagnosis.fix.kind == sync_report::FixKind::Suggested && !suggested {
                    suggested = true;
                    update_job_output(
                        self.aligner.state,
                        self.aligner.job_id,
                        &format!(
                            "{} and any chapters like it need the book re-synced as {}; choose that from its chapter grades.\n",
                            self.labels[index],
                            clues.heard.as_deref().unwrap_or_default()
                        ),
                    )
                    .await;
                }
                if diagnosis.fix.kind != sync_report::FixKind::Auto || diagnosis.fix.attempted {
                    break;
                }
                if diagnosis.cause == sync_report::Cause::NoisyAudio
                    && self.aligner.recognition.larger().is_none()
                {
                    break;
                }
                self.attempt(index, diagnosis.cause, grade, run).await?;
            }
        }
        pause_at_checkpoint(self.aligner.state, self.aligner.job_id).await
    }

    pub(super) async fn look_closer(
        &self,
        index: usize,
        run: &mut SyncCheckpoint,
        clues: &mut Clues,
    ) -> anyhow::Result<()> {
        let language = self.aligner.recognition.language.as_deref();
        let transcripts = clues.transcripts.get_or_insert_with(|| {
            self.scopes
                .iter()
                .map(|scope| scope_transcript(self.epub, scope).text)
                .collect()
        });
        let other_language = clues
            .heard
            .as_deref()
            .zip(language)
            .is_some_and(|(heard, expected)| !sync_report::same_language(heard, expected));
        let matching = (!other_language)
            .then(|| matching_scope(&run.outcomes[index].evidence.opening, transcripts, index))
            .flatten();
        if matching.is_none() && !clues.detection_tried && language.is_some() {
            clues.detection_tried = true;
            let scope = &self.scopes[index];
            let detected = tokio::select! {
                biased;
                _ = wait_for_manual_pause(self.aligner.state, self.aligner.job_id) => {
                    pause_at_checkpoint(self.aligner.state, self.aligner.job_id).await?;
                    return Err(SyncPaused.into());
                }
                result = self.aligner.detect_language(scope, &self.tracks[scope.track_index], index) => result,
            };
            let note = match &detected {
                Ok(Some((code, name))) => format!(
                    "The narration sounds like {name} ({code}); recognition was set to {}.\n",
                    language.unwrap_or_default()
                ),
                Ok(None) => String::new(),
                Err(error) => format!("Could not check the narration's language: {error:#}\n"),
            };
            update_job_output(self.aligner.state, self.aligner.job_id, &note).await;
            clues.heard = detected.ok().flatten().map(|(code, _)| code);
        }
        let evidence = &mut run.outcomes[index].evidence;
        evidence.matching_scope = matching;
        evidence.heard_language = clues.heard.clone();
        Ok(())
    }

    pub(super) async fn attempt(
        &self,
        index: usize,
        cause: sync_report::Cause,
        grade: sync_report::Grade,
        run: &mut SyncCheckpoint,
    ) -> anyhow::Result<()> {
        let state = self.aligner.state;
        let job_id = self.aligner.job_id;
        let scope = &self.scopes[index];
        let label = &scope.label;
        let outcome = &run.outcomes[index];
        let mut paired_with = outcome.paired_with;
        let scope = SyncAlignmentScope {
            section_range: paired_with
                .map(|other| self.scopes[other].section_range.clone())
                .unwrap_or_else(|| scope.section_range.clone()),
            ..scope.clone()
        };
        let recognition;
        let (fixer, scope, note) = match cause {
            sync_report::Cause::RuntimeCrash => {
                recognition = self.aligner.recognition.swapped();
                (
                    self.aligner.with_recognition(&recognition),
                    scope.clone(),
                    if recognition.cloud.is_some() {
                        format!("{label} crashed the aligner; trying it once more.")
                    } else {
                        format!(
                            "{label} crashed the speech recognizer; trying it once more, led by the {} model.",
                            model_label(recognition.model)
                        )
                    },
                )
            }
            sync_report::Cause::NoisyAudio => {
                recognition = self
                    .aligner
                    .recognition
                    .larger()
                    .expect("noisy audio is retried only with a larger model");
                (
                    self.aligner.with_recognition(&recognition),
                    scope.clone(),
                    format!(
                        "{label} was hard to recognize; trying the larger {} model once.",
                        model_label(recognition.model)
                    ),
                )
            }
            sync_report::Cause::ChapterMismatch => {
                let other = outcome
                    .evidence
                    .matching_scope
                    .expect("a chapter mismatch names its match");
                paired_with = Some(other);
                (
                    self.aligner.with_recognition(self.aligner.recognition),
                    SyncAlignmentScope {
                        section_range: self.scopes[other].section_range.clone(),
                        ..scope.clone()
                    },
                    format!(
                        "The audio of {label} sounds like the text of {}; aligning it with that text.",
                        self.scopes[other].label
                    ),
                )
            }
            _ => return Ok(()),
        };
        update_job_output(state, job_id, &format!("{note}\n")).await;
        let progress = ScopeProgress {
            base: ALIGN_PROGRESS_END,
            span: 0.0,
            step: format!("Trying a fix for {label}"),
            completed: 0,
            total: 1,
        };
        update_job_progress(state, job_id, progress.at(0.0)).await;
        let transcript = scope_transcript(self.epub, &scope);
        let Some(result) = align_unless_paused(
            &fixer,
            &scope,
            &self.tracks[scope.track_index],
            &transcript,
            index,
            &progress,
        )
        .await
        else {
            pause_at_checkpoint(state, job_id).await?;
            return Err(SyncPaused.into());
        };
        let evidence = fixer.take_evidence(&transcript.text);
        run.outcomes[index].fixes.push(cause);
        match result {
            Ok(aligned) => {
                let candidate = sync_report::ScopeOutcome {
                    skipped_text: aligned.skipped_text,
                    evidence,
                    fixes: run.outcomes[index].fixes.clone(),
                    fixed: Some(cause),
                    paired_with,
                    ..Default::default()
                };
                let new_grade = chapter_grade(
                    &sync_report::with_outcome(self.spans, index, &candidate),
                    &aligned.fragments,
                    &aligned.recovery_gaps,
                );
                let note = match new_grade {
                    Some(new) if new < grade => {
                        sync_report::remove_chapter_timing(
                            &mut run.fragments,
                            &mut run.recovery_gaps,
                            &self.spans[index].range(),
                        );
                        run.fragments.extend(aligned.fragments);
                        run.recovery_gaps.extend(aligned.recovery_gaps);
                        run.outcomes[index] = candidate;
                        format!(
                            "  That helped: {label} went from {grade:?} to {new:?}; keeping it.\n"
                        )
                    }
                    _ => format!("  That did not improve {label}; keeping the first result.\n"),
                };
                update_job_output(state, job_id, &note).await;
            }
            Err(error) => {
                update_job_output(state, job_id, &format!("  That failed too: {error:#}\n")).await;
            }
        }
        save_checkpoint(self.checkpoint_path, run).await?;
        pause_at_checkpoint(state, job_id).await
    }
}

pub(super) fn chapter_grade(
    span: &sync_report::ChapterSpan,
    fragments: &[alignment::SyncFragment],
    gaps: &[alignment::RecoveryGap],
) -> Option<sync_report::Grade> {
    sync_report::grade_chapters(
        std::slice::from_ref(span),
        fragments
            .iter()
            .map(|f| (f.start_seconds, f.end_seconds, f.text.as_str())),
        gaps,
    )
    .first()
    .and_then(sync_report::chapter_grade)
}

pub(super) fn matching_scope(opening: &str, transcripts: &[String], own: usize) -> Option<usize> {
    let words = opening
        .split_whitespace()
        .map(|text| alignment::RecognizedWord {
            text: text.to_string(),
            start_time: 0.0,
            end_time: 0.0,
        })
        .collect::<Vec<_>>();
    let phrases = words.len().checked_sub(4).filter(|count| *count > 0)? as f64;
    let share = |text: &str| alignment::recognition_anchor_count(&words, text) as f64 / phrases;
    let own_share = share(&transcripts[own]);
    transcripts
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != own)
        .map(|(index, text)| (index, share(text)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, best)| *best >= REPAIR_MIN_MATCH && *best >= own_share + REPAIR_MARGIN)
        .map(|(index, _)| index)
}

pub(super) fn chapter_labels(chapters: &[JobChapter]) -> String {
    let labels = chapters
        .iter()
        .map(|chapter| chapter.label.as_str())
        .collect::<Vec<_>>();
    match labels.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

pub(super) async fn write_sync_map(
    path: &FsPath,
    map: &alignment::SyncMap,
    before_publish: impl Future<Output = anyhow::Result<()>>,
) -> anyhow::Result<sync_report::MapIdentity> {
    let bytes = serde_json::to_vec(map)?;
    // The sync folder is a direct child of the private data directory. A
    // redirected directory must not turn publication into an external write.
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Missing sync folder"))?;
    fs::create_dir_all(dir).await?;
    let data = dir
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Missing data folder"))?;
    anyhow::ensure!(
        fs::canonicalize(dir).await? == fs::canonicalize(data).await?.join("sync"),
        "Invalid sync folder."
    );
    write_bytes_atomic_checked(path, &bytes, before_publish).await?;
    Ok(sync_report::MapIdentity::from_bytes(
        map.generated_at.clone(),
        &bytes,
    ))
}

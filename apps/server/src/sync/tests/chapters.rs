use super::*;
use sync_report::{ChapterStatus, Grade};

/// Times each chapter's sentence from `$0.start` seconds (1 unless
/// set), fails tracks listed in `$0.fail`, and holds tracks listed in
/// `$0.gate` until `$0.release` exists, or with `$0.gate-repeats`,
/// only once they have run before. Tracks in `$0.crash` exit cleanly
/// without a result, as a crashed worker does; with `$0.once`, only
/// the first time.
const FAKE_ALIGNER: &str = r#"#!/bin/sh
[ "$1" = "align" ] || exit 2
track=$(basename "$2")
printf '%s\n' "$2" >> "$0.inputs"
if [ -f "$0.change" ]; then
  printf '%s' 'updated after staging' > "$(cat "$0.change")"
  [ "$(cat "$2")" = fixture ] || exit 4
fi
if [ -f "$0.gate" ] && grep -qxF "$track" "$0.gate" && [ ! -f "$0.release" ] \
  && { [ ! -f "$0.gate-repeats" ] || grep -qxF "$track" "$0.calls"; }; then
  printf '%s' "$$" > "$0.started.tmp"
  mv "$0.started.tmp" "$0.started"
  exec sleep 60
fi
printf '%s\n' "$track" >> "$0.calls"
if [ -f "$0.fail" ] && grep -qxF "$track" "$0.fail"; then
  printf 'worker crashed\nsegfault in the recognizer\n' >&2
  exit 3
fi
if [ -f "$0.crash" ] && grep -qxF "$track" "$0.crash"; then
  if [ -f "$0.once" ]; then
    { grep -vxF "$track" "$0.crash" || true; } > "$0.crash.tmp"
    mv "$0.crash.tmp" "$0.crash"
  fi
  exit 0
fi
if [ -f "$0.empty" ] && grep -qxF "$track" "$0.empty"; then
  printf '[]' > "$4"
  exit 0
fi
start=1
[ -f "$0.start" ] && start=$(cat "$0.start")
printf '[{"type":"sentence","text":"%s","startTime":%s,"endTime":%s}]' "$(cat "$3")" "$start" "$((start + 2))" > "$4"
"#;

struct ChapterBook {
    _root: tempfile::TempDir,
    state: AppState,
    epub: PathBuf,
    tracks: Vec<SyncTrackInput>,
    runtime: SyncAddonRuntime,
}

#[tokio::test]
async fn sync_tools_read_only_private_job_copies() {
    let book = ChapterBook::new(2);
    book.run(None).await.unwrap();
    let paths = std::fs::read_to_string(book.runtime.cli_path.with_extension("inputs")).unwrap();
    assert_eq!(paths.lines().count(), 2);
    for path in paths.lines().map(FsPath::new) {
        assert!(!path.starts_with(&book.state.library_root));
        assert!(!path.exists(), "the finished job kept its input copy");
    }
}

#[tokio::test]
async fn a_changed_input_prevents_publication_and_keeps_the_previous_map() {
    let book = ChapterBook::new(3);
    let previous = book.seed_previous_map();
    book.control("change", book.tracks[0].path.to_str().unwrap());
    let error = book.run(None).await.unwrap_err();
    assert!(error.to_string().contains("input changed"), "{error:#}");
    assert_eq!(std::fs::read(book.map_path()).unwrap(), previous);
    assert_eq!(book.calls().len(), 3);
}

#[tokio::test]
async fn sync_rejects_redirected_inputs_before_alignment() {
    for audio in [false, true] {
        let book = ChapterBook::new(2);
        let path = if audio {
            &book.tracks[1].path
        } else {
            &book.epub
        };
        let original = path.with_extension("saved");
        std::fs::rename(path, &original).unwrap();
        std::os::unix::fs::symlink(original, path).unwrap();
        assert!(book.run(None).await.is_err());
        assert!(book.calls().is_empty());
        assert!(!book.map_path().exists());
    }
}

impl ChapterBook {
    fn new(count: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        let (state, _) = crate::unit_tests::fake_libation_state(root.path());
        let titles = (1..=count)
            .map(|n| format!("Chapter {n}"))
            .collect::<Vec<_>>();
        let bodies = (1..=count)
            .map(|n| format!("<p>Words of chapter {n}.</p>"))
            .collect::<Vec<_>>();
        let chapters = titles
            .iter()
            .zip(&bodies)
            .map(|(title, body)| (title.as_str(), body.as_str()))
            .collect::<Vec<_>>();
        let epub = state.library_root.join("book.epub");
        std::fs::write(&epub, alignment::build_test_epub_with_chapters(&chapters)).unwrap();
        let tracks = titles
            .iter()
            .enumerate()
            .map(|(index, title)| SyncTrackInput {
                path: state.library_root.join(format!("{}.wav", index + 1)),
                title: title.clone(),
                duration_seconds: Some(3600.0),
                chapters: Vec::new(),
            })
            .collect::<Vec<_>>();
        for track in &tracks {
            std::fs::write(&track.path, b"fixture").unwrap();
        }
        let cli = root.path().join("aligner");
        write_executable(&cli, FAKE_ALIGNER);
        std::fs::create_dir_all(&state.sync_dir).unwrap();
        Self {
            _root: root,
            state,
            epub,
            tracks,
            runtime: SyncAddonRuntime {
                cli_path: cli,
                cli_args: Vec::new(),
                ffmpeg_path: None,
                recognizer: None,
                quick_alignment: false,
            },
        }
    }

    fn control(&self, name: &str, value: &str) {
        std::fs::write(self.runtime.cli_path.with_extension(name), value).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.runtime.cli_path.with_extension("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    async fn run_job(
        &self,
        job: &str,
        chapters: Option<&[usize]>,
    ) -> anyhow::Result<SyncGenerated> {
        run_sync_generation(
            &self.state,
            job,
            "fixture",
            &self.runtime,
            &self.epub,
            &self.tracks,
            chapters,
        )
        .await
    }

    async fn run(&self, chapters: Option<&[usize]>) -> anyhow::Result<SyncGenerated> {
        let job = create_job(&self.state, SYNC_GENERATE_JOB_KIND).await;
        self.run_job(&job, chapters).await
    }

    fn map_path(&self) -> PathBuf {
        generated_map_path(&self.state, "fixture").unwrap()
    }

    fn map(&self) -> alignment::SyncMap {
        serde_json::from_slice(&std::fs::read(self.map_path()).unwrap()).unwrap()
    }

    fn report(&self) -> sync_report::SyncReport {
        let identity = probe_sync_map(&self.map_path(), true).unwrap().identity;
        sync_report::read_current_report(&self.state.sync_dir, "fixture", &identity)
            .expect("the report describes the served map")
    }

    /// A map from an earlier run: each chapter's sentence about 20 s
    /// in, a second sentence in chapter 2, a gap across the end of
    /// chapter 1 and one inside chapter 2. Graded as backfill would.
    fn seed_previous_map(&self) -> Vec<u8> {
        let mut fragments = (0..self.tracks.len())
            .map(|index| {
                let offset = if index == 5 { 2576.400999999998 } else { 20.0 };
                serde_json::json!({
                    "startSeconds": index as f64 * 3600.0 + offset,
                    "endSeconds": index as f64 * 3600.0 + 25.0,
                    "href": format!("text/ch{}.xhtml", index + 1),
                    "text": format!("Words of chapter {}.", index + 1),
                })
            })
            .collect::<Vec<_>>();
        fragments.insert(
            2,
            serde_json::json!({"startSeconds": 3640.0, "endSeconds": 3645.0, "href": "text/ch2.xhtml", "text": "An earlier guess."}),
        );
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": alignment::SYNC_MAP_VERSION,
            "mappingRevision": alignment::MAPPING_REVISION,
            "generator": "echogarden",
            "generatedAt": "100",
            "precision": "sentence",
            "fragments": fragments,
            "recoveryGaps": [
                {"startSeconds": 3500.0, "endSeconds": 3700.0},
                {"startSeconds": 3800.0, "endSeconds": 3900.0},
            ],
        }))
        .unwrap();
        std::fs::write(self.map_path(), &bytes).unwrap();
        let report =
            sync_report::estimate_report(&self.epub, &self.tracks, &self.map_path()).unwrap();
        std::fs::write(
            self.state.sync_dir.join("fixture.report.json"),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
        bytes
    }
}

fn chapter(index: usize) -> JobChapter {
    JobChapter {
        index,
        label: format!("Chapter {}", index + 1),
        cause: Some(sync_report::Cause::Unknown),
    }
}

fn starts(map: &alignment::SyncMap) -> Vec<f64> {
    map.fragments.iter().map(|f| f.start_seconds).collect()
}

fn gaps(map: &alignment::SyncMap) -> Vec<(f64, f64)> {
    map.recovery_gaps
        .iter()
        .map(|gap| (gap.start_seconds, gap.end_seconds))
        .collect()
}

fn in_chapter(map: &alignment::SyncMap, index: usize) -> serde_json::Value {
    let range = index as f64 * 3600.0..(index + 1) as f64 * 3600.0;
    serde_json::to_value(
        map.fragments
            .iter()
            .filter(|f| range.contains(&f.start_seconds))
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

#[tokio::test]
async fn a_failed_chapter_keeps_its_earlier_timing_and_the_book_completes() {
    let book = ChapterBook::new(4);
    book.seed_previous_map();
    book.control("fail", "2.wav\n");
    let generated = book.run(None).await.unwrap();
    assert_eq!(generated.failed, vec![chapter(1)]);
    let map = book.map();
    assert_eq!(starts(&map), [1.0, 3620.0, 3640.0, 7201.0, 10801.0]);
    assert_eq!(gaps(&map), [(3600.0, 3700.0), (3800.0, 3900.0)]);
    let report = book.report();
    let failed = &report.chapters[1];
    assert_eq!(failed.status, ChapterStatus::KeptPrevious);
    assert_eq!(failed.grade, Some(Grade::Failed));
    let error = failed.error.as_deref().unwrap();
    assert!(
        error.starts_with("Alignment of `Chapter 2` failed"),
        "{error}"
    );
    assert!(!error.contains('\n'));
    assert!(
        failed
            .error_detail
            .as_deref()
            .unwrap()
            .contains("segfault in the recognizer")
    );
    assert_eq!(report.chapters[0].status, ChapterStatus::Aligned);
    assert_eq!(report.grade, Some(Grade::Failed));
    assert_eq!(report.quality().unwrap().flagged, 1);

    std::fs::remove_file(book.map_path()).unwrap();
    let generated = book.run(None).await.unwrap();
    assert_eq!(generated.failed, vec![chapter(1)]);
    let map = book.map();
    assert_eq!(starts(&map), [1.0, 7201.0, 10801.0]);
    assert_eq!(gaps(&map), [(3600.0, 7200.0)]);
    let report = book.report();
    assert_eq!(report.chapters[1].status, ChapterStatus::Failed);
    assert_eq!(report.chapters[1].text_coverage, 0.0);
    assert_eq!(report.chapters[1].grade, Some(Grade::Failed));
}

#[tokio::test]
async fn failing_from_the_start_fails_the_job_and_keeps_the_old_map() {
    let book = ChapterBook::new(4);
    let previous = book.seed_previous_map();
    let report = std::fs::read(book.state.sync_dir.join("fixture.report.json")).unwrap();
    book.control("fail", "1.wav\n2.wav\n3.wav\n");
    let error = book.run(None).await.unwrap_err();
    assert!(error.to_string().contains("`Chapter 3`"), "{error:#}");
    assert_eq!(book.calls(), ["1.wav", "2.wav", "3.wav"]);
    assert_eq!(std::fs::read(book.map_path()).unwrap(), previous);
    assert_eq!(
        std::fs::read(book.state.sync_dir.join("fixture.report.json")).unwrap(),
        report
    );

    let book = ChapterBook::new(2);
    let previous = book.seed_previous_map();
    book.control("fail", "1.wav\n2.wav\n");
    book.run(None).await.unwrap_err();
    assert_eq!(std::fs::read(book.map_path()).unwrap(), previous);
}

#[tokio::test]
async fn a_resumed_run_keeps_the_chapters_that_failed_before_the_pause() {
    let book = ChapterBook::new(3);
    book.control("fail", "1.wav\n");
    book.control("gate", "2.wav\n");
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let (result, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(book.run_job(&job, None), pause_when_started(&book, &job))
    })
    .await
    .unwrap();
    assert!(result.unwrap_err().downcast_ref::<SyncPaused>().is_some());
    let checkpoint: SyncCheckpoint =
        serde_json::from_slice(&std::fs::read(sync_checkpoint_path(&book.state, &job)).unwrap())
            .unwrap();
    assert_eq!(checkpoint.completed_scopes, 1);
    assert!(checkpoint.outcomes[0].error.is_some());
    assert_eq!(gaps_of(&checkpoint.recovery_gaps), [(0.0, 3600.0)]);

    book.control("release", "");
    resume(&book, &job).await;
    let generated = book.run_job(&job, None).await.unwrap();
    assert_eq!(generated.failed, vec![chapter(0)]);
    assert_eq!(book.calls(), ["1.wav", "2.wav", "3.wav"]);
    let report = book.report();
    assert_eq!(report.chapters[0].status, ChapterStatus::Failed);
    assert!(report.chapters[0].error.is_some());
    assert_eq!(report.chapters[1].status, ChapterStatus::Aligned);
}

#[tokio::test]
async fn an_unreadable_checkpoint_restarts_the_book_instead_of_failing_the_job() {
    let book = ChapterBook::new(2);
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let checkpoint = sync_checkpoint_path(&book.state, &job);
    std::fs::create_dir_all(checkpoint.parent().unwrap()).unwrap();
    std::fs::write(&checkpoint, b"{\"fingerprint\": tru").unwrap();

    let generated = book.run_job(&job, None).await.unwrap();
    assert!(generated.failed.is_empty());
    assert_eq!(book.calls(), ["1.wav", "2.wav"]);
    assert_eq!(starts(&book.map()).len(), 2);
}

fn gaps_of(gaps: &[alignment::RecoveryGap]) -> Vec<(f64, f64)> {
    gaps.iter()
        .map(|gap| (gap.start_seconds, gap.end_seconds))
        .collect()
}

#[tokio::test]
async fn a_chapter_rerun_replaces_only_that_chapter() {
    let book = ChapterBook::new(6);
    book.seed_previous_map();
    let before = book.map();
    let graded_before = serde_json::to_value(book.report()).unwrap();
    book.control("start", "5");
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let generated = book.run_job(&job, Some(&[1])).await.unwrap();
    assert!(generated.failed.is_empty());
    assert_eq!(book.calls(), ["2.wav"]);
    let after = book.map();
    for index in [0, 2, 3, 4, 5] {
        assert_eq!(in_chapter(&after, index), in_chapter(&before, index));
    }
    assert_eq!(
        starts(&after),
        [20.0, 3605.0, 7220.0, 10820.0, 14420.0, 20576.400999999998]
    );
    assert!(
        String::from_utf8(std::fs::read(book.map_path()).unwrap())
            .unwrap()
            .contains("20576.400999999998")
    );
    assert_eq!(gaps(&after), [(3500.0, 3600.0)]);
    assert_ne!(after.generated_at, before.generated_at);
    assert_eq!(after.mapping_revision, before.mapping_revision);

    let report = book.report();
    let report_json = serde_json::to_value(&report).unwrap();
    assert_eq!(report_json["graded"], "estimate");
    for index in [0, 2, 3, 4, 5] {
        assert_eq!(
            report_json["chapters"][index],
            graded_before["chapters"][index]
        );
    }
    assert_eq!(report.chapters[1].status, ChapterStatus::Aligned);
    assert_eq!(report.chapters[1].text_coverage, 1.0);
    assert_eq!(report.chapters[1].grade, Some(Grade::Good));
    let output = book.state.jobs.read().await[&job].output.clone();
    assert!(output.contains("Re-running Chapter 2;"), "{output}");
}

#[tokio::test]
async fn empty_results_preserve_previous_chapter_timing() {
    let book = ChapterBook::new(3);
    let previous = book.seed_previous_map();
    let before = book.map();
    book.control("empty", "2.wav\n");
    book.run(Some(&[1])).await.unwrap_err();
    assert_eq!(std::fs::read(book.map_path()).unwrap(), previous);
    assert_eq!(
        book.report().chapters[1].status,
        ChapterStatus::KeptPrevious
    );
    assert!(book.report().chapters[1].error.is_some());

    let mut failed = chapter(1);
    failed.cause = Some(sync_report::Cause::NoisyAudio);
    let generated = book.run(Some(&[0, 1])).await.unwrap();
    assert_eq!(generated.failed, vec![failed.clone()]);
    let after = book.map();
    assert_eq!(in_chapter(&after, 0)[0]["startSeconds"], 1.0);
    assert_eq!(in_chapter(&after, 1), in_chapter(&before, 1));
    assert_eq!(in_chapter(&after, 2), in_chapter(&before, 2));

    let generated = book.run(None).await.unwrap();
    assert_eq!(generated.failed, vec![failed.clone()]);
    assert_eq!(in_chapter(&book.map(), 1), in_chapter(&before, 1));
}

#[tokio::test]
async fn early_failure_preserves_reports_for_unattempted_chapters() {
    let book = ChapterBook::new(4);
    let previous = book.seed_previous_map();
    let mut report = book.report();
    report.chapters[3].status = ChapterStatus::KeptPrevious;
    report.chapters[3].error = Some("Earlier chapter failure".into());
    report.chapters[3].error_detail = Some("Earlier chapter failure: original details".into());
    std::fs::write(
        book.state.sync_dir.join("fixture.report.json"),
        serde_json::to_vec(&report).unwrap(),
    )
    .unwrap();
    let fourth = serde_json::to_value(&book.report().chapters[3]).unwrap();
    book.control("fail", "1.wav\n2.wav\n3.wav\n");
    book.run(Some(&[0, 1, 2, 3])).await.unwrap_err();
    assert_eq!(book.calls(), ["1.wav", "2.wav", "3.wav"]);
    assert_eq!(std::fs::read(book.map_path()).unwrap(), previous);
    assert_eq!(
        serde_json::to_value(&book.report().chapters[3]).unwrap(),
        fourth
    );
}

#[tokio::test]
async fn a_failed_rerun_leaves_the_chapter_as_it_was() {
    let book = ChapterBook::new(3);
    let previous = book.seed_previous_map();
    let before = book.map();
    book.control("fail", "2.wav\n");
    book.run(Some(&[1])).await.unwrap_err();
    assert_eq!(std::fs::read(book.map_path()).unwrap(), previous);
    let report = book.report();
    assert_eq!(report.chapters[1].status, ChapterStatus::KeptPrevious);
    assert!(report.chapters[1].error.is_some());
    assert_eq!(report.chapters[0].status, ChapterStatus::Aligned);

    let generated = book.run(Some(&[0, 1])).await.unwrap();
    assert_eq!(generated.failed, vec![chapter(1)]);
    let after = book.map();
    assert_eq!(in_chapter(&after, 0)[0]["startSeconds"], 1.0);
    assert_eq!(in_chapter(&after, 1), in_chapter(&before, 1));
    assert_eq!(in_chapter(&after, 2), in_chapter(&before, 2));
    let report = book.report();
    assert_eq!(report.chapters[0].status, ChapterStatus::Aligned);
    assert_eq!(report.chapters[1].status, ChapterStatus::KeptPrevious);

    let error = book.run(Some(&[3])).await.unwrap_err();
    assert_eq!(error.to_string(), sync_report::BOOK_CHANGED);
}

async fn pause_when_started(book: &ChapterBook, job: &str) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !book.runtime.cli_path.with_extension("started").exists() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    book.state
        .jobs
        .write()
        .await
        .get_mut(job)
        .unwrap()
        .pause_requested = true;
    book.state
        .update_manager
        .sync_queue_changed
        .notify_waiters();
}

async fn resume(book: &ChapterBook, job: &str) {
    let mut jobs = book.state.jobs.write().await;
    let entry = jobs.get_mut(job).unwrap();
    entry.pause_requested = false;
    entry.status = "running".into();
}

#[tokio::test]
async fn a_crashed_chapter_is_retried_once_and_kept_when_it_aligns() {
    let book = ChapterBook::new(4);
    book.seed_previous_map();
    book.control("crash", "2.wav\n");
    book.control("once", "");
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let generated = book.run_job(&job, None).await.unwrap();
    assert!(generated.failed.is_empty(), "{:?}", generated.failed);
    assert_eq!(book.calls(), ["1.wav", "2.wav", "3.wav", "4.wav", "2.wav"]);
    let report = book.report();
    let fixed = &report.chapters[1];
    assert_eq!(fixed.status, ChapterStatus::Aligned);
    assert_eq!(fixed.grade, Some(Grade::Good));
    let diagnosis = fixed.diagnosis.as_ref().unwrap();
    assert_eq!(diagnosis.cause, sync_report::Cause::RuntimeCrash);
    assert!(diagnosis.fix.attempted && diagnosis.fix.applied);
    assert!(report.chapters[0].diagnosis.is_none());
    let output = book.state.jobs.read().await[&job].output.clone();
    assert!(
        output.contains("Chapter 2 crashed the speech recognizer"),
        "{output}"
    );
    assert!(output.contains("went from Failed to Good"), "{output}");
}

#[tokio::test]
async fn automatic_fixes_run_once_per_chapter_and_survive_a_pause() {
    let book = ChapterBook::new(4);
    book.seed_previous_map();
    book.control("crash", "2.wav\n3.wav\n");
    book.control("gate", "3.wav\n");
    book.control("gate-repeats", "");
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let (result, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(book.run_job(&job, None), pause_when_started(&book, &job))
    })
    .await
    .unwrap();
    assert!(result.unwrap_err().downcast_ref::<SyncPaused>().is_some());
    let checkpoint: SyncCheckpoint =
        serde_json::from_slice(&std::fs::read(sync_checkpoint_path(&book.state, &job)).unwrap())
            .unwrap();
    assert_eq!(checkpoint.completed_scopes, 4);
    assert_eq!(
        checkpoint.outcomes[1].fixes,
        [sync_report::Cause::RuntimeCrash]
    );
    assert!(checkpoint.outcomes[2].fixes.is_empty());

    book.control("release", "");
    resume(&book, &job).await;
    let generated = book.run_job(&job, None).await.unwrap();
    assert_eq!(
        book.calls(),
        ["1.wav", "2.wav", "3.wav", "4.wav", "2.wav", "3.wav"]
    );
    assert_eq!(
        generated
            .failed
            .iter()
            .map(|chapter| (chapter.index, chapter.cause))
            .collect::<Vec<_>>(),
        [
            (1, Some(sync_report::Cause::RuntimeCrash)),
            (2, Some(sync_report::Cause::RuntimeCrash))
        ]
    );
    let report = book.report();
    for chapter in &report.chapters[1..3] {
        assert_eq!(chapter.status, ChapterStatus::KeptPrevious);
        let diagnosis = chapter.diagnosis.as_ref().unwrap();
        assert_eq!(diagnosis.cause, sync_report::Cause::RuntimeCrash);
        assert_eq!(diagnosis.fix.kind, sync_report::FixKind::Auto);
        assert!(diagnosis.fix.attempted && !diagnosis.fix.applied);
    }

    book.run(Some(&[1])).await.unwrap_err();
    assert_eq!(book.calls().len(), 8);
}

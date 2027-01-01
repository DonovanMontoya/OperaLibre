use super::*;
use sync_report::{Cause, FixKind, Grade};

const SENTENCES: usize = 100;
const SENTENCE_SECONDS: f64 = 4.0;

/// Every word names its chapter, so no chapter's text anchors another's.
fn sentence(chapter: usize, index: usize) -> String {
    format!(
        "Sentence c{chapter}n{index} of part{chapter} word{chapter} three{chapter} four{chapter} five{chapter}n{index} six{chapter}n{index}."
    )
}

const FAKE_FFMPEG: &str = r#"#!/bin/sh
start=0; duration=0; previous=""; input=""
for argument in "$@"; do
  case "$previous" in -ss) start="$argument";; -t) duration="$argument";; -i) input="$argument";; esac
  previous="$argument"
done
source="$input"
if read s0 d0 inner < "$input" 2>/dev/null && [ -n "$inner" ]; then
  start=$(awk -v a="$s0" -v b="$start" 'BEGIN { print a + b }'); source="$inner"
fi
printf '%s %s %s\n' "$start" "$duration" "$source" > "$previous"
"#;

const FAKE_ECHOGARDEN: &str = r#"#!/bin/sh
command="$1"; audio="$2"
read start duration source < "$audio"
model=""; language=""
for argument in "$@"; do
  case "$argument" in --whisper.model=*) model="${argument#*=}";; --language=*) language="${argument#*=}";; esac
done
track=$(basename "$source")
printf '%s %s %s\n' "$command" "$track" "$model" >> "$0.calls"
case "$command" in
  detect-speech-language)
    if [ -f "$0.language-gate" ]; then
      touch "$0.language-started"
      while [ ! -f "$0.language-release" ]; do sleep 0.01; done
    fi
    printf '[{"language":"en","languageName":"English","probability":0.97}]' > "$3" ;;
  transcribe)
    mode=clear
    if [ -f "$0.noisy" ] && grep -qxF "$track" "$0.noisy" && ! grep -qxF "$model" "$0.clear-models" 2>/dev/null; then mode=noisy; fi
    [ -n "$language" ] && [ "$language" != "en" ] && mode=translated
    awk -v s="$start" -v d="$duration" -v mode="$mode" 'BEGIN { printf "["; n = 0; split("de het een van en", stock) }
      { t = $1 + 0
if (t >= s && t < s + d) {
  k++; w = $2
  if (mode == "noisy") { if (k % 4) next; w = "blah" k }
  if (mode == "translated") w = stock[k % 5 + 1]
  if (n > 0) printf ","
  printf "{\"type\":\"word\",\"text\":\"%s\",\"startTime\":%.3f,\"endTime\":%.3f}", w, t - s, t - s + 0.3
  n++ } }
      END { printf "]" }' "$(dirname "$0")/library/$track.words" > "$3" ;;
  sparse)
    [ "$7" = "--or-say-why" ] && [ "$5" = "--from=0.000" ] || exit 2
    duration="${6#--to=}"
    answer=$(cat "$0.quick-answer" 2>/dev/null)
    case "$answer" in
      crash) printf 'out of memory\n' >&2; exit 3 ;;
      ''|*[!0-9]*) printf '%s' "$answer" > "$4"; exit 0 ;;
    esac
    awk -v d="$duration" -v kept="$answer" 'BEGIN { RS = "\001" }
      { gsub(/\n/, " "); n = split($0, parts, /\. */); printf "["
for (i = 1; i <= n && i <= kept; i++) {
  if (parts[i] !~ /[A-Za-z0-9]/) continue
  if (i > 1) printf ","
  printf "{\"type\":\"sentence\",\"text\":\"%s.\",\"startTime\":%.3f,\"endTime\":%.3f}", parts[i], (i - 1) * d / n, i * d / n }
printf "]" }' "$3" > "$4" ;;
  align)
    if [ -f "$0.empty-align" ]; then printf "[]" > "$4"; exit 0; fi
    partial=0; [ -f "$0.partial" ] && partial=1
    awk -v d="$duration" -v partial="$partial" 'BEGIN { RS = "\001" }
      { gsub(/\n/, " "); n = split($0, parts, /\. */); m = 0
for (i = 1; i <= n; i++) if (parts[i] ~ /[A-Za-z0-9]/) m++
printf "["; k = 0
for (i = 1; i <= n; i++) {
  if (parts[i] !~ /[A-Za-z0-9]/) continue
  if (partial && i % 2 == 0) continue
  gsub(/^ +| +$/, "", parts[i])
  if (k > 0) printf ","
  printf "{\"type\":\"sentence\",\"text\":\"%s.\",\"startTime\":%.3f,\"endTime\":%.3f}", parts[i], k * d / m, (k + 1) * d / m
  k++ }
printf "]" }' "$3" > "$4" ;;
esac
"#;

struct SpokenBook {
    _root: tempfile::TempDir,
    state: AppState,
    epub: PathBuf,
    tracks: Vec<SyncTrackInput>,
    runtime: SyncAddonRuntime,
}

impl SpokenBook {
    /// `narrated[n]` is the chapter whose text track `n` speaks.
    fn new(narrated: &[usize], language: Option<&str>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let (state, _) = crate::unit_tests::fake_libation_state(root.path());
        let count = narrated.len();
        let titles = (1..=count)
            .map(|n| format!("Chapter {n}"))
            .collect::<Vec<_>>();
        let bodies = (0..count)
            .map(|chapter| {
                let text = (0..SENTENCES)
                    .map(|index| sentence(chapter, index))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("<p>{text}</p>")
            })
            .collect::<Vec<_>>();
        let chapters = titles
            .iter()
            .zip(&bodies)
            .map(|(title, body)| (title.as_str(), body.as_str()))
            .collect::<Vec<_>>();
        let epub = state.library_root.join("book.epub");
        std::fs::write(
            &epub,
            alignment::build_test_epub_in_language(&chapters, language),
        )
        .unwrap();
        let tracks = narrated
            .iter()
            .enumerate()
            .map(|(index, &chapter)| {
                let path = state.library_root.join(format!("{}.wav", index + 1));
                std::fs::write(&path, "fixture\n").unwrap();
                let words = (0..SENTENCES)
                    .flat_map(|sentence_index| {
                        sentence(chapter, sentence_index)
                            .split_whitespace()
                            .enumerate()
                            .map(move |(position, word)| {
                                format!(
                                    "{:.3} {}\n",
                                    2.0 + sentence_index as f64 * SENTENCE_SECONDS
                                        + position as f64 * 0.4,
                                    word.trim_end_matches('.')
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect::<String>();
                std::fs::write(path.with_extension("wav.words"), words).unwrap();
                SyncTrackInput {
                    path,
                    title: titles[index].clone(),
                    duration_seconds: Some(2.0 + SENTENCES as f64 * SENTENCE_SECONDS),
                    chapters: Vec::new(),
                }
            })
            .collect();
        let ffmpeg = root.path().join("ffmpeg");
        write_executable(&ffmpeg, FAKE_FFMPEG);
        let cli = root.path().join("echogarden");
        write_executable(&cli, FAKE_ECHOGARDEN);
        std::fs::create_dir_all(&state.sync_dir).unwrap();
        Self {
            _root: root,
            state,
            epub,
            tracks,
            runtime: SyncAddonRuntime {
                cli_path: cli,
                cli_args: Vec::new(),
                ffmpeg_path: Some(ffmpeg),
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

    async fn run(&self, chapters: Option<&[usize]>) -> (sync_report::SyncReport, String) {
        let job = create_job(&self.state, SYNC_GENERATE_JOB_KIND).await;
        self.run_job(&job, chapters).await.unwrap();
        let path = generated_map_path(&self.state, "fixture").unwrap();
        let identity = probe_sync_map(&path, true).unwrap().identity;
        let report =
            sync_report::read_current_report(&self.state.sync_dir, "fixture", &identity).unwrap();
        (report, self.state.jobs.read().await[&job].output.clone())
    }

    fn map(&self) -> alignment::SyncMap {
        let path = generated_map_path(&self.state, "fixture").unwrap();
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
}

fn grades(report: &sync_report::SyncReport) -> Vec<Option<Grade>> {
    report
        .chapters
        .iter()
        .map(|chapter| chapter.grade)
        .collect()
}

#[tokio::test]
async fn noisy_audio_gets_one_larger_model_pass_kept_only_if_it_grades_better() {
    let book = SpokenBook::new(&[0, 1, 2], Some("en"));
    book.control("noisy", "2.wav\n");
    book.control("clear-models", "small.en\n");
    let (report, output) = book.run(None).await;
    assert_eq!(grades(&report), [Some(Grade::Good); 3], "{output}");
    let diagnosis = report.chapters[1].diagnosis.as_ref().unwrap();
    assert_eq!(diagnosis.cause, Cause::NoisyAudio);
    assert!(diagnosis.fix.attempted && diagnosis.fix.applied);
    assert!(
        output.contains("trying the larger whisper small.en model once"),
        "{output}"
    );
    let larger = book
        .calls()
        .into_iter()
        .filter(|call| call.ends_with(" small.en"))
        .collect::<Vec<_>>();
    assert!(!larger.is_empty());
    assert!(
        larger.iter().all(|call| call.contains(" 2.wav ")),
        "{larger:?}"
    );

    std::fs::remove_file(book.runtime.cli_path.with_extension("calls")).unwrap();
    book.control("clear-models", "");
    let before = book.map();
    let (report, output) = book.run(None).await;
    assert_eq!(report.chapters[1].grade, Some(Grade::Failed), "{output}");
    assert_eq!(
        report.chapters[1].status,
        sync_report::ChapterStatus::KeptPrevious
    );
    let diagnosis = report.chapters[1].diagnosis.as_ref().unwrap();
    assert_eq!(diagnosis.cause, Cause::NoisyAudio);
    assert!(diagnosis.fix.attempted && !diagnosis.fix.applied);
    assert!(diagnosis.evidence.unanchored_windows.unwrap() > 0);
    assert!(output.contains("That failed too"), "{output}");
    assert_eq!(
        in_range(&book.map(), &report.chapters[1]),
        in_range(&before, &report.chapters[1])
    );
    assert_eq!(output.matches("trying the larger whisper").count(), 1);
}

#[tokio::test]
async fn quick_alignment_is_used_only_when_on_and_trusted_and_otherwise_hears_everything() {
    let mut book = SpokenBook::new(&[0, 1], Some("en"));
    let called = |book: &SpokenBook, what: &str| {
        let calls = book.calls();
        let _ = std::fs::remove_file(book.runtime.cli_path.with_extension("calls"));
        calls.iter().filter(|call| call.starts_with(what)).count()
    };
    // Off, it is never asked.
    book.control("quick-answer", "1000");
    let (_, output) = book.run(None).await;
    assert!(!output.contains("uick"), "{output}");
    assert_eq!(called(&book, "sparse"), 0);

    book.runtime.quick_alignment = true;
    let (report, output) = book.run(None).await;
    assert_eq!(grades(&report), [Some(Grade::Good); 2], "{output}");
    assert_eq!(output.matches("Aligned quickly").count(), 2, "{output}");
    let calls = book.calls();
    assert!(
        calls.len() == 2 && calls.iter().all(|call| call.starts_with("sparse")),
        "{calls:?}"
    );
    let map = book.map();
    assert_eq!(map.fragments.len(), 2 * SENTENCES);
    assert!(map.fragments[SENTENCES].start_seconds >= 402.0);

    // What the add-on left out because nobody read it does not count against
    // the chapter.
    book.control("quick-answer", "94");
    let (report, output) = book.run(None).await;
    assert_eq!(grades(&report), [Some(Grade::Good); 2], "{output}");
    assert_eq!(book.map().fragments.len(), 2 * 94);
    called(&book, "sparse");

    for (answer, note) in [
        (
            r#"{"timeline":[],"refused":"fit"}"#,
            "was not sure of its answer",
        ),
        (
            r#"{"timeline":[],"refused":"memory"}"#,
            "needs more memory for this recording",
        ),
        ("80", "left out too much of the text"),
        ("[]", "left out too much of the text"),
        ("{", "Quick alignment failed ("),
        ("", "Quick alignment failed ("),
        ("crash", "Quick alignment failed ("),
    ] {
        book.control("quick-answer", answer);
        let (report, output) = book.run(None).await;
        assert_eq!(grades(&report), [Some(Grade::Good); 2], "{output}");
        assert_eq!(output.matches(note).count(), 2, "{answer}: {output}");
        assert!(!output.contains("Aligned quickly"), "{output}");
        assert_eq!(book.map().fragments.len(), 2 * SENTENCES);
        assert!(called(&book, "transcribe") > 0, "{answer}");
    }

    // Someone who re-runs a chapter was not content with it.
    book.control("quick-answer", "1000");
    let (_, output) = book.run(Some(&[1])).await;
    assert!(!output.contains("uick"), "{output}");
    assert_eq!(called(&book, "sparse"), 0);

    let mut dutch = SpokenBook::new(&[0], Some("nl"));
    dutch.runtime.quick_alignment = true;
    dutch.control("quick-answer", "1000");
    let job = create_job(&dutch.state, SYNC_GENERATE_JOB_KIND).await;
    let _ = dutch.run_job(&job, None).await;
    assert_eq!(called(&dutch, "sparse"), 0);
}

fn in_range(map: &alignment::SyncMap, chapter: &sync_report::ChapterReport) -> Vec<String> {
    map.fragments
        .iter()
        .filter(|f| (chapter.start_seconds..chapter.end_seconds).contains(&f.start_seconds))
        .map(|f| f.text.clone())
        .collect()
}

#[tokio::test]
async fn audio_for_another_chapter_is_aligned_with_that_chapters_text() {
    let book = SpokenBook::new(&[0, 2, 1, 3], Some("en"));
    let (report, output) = book.run(None).await;
    assert_eq!(grades(&report), [Some(Grade::Good); 4], "{output}");
    for (index, other) in [(1, 2), (2, 1)] {
        let diagnosis = report.chapters[index].diagnosis.as_ref().unwrap();
        assert_eq!(diagnosis.cause, Cause::ChapterMismatch);
        assert!(diagnosis.fix.applied);
        assert_eq!(
            diagnosis
                .evidence
                .matching_chapter
                .as_ref()
                .map(|c| c.index),
            Some(other)
        );
        let texts = in_range(&book.map(), &report.chapters[index]);
        assert_eq!(texts.len(), SENTENCES);
        assert!(
            texts
                .iter()
                .all(|text| text.contains(&format!("part{other}")))
        );
    }
    assert!(
        output.contains("The audio of Chapter 2 sounds like the text of Chapter 3"),
        "{output}"
    );
    assert!(report.chapters[0].diagnosis.is_none());
    assert!(!book.calls().iter().any(|call| call.starts_with("detect")));
}

#[tokio::test]
async fn a_larger_model_keeps_an_earlier_chapter_pairing_repair() {
    let book = SpokenBook::new(&[1, 0], Some("en"));
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let epub = alignment::parse_epub_file(&book.epub).unwrap();
    let scopes = plan_scopes(&epub, &book.tracks, true).unwrap().scopes;
    let spans = sync_report::chapter_spans(&epub, &book.tracks, &scopes);
    let labels = spans
        .iter()
        .map(|span| span.label.clone())
        .collect::<Vec<_>>();
    let recognition = RecognitionSettings::for_language(Some("en"));
    let temp = tempfile::tempdir().unwrap();
    let aligner = Aligner::new(&book.state, &job, &book.runtime, temp.path(), &recognition);
    let checkpoint_path = sync_checkpoint_path(&book.state, &job);
    let fixes = AutomaticFixes {
        aligner: &aligner,
        epub: &epub,
        tracks: &book.tracks,
        scopes: &scopes,
        spans: &spans,
        labels: &labels,
        checkpoint_path: &checkpoint_path,
    };
    let mut run = SyncCheckpoint {
        fingerprint: "fixture".into(),
        completed_scopes: 1,
        fragments: Vec::new(),
        recovery_gaps: Vec::new(),
        outcomes: vec![sync_report::ScopeOutcome {
            error: Some("Windowed alignment stalled at 0 s.".into()),
            evidence: sync_report::ScopeEvidence {
                matching_scope: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }],
    };
    book.control("partial", "");
    fixes
        .attempt(0, Cause::ChapterMismatch, Grade::Failed, &mut run)
        .await
        .unwrap();
    let span = sync_report::with_outcome(&spans, 0, &run.outcomes[0]);
    assert_eq!(
        chapter_grade(&span, &run.fragments, &run.recovery_gaps),
        Some(Grade::Poor)
    );
    assert_eq!(run.outcomes[0].paired_with, Some(1));
    std::fs::remove_file(book.runtime.cli_path.with_extension("partial")).unwrap();

    fixes.run(&[0], &mut run).await.unwrap();
    assert_eq!(
        chapter_grade(&span, &run.fragments, &run.recovery_gaps),
        Some(Grade::Good)
    );
    assert_eq!(
        run.outcomes[0].fixes,
        [Cause::ChapterMismatch, Cause::NoisyAudio]
    );
    assert_eq!(run.outcomes[0].paired_with, Some(1));
    assert_eq!(run.fragments.len(), SENTENCES);
    assert!(
        run.fragments
            .iter()
            .all(|fragment| fragment.text.contains("part1"))
    );
}

#[tokio::test]
async fn language_detection_can_pause_and_resume_without_repeating_alignment() {
    let book = SpokenBook::new(&[0, 1], Some("nl"));
    book.control("language-gate", "");
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let (result, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(book.run_job(&job, None), async {
            while !book
                .runtime
                .cli_path
                .with_extension("language-started")
                .exists()
            {
                tokio::task::yield_now().await;
            }
            book.state
                .jobs
                .write()
                .await
                .get_mut(&job)
                .unwrap()
                .pause_requested = true;
            book.state
                .update_manager
                .sync_queue_changed
                .notify_waiters();
        })
    })
    .await
    .unwrap();
    assert!(result.unwrap_err().downcast_ref::<SyncPaused>().is_some());
    assert_eq!(book.state.jobs.read().await[&job].status, "paused");
    assert!(!generated_map_path(&book.state, "fixture").unwrap().exists());
    let checkpoint: SyncCheckpoint =
        serde_json::from_slice(&std::fs::read(sync_checkpoint_path(&book.state, &job)).unwrap())
            .unwrap();
    assert_eq!(checkpoint.completed_scopes, 2);
    let transcriptions = book
        .calls()
        .iter()
        .filter(|call| call.starts_with("transcribe "))
        .count();

    book.control("language-release", "");
    {
        let mut jobs = book.state.jobs.write().await;
        let entry = jobs.get_mut(&job).unwrap();
        entry.pause_requested = false;
        entry.status = "running".into();
    }
    let error = book.run_job(&job, None).await.unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<sync_report::DiagnosedFailure>()
            .unwrap()
            .cause,
        Cause::LanguageMismatch
    );
    assert_eq!(
        book.calls()
            .iter()
            .filter(|call| call.starts_with("transcribe "))
            .count(),
        transcriptions
    );
}

#[tokio::test]
async fn unrelated_narration_is_diagnosed_after_three_empty_chapters() {
    let book = SpokenBook::new(&[9, 10, 11], Some("en"));
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let error = book.run_job(&job, None).await.unwrap_err();
    let failure = error
        .downcast_ref::<sync_report::DiagnosedFailure>()
        .unwrap();
    assert_eq!(failure.cause, Cause::EditionMismatch);
    assert!(!generated_map_path(&book.state, "fixture").unwrap().exists());
    assert_eq!(
        book.calls()
            .iter()
            .filter(|call| call.starts_with("detect"))
            .count(),
        1
    );
    assert!(!book.calls().iter().any(|call| call.ends_with(" small.en")));

    let mixed = SpokenBook::new(&[0, 9, 2], Some("en"));
    let job = create_job(&mixed.state, SYNC_GENERATE_JOB_KIND).await;
    let generated = mixed.run_job(&job, None).await.unwrap();
    assert_eq!(generated.failed.len(), 1);
    assert_eq!(generated.failed[0].index, 1);
    assert_eq!(generated.failed[0].cause, Some(Cause::EditionMismatch));
}

#[tokio::test]
async fn empty_automatic_retries_keep_the_previous_map() {
    let book = SpokenBook::new(&[0, 1, 2], Some("en"));
    book.run(None).await;
    let map_path = generated_map_path(&book.state, "fixture").unwrap();
    let before = std::fs::read(&map_path).unwrap();
    book.control("empty-align", "");
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let error = book.run_job(&job, None).await.unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<sync_report::DiagnosedFailure>()
            .unwrap()
            .cause,
        Cause::NoisyAudio
    );
    assert_eq!(std::fs::read(&map_path).unwrap(), before);
    let output = book.state.jobs.read().await[&job].output.clone();
    assert_eq!(
        output.matches("trying the larger whisper").count(),
        3,
        "{output}"
    );
    assert_eq!(output.matches("That failed too").count(), 3, "{output}");
    assert!(!output.contains("keeping it"), "{output}");
}

async fn set_language(book: &SpokenBook, language: Option<&str>) {
    book.state
        .metadata_overrides
        .mutate(|overrides| {
            overrides
                .books
                .entry("fixture".into())
                .or_default()
                .sync_language = language.map(str::to_string);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_mislabelled_language_is_suggested_not_applied_and_the_override_fixes_it() {
    let book = SpokenBook::new(&[0, 1, 2], Some("nl"));
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    let error = book.run_job(&job, None).await.unwrap_err();
    let failure = error
        .downcast_ref::<sync_report::DiagnosedFailure>()
        .expect("a diagnosed failure");
    assert_eq!(failure.cause, Cause::LanguageMismatch);
    assert_eq!(failure.heard_language.as_deref(), Some("en"));
    let calls = book.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("detect")).count(), 1);
    assert!(
        !calls.iter().any(|call| call.ends_with(" small")),
        "{calls:?}"
    );

    set_language(&book, Some("en")).await;
    let (report, output) = book.run(None).await;
    assert_eq!(grades(&report), [Some(Grade::Good); 3], "{output}");
    assert!(output.contains("whisper tiny.en, language en"), "{output}");

    let map_path = generated_map_path(&book.state, "fixture").unwrap();
    let before = std::fs::read(&map_path).unwrap();
    set_language(&book, None).await;
    let job = create_job(&book.state, SYNC_GENERATE_JOB_KIND).await;
    book.run_job(&job, Some(&[1])).await.unwrap_err();
    assert_eq!(std::fs::read(&map_path).unwrap(), before);
    let identity = probe_sync_map(&map_path, true).unwrap().identity;
    let report =
        sync_report::read_current_report(&book.state.sync_dir, "fixture", &identity).unwrap();
    let output = book.state.jobs.read().await[&job].output.clone();
    assert_eq!(report.chapters[0].grade, Some(Grade::Good));
    assert_eq!(report.chapters[2].grade, Some(Grade::Good));
    let chapter = &report.chapters[1];
    assert_eq!(chapter.grade, Some(Grade::Failed), "{output}");
    assert_eq!(chapter.status, sync_report::ChapterStatus::KeptPrevious);
    let diagnosis = chapter.diagnosis.as_ref().unwrap();
    assert_eq!(diagnosis.cause, Cause::LanguageMismatch);
    assert_eq!(diagnosis.fix.kind, FixKind::Suggested);
    assert_eq!(
        diagnosis.fix.action,
        Some(sync_report::FixAction::ResyncLanguage)
    );
    assert!(!diagnosis.fix.attempted);
    assert_eq!(diagnosis.evidence.heard_language.as_deref(), Some("en"));
    assert_eq!(diagnosis.evidence.labelled_language.as_deref(), Some("nl"));
    assert!(output.contains("need the book re-synced as en"), "{output}");

    set_language(&book, Some("en")).await;
    let (report, _) = book.run(Some(&[1])).await;
    assert_eq!(grades(&report), [Some(Grade::Good); 3]);
    assert!(report.chapters.iter().all(|c| c.diagnosis.is_none()));
}

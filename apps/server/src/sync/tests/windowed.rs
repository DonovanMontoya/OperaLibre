use super::*;

const HEADING_SECONDS: f64 = 12.0;
const SENTENCE_SECONDS: f64 = 4.0;

fn sentence(index: usize) -> String {
    format!("Sentence {index} word two three four five{index} six{index}.")
}

fn narrated_start(index: usize) -> f64 {
    HEADING_SECONDS + index as f64 * SENTENCE_SECONDS
}

/// One `time word` line per spoken word: an unscripted heading, then
/// every sentence's eight words half a second apart. Sentences in
/// `garbled` are spoken as noise the recognizer cannot place.
fn narration(count: usize, garbled: &[std::ops::Range<usize>]) -> String {
    let mut lines = Vec::new();
    for (index, word) in "this is a narrated heading for the chapter"
        .split_whitespace()
        .enumerate()
    {
        lines.push(format!("{:.3} {word}", index as f64 * 0.5));
    }
    for index in 0..count {
        for (position, word) in sentence(index).split_whitespace().enumerate() {
            let word = if garbled.iter().any(|range| range.contains(&index)) {
                "blah"
            } else {
                word.trim_end_matches('.')
            };
            lines.push(format!(
                "{:.3} {word}",
                narrated_start(index) + position as f64 * 0.5
            ));
        }
    }
    lines.join("\n") + "\n"
}

const FAKE_FFMPEG: &str = r#"#!/bin/sh
start=0; duration=0; previous=""
for argument in "$@"; do
  case "$previous" in -ss) start="$argument";; -t) duration="$argument";; esac
  previous="$argument"
done
printf '%s %s\n' "$start" "$duration" > "$previous"
"#;

const FAKE_ECHOGARDEN: &str = r#"#!/bin/sh
command="$1"; audio="$2"
read start duration < "$audio"
case "$command" in
  transcribe)
    awk -v s="$start" -v d="$duration" 'BEGIN { printf "["; n = 0 }
      { t = $1 + 0
if (t >= s && t < s + d) {
  if (n > 0) printf ","
  printf "{\"type\":\"word\",\"text\":\"%s\",\"startTime\":%.3f,\"endTime\":%.3f}", $2, t - s, t - s + 0.4
  n++ } }
      END { printf "]" }' "NARRATION_PATH" > "$3" ;;
  align)
    awk -v d="$duration" 'BEGIN { RS = "\001" }
      { gsub(/\n/, " "); n = split($0, parts, /\. */); m = 0
for (i = 1; i <= n; i++) if (parts[i] ~ /[A-Za-z0-9]/) m++
printf "["; k = 0
for (i = 1; i <= n; i++) {
  if (parts[i] !~ /[A-Za-z0-9]/) continue
  gsub(/^ +| +$/, "", parts[i])
  if (k > 0) printf ","
  printf "{\"type\":\"sentence\",\"text\":\"%s.\",\"startTime\":%.3f,\"endTime\":%.3f}", parts[i], k * d / m, (k + 1) * d / m
  k++ }
printf "]" }' "$3" > "$4" ;;
esac
"#;

async fn align_fake_book(
    count: usize,
    garbled: std::ops::Range<usize>,
    unspoken_after: Option<usize>,
    additional_after: Option<usize>,
) -> (Vec<alignment::SyncFragment>, String) {
    align_fake_book_with_outages(count, &[garbled], unspoken_after, additional_after).await
}

async fn align_fake_book_with_outages(
    count: usize,
    garbled: &[std::ops::Range<usize>],
    unspoken_after: Option<usize>,
    additional_after: Option<usize>,
) -> (Vec<alignment::SyncFragment>, String) {
    align_fake_book_with_settings(
        count,
        garbled,
        unspoken_after,
        additional_after,
        0.0,
        None,
        false,
        None,
        None,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "each test toggles a different fake-book setting through this one helper"
)]
async fn align_fake_book_with_settings(
    count: usize,
    garbled: &[std::ops::Range<usize>],
    unspoken_after: Option<usize>,
    additional_after: Option<usize>,
    book_offset: f64,
    empty_sentence: Option<usize>,
    crashing_retry_model: bool,
    // Recognize with a stand-in for OpenAI at this address instead
    // of the fake on-device recognizer, which then refuses to run.
    cloud_endpoint: Option<&str>,
    // Recognize with a stand-in for the add-on's recognizer on a
    // server with cores to hear one window ahead. It lists the audio
    // files it was given in this file.
    served_calls: Option<&FsPath>,
) -> (Vec<alignment::SyncFragment>, String) {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let job_id = create_job(&state, "sync-generate").await;

    let narration_path = root.path().join("narration.txt");
    let mut speech = narration(count, garbled);
    if let Some(index) = additional_after {
        let start = narrated_start(index + 1);
        speech = speech
            .lines()
            .map(|line| {
                let (time, word) = line.split_once(' ').unwrap();
                let time: f64 = time.parse().unwrap();
                format!(
                    "{:.3} {word}",
                    time + if time >= start { SENTENCE_SECONDS } else { 0.0 }
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        for (offset, word) in "this drawing shows the river around the valley"
            .split_whitespace()
            .enumerate()
        {
            speech.push_str(&format!("\n{:.3} {word}", start + offset as f64 * 0.5));
        }
        let mut lines = speech.lines().collect::<Vec<_>>();
        lines.sort_by(|left, right| {
            left.split_once(' ')
                .unwrap()
                .0
                .parse::<f64>()
                .unwrap()
                .total_cmp(&right.split_once(' ').unwrap().0.parse::<f64>().unwrap())
        });
        speech = lines.join("\n") + "\n";
    }
    std::fs::write(&narration_path, speech).unwrap();
    let ffmpeg = root.path().join("ffmpeg");
    write_executable(&ffmpeg, FAKE_FFMPEG);
    let cli = root.path().join("echogarden");
    let script = FAKE_ECHOGARDEN.replace("NARRATION_PATH", &narration_path.display().to_string());
    let script = if let Some(index) = empty_sentence {
        script.replace("  align)\n", &format!("  align)\n    if grep -q '^Sentence {index} ' \"$3\"; then printf '[]' > \"$4\"; exit 0; fi\n"))
    } else {
        script
    };
    let script = if crashing_retry_model {
        script.replace(
            "command=\"$1\"",
            "case \" $* \" in *\" --whisper.model=base.en \"*) exit 0;; esac\ncommand=\"$1\"",
        )
    } else {
        script
    };
    let script = if cloud_endpoint.is_some() {
        script.replace(
            "  transcribe)\n",
            "  transcribe)\n    echo local recognizer used >&2; exit 3 ;;\n  unused)\n",
        )
    } else {
        script
    };
    // The add-on's recognizer is served: each request runs the fake
    // recognizer above on its audio.
    let script = if let Some(calls) = served_calls {
        let calls = calls.display();
        let serve = FAKE_SERVE.replace(
            "RECOGNIZE",
            &format!(r#"printf '%s\n' "$audio" >> "{calls}"; "$0" transcribe "$audio" "$output""#),
        );
        script.replacen(
            "command=\"$1\"",
            &format!("[ \"$2\" = serve ] && echo started >> \"{calls}\"\n{serve}command=\"$1\""),
            1,
        )
    } else {
        script
    };
    write_executable(&cli, &script);

    let book_sentence = |index| {
        let spoken = sentence(index);
        if unspoken_after == Some(index) {
            format!("{spoken} This extra paragraph exists only in the printed edition.")
        } else {
            spoken
        }
    };
    let half = count / 2;
    let sections = vec![
        alignment::SpineSection {
            href: "a.html".into(),
            text: (0..half).map(book_sentence).collect::<Vec<_>>().join(" "),
        },
        alignment::SpineSection {
            href: "b.html".into(),
            text: (half..count)
                .map(book_sentence)
                .collect::<Vec<_>>()
                .join(" "),
        },
    ];
    let transcript = alignment::build_transcript(&sections);
    let track = SyncTrackInput {
        path: root.path().join("book.m4b"),
        title: "Book".into(),
        // A short tail: the fake aligner spreads silence evenly over
        // the last segment's sentences, which a real one does not.
        duration_seconds: Some(
            narrated_start(count)
                + 0.5
                + if additional_after.is_some() {
                    SENTENCE_SECONDS
                } else {
                    0.0
                },
        ),
        chapters: Vec::new(),
    };
    std::fs::write(
        &track.path,
        format!("0 {}\n", track.duration_seconds.unwrap()),
    )
    .unwrap();
    let scope = SyncAlignmentScope {
        track_index: 0,
        section_range: 0..2,
        audio_range: None,
        time_offset_seconds: book_offset,
        label: "Book".into(),
    };
    let cloud = cloud_endpoint
        .map(|endpoint| Arc::new(cloud_recognition::CloudRecognizer::for_test(endpoint)));
    if cloud.is_some() {
        cloud_recognition::enable_for_test(&state).await;
    }
    let recognition = RecognitionSettings::for_language(Some("en")).with_cloud(cloud);
    let recognition = if served_calls.is_some() {
        recognition.with_plan(&RecognizerPlan {
            model: Some(PARAKEET_FAST.into()),
            retry_model: None,
            note: None,
        })
    } else {
        recognition
    };
    let recognizer = root.path().join("recognize.mjs");
    let temp_dir = tempfile::tempdir().unwrap();
    let aligner = Aligner {
        state: &state,
        job_id: &job_id,
        cli_path: &cli,
        cli_args: &[],
        ffmpeg_path: Some(&ffmpeg),
        recognizer: served_calls.map(|_| recognizer.as_path()),
        temp_dir: temp_dir.path(),
        recognition: &recognition,
        heard: Default::default(),
        prefetch: None,
        can_hear_ahead: served_calls.is_some(),
        workers: Default::default(),
        quick: false,
    };

    let progress = ScopeProgress {
        base: 0.1,
        span: 0.8,
        step: "Aligning the narration to the text".into(),
        completed: 0,
        total: 1,
    };
    let result = aligner
        .align_windowed(
            &scope,
            &track,
            &transcript,
            0,
            &ffmpeg,
            0.0,
            track.duration_seconds.unwrap(),
            &progress,
        )
        .await
        .unwrap();
    assert_eq!(
        result.skipped_text,
        if unspoken_after.is_some() {
            sync_report::text_units("This extra paragraph exists only in the printed edition.")
        } else {
            0
        }
    );
    for gap in &result.recovery_gaps {
        assert!(gap.start_seconds.is_finite() && gap.end_seconds.is_finite());
        assert!(gap.start_seconds < gap.end_seconds);
        assert!(
            result
                .fragments
                .iter()
                .all(|fragment| fragment.end_seconds <= gap.start_seconds + 1e-6
                    || fragment.start_seconds >= gap.end_seconds - 1e-6)
        );
    }
    for outage in garbled.iter().filter(|range| !range.is_empty()) {
        let during = book_offset + narrated_start((outage.start + outage.end) / 2);
        assert!(
            result
                .recovery_gaps
                .iter()
                .any(|gap| gap.start_seconds <= during && during < gap.end_seconds),
            "outage {outage:?} has no recovery metadata: {:?}",
            result.recovery_gaps
        );
    }
    let job = state.jobs.read().await.get(&job_id).unwrap().clone();
    if track.duration_seconds.unwrap() > MAX_SINGLE_PASS_SECONDS {
        let reported = job
            .progress
            .and_then(|progress| progress.fraction)
            .expect("windowed alignment reports progress");
        assert!(
            reported > 0.85 && reported <= 0.9 + 1e-6,
            "progress ended at {reported}, not near the end of the scope's span"
        );
    }
    (result.fragments, job.output)
}

fn assert_monotonic(fragments: &[alignment::SyncFragment]) {
    for pair in fragments.windows(2) {
        assert!(
            pair[1].start_seconds >= pair[0].end_seconds - 1e-6,
            "fragments overlap or run backwards: {pair:?}"
        );
    }
}

#[tokio::test]
async fn windows_are_anchored_by_recognition_and_skip_the_narrated_heading() {
    let count = 200;
    let (fragments, output) = align_fake_book(count, 0..0, None, None).await;

    assert_eq!(fragments.len(), count);
    assert_monotonic(&fragments);
    for (index, fragment) in fragments.iter().enumerate() {
        assert_eq!(fragment.text, sentence(index));
        assert_eq!(
            fragment.href,
            if index < count / 2 {
                "a.html"
            } else {
                "b.html"
            }
        );
        let expected = narrated_start(index);
        assert!(
            (fragment.start_seconds - expected).abs() < 0.75,
            "sentence {index} starts at {:.2}, narrated at {expected:.2}",
            fragment.start_seconds
        );
    }
    assert!(fragments[0].start_seconds >= HEADING_SECONDS - 0.5);
    assert!(output.contains(" windows.\n"), "{output}");
    assert!(!output.contains("without a recognized anchor"), "{output}");
    let windows: usize = output
        .split("Aligned in ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|value| value.parse().ok())
        .unwrap();
    assert!(windows >= 3, "{output}");
}

#[tokio::test]
async fn the_next_window_is_heard_while_the_current_one_is_aligned() {
    let count = 200;
    let (expected, _) = align_fake_book(count, 0..0, None, None).await;
    let directory = tempfile::tempdir().unwrap();
    let calls = directory.path().join("calls");
    let (fragments, output) =
        align_fake_book_with_settings(count, &[], None, None, 0.0, None, false, None, Some(&calls))
            .await;

    assert_eq!(
        serde_json::to_value(&fragments).unwrap(),
        serde_json::to_value(&expected).unwrap(),
        "{output}"
    );
    let calls = std::fs::read_to_string(&calls).unwrap();
    let heard = |kind: &str| calls.lines().filter(|audio| audio.ends_with(kind)).count();
    // The walk recognizes only its first window itself.
    assert_eq!(heard("-window.wav"), 1, "{calls}");
    assert!(heard("-ahead.wav") >= 2, "{calls}");
    // One recognizer served them all.
    assert_eq!(heard("started"), 1, "{calls}");
}

#[tokio::test]
async fn edition_only_sentences_are_skipped_in_short_middle_and_final_windows() {
    for (count, unspoken_after) in [(40, 10), (200, 20), (200, 51), (200, 180)] {
        let (fragments, output) = align_fake_book(count, 0..0, Some(unspoken_after), None).await;
        assert_eq!(fragments.len(), count, "{output}");
        assert!(output.contains("unspoken text passage"), "{output}");
        assert_monotonic(&fragments);
        for (index, fragment) in fragments.iter().enumerate() {
            assert_eq!(fragment.text, sentence(index));
            if count > 40 {
                assert!(
                    (fragment.start_seconds - narrated_start(index)).abs() < 0.75,
                    "sentence {index}: {fragment:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_stretch_without_anchors_stays_unmapped_and_recovers_at_the_first_clear_sentence() {
    let count = 400;
    let (fragments, output) = align_fake_book(count, 60..190, None, None).await;

    assert_eq!(fragments.len(), count - 130);
    assert_monotonic(&fragments);
    assert!(output.contains("without a recognized anchor"), "{output}");
    assert!(output.contains("Recovered at 772.0 s"), "{output}");
    for (index, fragment) in (0..60).chain(190..count).zip(&fragments) {
        assert_eq!(fragment.text, sentence(index));
        let expected = narrated_start(index);
        assert!(
            (fragment.start_seconds - expected).abs() < 0.75,
            "sentence {index} starts at {:.2}, narrated at {expected:.2}",
            fragment.start_seconds
        );
    }
}

#[derive(Default)]
struct OpenAiCalls {
    in_flight: usize,
    most_in_flight: usize,
    seconds_sent: f64,
    starts: Vec<f64>,
}

async fn fake_openai(narration: PathBuf) -> String {
    fake_openai_with_delay(narration, Duration::ZERO).await.0
}

/// Answers like OpenAI with the scripted narration words inside the
/// time range the fake ffmpeg wrote into the uploaded "audio", each
/// reply taking `delay`.
async fn fake_openai_with_delay(
    narration: PathBuf,
    delay: Duration,
) -> (String, Arc<std::sync::Mutex<OpenAiCalls>>) {
    let calls = Arc::new(std::sync::Mutex::new(OpenAiCalls::default()));
    let seen = calls.clone();
    let overlapped = Arc::new(tokio::sync::Notify::new());
    let app = Router::new().route(
        "/v1/audio/transcriptions",
        post(move |body: axum::body::Bytes| {
            let narration = narration.clone();
            let seen = seen.clone();
            let overlapped = overlapped.clone();
            async move {
                let body = String::from_utf8_lossy(&body);
                let audio = body
                    .split("Content-Type: application/octet-stream\r\n\r\n")
                    .nth(1)
                    .unwrap();
                let mut range = audio
                    .split_whitespace()
                    .map(|value| value.parse::<f64>().unwrap());
                let (start, duration) = (range.next().unwrap(), range.next().unwrap());
                let should_wait = {
                    let mut calls = seen.lock().unwrap();
                    calls.in_flight += 1;
                    calls.starts.push(start);
                    calls.most_in_flight = calls.most_in_flight.max(calls.in_flight);
                    if duration > 200.0 {
                        calls.seconds_sent += duration;
                    }
                    if calls.most_in_flight > 1 {
                        overlapped.notify_waiters();
                        false
                    } else {
                        !delay.is_zero()
                    }
                };
                if should_wait {
                    let _ = tokio::time::timeout(delay, overlapped.notified()).await;
                }
                seen.lock().unwrap().in_flight -= 1;
                let words = std::fs::read_to_string(narration)
                    .unwrap()
                    .lines()
                    .filter_map(|line| {
                        let (time, word) = line.split_once(' ')?;
                        let time = time.parse::<f64>().ok()? - start;
                        (0.0..duration).contains(&time).then(
                            || serde_json::json!({"word": word, "start": time, "end": time + 0.4}),
                        )
                    })
                    .collect::<Vec<_>>();
                Json(serde_json::json!({"text": "", "words": words}))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}/v1/audio/transcriptions"), calls)
}

#[tokio::test]
async fn openai_pieces_are_requested_ahead_of_the_window_being_aligned() {
    let count = 400;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("narration.txt");
    std::fs::write(&path, narration(count, &[])).unwrap();
    let (endpoint, calls) = fake_openai_with_delay(path, Duration::from_millis(150)).await;
    let (fragments, output) = align_fake_book_with_settings(
        count,
        &[],
        None,
        None,
        0.0,
        None,
        false,
        Some(&endpoint),
        None,
    )
    .await;
    assert_eq!(fragments.len(), count, "{output}");
    assert_monotonic(&fragments);
    for (index, fragment) in fragments.iter().enumerate() {
        assert_eq!(fragment.text, sentence(index));
        assert!(
            (fragment.start_seconds - narrated_start(index)).abs() < 0.75,
            "sentence {index} starts at {:.2}",
            fragment.start_seconds
        );
    }
    let calls = calls.lock().unwrap();
    assert!(
        calls.most_in_flight > 1,
        "pieces were requested one at a time"
    );
    let narrated = narrated_start(count);
    assert!(
        calls.seconds_sent < narrated * 1.2,
        "sent {:.0} s for {narrated:.0} s of narration",
        calls.seconds_sent
    );
}

/// A prefetch over a long scope of scripted narration, recognized by
/// a stand-in for OpenAI. The fake ffmpeg takes `extract_delay`.
async fn fake_prefetch(
    root: &FsPath,
    extract_delay: &str,
) -> (AppState, BookPrefetch, Arc<std::sync::Mutex<OpenAiCalls>>) {
    let (state, _) = crate::unit_tests::fake_libation_state(root);
    let narration_path = root.join("narration.txt");
    std::fs::write(&narration_path, narration(1000, &[])).unwrap();
    let (endpoint, calls) = fake_openai_with_delay(narration_path, Duration::ZERO).await;
    let ffmpeg = root.join("ffmpeg");
    write_executable(
        &ffmpeg,
        &FAKE_FFMPEG.replace(
            "#!/bin/sh\n",
            &format!(
                "#!/bin/sh\ntouch '{}'\nsleep {extract_delay}\n",
                root.join("cutting").display()
            ),
        ),
    );
    cloud_recognition::enable_for_test(&state).await;
    let cloud = Arc::new(cloud_recognition::CloudRecognizer::for_test(&endpoint));
    let scopes = [(0.0, 4000.0), (4000.0, 5000.0)]
        .into_iter()
        .enumerate()
        .map(|(number, (start, end))| {
            let pieces = CloudPrefetch::new(
                &state,
                cloud.clone(),
                Some("en".into()),
                &ffmpeg,
                &root.join("book.m4b"),
                root,
                number,
                start,
                end,
            );
            (number, pieces)
        })
        .collect();
    (state, BookPrefetch { scopes }, calls)
}

#[tokio::test]
async fn pieces_are_requested_into_the_next_chapter_but_not_where_a_scan_passed_over() {
    let root = tempfile::tempdir().unwrap();
    let (_state, mut prefetch, calls) = fake_prefetch(root.path(), "0").await;
    async fn settle(prefetch: &mut BookPrefetch) {
        for (_, scope) in &mut prefetch.scopes {
            for piece in &mut scope.pieces {
                if let PrefetchPiece::Pending(task) = piece {
                    *piece = PrefetchPiece::Ready(task.await.unwrap().unwrap());
                }
            }
        }
    }
    prefetch.words(0, 0.0, 240.0).await.unwrap();
    settle(&mut prefetch).await;
    let words = prefetch.words(0, 2400.0, 2640.0).await.unwrap();
    assert!(!words.is_empty());
    assert!(
        words
            .iter()
            .all(|word| (0.0..240.0).contains(&word.start_time))
    );
    settle(&mut prefetch).await;
    let starts = prefetch
        .scopes
        .iter()
        .flat_map(|(number, scope)| {
            scope
                .cores
                .iter()
                .enumerate()
                .map(move |(index, &(core, _))| {
                    let start = (core - PREFETCH_OVERLAP_SECONDS).max(scope.scope_range.0);
                    (start, (*number, index))
                })
        })
        .collect::<Vec<_>>();
    let mut sent = calls
        .lock()
        .unwrap()
        .starts
        .iter()
        .map(|&sent| {
            starts
                .iter()
                .find(|(start, _)| (start - sent).abs() < 0.01)
                .unwrap()
                .1
        })
        .collect::<Vec<_>>();
    sent.sort_unstable();
    let expected = (0..8)
        .chain(10..17)
        .map(|index| (0, index))
        .chain([(1, 0)])
        .collect::<Vec<_>>();
    assert_eq!(sent, expected);

    prefetch.words(1, 4000.0, 4240.0).await.unwrap();
    assert!(prefetch.scopes[0].1.pieces.is_empty());
}

#[tokio::test]
async fn turning_openai_off_while_a_piece_is_cut_keeps_it_on_the_server() {
    let root = tempfile::tempdir().unwrap();
    let (state, mut book, calls) = fake_prefetch(root.path(), "0.5").await;
    let prefetch = &mut book.scopes[0].1;
    prefetch.request(0, 0);
    let cutting = root.path().join("cutting");
    while !cutting.exists() {
        tokio::task::yield_now().await;
    }
    state
        .database
        .transaction(|db| delete_document(db, "readalong-cloud-recognition-v1"))
        .await
        .unwrap();
    let error = prefetch.words(0.0, 240.0).await.unwrap_err();
    assert!(error.to_string().contains("turned off"), "{error}");
    assert!(calls.lock().unwrap().starts.is_empty());
}

#[tokio::test]
async fn openai_recognition_anchors_windows_without_the_local_recognizer() {
    let count = 200;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("narration.txt");
    std::fs::write(&path, narration(count, &[])).unwrap();
    let endpoint = fake_openai(path).await;
    let (fragments, output) = align_fake_book_with_settings(
        count,
        &[],
        None,
        None,
        0.0,
        None,
        false,
        Some(&endpoint),
        None,
    )
    .await;
    assert!(!output.contains("local recognizer used"), "{output}");
    assert_eq!(fragments.len(), count, "{output}");
    assert_monotonic(&fragments);
    for (index, fragment) in fragments.iter().enumerate() {
        assert_eq!(fragment.text, sentence(index));
        assert!(
            (fragment.start_seconds - narrated_start(index)).abs() < 0.75,
            "sentence {index} starts at {:.2}",
            fragment.start_seconds
        );
    }
}

#[tokio::test]
async fn a_crashing_retry_model_falls_back_instead_of_failing_the_book() {
    let count = 400;
    let outage = 60..190;
    let (fragments, output) = align_fake_book_with_settings(
        count,
        std::slice::from_ref(&outage),
        None,
        None,
        0.0,
        None,
        true,
        None,
        None,
    )
    .await;

    assert!(
        output.contains("Continuing without a failed recognition retry"),
        "{output}"
    );
    assert_eq!(fragments.len(), count - 130, "{output}");
    assert_monotonic(&fragments);
    for (index, fragment) in (0..60).chain(190..count).zip(&fragments) {
        assert_eq!(fragment.text, sentence(index));
        assert!(
            (fragment.start_seconds - narrated_start(index)).abs() < 0.75,
            "{index}: {fragment:?}"
        );
    }
}

#[tokio::test]
async fn recovery_handles_bad_openings_and_endings_without_guessing() {
    for (count, outage) in [(40, 0..15), (40, 0..40), (40, 25..40), (200, 130..200)] {
        let (fragments, output) = align_fake_book(count, outage.clone(), None, None).await;
        assert_monotonic(&fragments);
        let expected = (0..count)
            .filter(|index| !outage.contains(index))
            .collect::<Vec<_>>();
        assert_eq!(fragments.len(), expected.len(), "{output}");
        for (index, fragment) in expected.into_iter().zip(&fragments) {
            assert_eq!(fragment.text, sentence(index));
            assert!(
                (fragment.start_seconds - narrated_start(index)).abs() < 0.75,
                "{index}: {fragment:?}"
            );
        }
    }
}

#[tokio::test]
async fn recovery_can_lose_and_regain_alignment_more_than_once() {
    let outages = [40..165, 225..350];
    let (fragments, output) = align_fake_book_with_outages(400, &outages, None, None).await;
    assert_monotonic(&fragments);
    let expected = (0..400)
        .filter(|index| !outages.iter().any(|range| range.contains(index)))
        .collect::<Vec<_>>();
    assert_eq!(fragments.len(), expected.len(), "{output}");
    assert!(output.matches("Recovered at").count() >= 2, "{output}");
    for (index, fragment) in expected.into_iter().zip(&fragments) {
        assert_eq!(fragment.text, sentence(index));
        assert!(
            (fragment.start_seconds - narrated_start(index)).abs() < 0.75,
            "{index}: {fragment:?}"
        );
    }
}

#[tokio::test]
async fn recovery_requires_forced_timing_and_keeps_book_offsets() {
    let outage = 0..15;
    let (fragments, output) = align_fake_book_with_settings(
        40,
        std::slice::from_ref(&outage),
        None,
        None,
        1000.0,
        Some(15),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(fragments.len(), 24, "{output}");
    assert_eq!(fragments[0].text, sentence(16));
    assert!((fragments[0].start_seconds - 1076.0).abs() < 0.01);
    assert!(output.contains("Recovered at 1076.0 s"), "{output}");
    assert!(!output.contains("Recovered at 1072.0 s"), "{output}");
    assert_monotonic(&fragments);
}

#[tokio::test]
async fn different_editions_can_add_text_and_narration_in_the_same_scope() {
    let (fragments, output) = align_fake_book(200, 0..0, Some(60), Some(130)).await;
    assert_eq!(fragments.len(), 200, "{output}");
    assert_monotonic(&fragments);
    for (index, fragment) in fragments.iter().enumerate() {
        assert_eq!(fragment.text, sentence(index));
        let expected = narrated_start(index) + if index > 130 { SENTENCE_SECONDS } else { 0.0 };
        assert!(
            (fragment.start_seconds - expected).abs() < 0.75,
            "{fragment:?}: expected {expected}"
        );
    }
}

#[tokio::test]
async fn additional_narration_is_unmapped_in_short_middle_and_final_windows() {
    for (count, after) in [
        (40, 10),
        (40, 39),
        (200, 20),
        (200, 51),
        (200, 180),
        (200, 199),
    ] {
        let (fragments, output) = align_fake_book(count, 0..0, None, Some(after)).await;
        assert_eq!(fragments.len(), count, "{output}");
        assert!(output.contains("additional narration passage"), "{output}");
        assert_monotonic(&fragments);
        for (index, fragment) in fragments.iter().enumerate() {
            assert_eq!(fragment.text, sentence(index));
            if count > 40 {
                let expected =
                    narrated_start(index) + if index > after { SENTENCE_SECONDS } else { 0.0 };
                assert!(
                    (fragment.start_seconds - expected).abs() < 0.75,
                    "sentence {index}: {fragment:?}, expected {expected}"
                );
            }
        }
    }
}

#[tokio::test]
async fn shorter_recognition_recovers_missing_speech_and_keeps_absolute_window_times() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let job_id = create_job(&state, "sync-generate").await;
    let narration = root.path().join("narration.txt");
    std::fs::write(
        &narration,
        (0..120)
            .map(|index| format!("{index} word{index}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let ffmpeg = root.path().join("ffmpeg");
    write_executable(&ffmpeg, FAKE_FFMPEG);
    let cli = root.path().join("echogarden");
    write_executable(
        &cli,
        &FAKE_ECHOGARDEN
            .replace("NARRATION_PATH", &narration.display().to_string())
            .replace(
                "if (t >= s && t < s + d)",
                "if (t >= s && t < s + d && !(d > 90 && t >= 30 && t < 50))",
            ),
    );
    let audio = root.path().join("input.wav");
    std::fs::write(&audio, "0 120\n").unwrap();
    let recognition = RecognitionSettings::for_language(Some("en"));
    let aligner = Aligner {
        state: &state,
        job_id: &job_id,
        cli_path: &cli,
        cli_args: &[],
        ffmpeg_path: Some(&ffmpeg),
        recognizer: None,
        temp_dir: root.path(),
        recognition: &recognition,
        heard: Default::default(),
        prefetch: None,
        can_hear_ahead: false,
        workers: Default::default(),
        quick: false,
    };
    let text = (0..120)
        .map(|index| format!("word{index}"))
        .collect::<Vec<_>>()
        .join(" ");
    let recovered = aligner
        .transcribe_checked(&audio, 0, 1, &text, 120.0)
        .await
        .unwrap();
    assert_eq!(recovered.len(), 120);
    for (index, word) in recovered.iter().enumerate() {
        assert_eq!(word.text, format!("word{index}"));
        assert!((word.start_time - index as f64).abs() < 0.001);
    }
}

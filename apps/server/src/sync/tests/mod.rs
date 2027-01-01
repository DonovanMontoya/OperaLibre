use super::*;
use crate::updates::SyncAddonRuntime;
use crate::*;

#[tokio::test]
async fn invalid_sync_targets_never_enter_the_queue_or_name_a_map() {
    let root = tempfile::tempdir().unwrap();
    let config = crate::test_support::test_config(root.path());
    std::fs::create_dir_all(&config.data_dir).unwrap();
    let mut state = crate::test_support::test_app_state(&config, "sync-targets".into());
    let cli = root.path().join("sync-cli");
    std::fs::write(&cli, "fixture").unwrap();
    state.alignment_config = AlignmentConfig::Manual(cli);
    let valid = "a-1_B";
    assert_eq!(
        generated_map_path(&state, valid).unwrap(),
        state.sync_dir.join("a-1_B.sync.json")
    );
    for id in [
        "",
        "../book",
        "/absolute",
        "a\\b",
        "C:\\book",
        "a%2Fb",
        "a.b",
    ] {
        assert!(generated_map_path(&state, id).is_err());
        let single = enqueue_sync_map(state.clone(), id.into())
            .await
            .err()
            .unwrap();
        assert_eq!(single.status, StatusCode::BAD_REQUEST);
        assert_eq!(single.message, "Invalid book ID for sync generation.");
        let batch = enqueue_sync_batch(state.clone(), vec![valid.into(), id.into()])
            .await
            .unwrap_err();
        assert_eq!(batch.status, StatusCode::BAD_REQUEST);
        assert_eq!(batch.message, single.message);
    }
    assert!(state.jobs.read().await.is_empty());
    assert!(!config.data_dir.join("sync-jobs.json").exists());
}

#[tokio::test]
async fn a_pause_before_publication_keeps_the_previous_map() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.sync.json");
    std::fs::write(&path, "previous").unwrap();
    let paused = write_bytes_atomic_checked(&path, b"replacement", async {
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
        Err(anyhow::Error::new(SyncPaused))
    })
    .await
    .unwrap_err();
    assert!(paused.is::<SyncPaused>());
    let (checking, reached) = tokio::sync::oneshot::channel();
    {
        let pending = write_bytes_atomic_checked(&path, b"cancelled", async {
            checking.send(()).unwrap();
            std::future::pending::<anyhow::Result<()>>().await
        });
        tokio::select! {
            _ = reached => {}
            _ = pending => panic!("published without completing the check"),
        }
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), "previous");
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn generated_maps_require_the_private_sync_directory() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let dir = root.path().join("sync");
    let path = dir.join("book.sync.json");
    let map = alignment::SyncMap {
        version: alignment::SYNC_MAP_VERSION,
        mapping_revision: alignment::MAPPING_REVISION,
        generator: None,
        generated_at: None,
        precision: None,
        fragments: vec![],
        recovery_gaps: vec![],
    };
    std::os::unix::fs::symlink(other.path(), &dir).unwrap();
    assert!(write_sync_map(&path, &map, async { Ok(()) }).await.is_err());
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
    std::fs::remove_file(dir).unwrap();
    write_sync_map(&path, &map, async { Ok(()) }).await.unwrap();
    assert_eq!(
        std::fs::read(path).unwrap(),
        serde_json::to_vec(&map).unwrap()
    );
}

/// Writes a fake tool for a test to run. Tests spawn children in parallel,
/// and a child forked while this process holds the file open for writing
/// keeps that descriptor until it execs, so running the tool can fail with
/// "Text file busy". Copying it into place with `cp` keeps every write
/// descriptor out of this process.
#[cfg(unix)]
fn write_executable(path: &FsPath, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let source = path.with_extension("source");
    std::fs::write(&source, body).unwrap();
    let status = std::process::Command::new("cp")
        .arg(&source)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "cp exited with {status}");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn path_runtime_discovery_preserves_source_and_manual_precedence() {
    const CHILD: &str = "OPERALIBRE_TEST_PATH_RUNTIME";
    if let Some(expected_path) = std::env::var_os(CHILD) {
        let config = ServerConfig::load().unwrap();
        let alignment = AlignmentConfig::from_server_config(&config);
        match (config.alignment_cli_path, alignment) {
            (None, AlignmentConfig::Path(path)) => {
                assert_eq!(path, PathBuf::from(expected_path))
            }
            (Some(expected), AlignmentConfig::Manual(path)) => assert_eq!(path, expected),
            (configured, actual) => {
                panic!("Unexpected runtime source: {configured:?}, {actual:?}")
            }
        }
        return;
    }
    // Isolate PATH in a child process so parallel tests never see it.
    let root = tempfile::tempdir().unwrap();
    let cli = root.path().join("echogarden");
    let manual = root.path().join("manual-cli");
    std::fs::write(&cli, []).unwrap();
    std::fs::write(&manual, []).unwrap();
    let config = root.path().join("fixture.config");
    for explicit in [false, true] {
        std::fs::write(
            &config,
            if explicit {
                "alignment_cli_path=manual-cli\n"
            } else {
                ""
            },
        )
        .unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sync::tests::path_runtime_discovery_preserves_source_and_manual_precedence",
                "--nocapture",
            ])
            .env("PATH", root.path())
            .env("OPERALIBRE_SERVER_CONFIG", &config)
            .env(CHILD, &cli)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

/// A map read back for a re-sync is refused, not read whole, once it is
/// larger than any map the server reads into memory.
#[tokio::test]
async fn an_oversized_map_is_refused_before_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let map = dir.path().join("book.sync.json");
    // Sparse, so the size costs nothing on disk.
    std::fs::File::create(&map)
        .unwrap()
        .set_len(sync_report::MAX_SYNC_MAP_BYTES + 1)
        .unwrap();
    let error = generation::read_sync_map(&map).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        sync_report::sync_map_too_large(sync_report::MAX_SYNC_MAP_BYTES).to_string()
    );
}

#[tokio::test]
async fn checkpoint_detects_replaced_audio_with_unchanged_metadata() {
    let root = tempfile::tempdir().unwrap();
    let epub = root.path().join("book.epub");
    let audio = root.path().join("track.pcm");
    let cli = root.path().join("cli");
    std::fs::write(&epub, alignment::build_test_epub()).unwrap();
    for path in [&cli, &audio] {
        std::fs::write(path, b"aaa").unwrap();
    }
    let runtime = SyncAddonRuntime {
        cli_path: cli,
        cli_args: vec![],
        ffmpeg_path: None,
        recognizer: None,
        quick_alignment: false,
    };
    let recognition = RecognitionSettings::for_language(Some("en"));
    let tracks = vec![SyncTrackInput {
        path: audio.clone(),
        title: "track".into(),
        duration_seconds: Some(10.0),
        chapters: vec![],
    }];
    let scopes = vec![SyncAlignmentScope {
        track_index: 0,
        section_range: 0..1,
        audio_range: Some((0.0, 10.0)),
        time_offset_seconds: 0.0,
        label: "chapter".into(),
    }];
    let inputs = inputs::prepare(root.path(), root.path(), 0, &epub, &tracks)
        .await
        .unwrap();
    let before = checkpoint_fingerprint(&inputs.fingerprint, &scopes, &runtime, &recognition)
        .await
        .unwrap();
    inputs.verify(root.path()).await.unwrap();
    inputs.check_revisions(root.path()).await.unwrap();
    let stamp = std::fs::metadata(&audio).unwrap().modified().unwrap();
    #[cfg(windows)]
    tokio::time::sleep(Duration::from_millis(40)).await;
    std::fs::write(&audio, b"bbb").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&audio)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    #[cfg(windows)]
    assert!(inputs.check_revisions(root.path()).await.is_err());
    assert!(inputs.verify(root.path()).await.is_err());
    assert_eq!(std::fs::read(&inputs.tracks[0].path).unwrap(), b"aaa");
    let inputs = inputs::prepare(root.path(), root.path(), 0, &epub, &tracks)
        .await
        .unwrap();
    let after = checkpoint_fingerprint(&inputs.fingerprint, &scopes, &runtime, &recognition)
        .await
        .unwrap();
    assert_ne!(before, after);
}

#[tokio::test]
async fn restart_only_removes_abandoned_sync_jobs() {
    let root = tempfile::tempdir().unwrap();
    let scratch = root.path().join("scratch");
    let epub = root.path().join("book.epub");
    std::fs::write(&epub, alignment::build_test_epub()).unwrap();
    let left_over = {
        let inputs = inputs::prepare(root.path(), &scratch, 0, &epub, &[])
            .await
            .unwrap();
        let path = inputs.directory.keep();
        std::fs::write(path.join("1.wav"), b"audio").unwrap();
        sweep_input_copies(&scratch).unwrap();
        assert!(path.is_dir(), "removed a running job");
        path
    };
    let unrelated = scratch.join("operalibre-sync-abcdefghijklmnop");
    std::fs::create_dir(&unrelated).unwrap();
    sweep_input_copies(&scratch).unwrap();
    assert!(!left_over.exists());
    assert!(unrelated.is_dir());
}

#[tokio::test]
async fn checkpoint_rejects_changed_runtime_components_at_the_same_paths() {
    let root = tempfile::tempdir().unwrap();
    let cli = root.path().join("python");
    let script = root.path().join("align.py");
    let ffmpeg = root.path().join("ffmpeg");
    for path in [&cli, &script, &ffmpeg] {
        fs::write(path, b"original").await.unwrap();
    }
    let runtime = SyncAddonRuntime {
        cli_path: cli,
        cli_args: vec![script.to_string_lossy().into_owned(), "--fixture".into()],
        ffmpeg_path: Some(ffmpeg.clone()),
        recognizer: None,
        quick_alignment: false,
    };
    let recognition = RecognitionSettings::for_language(Some("en"));
    let original = checkpoint_fingerprint("unchanged inputs", &[], &runtime, &recognition)
        .await
        .unwrap();
    assert_eq!(
        checkpoint_fingerprint("unchanged inputs", &[], &runtime, &recognition)
            .await
            .unwrap(),
        original
    );
    fs::write(&script, b"updated alignment script")
        .await
        .unwrap();
    let changed_script = checkpoint_fingerprint("unchanged inputs", &[], &runtime, &recognition)
        .await
        .unwrap();
    assert_ne!(changed_script, original);
    fs::write(&ffmpeg, b"updated audio slicing binary")
        .await
        .unwrap();
    assert_ne!(
        checkpoint_fingerprint("unchanged inputs", &[], &runtime, &recognition)
            .await
            .unwrap(),
        changed_script
    );
}

#[cfg(unix)]
#[tokio::test]
async fn failed_sync_jobs_name_their_cause() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let finish = |kind: &'static str, error: &'static str| {
        let state = state.clone();
        async move {
            let id = create_job(&state, kind).await;
            update_job_finished(&state, &id, "failed", None, Some(error.into())).await;
            state.jobs.read().await[&id].clone()
        }
    };
    let missing = "Failed to run alignment CLI: No such file or directory (os error 2)";
    let job = finish(SYNC_GENERATE_JOB_KIND, missing).await;
    assert_eq!(job.cause, Some(sync_report::Cause::RuntimeMissing));
    assert_eq!(job.error.as_deref(), Some(missing));
    assert_eq!(
        serde_json::to_value(&job).unwrap()["cause"],
        "runtime-missing"
    );
    assert_eq!(finish("faststart", missing).await.cause, None);
    let id = create_job(&state, SYNC_GENERATE_JOB_KIND).await;
    state.jobs.write().await.get_mut(&id).unwrap().cause =
        Some(sync_report::Cause::EditionMismatch);
    update_job_finished(
        &state,
        &id,
        "failed",
        None,
        Some("Alignment produced no usable sentence fragments.".into()),
    )
    .await;
    assert_eq!(
        state.jobs.read().await[&id].cause,
        Some(sync_report::Cause::EditionMismatch)
    );
}

#[test]
fn recognition_language_is_a_code_the_recognizer_accepts() {
    for (label, language) in [
        ("ger", "de"),
        ("fre", "fr"),
        ("fra", "fr"),
        ("fr-FR", "fr"),
        ("dut", "nl"),
        ("eng", "en"),
        ("haw", "haw"),
    ] {
        let recognition = RecognitionSettings::for_language(Some(label));
        assert_eq!(recognition.language.as_deref(), Some(language), "{label}");
    }
    assert_eq!(
        RecognitionSettings::for_language(Some("eng")).model,
        "tiny.en"
    );
    assert_eq!(RecognitionSettings::for_language(Some(" ")).language, None);
}

#[cfg(unix)]
#[tokio::test]
async fn a_books_language_override_replaces_the_epub_label_for_recognition() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let epub = alignment::parse_epub(&alignment::build_test_epub_in_language(
        &[("Chapter 1", "<p>Hallo.</p>")],
        Some("nl-NL"),
    ))
    .unwrap();
    let recognition = book_recognition(&state, "book", &epub).await;
    assert_eq!(
        (recognition.model, recognition.language.as_deref()),
        ("tiny", Some("nl"))
    );
    state
        .metadata_overrides
        .mutate(|overrides| {
            overrides
                .books
                .entry("book".into())
                .or_default()
                .sync_language = Some("en".into());
            Ok(())
        })
        .await
        .unwrap();
    let recognition = book_recognition(&state, "book", &epub).await;
    assert_eq!(
        (
            recognition.model,
            recognition.retry_model,
            recognition.language.as_deref()
        ),
        ("tiny.en", "base.en", Some("en"))
    );
    assert_eq!(recognition.larger().unwrap().model, "small.en");
    assert_eq!(recognition.swapped().model, "base.en");
    let other = book_recognition(&state, "other", &epub).await;
    assert_eq!(other.language.as_deref(), Some("nl"));
    assert_eq!(other.larger().unwrap().model, "small");
}

#[cfg(unix)]
#[tokio::test]
async fn manual_pause_interrupts_checkpoint_fingerprinting() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let epub = state.library_root.join("book.epub");
    fs::write(&epub, alignment::build_test_epub())
        .await
        .unwrap();
    let audio = state.library_root.join("slow.wav");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&audio)
            .status()
            .unwrap()
            .success()
    );
    let tracks = [SyncTrackInput {
        path: audio.clone(),
        title: "Chapter 1".into(),
        duration_seconds: Some(60.0),
        chapters: vec![],
    }];
    let runtime = SyncAddonRuntime {
        cli_path: root.path().join("unused"),
        cli_args: vec![],
        ffmpeg_path: None,
        recognizer: None,
        quick_alignment: false,
    };
    let (id, _) = create_queued_job(&state, SYNC_GENERATE_JOB_KIND, Some("fixture".into())).await;
    update_job_running(&state, &id).await;
    let fifo = inputs::prepare(
        &state.library_root,
        &state.download_temp_dir,
        0,
        &epub,
        &tracks,
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(3), fifo)
            .await
            .unwrap()
            .is_err()
    );
    std::fs::remove_file(&audio).unwrap();
    let file = std::fs::File::create(&audio).unwrap();
    file.set_len(inputs::MAX_INPUT_BYTES).unwrap();
    assert!(
        inputs::prepare(
            &state.library_root,
            &state.download_temp_dir,
            0,
            &epub,
            &tracks
        )
        .await
        .is_err()
    );
    let length = 64 * 1024 * 1024;
    file.set_len(length).unwrap();
    let request_pause = async {
        // Wait until the worker has actually written a partial track.
        loop {
            if let Ok(entries) = std::fs::read_dir(&state.download_temp_dir)
                && entries.flatten().any(|entry| {
                    entry
                        .path()
                        .join("1.wav")
                        .metadata()
                        .is_ok_and(|m| m.len() > 0 && m.len() < length)
                })
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        state
            .jobs
            .write()
            .await
            .get_mut(&id)
            .unwrap()
            .pause_requested = true;
        state.update_manager.sync_queue_changed.notify_waiters();
    };
    let generation = run_sync_generation(&state, &id, "fixture", &runtime, &epub, &tracks, None);
    let (result, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(biased; generation, request_pause)
    })
    .await
    .expect("pause must interrupt input preparation");
    let error = result.unwrap_err();
    assert!(error.is::<SyncPaused>(), "{error:#}");
    assert_eq!(state.jobs.read().await[&id].status, "paused");
    tokio::time::timeout(Duration::from_secs(3), async {
        while std::fs::read_dir(&state.download_temp_dir)
            .unwrap()
            .next()
            .is_some()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("paused worker kept its snapshot");
}

#[cfg(unix)]
#[tokio::test]
async fn paused_generation_restores_completed_tracks_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _) = crate::unit_tests::fake_libation_state(root.path());
    let epub = state.library_root.join("book.epub");
    fs::write(&epub, alignment::build_test_epub())
        .await
        .unwrap();
    let cli = root.path().join("aligner");
    write_executable(
        &cli,
        r#"#!/bin/sh
[ "$1" = "align" ] || exit 2
case "$2" in
  *2.wav)
if [ ! -f "$0.release" ]; then
  printf '%s' "$$" > "$0.started.tmp"
  mv "$0.started.tmp" "$0.started"
  exec sleep 60
fi;;
esac
printf '%s\n' "$2" >> "$0.calls"
case "$2" in
  *2.wav) text='The river ran fast & cold.';;
  *) text='The meadow was quiet.';;
esac
printf '[{"type":"sentence","text":"%s","startTime":1,"endTime":3}]' "$text" > "$4"
"#,
    );
    let runtime = SyncAddonRuntime {
        cli_path: cli.clone(),
        cli_args: Vec::new(),
        ffmpeg_path: None,
        recognizer: None,
        quick_alignment: false,
    };
    let tracks = vec![
        SyncTrackInput {
            path: state.library_root.join("first.wav"),
            title: "Chapter 1: The Meadow".into(),
            duration_seconds: Some(3600.0),
            chapters: Vec::new(),
        },
        SyncTrackInput {
            path: state.library_root.join("second.wav"),
            title: "Chapter 2: The River".into(),
            duration_seconds: Some(3600.0),
            chapters: Vec::new(),
        },
    ];
    for track in &tracks {
        fs::write(&track.path, b"fixture").await.unwrap();
    }
    let (id, _) = create_queued_job(&state, SYNC_GENERATE_JOB_KIND, Some("fixture".into())).await;
    update_job_running(&state, &id).await;
    let generation = run_sync_generation(&state, &id, "fixture", &runtime, &epub, &tracks, None);
    let request_pause = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !fs::try_exists(cli.with_extension("started")).await.unwrap() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        state
            .jobs
            .write()
            .await
            .get_mut(&id)
            .unwrap()
            .pause_requested = true;
        state.update_manager.sync_queue_changed.notify_waiters();
    };
    let (result, _) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(generation, request_pause)
    })
    .await
    .expect("pause must not wait for the blocked aligner to finish");
    let error = result.unwrap_err();
    assert!(error.downcast_ref::<SyncPaused>().is_some(), "{error:#}");
    assert_eq!(state.jobs.read().await[&id].status, "paused");
    let checkpoint: SyncCheckpoint =
        serde_json::from_slice(&fs::read(sync_checkpoint_path(&state, &id)).await.unwrap())
            .unwrap();
    assert_eq!(checkpoint.completed_scopes, 1);
    assert_eq!(checkpoint.fragments.len(), 1);
    assert_eq!(checkpoint.outcomes.len(), 1);
    let mut edited: serde_json::Value =
        serde_json::from_slice(&fs::read(sync_checkpoint_path(&state, &id)).await.unwrap())
            .unwrap();
    edited["outcomes"][0]["skippedText"] = 34.into();
    fs::write(
        sync_checkpoint_path(&state, &id),
        serde_json::to_vec(&edited).unwrap(),
    )
    .await
    .unwrap();
    let paused_progress = state.jobs.read().await[&id].progress.clone().unwrap();
    assert_eq!(paused_progress.completed, Some(1));
    assert_eq!(paused_progress.fraction, Some(0.49));
    assert!(
        !state
            .sync_dir
            .join(format!("fixture{SYNC_SIDECAR_SUFFIX}"))
            .exists()
    );
    assert_eq!(
        fs::read_to_string(cli.with_extension("calls"))
            .await
            .unwrap()
            .lines()
            .count(),
        1
    );
    let pid: i32 = fs::read_to_string(cli.with_extension("started"))
        .await
        .unwrap()
        .parse()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        // Observe the captured fixture child; never signal unrelated jobs.
        while unsafe { libc::kill(pid, 0) } == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("pausing must stop the alignment process");
    fs::write(cli.with_extension("release"), b"ready")
        .await
        .unwrap();
    state.jobs = Arc::new(RwLock::new(HashMap::new()));
    restore_queue(&state).await.unwrap();
    assert_eq!(state.jobs.read().await[&id].status, "paused");
    state
        .jobs
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .pause_requested = false;
    update_job_running(&state, &id).await;
    assert_eq!(
        run_sync_generation(&state, &id, "fixture", &runtime, &epub, &tracks, None)
            .await
            .unwrap()
            .fragment_count,
        2
    );
    let calls = fs::read_to_string(cli.with_extension("calls"))
        .await
        .unwrap();
    assert_eq!(
        calls.lines().count(),
        2,
        "the completed first track must not run twice"
    );
    let map: alignment::SyncMap = serde_json::from_slice(
        &fs::read(state.sync_dir.join(format!("fixture{SYNC_SIDECAR_SUFFIX}")))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(map.fragments[0].start_seconds, 1.0);
    assert_eq!(map.fragments[1].start_seconds, 3601.0);
    assert!(!sync_checkpoint_path(&state, &id).exists());
    let identity = probe_sync_map(
        &state.sync_dir.join(format!("fixture{SYNC_SIDECAR_SUFFIX}")),
        true,
    )
    .unwrap()
    .identity;
    let report = sync_report::read_current_report(&state.sync_dir, "fixture", &identity)
        .expect("a finished run grades its own map");
    assert_eq!(report.graded, sync_report::Graded::Run);
    assert_eq!(
        report
            .chapters
            .iter()
            .map(|c| (c.start_seconds, c.end_seconds, c.skipped_text))
            .collect::<Vec<_>>(),
        vec![(0.0, 3600.0, 34), (3600.0, 7200.0, 0)]
    );
    // Only the first sentence of each chapter was aligned; the saved
    // skipped text accounts for the rest of the first.
    assert_eq!(report.chapters[0].text_coverage, 1.0);
    assert!(report.chapters[1].text_coverage < 0.8);
    fs::write(
        sync_checkpoint_path(&state, &id),
        serde_json::to_vec(&checkpoint).unwrap(),
    )
    .await
    .unwrap();
    fs::write(
        &epub,
        alignment::build_test_epub_with_text(
            "<p>The meadow was quiet. Changed text and timing.</p>",
            "<p>The river ran fast &amp; cold.</p>",
        ),
    )
    .await
    .unwrap();
    run_sync_generation(&state, &id, "fixture", &runtime, &epub, &tracks, None)
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(cli.with_extension("calls"))
            .await
            .unwrap()
            .lines()
            .count(),
        4
    );
}

#[cfg(unix)]
#[tokio::test]
async fn failed_or_interrupted_generation_preserves_the_map_and_can_retry() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let epub = state.library_root.join("book.epub");
    std::fs::write(&epub, alignment::build_test_epub()).unwrap();
    let cli = root.path().join("aligner");
    let runtime = SyncAddonRuntime {
        cli_path: cli.clone(),
        cli_args: Vec::new(),
        ffmpeg_path: None,
        recognizer: None,
        quick_alignment: false,
    };
    let tracks = vec![SyncTrackInput {
        path: state.library_root.join("audio.wav"),
        title: "Book".into(),
        duration_seconds: None,
        chapters: Vec::new(),
    }];
    fs::write(&tracks[0].path, b"fixture audio").await.unwrap();
    fs::create_dir_all(&state.sync_dir).await.unwrap();
    let destination = state.sync_dir.join(format!("fixture{SYNC_SIDECAR_SUFFIX}"));
    let original = br#"{"version":2,"fragments":[{"startSeconds":20,"endSeconds":25,"href":"text/ch1.xhtml","text":"Previous usable timing."}]}"#;
    fs::write(&destination, original).await.unwrap();
    for script in [
        "#!/bin/sh\nexit 7\n",
        "#!/bin/sh\n: > \"$0.started\"\nexec sleep 60\n",
    ] {
        write_executable(&cli, script);
        let job = create_job(&state, "sync-fixture").await;
        let generation =
            run_sync_generation(&state, &job, "fixture", &runtime, &epub, &tracks, None);
        if script.contains("sleep") {
            let started = cli.with_extension("started");
            tokio::time::timeout(Duration::from_secs(30), async {
                tokio::select! {
                    _ = generation => panic!("generation ended before it was interrupted"),
                    () = async {
                        while !fs::try_exists(&started).await.unwrap() {
                            tokio::task::yield_now().await;
                        }
                    } => {}
                }
            })
            .await
            .unwrap();
        } else {
            assert!(generation.await.is_err());
        }
        assert_eq!(fs::read(&destination).await.unwrap(), original);
    }
    write_executable(
        &cli,
        "#!/bin/sh\nprintf '%s' '[{\"type\":\"sentence\",\"text\":\"The meadow was quiet.\",\"startTime\":1,\"endTime\":3}]' > \"$4\"\n",
    );
    let job = create_job(&state, "sync-fixture-retry").await;
    assert_eq!(
        run_sync_generation(&state, &job, "fixture", &runtime, &epub, &tracks, None)
            .await
            .unwrap()
            .fragment_count,
        1
    );
    let published: alignment::SyncMap =
        serde_json::from_slice(&fs::read(&destination).await.unwrap()).unwrap();
    assert_eq!(published.fragments[0].start_seconds, 1.0);
    assert_eq!(published.fragments[0].text, "The meadow was quiet.");
}

#[cfg(unix)]
#[tokio::test]
async fn hung_audio_extraction_times_out() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("ffmpeg");
    write_executable(&executable, "#!/bin/sh\nexec sleep 60\n");
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        extract_alignment_audio_with_timeout(
            &executable,
            &root.path().join("input"),
            &root.path().join("output"),
            0.0,
            10.0,
            Duration::from_millis(50),
        ),
    )
    .await
    .unwrap();
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("audio extraction timed out")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn forced_alignment_uses_the_book_language_instead_of_guessing() {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let job_id = create_job(&state, "sync-generate").await;
    let cli = root.path().join("aligner");
    write_executable(
        &cli,
        r#"#!/bin/sh
case " $* " in
  *" --language=en "*) ;;
  *) echo "Error: Couldn't parse language identifier 'tlh'." >&2; exit 1;;
esac
printf '[{"type":"sentence","text":"Kaladin ran.","startTime":0,"endTime":2}]' > "$4"
"#,
    );
    let audio = root.path().join("chapter.wav");
    std::fs::write(&audio, "").unwrap();
    let transcript = alignment::build_transcript(&[alignment::SpineSection {
        href: "a.html".into(),
        text: "Kaladin ran.".into(),
    }]);
    let recognition = RecognitionSettings::for_language(Some("eng"));
    let aligner = Aligner {
        state: &state,
        job_id: &job_id,
        cli_path: &cli,
        cli_args: &[],
        ffmpeg_path: None,
        recognizer: None,
        temp_dir: root.path(),
        recognition: &recognition,
        heard: Default::default(),
        prefetch: None,
        can_hear_ahead: false,
        workers: Default::default(),
        quick: false,
    };
    let fragments = aligner
        .align_pass(&audio, &transcript, 0.0, 0, 0, "Chapter 55", &[])
        .await
        .unwrap();
    assert_eq!(recognition.model, "tiny.en");
    assert_eq!(fragments.len(), 1);
    assert_eq!(fragments[0].text, "Kaladin ran.");
}

#[test]
fn the_addons_plan_chooses_the_models_and_whisper_backs_a_lone_one() {
    let whisper = RecognitionSettings::for_language(Some("en"));
    let plan = |model: Option<&str>, retry_model: Option<&str>| RecognizerPlan {
        model: model.map(str::to_string),
        retry_model: retry_model.map(str::to_string),
        note: None,
    };

    let ordinary = whisper
        .clone()
        .with_plan(&plan(Some(PARAKEET_FAST), Some(PARAKEET_ACCURATE)));
    assert_eq!(
        (ordinary.model, ordinary.retry_model),
        (PARAKEET_FAST, PARAKEET_ACCURATE)
    );
    assert_eq!(ordinary.describe(), "parakeet-tdt-110m, language en");
    assert_eq!(ordinary.larger().unwrap().model, PARAKEET_ACCURATE);

    let fast = whisper
        .clone()
        .with_plan(&plan(Some(PARAKEET_ACCURATE), Some(PARAKEET_FAST)));
    assert_eq!(fast.swapped().model, PARAKEET_FAST);
    assert!(fast.larger().is_none());

    let small = whisper.clone().with_plan(&plan(Some(PARAKEET_FAST), None));
    assert_eq!((small.model, small.retry_model), (PARAKEET_FAST, "base.en"));
    assert_eq!(small.larger().unwrap().model, "small.en");

    for unusable in [
        plan(None, None),
        plan(Some("a-model-from-a-newer-add-on"), None),
    ] {
        let kept = whisper.clone().with_plan(&unusable);
        assert_eq!((kept.model, kept.retry_model), ("tiny.en", "base.en"));
        assert_eq!(kept.describe(), "whisper tiny.en, language en");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_gpu_setting_reaches_the_addons_plan_and_its_model_has_none_larger() {
    let root = tempfile::tempdir().unwrap();
    // Stands in for the add-on's runtime: it records how it was called and
    // plans the graphics card's model only when asked to use the card.
    let cli = root.path().join("node");
    write_executable(
        &cli,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$0.calls"
case "$*" in
  *--gpu*) printf '{"model":"parakeet-tdt-0.6b-v2-gpu","retryModel":"parakeet-tdt-110m","note":"Downloaded."}' > "$3" ;;
  *) printf '{"model":"parakeet-tdt-110m","retryModel":null}' > "$3" ;;
esac
"#,
    );
    let recognizer = root.path().join("recognize.mjs");
    let runtime = SyncAddonRuntime {
        cli_path: cli.clone(),
        cli_args: Vec::new(),
        ffmpeg_path: None,
        recognizer: Some(recognizer.clone()),
        quick_alignment: false,
    };
    let whisper = RecognitionSettings::for_language(Some("en"));

    let off = recognizer_plan(&runtime, &recognizer, Some("en"), false, root.path())
        .await
        .unwrap();
    assert_eq!(whisper.clone().with_plan(&off).model, PARAKEET_FAST);

    let on = recognizer_plan(&runtime, &recognizer, Some("en"), true, root.path())
        .await
        .unwrap();
    assert_eq!(on.note.as_deref(), Some("Downloaded."));
    let recognition = whisper.with_plan(&on);
    assert_eq!(
        (recognition.model, recognition.retry_model),
        (PARAKEET_ACCURATE_GPU, PARAKEET_FAST)
    );
    assert_eq!(
        recognition.describe(),
        "parakeet-tdt-0.6b-v2-gpu, language en"
    );
    assert!(recognition.larger().is_none());

    let calls = std::fs::read_to_string(cli.with_extension("calls")).unwrap();
    let calls = calls.lines().collect::<Vec<_>>();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(!calls[0].contains(" --gpu"), "{calls:?}");
    assert!(calls[1].contains(" --language=en --gpu"), "{calls:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn parakeet_models_run_in_the_addons_recognizer_and_whisper_models_in_the_aligner() {
    with_served_recognizer(HEARD, async |aligner, root| {
        let audio = root.join("window.wav");
        // The second window of the leading model goes to the recognizer
        // the first started. A model that does not lead waits less long.
        for model in [
            PARAKEET_FAST,
            PARAKEET_FAST,
            PARAKEET_ACCURATE,
            aligner.recognition.retry_model,
        ] {
            let words = aligner.transcribe(&audio, 0, "1", model).await.unwrap();
            assert_eq!(words.len(), 1);
            assert_eq!(words[0].text, "heard");
        }
        let calls = std::fs::read_to_string(root.join("node.calls")).unwrap();
        let calls = calls.lines().collect::<Vec<_>>();
        assert_eq!(calls.len(), 3, "{calls:?}");
        let served = format!("{} serve --model=", root.join("recognize.mjs").display());
        assert_eq!(calls[0], format!("{served}parakeet-tdt-110m"));
        assert_eq!(calls[1], format!("{served}parakeet-tdt-0.6b-v2 --idle=30"));
        assert!(calls[2].starts_with("transcribe "), "{calls:?}");
        assert!(
            calls[2].contains(" --engine=whisper --whisper.model=base.en --language=en"),
            "{calls:?}"
        );
    })
    .await;
}

/// The part of a stand-in for the add-on's runtime that answers
/// `recognize.mjs serve`: for each request it runs `RECOGNIZE` with
/// `$audio` and `$output` set, then replies as the recognizer does.
#[cfg(unix)]
const FAKE_SERVE: &str = r#"if [ "$2" = serve ]; then
  while IFS= read -r line; do
audio=$(printf '%s' "$line" | sed 's/.*"audio":"\([^"]*\)".*/\1/')
output=$(printf '%s' "$line" | sed 's/.*"output":"\([^"]*\)".*/\1/')
RECOGNIZE
printf '\nruntime chatter\n@operalibre-recognizer {"ok":true}\n'
  done
  exit 0
fi
"#;

/// What a served stand-in does with a request to recognize one word.
#[cfg(unix)]
const HEARD: &str =
    r#"printf '[{"type":"word","text":"heard","startTime":0.5,"endTime":0.9}]' > "$output""#;

/// An aligner whose add-on runtime is a stand-in. It lists how it was
/// started in `node.calls`, serves the recognizer with `recognize` as
/// what it does with each request, and started any other way writes one
/// recognized word where the aligner's whisper would.
#[cfg(unix)]
async fn with_served_recognizer<T>(
    recognize: &str,
    run: impl AsyncFnOnce(&Aligner<'_>, &FsPath) -> T,
) -> T {
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let job_id = create_job(&state, "sync-generate").await;
    let cli = root.path().join("node");
    write_executable(
        &cli,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$0.calls\"\n{}output=\"$3\"\n{HEARD}\n",
            FAKE_SERVE.replace("RECOGNIZE", recognize)
        ),
    );
    let recognizer = root.path().join("recognize.mjs");
    let recognition = RecognitionSettings::for_language(Some("en")).with_plan(&RecognizerPlan {
        model: Some(PARAKEET_FAST.into()),
        retry_model: None,
        note: None,
    });
    let aligner = Aligner {
        state: &state,
        job_id: &job_id,
        cli_path: &cli,
        cli_args: &[],
        ffmpeg_path: None,
        recognizer: Some(&recognizer),
        temp_dir: root.path(),
        recognition: &recognition,
        heard: Default::default(),
        prefetch: None,
        can_hear_ahead: false,
        workers: Default::default(),
        quick: false,
    };
    run(&aligner, root.path()).await
}

#[cfg(unix)]
#[tokio::test]
async fn a_recognizer_that_dies_on_a_window_is_a_crash_and_the_next_window_gets_a_new_one() {
    // The first window aborts the process, as the speech runtime can.
    let recognize = format!(
        r#"if [ ! -e "$0.crashed" ]; then : > "$0.crashed"; echo "audio too short" >&2; kill -ABRT $$; fi
{HEARD}"#
    );
    with_served_recognizer(&recognize, async |aligner, root| {
        let audio = root.join("window.wav");
        let error = aligner
            .transcribe(&audio, 0, "1", PARAKEET_FAST)
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(
            sync_report::classify_error(&error),
            sync_report::Cause::RuntimeCrash,
            "{error}"
        );
        assert!(error.contains("audio too short"), "{error}");

        let words = aligner
            .transcribe(&audio, 0, "2", PARAKEET_FAST)
            .await
            .unwrap();
        assert_eq!(words[0].text, "heard");
        let starts = std::fs::read_to_string(root.join("node.calls")).unwrap();
        assert_eq!(starts.lines().count(), 2, "{starts}");
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_window_that_meets_a_recognizer_leaving_idle_goes_to_a_new_one() {
    // The first recognizer takes the request and leaves cleanly without
    // answering, as one whose idle time ran out just then would.
    let recognize = format!(
        r#"if [ ! -e "$0.left" ]; then : > "$0.left"; exit 0; fi
{HEARD}"#
    );
    with_served_recognizer(&recognize, async |aligner, root| {
        let words = aligner
            .transcribe(&root.join("window.wav"), 0, "1", PARAKEET_FAST)
            .await
            .unwrap();
        assert_eq!(words[0].text, "heard");
        let starts = std::fs::read_to_string(root.join("node.calls")).unwrap();
        assert_eq!(starts.lines().count(), 2, "{starts}");
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_window_the_recognizer_cannot_read_fails_without_stopping_it() {
    let recognize = format!(
        r#"case "$audio" in *missing.wav) printf '\n@operalibre-recognizer {{"ok":false,"error":"Could not read missing.wav"}}\n'; continue;; esac
{HEARD}"#
    );
    with_served_recognizer(&recognize, async |aligner, root| {
        let error = aligner
            .transcribe(&root.join("missing.wav"), 0, "1", PARAKEET_FAST)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Could not read missing.wav"), "{error}");
        aligner
            .transcribe(&root.join("window.wav"), 0, "2", PARAKEET_FAST)
            .await
            .unwrap();
        let starts = std::fs::read_to_string(root.join("node.calls")).unwrap();
        assert_eq!(starts.lines().count(), 1, "{starts}");
    })
    .await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_cancelled_sync_stops_its_recognizer() {
    // The recognizer notes its process and then never answers.
    let pid = with_served_recognizer(
        r#"echo $$ > "$0.pid"; exec sleep 600"#,
        async |aligner, root| {
            let audio = root.join("window.wav");
            tokio::time::timeout(
                Duration::from_secs(30),
                async {
                    tokio::select! {
                        _ = aligner.transcribe(&audio, 0, "1", PARAKEET_FAST) => unreachable!("the recognizer never answers"),
                        pid = async {
                            loop {
                                if let Ok(pid) = fs::read_to_string(root.join("node.pid")).await
                                    && !pid.trim().is_empty()
                                {
                                    break pid.trim().to_string();
                                }
                                tokio::task::yield_now().await;
                            }
                        } => pid,
                    }
                },
            )
            .await
            .expect("the recognizer starts")
        },
    )
    .await;
    // A stopped process is gone from /proc, or is a zombie until reaped.
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match fs::read_to_string(format!("/proc/{pid}/stat")).await {
                Ok(stat) if !stat.contains(") Z ") => tokio::task::yield_now().await,
                _ => break,
            }
        }
    })
    .await
    .expect("the recognizer is stopped with the sync");
}

fn chapter(title: &str, start_seconds: f64, end_seconds: Option<f64>) -> SyncChapterInput {
    SyncChapterInput {
        title: title.to_string(),
        start_seconds,
        end_seconds,
    }
}

fn text_sections(count: usize) -> Vec<alignment::SpineSection> {
    (0..count)
        .map(|index| alignment::SpineSection {
            href: format!("{index}.xhtml"),
            text: "Chapter text.".into(),
        })
        .collect()
}

#[test]
fn chapter_alignment_uses_embedded_audio_ranges() {
    let track = SyncTrackInput {
        path: PathBuf::from("book.m4b"),
        title: "Book".into(),
        duration_seconds: Some(95.0),
        chapters: vec![
            chapter("Opening Credits", 0.0, Some(5.0)),
            chapter("Chapter 1", 5.0, Some(45.0)),
            chapter("Chapter 2", 45.0, None),
        ],
    };
    let toc = vec![
        alignment::TocEntry {
            title: "Chapter 1".into(),
            spine_index: 1,
        },
        alignment::TocEntry {
            title: "Chapter 2".into(),
            spine_index: 2,
        },
    ];

    let scopes = chapter_alignment_scopes(&track, &toc, &text_sections(3), true).unwrap();

    assert_eq!(scopes.len(), 2);
    assert_eq!(scopes[0].section_range, 1..2);
    assert_eq!(scopes[0].audio_range, Some((5.0, 45.0)));
    assert_eq!(scopes[0].time_offset_seconds, 5.0);
    assert_eq!(scopes[1].section_range, 2..3);
    assert_eq!(scopes[1].audio_range, Some((45.0, 95.0)));
    assert_eq!(scopes[1].time_offset_seconds, 45.0);
}

#[test]
fn split_chapter_scope_includes_every_audio_part() {
    let track = SyncTrackInput {
        path: PathBuf::from("book.m4b"),
        title: "Book".into(),
        duration_seconds: Some(120.0),
        chapters: vec![
            chapter("Chapter 1A", 0.0, Some(30.0)),
            chapter("Chapter 1B", 30.0, Some(70.0)),
            chapter("Chapter 2", 70.0, Some(120.0)),
        ],
    };
    let toc = ["Chapter 1", "Chapter 2"]
        .iter()
        .enumerate()
        .map(|(spine_index, title)| alignment::TocEntry {
            title: title.to_string(),
            spine_index,
        })
        .collect::<Vec<_>>();
    let scopes = chapter_alignment_scopes(&track, &toc, &text_sections(2), true).unwrap();
    assert_eq!(scopes.len(), 2);
    assert_eq!(scopes[0].audio_range, Some((0.0, 70.0)));
    assert_eq!(scopes[1].audio_range, Some((70.0, 120.0)));
}

#[test]
fn chapter_alignment_requires_ffmpeg() {
    let track = SyncTrackInput {
        path: PathBuf::from("book.m4b"),
        title: "Book".into(),
        duration_seconds: Some(60.0),
        chapters: vec![
            chapter("Chapter 1", 0.0, Some(30.0)),
            chapter("Chapter 2", 30.0, Some(60.0)),
        ],
    };
    let toc = vec![
        alignment::TocEntry {
            title: "Chapter 1".into(),
            spine_index: 0,
        },
        alignment::TocEntry {
            title: "Chapter 2".into(),
            spine_index: 1,
        },
    ];

    assert!(chapter_alignment_scopes(&track, &toc, &text_sections(2), false).is_err());
}

#[test]
fn chapter_alignment_rejects_invalid_audio_ranges() {
    let track = SyncTrackInput {
        path: PathBuf::from("book.m4b"),
        title: "Book".into(),
        duration_seconds: Some(60.0),
        chapters: vec![
            chapter("Chapter 1", 0.0, Some(30.0)),
            chapter("Chapter 2", 30.0, Some(30.0)),
        ],
    };
    let toc = vec![
        alignment::TocEntry {
            title: "Chapter 1".into(),
            spine_index: 0,
        },
        alignment::TocEntry {
            title: "Chapter 2".into(),
            spine_index: 1,
        },
    ];

    assert!(chapter_alignment_scopes(&track, &toc, &text_sections(2), true).is_err());
}

#[test]
fn progress_weights_are_equal_when_any_track_duration_is_unknown() {
    let tracks = vec![
        SyncTrackInput {
            path: PathBuf::from("one.mp3"),
            title: "One".into(),
            duration_seconds: Some(3_600.0),
            chapters: Vec::new(),
        },
        SyncTrackInput {
            path: PathBuf::from("two.mp3"),
            title: "Two".into(),
            duration_seconds: None,
            chapters: Vec::new(),
        },
    ];
    let scopes = (0..2)
        .map(|track_index| SyncAlignmentScope {
            track_index,
            section_range: track_index..track_index + 1,
            audio_range: None,
            time_offset_seconds: 0.0,
            label: tracks[track_index].title.clone(),
        })
        .collect::<Vec<_>>();

    assert_eq!(scope_progress_weights(&scopes, &tracks), vec![1.0, 1.0]);
}

#[test]
fn omitted_audio_is_uncertain_but_matched_picture_intervals_are_preserved() {
    let track = SyncTrackInput {
        path: "book.m4b".into(),
        title: "Book".into(),
        duration_seconds: Some(100.0),
        chapters: Vec::new(),
    };
    let mut scopes = [(10.0, 30.0), (30.0, 40.0), (60.0, 80.0)]
        .into_iter()
        .enumerate()
        .map(|(i, range)| SyncAlignmentScope {
            track_index: 0,
            section_range: i..i + 1,
            audio_range: Some(range),
            time_offset_seconds: range.0,
            label: "Chapter or picture".into(),
        })
        .collect::<Vec<_>>();
    let gaps = unscoped_audio_gaps(&track, &scopes);
    assert_eq!(
        gaps.iter()
            .map(|g| (g.start_seconds, g.end_seconds))
            .collect::<Vec<_>>(),
        vec![(0.0, 10.0), (40.0, 60.0), (80.0, 100.0)]
    );
    scopes[0].audio_range = None;
    assert!(unscoped_audio_gaps(&track, &scopes).is_empty());
}

#[test]
#[ignore = "manual real-book probe"]
fn manual_real_book_scope_probe() {
    let epub_path = PathBuf::from(std::env::var_os("OPERALIBRE_PROBE_EPUB").unwrap());
    let epub = alignment::parse_epub_file(&epub_path).unwrap();
    let track = if let Some(chapters_path) = std::env::var_os("OPERALIBRE_PROBE_CHAPTERS_JSON") {
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(chapters_path).unwrap()).unwrap();
        let chapters = value["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| SyncChapterInput {
                title: entry["tags"]["title"].as_str().unwrap().to_string(),
                start_seconds: entry["start_time"].as_str().unwrap().parse().unwrap(),
                end_seconds: Some(entry["end_time"].as_str().unwrap().parse().unwrap()),
            })
            .collect::<Vec<_>>();
        SyncTrackInput {
            path: PathBuf::from("probe.m4a"),
            title: "Book".into(),
            duration_seconds: chapters.last().and_then(|chapter| chapter.end_seconds),
            chapters,
        }
    } else {
        let audio_path = PathBuf::from(std::env::var_os("OPERALIBRE_PROBE_AUDIO").unwrap());
        let metadata = read_track_metadata(&audio_path);
        SyncTrackInput {
            path: audio_path,
            title: metadata.title.unwrap_or_else(|| "Book".to_string()),
            duration_seconds: metadata.duration_seconds,
            chapters: metadata
                .chapters
                .into_iter()
                .map(|chapter| SyncChapterInput {
                    title: chapter.title,
                    start_seconds: chapter.start_seconds,
                    end_seconds: chapter.end_seconds,
                })
                .collect(),
        }
    };

    if let Some(path) = std::env::var_os("OPERALIBRE_PROBE_INPUT") {
        let input = serde_json::json!({
            "toc": epub.toc.iter().map(|e| serde_json::json!({"title": e.title, "spine": e.spine_index})).collect::<Vec<_>>(),
            "sections": epub.sections.iter().map(|s| serde_json::json!({"href": s.href, "text": s.text})).collect::<Vec<_>>(),
            "chapters": track.chapters.iter().map(|c| serde_json::json!({"title": c.title, "start": c.start_seconds, "end": c.end_seconds})).collect::<Vec<_>>(),
        });
        std::fs::write(path, serde_json::to_vec(&input).unwrap()).unwrap();
    }
    let result = chapter_alignment_scopes(&track, &epub.toc, &epub.sections, true);
    if result.is_err() {
        let mut ordered_toc = epub.toc.iter().collect::<Vec<_>>();
        ordered_toc.sort_by_key(|entry| entry.spine_index);
        let targets = track
            .chapters
            .iter()
            .map(|chapter| alignment::parse_label(&chapter.title))
            .collect::<Vec<_>>();
        let items = ordered_toc
            .iter()
            .map(|entry| alignment::parse_label(&entry.title))
            .collect::<Vec<_>>();
        let matched = alignment::match_in_order(&targets, &items);
        for (index, toc_index) in matched.iter().enumerate() {
            if toc_index.is_none() {
                println!("unmatched audio {index}: {}", track.chapters[index].title);
            }
        }
    }
    println!(
        "audio_chapters={} epub_toc={} epub_sections={} result={}",
        track.chapters.len(),
        epub.toc.len(),
        epub.sections.len(),
        match &result {
            Ok(scopes) => format!("{} scopes", scopes.len()),
            Err(error) => error.clone(),
        }
    );
    if let Ok(scopes) = result {
        if let Some(output_path) = std::env::var_os("OPERALIBRE_PROBE_MANIFEST") {
            let manifest = scopes
                .iter()
                .enumerate()
                .map(|(index, scope)| {
                    let transcript = scope_transcript(&epub, scope);
                    serde_json::json!({
                        "index": index,
                        "label": scope.label,
                        "audioRange": scope.audio_range,
                        "sectionRange": [scope.section_range.start, scope.section_range.end],
                        "text": transcript.text,
                        "mappedText": alignment::build_transcript(&epub.sections[scope.section_range.clone()]).text,
                        "hrefs": epub.sections[scope.section_range.clone()]
                            .iter().map(|section| &section.href).collect::<Vec<_>>(),
                    })
                })
                .collect::<Vec<_>>();
            std::fs::write(output_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        }
        for (index, scope) in scopes
            .iter()
            .enumerate()
            .filter(|(index, _)| *index < 5 || (98..=103).contains(index))
        {
            println!(
                "{index} {} {:?} {:?}",
                scope.label, scope.audio_range, scope.section_range
            );
        }
        if let Some(output_path) = std::env::var_os("OPERALIBRE_PROBE_TRANSCRIPT") {
            let selected = std::env::var("OPERALIBRE_PROBE_SCOPE")
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(2);
            let scope = &scopes[selected];
            let transcript = scope_transcript(&epub, scope);
            std::fs::write(output_path, transcript.text).unwrap();
            println!(
                "selected_scope={selected} label={} audio={:?} sections={:?}",
                scope.label, scope.audio_range, scope.section_range
            );
        }
    } else {
        panic!("Could not establish chapter scopes for the supplied book");
    }
}

/// Opt-in real audio exercise of the production aligner. Writes only to
/// the supplied test directory; existing per-scope results allow resume.
#[cfg(unix)]
#[tokio::test]
#[ignore = "manual real-book alignment probe"]
async fn manual_real_book_alignment_probe() {
    let epub_path = PathBuf::from(std::env::var_os("OPERALIBRE_PROBE_EPUB").unwrap());
    let audio_path = PathBuf::from(std::env::var_os("OPERALIBRE_PROBE_AUDIO").unwrap());
    let cli = PathBuf::from(std::env::var_os("OPERALIBRE_PROBE_CLI").unwrap());
    let output = PathBuf::from(std::env::var_os("OPERALIBRE_PROBE_OUTPUT").unwrap());
    let ffmpeg = PathBuf::from(
        std::env::var_os("OPERALIBRE_PROBE_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
    );
    let selected = std::env::var("OPERALIBRE_PROBE_SCOPES").ok().map(|value| {
        value
            .split(',')
            .map(|index| index.parse::<usize>().unwrap())
            .collect::<Vec<_>>()
    });
    let epub = alignment::parse_epub_file(&epub_path).unwrap();
    let metadata = read_track_metadata(&audio_path);
    let mut track = SyncTrackInput {
        path: audio_path,
        title: metadata.title.unwrap_or_else(|| "Book".into()),
        duration_seconds: metadata.duration_seconds,
        chapters: metadata
            .chapters
            .into_iter()
            .map(|chapter| SyncChapterInput {
                title: chapter.title,
                start_seconds: chapter.start_seconds,
                end_seconds: chapter.end_seconds,
            })
            .collect(),
    };
    // Portable private fixtures retain original chapter metadata while
    // storing only the preselected audio windows. Production is unchanged.
    if let Some(path) = std::env::var_os("OPERALIBRE_PROBE_CLIP_METADATA") {
        let input: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        track.duration_seconds = input["audioDurationSeconds"].as_f64();
        track.chapters = input["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chapter| SyncChapterInput {
                title: chapter["title"].as_str().unwrap().to_string(),
                start_seconds: chapter["start"].as_f64().unwrap(),
                end_seconds: chapter["end"].as_f64(),
            })
            .collect();
    }
    #[derive(serde::Deserialize)]
    struct ProbeClip {
        path: PathBuf,
        start: f64,
        end: f64,
    }
    let clips: std::collections::HashMap<usize, ProbeClip> =
        std::env::var("OPERALIBRE_PROBE_CLIPS")
            .map(|value| serde_json::from_str(&value).unwrap())
            .unwrap_or_default();
    let scopes = chapter_alignment_scopes(&track, &epub.toc, &epub.sections, true).unwrap();
    let samples: std::collections::HashMap<usize, (f64, f64)> =
        std::env::var("OPERALIBRE_PROBE_SAMPLE_RANGES")
            .map(|value| serde_json::from_str(&value).unwrap())
            .unwrap_or_default();
    if let Some(selected) = &selected {
        assert!(!selected.is_empty(), "No scopes selected");
        assert!(
            selected.iter().all(|index| *index < scopes.len()),
            "Unknown scope selected"
        );
    }
    std::fs::create_dir_all(&output).unwrap();
    let root = tempfile::tempdir().unwrap();
    let (state, _) = crate::unit_tests::fake_libation_state(root.path());
    let job_id = create_job(&state, "sync-probe").await;
    let recognition = RecognitionSettings::for_language(epub.language.as_deref());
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
    for (index, scope) in scopes.iter().enumerate() {
        if selected
            .as_ref()
            .is_some_and(|indices| !indices.contains(&index))
        {
            continue;
        }
        let path = output.join(format!("scope-{index}.json"));
        if path.exists() {
            continue;
        }
        let mut scope = scope.clone();
        if let Some(&(start, end)) = samples.get(&index) {
            let (a, b) = scope.audio_range.unwrap();
            assert!(start.is_finite() && end.is_finite() && a <= start && start < end && end <= b);
            scope.audio_range = Some((start, end));
            scope.time_offset_seconds = start;
        }
        let clip_track;
        let track = if let Some(clip) = clips.get(&index) {
            assert_eq!(scope.audio_range, Some((clip.start, clip.end)));
            scope.audio_range = Some((0.0, clip.end - clip.start));
            scope.time_offset_seconds = clip.start;
            clip_track = SyncTrackInput {
                path: clip.path.clone(),
                title: track.title.clone(),
                duration_seconds: Some(clip.end - clip.start),
                chapters: Vec::new(),
            };
            &clip_track
        } else {
            &track
        };
        let scope = &scope;
        let transcript = scope_transcript(&epub, scope);
        let progress = ScopeProgress {
            base: 0.0,
            span: 1.0,
            step: scope.label.clone(),
            completed: index,
            total: scopes.len(),
        };
        let result = if transcript.text.trim().is_empty() {
            ScopeAlignment::default()
        } else {
            aligner
                .align_scope(scope, track, &transcript, index, &progress)
                .await
                .unwrap()
        };
        let map = alignment::SyncMap {
            version: alignment::SYNC_MAP_VERSION,
            mapping_revision: alignment::MAPPING_REVISION,
            generator: Some("echogarden".into()),
            generated_at: None,
            precision: Some(alignment::PRECISION_SENTENCE.into()),
            fragments: result.fragments,
            recovery_gaps: result.recovery_gaps,
        };
        std::fs::write(&path, serde_json::to_vec(&map).unwrap()).unwrap();
        println!(
            "scope={index} label={} audio={:?} fragments={}",
            scope.label,
            scope.audio_range,
            map.fragments.len()
        );
    }
    println!("{}", state.jobs.read().await.get(&job_id).unwrap().output);
}

#[test]
fn source_fingerprint_covers_every_sync_production_module() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/sync");
    let mut production_files = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("rs"))
                .then_some(path)
        })
        .collect::<Vec<_>>();
    production_files.sort();
    assert_eq!(
        SOURCE_FINGERPRINT_PARTS.len(),
        production_files.len(),
        "every production file under src/sync/ must be included in SOURCE_FINGERPRINT_PARTS: {production_files:?}"
    );
    for path in &production_files {
        let source = std::fs::read_to_string(path).unwrap();
        assert!(
            SOURCE_FINGERPRINT_PARTS.contains(&source.as_str()),
            "missing {} from sync::SOURCE_FINGERPRINT_PARTS",
            path.display()
        );
    }
}

/// Drives the windowed aligner with shell-script stand-ins for ffmpeg
/// and echogarden. The fake ffmpeg records the requested time range in
/// the "audio" file; the fake recognizer replies with the scripted
/// narration words inside that range; the fake aligner spaces the
/// transcript's sentences evenly across it. Sentences are narrated at a
/// constant pace, so even spacing is exact only when the window walk
/// hands the aligner precisely the text that was spoken.
#[cfg(unix)]
mod windowed;

/// Whole-book runs that survive a failing chapter, and re-runs of chosen
/// chapters spliced into the served map. Each chapter is one hour-long
/// track holding a single sentence.
#[cfg(unix)]
mod chapters;

/// Diagnosis and automatic fixes that depend on what recognition heard.
/// Each chapter is a track whose narration is scripted in `TRACK.words`;
/// the fake ffmpeg passes the requested range along, and the fake
/// recognizer answers from the script, sparse and garbled for tracks in
/// `$0.noisy` unless the model is listed in `$0.clear-models`, and as
/// stock words when told a language other than English.
#[cfg(unix)]
mod recognition;

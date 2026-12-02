//! Rules that past fixes established, checked over generated inputs instead
//! of the one case that first broke them.

use super::*;
use proptest::prelude::*;
// Named so it wins over the router's `any` from the crate-wide imports.
use proptest::prelude::any;
use proptest::test_runner::{Config, RngSeed};

/// A fixed seed keeps CI repeatable, and nothing is written beside the
/// sources when a case fails.
pub(crate) fn property_config() -> Config {
    Config {
        cases: 256,
        failure_persistence: None,
        rng_seed: RngSeed::Fixed(0x0b00c5),
        ..Config::default()
    }
}

const NOW_MILLIS: u64 = 1_800_000_000_000;

fn quarter_seconds(max_seconds: u32) -> impl Strategy<Value = f64> {
    (0..=max_seconds * 4).prop_map(|quarters| f64::from(quarters) / 4.0)
}

/// Positions weighted toward the first minute, where the reset rules live.
fn track_position() -> impl Strategy<Value = f64> {
    prop_oneof![2 => quarter_seconds(59), 5 => quarter_seconds(8000)]
}

fn timed_durations() -> impl Strategy<Value = Vec<Option<f64>>> {
    prop::collection::vec((60u32..7200).prop_map(|s| Some(f64::from(s))), 1..5)
}

/// Tracks as a scan can leave them: timed, untimed, or measured as zero.
fn scanned_durations() -> impl Strategy<Value = Vec<Option<f64>>> {
    prop::collection::vec(
        prop_oneof![
            1 => Just(None),
            1 => Just(Some(0.0)),
            6 => (60u32..7200).prop_map(|s| Some(f64::from(s))),
        ],
        1..5,
    )
}

fn any_durations() -> impl Strategy<Value = Vec<Option<f64>>> {
    prop_oneof![timed_durations(), scanned_durations()]
}

fn known_total(durations: &[Option<f64>]) -> f64 {
    durations.iter().flatten().sum()
}

fn book_of(durations: &[Option<f64>], declared: Option<f64>) -> Book {
    book_with_tracks(
        declared,
        durations
            .iter()
            .enumerate()
            .map(|(index, duration)| track_with_duration(&format!("t{index}"), index, *duration))
            .collect(),
    )
}

/// The track and offset a whole-book position falls on in a fully timed book.
fn locate(durations: &[Option<f64>], book_position: f64) -> (usize, f64) {
    let mut start = 0.0;
    for (index, duration) in durations.iter().enumerate() {
        let duration = duration.expect("a timed book");
        if book_position < start + duration || index + 1 == durations.len() {
            return (index, book_position - start);
        }
        start += duration;
    }
    unreachable!("a book has at least one track")
}

/// How a stored row carries its whole-book position: current rows hold it,
/// rows migrated from the JSON store hold only the track offset.
#[derive(Debug, Clone, Copy)]
enum StoredShape {
    Current,
    Legacy,
}

fn stored_shape() -> impl Strategy<Value = StoredShape> {
    prop_oneof![2 => Just(StoredShape::Current), 1 => Just(StoredShape::Legacy)]
}

/// Stored revisions, as epoch milliseconds or the older epoch seconds, on
/// either side of the server clock.
fn stored_revision() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (-10_000_000i64..10_000).prop_map(|offset| (NOW_MILLIS as i64 + offset).to_string()),
        2 => (-5_000i64..20_000).prop_map(|offset| (NOW_MILLIS as i64 + offset).to_string()),
        1 => (-10_000i64..10).prop_map(|offset| ((NOW_MILLIS / 1000) as i64 + offset).to_string()),
    ]
}

fn stored_progress(
    book: &Book,
    track: usize,
    position: f64,
    shape: StoredShape,
    updated_at: String,
    finished_override: Option<bool>,
) -> Progress {
    let track = &book.tracks[track];
    let position_seconds = clamped_track_position(position, track.duration_seconds);
    Progress {
        recording: None,
        book_id: book.id.clone(),
        track_id: track.id.clone(),
        position_seconds,
        book_position_seconds: match shape {
            StoredShape::Current => book_position_seconds(book, track, position_seconds),
            StoredShape::Legacy => 0.0,
        },
        duration_seconds: track.duration_seconds,
        updated_at,
        finished_override,
    }
}

fn update_for(book: &Book, track: usize, position_seconds: f64) -> ProgressUpdate {
    ProgressUpdate {
        track_id: book.tracks[track].id.clone(),
        position_seconds,
        book_position_seconds: None,
        duration_seconds: None,
        updated_at_ms: None,
        intentional_regression: false,
        intentional_seek: false,
        tz_offset_minutes: None,
        speed: None,
        client: None,
    }
}

fn revision_millis(progress: &Progress) -> u64 {
    progress_timestamp_millis(&progress.updated_at)
}

fn derived_position(book: &Book, progress: &Progress) -> f64 {
    enrich_progress(book, progress).book_position_seconds
}

#[derive(Debug, Clone)]
struct WriteCase {
    book: Book,
    track: usize,
    previous: Progress,
    update: ProgressUpdate,
    now: u64,
}

impl WriteCase {
    fn decide(&self) -> ProgressDecision {
        decide_progress_write(
            &self.book,
            &self.book.tracks[self.track],
            Some(&self.previous),
            &self.update,
            self.now,
        )
    }
}

/// Any write over any stored row: either track, either direction, with or
/// without the listener's flags, from a client that may or may not report a
/// whole-book position.
fn write_case() -> impl Strategy<Value = WriteCase> {
    (any_durations(), any::<bool>())
        .prop_flat_map(|(durations, declared)| {
            let tracks = durations.len();
            (
                Just(durations),
                Just(declared),
                (0..tracks, track_position(), stored_shape()),
                (stored_revision(), prop::option::of(any::<bool>())),
                (0..tracks, track_position()),
                prop::option::of(quarter_seconds(30_000)),
                any::<(bool, bool)>(),
                0u64..10_000,
            )
        })
        .prop_map(
            |(durations, declared, stored, stamp, incoming, reported, flags, clock)| {
                let book = book_of(&durations, declared.then(|| known_total(&durations)));
                let previous =
                    stored_progress(&book, stored.0, stored.1, stored.2, stamp.0, stamp.1);
                let mut update = update_for(&book, incoming.0, incoming.1);
                update.book_position_seconds = reported;
                (update.intentional_seek, update.intentional_regression) = flags;
                WriteCase {
                    book,
                    track: incoming.0,
                    previous,
                    update,
                    now: NOW_MILLIS + clock,
                }
            },
        )
}

/// A stored position and a write at or after it, in a fully timed book.
#[derive(Debug, Clone)]
struct ForwardCase {
    book: Book,
    track: usize,
    previous: Progress,
    update: ProgressUpdate,
}

fn forward_case() -> impl Strategy<Value = ForwardCase> {
    (
        timed_durations(),
        0u32..=1000,
        0u32..=1000,
        stored_revision(),
    )
        .prop_map(|(durations, first, second, updated_at)| {
            let book = book_of(&durations, Some(known_total(&durations)));
            // Short of the end, so neither position is clamped to a boundary.
            let span = known_total(&durations) - 1.0;
            let (earlier, later) = (first.min(second), first.max(second));
            let stored = locate(&durations, span * f64::from(earlier) / 1000.0);
            let incoming = locate(&durations, span * f64::from(later) / 1000.0);
            let previous = stored_progress(
                &book,
                stored.0,
                stored.1,
                StoredShape::Current,
                updated_at,
                None,
            );
            let update = update_for(&book, incoming.0, incoming.1);
            ForwardCase {
                book,
                track: incoming.0,
                previous,
                update,
            }
        })
}

fn recording_id() -> impl Strategy<Value = String> {
    "[0-9a-f]{32}"
}

fn legacy_recording(id: String, sequence: u64) -> Box<ProgressRecording> {
    Box::new(ProgressRecording {
        id,
        sequence,
        edit_id: None,
        parent_edit_id: None,
        branch_id: None,
        prior_branches: Default::default(),
        deliberate: false,
        fork_base: None,
    })
}

/// A device clock as far off the server's as it likes, including days behind
/// the stored revision.
fn device_clock() -> impl Strategy<Value = Option<u64>> {
    prop::option::of(NOW_MILLIS - 400_000_000..NOW_MILLIS + 400_000_000)
}

proptest! {
    #![proptest_config(property_config())]

    // 09478cef (playback recovery hardening), d2bb4979: every stored write
    // gets a revision after the one it replaces, whatever the clocks say.
    #[test]
    fn a_stored_write_always_carries_a_later_revision(case in write_case()) {
        if let ProgressDecision::Store { saved, .. } = case.decide() {
            prop_assert!(revision_millis(&saved) > revision_millis(&case.previous));
            prop_assert!(revision_millis(&saved) >= case.now);
        }
    }

    // d2bb4979, 853fe86f (stale checkpoint rollback): a write nobody asked to
    // move backwards never takes the book back, including over a migrated
    // row that holds only a track offset.
    #[test]
    fn an_automatic_write_never_moves_the_book_backwards(mut case in write_case()) {
        case.update.intentional_seek = false;
        case.update.intentional_regression = false;
        if let ProgressDecision::Store { saved, .. } = case.decide() {
            let stored = derived_position(&case.book, &case.previous);
            prop_assert!(
                saved.book_position_seconds + PROGRESS_AUTOMATIC_REGRESSION_SLACK_SECONDS >= stored,
                "{} replaced {stored}",
                saved.book_position_seconds
            );
        }
    }

    // Fails today, so it is ignored: each automatic write may sit up to the
    // regression slack behind the stored position, and the next write is
    // measured against the position that one left. A run of them walks the
    // book back as far as it likes without a seek or a restart.
    #[test]
    #[ignore = "automatic writes can walk the position back one slack at a time"]
    fn a_run_of_automatic_writes_never_drifts_back_past_the_slack(
        start in 600u32..3000,
        steps in prop::collection::vec(0u32..=8, 1..400),
    ) {
        let durations = [Some(3600.0)];
        let book = book_of(&durations, Some(3600.0));
        let start = f64::from(start);
        let mut stored = stored_progress(
            &book, 0, start, StoredShape::Current, NOW_MILLIS.to_string(), None,
        );
        for (index, quarters) in steps.iter().enumerate() {
            let position = stored.book_position_seconds - f64::from(*quarters) / 4.0;
            let update = update_for(&book, 0, position.max(0.0));
            let now = NOW_MILLIS + 1000 * (index as u64 + 1);
            if let ProgressDecision::Store { saved, .. } =
                decide_progress_write(&book, &book.tracks[0], Some(&stored), &update, now)
            {
                stored = saved;
            }
        }
        prop_assert!(
            stored.book_position_seconds + PROGRESS_AUTOMATIC_REGRESSION_SLACK_SECONDS >= start,
            "{} writes took {start} back to {}",
            steps.len(),
            stored.book_position_seconds
        );
    }

    // 2875d26e, d2bb4979: a seek alone never swaps real progress for the
    // first minute of the book; only an explicit restart does.
    #[test]
    fn only_an_explicit_restart_resets_a_book(mut case in write_case()) {
        case.update.intentional_regression = false;
        if let ProgressDecision::Store { saved, .. } = case.decide() {
            let stored = derived_position(&case.book, &case.previous);
            prop_assert!(
                saved.book_position_seconds >= PROGRESS_NEAR_ZERO_SECONDS
                    || stored - saved.book_position_seconds <= PROGRESS_BACKUP_REGRESSION_SECONDS,
                "{} replaced {stored}",
                saved.book_position_seconds
            );
        }
    }

    // d2bb4979: a stored write that drops the book far back asks for the
    // previous position to be kept, measured the way reads derive it.
    #[test]
    fn a_far_drop_keeps_a_copy_of_the_previous_position(case in write_case()) {
        if let ProgressDecision::Store { saved, backup_previous } = case.decide() {
            let drop = derived_position(&case.book, &case.previous) - saved.book_position_seconds;
            prop_assert_eq!(backup_previous, drop > PROGRESS_BACKUP_REGRESSION_SECONDS);
        }
    }

    // dee955eb, 853fe86f: ahead of fully timed tracks the server derives the
    // whole-book position itself, so a client's report cannot move it.
    #[test]
    fn a_reported_position_cannot_override_timed_tracks(
        durations in timed_durations(),
        track in any::<prop::sample::Index>(),
        position in quarter_seconds(8000),
        reported in prop::option::of(quarter_seconds(100_000)),
    ) {
        let book = book_of(&durations, None);
        let track = &book.tracks[track.index(durations.len())];
        let derived = book_position_seconds(&book, track, position);
        prop_assert_eq!(validated_book_position_seconds(&book, track, position, reported), derived);
    }

    // 2875d26e, d2bb4979: changing only the finished mark leaves the
    // position and its revision alone and keeps no copy, so the device's
    // next checkpoint still builds on the revision it knows.
    #[test]
    fn a_status_only_completion_changes_nothing_but_the_mark(
        case in write_case(),
        finished in any::<bool>(),
    ) {
        let update = CompletionUpdate {
            finished,
            track_id: None,
            position_seconds: None,
            book_position_seconds: None,
            duration_seconds: None,
            tz_offset_minutes: None,
        };
        let decision = decide_completion_write(
            &case.book,
            &case.book.tracks[0],
            Some(&case.previous),
            &update,
            None,
            case.now,
        );
        let ProgressDecision::Store { saved, backup_previous } = decision else {
            return Err(TestCaseError::fail("a completion change is always stored"));
        };
        prop_assert_eq!(saved.finished_override, Some(finished));
        prop_assert_eq!(&saved.track_id, &case.previous.track_id);
        prop_assert_eq!(saved.position_seconds, case.previous.position_seconds);
        prop_assert_eq!(saved.book_position_seconds, case.previous.book_position_seconds);
        prop_assert_eq!(&saved.updated_at, &case.previous.updated_at);
        prop_assert!(!backup_previous);
    }

    // d2bb4979, 2875d26e: a completion that moves the book far back keeps a
    // copy of the previous position, for migrated rows too, and is a new
    // revision.
    #[test]
    fn a_completion_that_moves_far_back_keeps_a_copy(
        case in write_case(),
        finished in any::<bool>(),
    ) {
        let track = &case.book.tracks[case.track];
        let position = clamped_track_position(case.update.position_seconds, track.duration_seconds);
        let update = CompletionUpdate {
            finished,
            track_id: Some(track.id.clone()),
            position_seconds: Some(position),
            book_position_seconds: case.update.book_position_seconds,
            duration_seconds: None,
            tz_offset_minutes: None,
        };
        let decision = decide_completion_write(
            &case.book,
            &case.book.tracks[0],
            Some(&case.previous),
            &update,
            Some((track, position)),
            case.now,
        );
        let ProgressDecision::Store { saved, backup_previous } = decision else {
            return Err(TestCaseError::fail("a completion change is always stored"));
        };
        let drop = derived_position(&case.book, &case.previous) - derived_position(&case.book, &saved);
        prop_assert_eq!(backup_previous, drop > PROGRESS_BACKUP_REGRESSION_SECONDS);
        prop_assert!(revision_millis(&saved) > revision_millis(&case.previous));
    }

    // 0af3ac8c: a checkpoint the server already holds, or one older than it
    // in the same recording, is refused however it is flagged or based.
    #[test]
    fn a_replayed_recording_is_never_stored_twice(
        case in write_case(),
        id in recording_id(),
        stored_sequence in 1u64..1000,
        replay_back in prop_oneof![Just(0u64), 0u64..1000],
        base in prop::option::of(stored_revision()),
        sent_at_ms in device_clock(),
    ) {
        let mut previous = case.previous.clone();
        previous.recording = Some(legacy_recording(id.clone(), stored_sequence));
        let checkpoint = ProgressCheckpoint {
            update: case.update.clone(),
            sent_at_ms,
            base_updated_at: base,
            recording: Some(legacy_recording(id, stored_sequence.saturating_sub(replay_back).max(1))),
        };
        let decision = decide_progress_checkpoint(
            &case.book,
            &case.book.tracks[case.track],
            Some(&previous),
            &checkpoint,
            case.now,
        );
        prop_assert!(matches!(decision, ProgressDecision::Keep));
    }

    // 0af3ac8c: after a save whose confirmation was lost, the device's next
    // checkpoint in the same recording is stored even though it still names
    // the revision before that save and was recorded on the device's clock.
    #[test]
    fn the_next_checkpoint_of_a_recording_survives_a_lost_confirmation(
        case in forward_case(),
        id in recording_id(),
        stored_sequence in 1u64..1000,
        ahead in 1u64..1000,
        base in prop::option::of(stored_revision()),
        updated_at_ms in device_clock(),
        sent_at_ms in device_clock(),
    ) {
        let mut previous = case.previous.clone();
        previous.recording = Some(legacy_recording(id.clone(), stored_sequence));
        let recording = legacy_recording(id, stored_sequence + ahead);
        let mut update = case.update.clone();
        update.updated_at_ms = updated_at_ms;
        let checkpoint = ProgressCheckpoint {
            update,
            sent_at_ms,
            base_updated_at: base,
            recording: Some(recording.clone()),
        };
        let decision = decide_progress_checkpoint(
            &case.book,
            &case.book.tracks[case.track],
            Some(&previous),
            &checkpoint,
            NOW_MILLIS,
        );
        let ProgressDecision::Store { saved, .. } = decision else {
            return Err(TestCaseError::fail("the continuation was refused"));
        };
        prop_assert_eq!(saved.recording, Some(recording));
    }

    // 9b1ed2d8: a checkpoint built on the revision the server holds is
    // ordered by that revision, not by how long ago the device recorded it.
    #[test]
    fn a_checkpoint_on_the_current_revision_is_not_judged_by_its_age(
        case in forward_case(),
        updated_at_ms in device_clock(),
        sent_at_ms in device_clock(),
    ) {
        let mut update = case.update.clone();
        update.updated_at_ms = updated_at_ms;
        let checkpoint = ProgressCheckpoint {
            update,
            sent_at_ms,
            base_updated_at: Some(case.previous.updated_at.clone()),
            recording: None,
        };
        let decision = decide_progress_checkpoint(
            &case.book,
            &case.book.tracks[case.track],
            Some(&case.previous),
            &checkpoint,
            NOW_MILLIS,
        );
        let stored = matches!(decision, ProgressDecision::Store { .. });
        prop_assert!(stored);
    }

    // 5ee4ffea: a checkpoint built on any other revision cannot replace what
    // another device saved since, whatever position or flags it carries.
    #[test]
    fn a_checkpoint_on_another_revision_never_replaces_stored_progress(
        case in write_case(),
        base in stored_revision(),
        sent_at_ms in device_clock(),
    ) {
        prop_assume!(base != case.previous.updated_at);
        let checkpoint = ProgressCheckpoint {
            update: case.update.clone(),
            sent_at_ms,
            base_updated_at: Some(base),
            recording: None,
        };
        let decision = decide_progress_checkpoint(
            &case.book,
            &case.book.tracks[case.track],
            Some(&case.previous),
            &checkpoint,
            case.now,
        );
        prop_assert!(matches!(decision, ProgressDecision::Keep));
    }

    // c2f98bcc: a device clock is shifted into the server's by how long ago
    // the device says it recorded the checkpoint, so nothing recorded before
    // it was sent is dated in the server's future, at any clock skew.
    #[test]
    fn a_checkpoint_recorded_before_it_was_sent_is_never_dated_in_the_future(
        updated_at_ms in any::<u64>(),
        sent_at_ms in any::<u64>(),
        now in any::<u64>(),
    ) {
        let corrected = server_domain_timestamp_ms(Some(updated_at_ms), Some(sent_at_ms), now)
            .expect("a timestamp was given");
        if updated_at_ms <= sent_at_ms {
            prop_assert!(corrected <= now);
            prop_assert_eq!(now - corrected, (sent_at_ms - updated_at_ms).min(now));
        } else {
            prop_assert!(corrected >= now);
        }
    }

    // e87ac9d8, 09478cef: the summary rules the web app mirrors. Position
    // and percent stay in range, a partly timed book has no length, and
    // finished means marked, within 30 seconds, or 99.5 percent through.
    #[test]
    fn a_progress_summary_stays_within_the_book(
        durations in any_durations(),
        declared in prop_oneof![
            Just(None),
            Just(Some(0.0)),
            (1u32..40_000).prop_map(|s| Some(f64::from(s))),
        ],
        track in any::<prop::sample::Index>(),
        position in track_position(),
        book_position in prop_oneof![
            1 => Just(0.0),
            1 => (-100i32..0).prop_map(f64::from),
            4 => quarter_seconds(45_000),
        ],
        finished_override in prop::option::of(any::<bool>()),
    ) {
        let book = book_of(&durations, declared);
        let mut progress = stored_progress(
            &book,
            track.index(durations.len()),
            position,
            StoredShape::Current,
            NOW_MILLIS.to_string(),
            finished_override,
        );
        progress.book_position_seconds = book_position;
        let summary = summarize_book_progress(&book, &progress);

        let every_track_timed = durations.iter().all(|d| d.is_some_and(|d| d > 0.0));
        let expected_duration = declared
            .filter(|d| *d > 0.0)
            .or_else(|| every_track_timed.then(|| known_total(&durations)));
        prop_assert_eq!(summary.duration_seconds, expected_duration);
        prop_assert!(summary.book_position_seconds >= 0.0);
        match summary.duration_seconds {
            Some(duration) => {
                let remaining = summary.remaining_seconds.expect("a timed book");
                let percent = summary.percent_complete.expect("a timed book");
                prop_assert!(summary.book_position_seconds <= duration);
                prop_assert_eq!(remaining, duration - summary.book_position_seconds);
                prop_assert!((0.0..=100.0).contains(&percent));
            }
            None => {
                prop_assert_eq!(summary.remaining_seconds, None);
                prop_assert_eq!(summary.percent_complete, None);
            }
        }
        let reached_the_end = summary.duration_seconds.is_some_and(|duration| {
            duration - summary.book_position_seconds <= 30.0
                || summary.book_position_seconds / duration >= 0.995
        });
        let expected_status = match finished_override {
            Some(true) => BookProgressStatus::Finished,
            None if reached_the_end => BookProgressStatus::Finished,
            _ if summary.book_position_seconds > 0.0 => BookProgressStatus::InProgress,
            _ => BookProgressStatus::NotStarted,
        };
        prop_assert_eq!(summary.status, expected_status);
    }

    // 91412156: whether playback reached the end is a fact about the
    // position; marking a book finished or unfinished by hand cannot change
    // it, so a later natural finish is still recorded.
    #[test]
    fn reaching_the_end_does_not_depend_on_a_manual_mark(
        durations in timed_durations(),
        thousandths in 0u32..=1000,
        marked in prop::option::of(any::<bool>()),
    ) {
        let book = book_of(&durations, Some(known_total(&durations)));
        let (track, position) =
            locate(&durations, known_total(&durations) * f64::from(thousandths) / 1000.0);
        let unmarked = stored_progress(
            &book,
            track,
            position,
            StoredShape::Current,
            NOW_MILLIS.to_string(),
            None,
        );
        let mut hand_marked = unmarked.clone();
        hand_marked.finished_override = marked;
        prop_assert_eq!(
            playback_position_is_finished(&book, &hand_marked),
            playback_position_is_finished(&book, &unmarked)
        );
    }

    // a208d424 (per-book volume): whatever number a client or a
    // damaged row supplies, the gain applied is a real number within range.
    #[test]
    fn a_book_gain_is_always_usable(
        value in prop_oneof![
            any::<f64>(),
            Just(f64::NAN),
            Just(f64::INFINITY),
            Just(f64::NEG_INFINITY),
        ],
    ) {
        let gain = clamp_book_volume_gain(value);
        prop_assert!((BOOK_VOLUME_GAIN_MIN..=BOOK_VOLUME_GAIN_MAX).contains(&gain));
    }
}

// ---------------------------------------------------------------------------
// Audiobookshelf-compatible progress
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(property_config())]

    // c2f98bcc: Audiobookshelf clients send no seek flag, so a fresh rewind
    // of under half an hour that lands past the first minute is the listener
    // going back, and is stored.
    #[test]
    fn an_audiobookshelf_rewind_within_half_an_hour_is_honoured(
        durations in timed_durations(),
        from in 0u32..=1000,
        back in (PROGRESS_AUTOMATIC_REGRESSION_SLACK_SECONDS as u32 + 1)..1800,
    ) {
        let book = book_of(&durations, Some(known_total(&durations)));
        let stored_at = (known_total(&durations) - 1.0) * f64::from(from) / 1000.0;
        let requested = stored_at - f64::from(back);
        prop_assume!(requested >= PROGRESS_NEAR_ZERO_SECONDS);
        let (track, position) = locate(&durations, stored_at);
        let previous = stored_progress(
            &book,
            track,
            position,
            StoredShape::Current,
            (NOW_MILLIS - 60_000).to_string(),
            None,
        );
        let decision = decide_abs_progress_write(
            &book,
            Some(&previous),
            Some(requested),
            None,
            Some(NOW_MILLIS),
            &book.tracks[0],
            NOW_MILLIS,
        );
        let ProgressDecision::Store { saved, .. } = decision else {
            return Err(TestCaseError::fail("the rewind was refused"));
        };
        prop_assert!((saved.book_position_seconds - requested).abs() < 1e-6);
    }

    // c2f98bcc, 5ee4ffea: a larger drop, or one into the first minute, is a
    // client that lost its place. Without an explicit restart it is refused.
    #[test]
    fn an_audiobookshelf_client_that_lost_its_place_cannot_rewind_the_book(
        durations in timed_durations(),
        from in 0u32..=1000,
        to in 0u32..=1000,
        last_update in prop::option::of(NOW_MILLIS - 400_000_000..=NOW_MILLIS),
    ) {
        let book = book_of(&durations, Some(known_total(&durations)));
        let span = known_total(&durations) - 60.0;
        let stored_at = span * f64::from(from) / 1000.0;
        let requested = span * f64::from(to) / 1000.0;
        let (track, position) = locate(&durations, stored_at);
        let previous = stored_progress(
            &book,
            track,
            position,
            StoredShape::Current,
            (NOW_MILLIS - 60_000).to_string(),
            None,
        );
        let decision = decide_abs_progress_write(
            &book,
            Some(&previous),
            Some(requested),
            None,
            last_update,
            &book.tracks[0],
            NOW_MILLIS,
        );
        if let ProgressDecision::Store { saved, .. } = decision {
            let drop = stored_at - saved.book_position_seconds;
            prop_assert!(drop < ABS_INTENTIONAL_REWIND_MAX_SECONDS, "dropped {drop}");
            prop_assert!(
                saved.book_position_seconds >= PROGRESS_NEAR_ZERO_SECONDS
                    || drop <= PROGRESS_BACKUP_REGRESSION_SECONDS,
                "reset from {stored_at} to {}",
                saved.book_position_seconds
            );
        }
    }

    // c2f98bcc: a book whose tracks carry no durations reports a length of
    // zero, and that must not pin every listener to the start of it.
    #[test]
    fn an_unknown_length_does_not_pin_the_position_to_zero(
        position in -100.0f64..100_000.0,
        duration in prop_oneof![Just(0.0), 1.0f64..100_000.0],
    ) {
        let clamped = clamp_abs_book_position(position, duration);
        prop_assert!(clamped >= 0.0);
        if duration > 0.0 {
            prop_assert!(clamped <= duration);
        }
        if (0.0..=duration).contains(&position) || duration == 0.0 {
            prop_assert_eq!(clamped, position.max(0.0));
        }
    }
}

// ---------------------------------------------------------------------------
// Streaming, downloads and identifiers
// ---------------------------------------------------------------------------

fn range_number() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (0u64..5000).prop_map(|value| value.to_string()),
        1 => any::<u64>().prop_map(|value| value.to_string()),
        1 => Just(String::new()),
        1 => "[0-9a-z+ -]{0,6}",
    ]
}

fn isbn10_with_check_digit(digits: &[u32]) -> String {
    let sum: u32 = digits
        .iter()
        .enumerate()
        .map(|(index, digit)| (10 - index as u32) * digit)
        .sum();
    let check = (11 - sum % 11) % 11;
    let mut isbn: String = digits.iter().map(|digit| digit.to_string()).collect();
    isbn.push(if check == 10 {
        'X'
    } else {
        char::from_digit(check, 10).expect("a decimal digit")
    });
    isbn
}

proptest! {
    #![proptest_config(property_config())]

    // c2f98bcc: a Range header is answered with bytes that exist in the
    // file, refused when it starts past the end, or ignored. It never yields
    // a range outside the file, for any header text.
    #[test]
    fn a_byte_range_is_always_inside_the_file(
        unit in prop_oneof![4 => Just("bytes="), 1 => Just("items="), 1 => Just("")],
        start in range_number(),
        end in range_number(),
        extra in prop_oneof![4 => Just(""), 1 => Just(",5-9")],
        file_size in prop_oneof![1 => Just(0u64), 4 => 1u64..5000],
    ) {
        let header = format!("{unit}{start}-{end}{extra}");
        match parse_byte_range(&header, file_size) {
            ByteRange::Satisfiable(first, last) => {
                prop_assert!(first <= last && last < file_size, "{header} gave {first}-{last}");
            }
            ByteRange::Unsatisfiable => {
                prop_assert_eq!(unit, "bytes=");
                let starts_inside = start.parse::<u64>().is_ok_and(|start| start < file_size);
                prop_assert!(!starts_inside, "{header} was refused for a {file_size} byte file");
            }
            ByteRange::Unsupported => {}
        }
    }

    // c2f98bcc: a download's filename* parameter carries only the characters
    // RFC 8187 allows bare, and decodes back to the exact name.
    #[test]
    fn an_encoded_download_name_round_trips(name in "\\PC{0,40}") {
        let encoded = rfc8187_encode(&name);
        let mut decoded = Vec::new();
        let mut bytes = encoded.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'%' {
                let hex = [bytes.next().expect("two hex digits"), bytes.next().expect("two hex digits")];
                let hex = std::str::from_utf8(&hex).expect("ascii");
                decoded.push(u8::from_str_radix(hex, 16).expect("hex digits"));
            } else {
                prop_assert!(
                    byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte),
                    "{:?} is not an attr-char",
                    byte as char
                );
                decoded.push(byte);
            }
        }
        prop_assert_eq!(decoded, name.into_bytes());
    }

    // b5888c0f, 36afbffb: an ISBN-10 is accepted as an Audible product id
    // only when its check digit is right, and a product id guessed from a
    // file name is never an ISBN.
    #[test]
    fn only_a_checksummed_isbn_is_a_product_id(
        digits in prop::collection::vec(0u32..10, 9),
        changed in 0usize..9,
        bump in 1u32..10,
        lowercase in any::<bool>(),
    ) {
        let isbn = isbn10_with_check_digit(&digits);
        let typed = if lowercase { isbn.to_ascii_lowercase() } else { isbn.clone() };
        prop_assert_eq!(normalize_asin(&format!(" {typed} ")), Some(isbn.clone()));
        prop_assert_eq!(normalize_guessed_asin(&typed), None);

        let mut mistyped = digits.clone();
        mistyped[changed] = (mistyped[changed] + bump) % 10;
        let mut mistyped: String = mistyped.iter().map(|digit| digit.to_string()).collect();
        mistyped.push_str(&isbn[9..]);
        prop_assert_eq!(normalize_asin(&mistyped), None);
    }
}

// ---------------------------------------------------------------------------
// Scanning, sessions and configuration
// ---------------------------------------------------------------------------

/// A reader that hands back at most the next chunk size on each call and is
/// sometimes interrupted, as network and FUSE mounts do.
struct ShortReads {
    data: Vec<u8>,
    read: usize,
    chunks: std::iter::Cycle<std::vec::IntoIter<usize>>,
}

impl std::io::Read for ShortReads {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let chunk = self.chunks.next().expect("a cycle never ends");
        if chunk == 0 {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let count = chunk.min(buffer.len()).min(self.data.len() - self.read);
        buffer[..count].copy_from_slice(&self.data[self.read..self.read + count]);
        self.read += count;
        Ok(count)
    }
}

proptest! {
    #![proptest_config(property_config())]

    // a3ccca8b: a fingerprint sample is the same bytes however the
    // filesystem splits the reads, so one file never gets two fingerprints.
    #[test]
    fn a_fingerprint_sample_does_not_depend_on_read_sizes(
        data in prop::collection::vec(any::<u8>(), 0..200),
        sample_len in 0usize..150,
        chunks in prop::collection::vec(0usize..40, 1..6),
    ) {
        prop_assume!(chunks.iter().any(|chunk| *chunk > 0));
        let mut reader = ShortReads { data: data.clone(), read: 0, chunks: chunks.into_iter().cycle() };
        let mut sample = vec![0u8; sample_len];
        let filled = read_sample(&mut reader, &mut sample).unwrap();
        prop_assert_eq!(filled, sample_len.min(data.len()));
        prop_assert_eq!(&sample[..filled], &data[..filled]);
    }

    // c9ee8020: a book that predates addition tracking is dated from its
    // files, never at the epoch and never in the future.
    #[test]
    fn a_recovered_addition_date_is_a_real_past_date(
        created in prop::option::of(0u64..4_000_000_000),
        modified in prop::option::of(0u64..4_000_000_000),
    ) {
        let at = |seconds: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        let now = unix_now_seconds();
        let usable = |seconds: &u64| *seconds > 0 && *seconds <= now;
        let recovered = historical_file_time(created.map(at), modified.map(at));
        prop_assert_eq!(recovered, created.filter(usable).or(modified.filter(usable)));
    }

    // 3c1839df: session times follow the progress revision, which can run
    // ahead of the wall clock, so a checkpoint stamped before the sitting's
    // last one continues it. Only a long forward gap starts a new sitting.
    #[test]
    fn only_a_long_gap_ends_a_sitting(
        ended_at_ms in 1_000_000u64..2_000_000_000_000,
        at_ms in prop_oneof![0u64..2_000_000_000_000, 0u64..3_000_000],
        near in any::<bool>(),
    ) {
        let at_ms = if near { (ended_at_ms + at_ms).saturating_sub(1_500_000) } else { at_ms };
        let session: ReadingSession = serde_json::from_value(serde_json::json!({
            "id": "s", "userId": "u", "bookId": "b",
            "startedAtMs": ended_at_ms - 1_000, "endedAtMs": ended_at_ms,
            "listenedSeconds": 1.0, "startPositionSeconds": 0.0, "endPositionSeconds": 1.0,
            "startedOn": "2026-08-19",
        }))
        .unwrap();
        let gap_ms = SESSION_GAP_SECONDS * 1_000;
        prop_assert_eq!(session.accepts(at_ms), at_ms <= ended_at_ms + gap_ms);
    }

    // c2f98bcc: however the owner types an allowed origin, the CORS list and
    // the cookie check end up with the same canonical value, and anything
    // that is more than an origin is refused at startup.
    #[test]
    fn a_configured_origin_is_matched_however_it_is_typed(
        scheme in prop::sample::select(vec!["https", "http", "HTTPS", "Http"]),
        host in "[a-zA-Z]{1,8}(\\.[a-zA-Z]{2,5})?(:[1-9][0-9]{1,3})?",
        typed_slash in any::<bool>(),
        sent_slash in any::<bool>(),
        path in "/[a-z]{1,5}",
    ) {
        let typed = format!("{scheme}://{host}{}", if typed_slash { "/" } else { "" });
        let normalized = normalize_allowed_origins(vec![typed.clone(), typed.to_ascii_lowercase()]).unwrap();
        prop_assert_eq!(&normalized, &vec![format!("{scheme}://{host}").to_ascii_lowercase()]);

        let mut headers = HeaderMap::new();
        let sent = format!("{}{}", normalized[0], if sent_slash { "/" } else { "" });
        headers.insert(axum::http::header::ORIGIN, sent.parse().unwrap());
        headers.insert(axum::http::header::HOST, "elsewhere.example".parse().unwrap());
        prop_assert!(cookie_request_origin_allowed(&build_csrf_allowed_origins(&normalized), &headers));

        let with_path = format!("{scheme}://{host}{path}");
        prop_assert!(normalize_allowed_origins(vec![with_path]).is_err());
    }

    // 1a0c04db: what the server stores for a session cannot be presented as
    // a credential: neither the bearer token nor its media token appears in
    // the stored key or row.
    #[test]
    fn a_stored_session_holds_nothing_a_client_could_present(token in "[A-Za-z0-9_-]{8,43}") {
        let media_token = media_token_for_session(&token);
        let key = session_id_for_token(&token);
        let row = serde_json::to_string(&Session::new("user", 1, &token)).unwrap();
        for stored in [&key, &row] {
            prop_assert!(!stored.contains(&token));
            prop_assert!(!stored.contains(&media_token));
        }
        prop_assert_ne!(&media_token, &token);
    }
}

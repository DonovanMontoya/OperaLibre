//! Properties over the updater's decisions, each stated for every input of a
//! kind an earlier fix handled one example of. They run on a fixed seed so a
//! failure repeats.

use super::{
    AfterFailure, CommitAnswer, DATABASE, FAILED_DATA, FAILED_DATA_PARTIAL, IDENTITIES,
    RESTORE_REQUIRED, TrialCommit, after_failed_update, configured_value_in,
    create_backup_generation, data_was_upgraded, parse_commit_response, port_from,
    prepare_rollback_records, read_commit_record, restore_copies, roll_back_data, schema_version,
    snapshot_data, trial_commit_record,
};
use proptest::{
    prelude::*,
    test_runner::{Config, RngSeed},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn config(cases: u32) -> Config {
    Config {
        cases,
        failure_persistence: None,
        rng_seed: RngSeed::Fixed(0x0b00c5),
        ..Config::default()
    }
}

/// A folder of this process's own, removed when the case ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "operalibre-property-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn config_line() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        "# [a-z_ =0-9]{0,12}",
        "(port|library_root|PORT|Data-Dir|data_dir|DATA_DIR) ?= ?[a-z0-9'\"/]{0,6}",
        "[a-z]{1,6}",
    ]
}

fn unrelated_line() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        "# data_dir = [a-z0-9]{0,6}",
        "(port|library_root|PORT) ?= ?[a-z0-9'\"/]{0,6}",
        "data_dir [a-z]{0,6}",
    ]
}

proptest! {
    #![proptest_config(config(256))]

    // 4e459682: the server keeps a repeated key's last value and strips one
    // pair of quotes; the launcher must read the same value from any file.
    #[test]
    fn the_last_assignment_of_a_key_is_its_value(
        earlier in prop::collection::vec(config_line(), 0..6),
        spelling in "(data_dir|DATA-DIR|Data_Dir|data-dir)",
        gap in "[ \t]{0,2}",
        quote in prop_oneof![Just(""), Just("\""), Just("'")],
        value in "[a-z0-9/'\"]{0,8}",
        later in prop::collection::vec(unrelated_line(), 0..4),
    ) {
        // Bare, a value wrapped in its own matching quotes would lose them.
        let bare = value.as_bytes();
        prop_assume!(
            !quote.is_empty()
                || bare.len() < 2
                || bare[0] != bare[bare.len() - 1]
                || bare[0].is_ascii_alphanumeric()
                || bare[0] == b'/'
        );
        let mut lines = earlier;
        lines.push(format!("{gap}{spelling}{gap}={gap}{quote}{value}{quote}{gap}"));
        lines.extend(later);
        for newline in ["\n", "\r\n"] {
            prop_assert_eq!(
                configured_value_in(&lines.join(newline), "data_dir"),
                Some(value.clone())
            );
        }
    }

    // 66ed1f7d: a blank `port` line is no port at all, so PORT decides exactly
    // as it would with the line missing; a written port always wins.
    #[test]
    fn a_blank_port_is_the_same_as_no_port(
        blank in "[ \t]{0,3}",
        environment in prop::option::of("( ?[0-9]{1,6} ?|[a-z ]{0,3})"),
        written in 1_u16..,
    ) {
        prop_assert_eq!(
            port_from(Some(blank), environment.clone()),
            port_from(None, environment.clone())
        );
        prop_assert_eq!(port_from(Some(format!(" {written}")), environment), Some(written));
    }

    // 89954bc9: only a complete status line is the trial's answer. A reply
    // cut short anywhere before that leaves the commit undecided, never
    // refused or done.
    #[test]
    fn only_a_complete_status_line_answers_a_commit(
        status in 100_u16..600,
        reason in "[A-Za-z ]{0,12}",
        rest in "[ -~\r\n]{0,24}",
        cut in any::<prop::sample::Index>(),
    ) {
        let line = format!("HTTP/1.1 {status} {reason}\r\n");
        let response = format!("{line}{rest}");
        let cut = cut.index(response.len() + 1);
        let answer = parse_commit_response(&response.as_bytes()[..cut]);
        if cut < line.len() {
            prop_assert!(matches!(answer, CommitAnswer::Unanswered(_)), "{answer:?}");
        } else {
            match (status, answer) {
                (204, CommitAnswer::Answered(Ok(TrialCommit::Committed)))
                | (404, CommitAnswer::Answered(Ok(TrialCommit::Unsupported))) => {}
                (204 | 404, answer) => prop_assert!(false, "{answer:?}"),
                (_, CommitAnswer::Answered(Err(_))) => {}
                (_, answer) => prop_assert!(false, "{answer:?}"),
            }
        }
    }
}

proptest! {
    #![proptest_config(config(48))]

    // fa10e9f8: every update gets a backup generation of its own, at or after
    // its timestamp, and never disturbs one an earlier update left behind.
    #[test]
    fn every_update_gets_its_own_backup_generation(
        timestamps in prop::collection::vec(100_u64..104, 1..8),
    ) {
        let scratch = Scratch::new("generations");
        let backups = scratch.0.join("update-backups");
        let mut made: Vec<PathBuf> = Vec::new();
        for (index, timestamp) in timestamps.into_iter().enumerate() {
            let generation = create_backup_generation(&backups, timestamp)
                .map_err(|error| TestCaseError::fail(error.to_string()))?;
            let number: u64 = generation.file_name().unwrap().to_str().unwrap().parse().unwrap();
            prop_assert!(number >= timestamp);
            prop_assert!(!made.contains(&generation));
            for (earlier, kept) in made.iter().enumerate() {
                prop_assert_eq!(
                    fs::read_to_string(kept.join("kept")).unwrap(),
                    earlier.to_string()
                );
            }
            fs::write(generation.join("kept"), index.to_string()).unwrap();
            made.push(generation);
        }
    }

    // 2b3f9b8a, ceb71467: a failed update restores the snapshot only when the
    // trial is stopped and left no commit record at all. Any record, whole or
    // damaged, means it may hold changes the snapshot lacks.
    #[test]
    fn only_a_stopped_trial_without_a_record_is_rolled_back(
        token in "[a-f0-9]{8}",
        record in prop::option::of(prop_oneof![
            Just(None),
            "[a-f0-9]{0,9}".prop_map(Some),
        ]),
        running in any::<bool>(),
        refused in any::<bool>(),
    ) {
        let scratch = Scratch::new("commit-record");
        let path = trial_commit_record(&scratch.0);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let written = record.map(|other| other.unwrap_or_else(|| token.clone()));
        if let Some(contents) = &written {
            fs::write(&path, contents).unwrap();
        }
        let stopped = if running { Err("still running".to_string()) } else { Ok(()) };
        let decision = after_failed_update(stopped, read_commit_record(&scratch.0, &token), refused);
        prop_assert_eq!(
            decision == AfterFailure::RollBack,
            !running && written.is_none(),
            "{:?}", decision
        );
        if decision == AfterFailure::KeepCommitted {
            prop_assert!(!running && !refused && written.as_ref() == Some(&token));
        }
    }
}

fn seed(data: &Path, schema: i64, identities: &str) {
    fs::create_dir_all(data).unwrap();
    rusqlite::Connection::open(data.join(DATABASE))
        .unwrap()
        .execute_batch(&format!(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE schema_version (version INTEGER NOT NULL);
             INSERT INTO schema_version VALUES ({schema});
             CREATE TABLE progress (book TEXT PRIMARY KEY, seconds REAL NOT NULL);
             INSERT INTO progress VALUES ('before-update', 120);"
        ))
        .unwrap();
    fs::write(data.join(IDENTITIES), identities).unwrap();
}

fn progress_books(data: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(data.join(DATABASE)).unwrap();
    let mut statement = connection
        .prepare("SELECT book FROM progress ORDER BY book")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Every file under the folders that keep a failed build's data.
fn kept_files(backup: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for folder in [FAILED_DATA, FAILED_DATA_PARTIAL] {
        let Ok(entries) = fs::read_dir(backup.join(folder)) else {
            continue;
        };
        for entry in entries.map(Result::unwrap) {
            files.insert(entry.path(), fs::read(entry.path()).unwrap());
        }
    }
    files
}

#[derive(Debug, Clone, Copy)]
enum Obstacle {
    None,
    /// Rollback records were never prepared.
    NoRecords,
    /// A file sits where the kept data should go.
    KeptDataBlocked,
    /// An earlier rollback got past recording its decision.
    AlreadyDecided,
}

proptest! {
    #![proptest_config(config(40))]

    // f058404b, a75e790c, 03bdd0ab, 90c8e61e, e978262a: whatever the failed
    // build did to the data and however often rollback runs, the data that
    // comes back is the snapshot's, the snapshot stays for another attempt,
    // and what was kept of the failed build is never topped up afterwards.
    #[test]
    fn rollback_always_returns_the_data_the_update_started_from(
        schema in 1_i64..6,
        format in 1_i64..4,
        schema_raised in 0_i64..3,
        format_raised in 0_i64..3,
        rollbacks in 1_usize..4,
        prepared_copies in any::<bool>(),
        obstacle in prop_oneof![
            Just(Obstacle::None),
            Just(Obstacle::NoRecords),
            Just(Obstacle::KeptDataBlocked),
            Just(Obstacle::AlreadyDecided),
        ],
    ) {
        let scratch = Scratch::new("rollback");
        let data = scratch.0.join("data");
        let backup = scratch.0.join("backup");
        let snapshot = backup.join("data");
        let before = format!("{{\"version\":{format},\"books\":[\"kept\"]}}");
        seed(&data, schema, &before);
        snapshot_data(&data, &snapshot).unwrap();
        if !matches!(obstacle, Obstacle::NoRecords) {
            prepare_rollback_records(&backup).unwrap();
        }
        prop_assert!(!data_was_upgraded(&data, &snapshot));

        // The failed build upgrades and writes to the data.
        rusqlite::Connection::open(data.join(DATABASE))
            .unwrap()
            .execute_batch(&format!(
                "UPDATE schema_version SET version = {};
                 INSERT INTO progress VALUES ('after-update', 30);",
                schema + schema_raised
            ))
            .unwrap();
        let failed = format!("{{\"version\":{},\"books\":[]}}", format + format_raised);
        fs::write(data.join(IDENTITIES), &failed).unwrap();
        prop_assert_eq!(
            data_was_upgraded(&data, &snapshot),
            schema_raised > 0 || format_raised > 0
        );

        if !prepared_copies {
            fs::remove_dir_all(restore_copies(&snapshot)).unwrap();
        }
        match obstacle {
            Obstacle::KeptDataBlocked => fs::write(backup.join(FAILED_DATA), b"in the way").unwrap(),
            Obstacle::AlreadyDecided => {
                fs::write(backup.join(RESTORE_REQUIRED), b"").unwrap();
                fs::write(backup.join(FAILED_DATA_PARTIAL).join(IDENTITIES), &failed).unwrap();
            }
            Obstacle::None | Obstacle::NoRecords => {}
        }
        let decided = kept_files(&backup);

        let mut kept = None;
        for _ in 0..rollbacks {
            roll_back_data(&scratch.0, &data, &backup).map_err(TestCaseError::fail)?;
            prop_assert_eq!(schema_version(&data.join(DATABASE)), Ok(schema));
            prop_assert_eq!(progress_books(&data), ["before-update"]);
            prop_assert_eq!(fs::read_to_string(data.join(IDENTITIES)).unwrap(), before.clone());
            prop_assert!(!data_was_upgraded(&data, &snapshot));
            prop_assert!(snapshot.join(DATABASE).is_file() && snapshot.join(IDENTITIES).is_file());
            let now = kept_files(&backup);
            if matches!(obstacle, Obstacle::AlreadyDecided) {
                prop_assert_eq!(&now, &decided);
            }
            prop_assert_eq!(kept.get_or_insert_with(|| now.clone()), &now);
            let saved = backup.join(FAILED_DATA).join(IDENTITIES);
            if saved.is_file() {
                prop_assert_eq!(fs::read_to_string(saved).unwrap(), failed.clone());
            }
        }
    }
}

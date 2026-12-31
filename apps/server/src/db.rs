//! SQLite storage.
//!
//! One database file holds everything the server used to keep in a directory
//! of JSON documents. Two shapes live here for two different reasons.
//!
//! Playback positions, per-book settings, listening activity, accounts, and
//! sessions are real tables with real keys. They are queried by a listener, a
//! book, or a token, and progress in particular is unbounded — one row per
//! listener per book — so loading the whole set to answer one question was the
//! thing that needed to stop.
//!
//! Metadata overrides and the Libation stores keep their JSON shape in a
//! `documents` table. They are small, bounded, already cached in memory, and
//! their structures are still moving; inventing columns for them would buy
//! nothing and cost a migration every time a field is added.

use crate::*;
use rusqlite::{Connection, OptionalExtension, params};

/// Bumped when the schema changes in a way `migrate` has to react to.
pub(crate) const SCHEMA_VERSION: i64 = 5;

/// Marks a database that is the authority over any legacy JSON files beside
/// it: either it finished importing them, or it never had any to import.
pub(crate) const JSON_IMPORT_COMPLETE_DOCUMENT: &str = "json-import-complete";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS schema_version (
    version INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    id                            TEXT PRIMARY KEY,
    username                      TEXT NOT NULL,
    password_hash                 TEXT NOT NULL,
    is_admin                      INTEGER NOT NULL,
    is_owner                      INTEGER NOT NULL,
    can_approve_libation_requests INTEGER NOT NULL,
    libation_access               TEXT NOT NULL,
    share_progress                INTEGER NOT NULL,
    announce_finishes             INTEGER NOT NULL DEFAULT 1,
    notify_finishes               INTEGER NOT NULL DEFAULT 1,
    created_at                    TEXT NOT NULL,
    -- 0 means unrestricted. An empty book_access set for a user with
    -- restrictions is meaningfully different from no restrictions at all,
    -- which a join alone could not express.
    restricted                    INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS users_username ON users (username COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS book_access (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    book_id TEXT NOT NULL,
    PRIMARY KEY (user_id, book_id)
);

CREATE TABLE IF NOT EXISTS sessions (
    -- Since schema 3 both key columns hold one-way digests, never a token a
    -- client could present: session_id_for_token and media_token_lookup_key.
    -- The column names predate that and are kept to avoid a table rebuild.
    token       TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    -- Indexed so the media-token route can look a session up directly
    -- instead of hashing every session on every range request.
    media_token TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS sessions_user ON sessions (user_id);
CREATE UNIQUE INDEX IF NOT EXISTS sessions_media_token ON sessions (media_token);

CREATE TABLE IF NOT EXISTS progress (
    user_id               TEXT NOT NULL,
    book_id               TEXT NOT NULL,
    track_id              TEXT NOT NULL,
    position_seconds      REAL NOT NULL,
    book_position_seconds REAL NOT NULL,
    duration_seconds      REAL,
    updated_at            TEXT NOT NULL,
    finished_override     INTEGER,
    recording             TEXT,
    PRIMARY KEY (user_id, book_id)
);

CREATE TABLE IF NOT EXISTS progress_backups (
    user_id     TEXT NOT NULL,
    book_id     TEXT NOT NULL,
    backed_up_at TEXT NOT NULL,
    payload     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS progress_backups_key ON progress_backups (user_id, book_id);

CREATE TABLE IF NOT EXISTS book_settings (
    user_id     TEXT NOT NULL,
    book_id     TEXT NOT NULL,
    volume_gain REAL NOT NULL,
    -- 0 when the row only records auto_volume and volume_gain is a
    -- placeholder: the listener never set a level for this book.
    manual      INTEGER NOT NULL DEFAULT 1,
    -- 0 when the listener switched the suggested gain off for this book.
    auto_volume INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (user_id, book_id)
);

-- Added without a schema bump: an older build opens this database and never
-- touches the table, so moving between release channels stays possible.
CREATE TABLE IF NOT EXISTS clips (
    user_id       TEXT NOT NULL,
    id            TEXT NOT NULL,
    book_id       TEXT NOT NULL,
    -- Whole-book seconds, like progress.book_position_seconds.
    start_seconds REAL NOT NULL,
    end_seconds   REAL NOT NULL,
    title         TEXT,
    note          TEXT,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    PRIMARY KEY (user_id, id)
);
CREATE INDEX IF NOT EXISTS clips_book ON clips (user_id, book_id);

-- Also added without a schema bump. A listener's rating of a finished book:
-- loved, liked or "fine" (thumbs down; the word is kept from 0.5.8).
CREATE TABLE IF NOT EXISTS book_ratings (
    user_id  TEXT NOT NULL,
    book_id  TEXT NOT NULL,
    -- The work the book belonged to when rated, so another edition carries it.
    work_id  TEXT,
    rating   TEXT NOT NULL,
    -- Unix milliseconds.
    rated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, book_id)
);

-- Small facts around listening: a sleep timer set again, a jump forward, why
-- playback stopped, a gift sent, a book requested. `detail` is the event as
-- JSON, tagged by `kind`, so a new kind needs no new columns.
CREATE TABLE IF NOT EXISTS listening_events (
    user_id           TEXT NOT NULL,
    id                TEXT NOT NULL,
    kind              TEXT NOT NULL,
    book_id           TEXT,
    at_ms             INTEGER NOT NULL,
    tz_offset_minutes INTEGER NOT NULL,
    detail            TEXT NOT NULL,
    PRIMARY KEY (user_id, id)
);
CREATE INDEX IF NOT EXISTS listening_events_time ON listening_events (user_id, at_ms);
CREATE INDEX IF NOT EXISTS listening_events_user_kind ON listening_events (user_id, kind, at_ms, id);
-- Loudness measurements per book, derived from the audio and never written
-- back to it. Rebuilt whenever the book's fingerprint changes, so it is not
-- part of a backup.
CREATE TABLE IF NOT EXISTS audio_analysis (
    book_id            TEXT PRIMARY KEY,
    fingerprint        TEXT NOT NULL,
    analyzer_version   INTEGER NOT NULL,
    analyzed_at        INTEGER NOT NULL,
    sampled_seconds    REAL NOT NULL,
    -- NULL when the book could not be measured.
    integrated_lufs    REAL,
    true_peak_dbtp     REAL,
    track_spread_lu    REAL,
    channel_balance_db REAL
);

CREATE TABLE IF NOT EXISTS activity (
    user_id TEXT NOT NULL,
    day     TEXT NOT NULL,
    seconds REAL NOT NULL,
    PRIMARY KEY (user_id, day)
);

CREATE TABLE IF NOT EXISTS documents (
    name    TEXT PRIMARY KEY,
    payload TEXT NOT NULL
);
"#;

/// Open the database, apply pragmas, and create the schema.
pub(crate) fn open(path: &FsPath) -> anyhow::Result<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut connection = Connection::open(path)?;
    // WAL is what stops readers blocking on the writer, which is the whole
    // point of moving off a single rewritten file. NORMAL is the matching
    // durability setting: a crash can lose the last transaction, a power cut
    // cannot corrupt the database.
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "busy_timeout", 5_000)?;
    connection.execute_batch(SCHEMA)?;

    let stored: Option<i64> = connection
        .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
        .optional()?;
    match stored {
        None => {
            connection.execute(
                "INSERT INTO schema_version (version) VALUES (?1)",
                params![SCHEMA_VERSION],
            )?;
        }
        Some(version) if version > SCHEMA_VERSION => {
            anyhow::bail!(
                "This data directory was written by a newer OperaLibre (schema {version}, this build understands {SCHEMA_VERSION}). Upgrade the server or restore a backup."
            );
        }
        Some(version) => {
            if version < 2 {
                upgrade_v1_to_v2(&mut connection)?;
            }
            if version < 3 {
                upgrade_v2_to_v3(&mut connection)?;
            }
            if version < 4 {
                upgrade_v3_to_v4(&mut connection)?;
            }
            if version < 5 {
                upgrade_v4_to_v5(&mut connection)?;
            }
        }
    }
    // Playback queries use the primary key beginning with user_id.
    connection.execute_batch("DROP INDEX IF EXISTS progress_book;")?;
    Ok(connection)
}

/// Adds the finish-notification columns.
///
/// One transaction, so a crash cannot leave the columns present with the
/// version still at 1 — and each column is checked for first, so a database
/// an older build did leave that way still comes through cleanly instead of
/// failing on a duplicate column at every start.
fn upgrade_v1_to_v2(connection: &mut Connection) -> anyhow::Result<()> {
    let transaction = connection.transaction()?;
    for column in ["announce_finishes", "notify_finishes"] {
        if !table_has_column(&transaction, "users", column)? {
            transaction.execute_batch(&format!(
                "ALTER TABLE users ADD COLUMN {column} INTEGER NOT NULL DEFAULT 1;"
            ))?;
        }
    }
    transaction.execute("UPDATE schema_version SET version = 2", [])?;
    transaction.commit()?;
    Ok(())
}

/// Replaces stored session and media tokens with their digests.
///
/// Every live session survives: the digest of a token a client still holds
/// is exactly what the server now looks up, and media tokens are derived the
/// same way as before, so links already handed out keep working.
fn upgrade_v2_to_v3(connection: &mut Connection) -> anyhow::Result<()> {
    let transaction = connection.transaction()?;
    let rows = {
        let mut statement = transaction.prepare("SELECT token, media_token FROM sessions")?;
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (token, media_token) in rows {
        transaction.execute(
            "UPDATE sessions SET token = ?1, media_token = ?2 WHERE token = ?3",
            params![
                session_id_for_token(&token),
                media_token_lookup_key(&media_token),
                token
            ],
        )?;
    }
    transaction.execute("UPDATE schema_version SET version = 3", [])?;
    transaction.commit()?;
    Ok(())
}

fn upgrade_v3_to_v4(connection: &mut Connection) -> anyhow::Result<()> {
    let transaction = connection.transaction()?;
    if !table_has_column(&transaction, "progress", "recording")? {
        transaction.execute_batch("ALTER TABLE progress ADD COLUMN recording TEXT;")?;
    }
    transaction.execute("UPDATE schema_version SET version = 4", [])?;
    transaction.commit()?;
    Ok(())
}

/// Adds the per-book auto-volume columns. Existing rows were all set by hand,
/// which is what the defaults record. The `audio_analysis` table is created
/// by the schema itself.
fn upgrade_v4_to_v5(connection: &mut Connection) -> anyhow::Result<()> {
    let transaction = connection.transaction()?;
    for column in ["manual", "auto_volume"] {
        if !table_has_column(&transaction, "book_settings", column)? {
            transaction.execute_batch(&format!(
                "ALTER TABLE book_settings ADD COLUMN {column} INTEGER NOT NULL DEFAULT 1;"
            ))?;
        }
    }
    transaction.execute("UPDATE schema_version SET version = 5", [])?;
    transaction.commit()?;
    Ok(())
}

fn table_has_column(connection: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = statement.query_map([], |row| row.get::<_, String>(1))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Record that this database, not any JSON file beside it, is the authority.
///
/// The import writes the marker itself, but a database created fresh never
/// went through an import and so never carried one. Without it, JSON files
/// appearing later — an old backup copied in, say — read as an interrupted
/// import, and the live database was deleted and rebuilt from them. By the
/// time a database is opened for serving, the import has already had its
/// turn, so there is nothing left that the marker could suppress.
pub(crate) fn mark_json_import_complete(connection: &Connection) -> rusqlite::Result<()> {
    write_document(connection, JSON_IMPORT_COMPLETE_DOCUMENT, "true")
}

/// Open an already-initialized database without creating a new file.
///
/// Administrative export must never turn a misspelled data directory into an
/// empty database and then overwrite the JSON rollback files with its defaults.
pub(crate) fn open_existing(path: &FsPath) -> anyhow::Result<Connection> {
    if !path.is_file() {
        anyhow::bail!(
            "No SQLite database exists at {}. Start the server normally first, or check the data directory.",
            path.display()
        );
    }
    open(path)
}

/// A database path plus the `-wal` and `-shm` sidecars SQLite may keep beside
/// it. Anything that sizes, secures, or removes a database must cover all
/// three.
pub(crate) fn sqlite_related_paths(path: &FsPath) -> impl Iterator<Item = PathBuf> + '_ {
    ["", "-wal", "-shm"].into_iter().map(move |suffix| {
        let mut candidate = path.as_os_str().to_os_string();
        candidate.push(suffix);
        PathBuf::from(candidate)
    })
}

#[cfg(unix)]
pub(crate) fn secure_database_files(path: &FsPath) {
    use std::os::unix::fs::PermissionsExt;
    for candidate in sqlite_related_paths(path) {
        if candidate.exists() {
            let _ = std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o600));
        }
    }
}

#[cfg(not(unix))]
pub(crate) fn secure_database_files(_path: &FsPath) {}

/// One writer and two read-only connections share the WAL. Readers wait
/// asynchronously for a free connection before entering the blocking pool.
#[derive(Clone, Debug)]
pub(crate) struct Database {
    connection: Arc<std::sync::Mutex<Connection>>,
    readers: [Arc<tokio::sync::Mutex<Connection>>; 2],
    /// Ordinary reads and writes share this gate. Administrative restore takes
    /// it exclusively so no state write can be drafted against the old caches
    /// and committed after the replacement database is installed.
    state_gate: Arc<RwLock<()>>,
    /// Moves whenever a listener's progress, volume settings or ratings are
    /// written, so the library listing can answer a revalidation without
    /// reading them.
    pub(crate) listeners: Arc<ListenerRevisions>,
}

impl Database {
    pub(crate) fn open(path: &FsPath) -> anyhow::Result<Self> {
        let mut connection = open(path)?;
        // A transaction that reads before it writes cannot wait for another
        // program's write once it has read: SQLite refuses it at once, whatever
        // the busy timeout. Taking the write lock first lets it wait.
        connection.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
        mark_json_import_complete(&connection)?;
        secure_database_files(path);
        let reader = || -> rusqlite::Result<_> {
            let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            db.busy_timeout(std::time::Duration::from_secs(5))?;
            Ok(Arc::new(tokio::sync::Mutex::new(db)))
        };
        Ok(Self {
            readers: [reader()?, reader()?],
            connection: Arc::new(std::sync::Mutex::new(connection)),
            state_gate: Arc::new(RwLock::new(())),
            listeners: Arc::default(),
        })
    }

    pub(crate) async fn state_read_guard(&self) -> tokio::sync::OwnedRwLockReadGuard<()> {
        self.state_gate.clone().read_owned().await
    }

    pub(crate) async fn quiesce_state(&self) -> tokio::sync::OwnedRwLockWriteGuard<()> {
        self.state_gate.clone().write_owned().await
    }

    /// All statements in one read see the same committed snapshot. The worker
    /// owns both guards so cancelling a request cannot race a restore.
    pub(crate) async fn read<T, F>(&self, work: F) -> Result<T, ApiError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let state_guard = self.state_read_guard().await;
        let mut reader = tokio::select! {
            first = self.readers[0].clone().lock_owned() => first,
            second = self.readers[1].clone().lock_owned() => second,
        };
        tokio::task::spawn_blocking(move || {
            let _state_guard = state_guard;
            let snapshot = reader.transaction()?;
            let result = work(&snapshot)?;
            snapshot.commit()?;
            Ok::<_, rusqlite::Error>(result)
        })
        .await
        .map_err(|error| ApiError::internal(format!("Database task failed: {error}")))?
        .map_err(|error| ApiError::internal(format!("Database error: {error}")))
    }

    /// Run a query on a blocking task.
    pub(crate) async fn call<T, F>(&self, work: F) -> Result<T, ApiError>
    where
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let state_guard = self.state_read_guard().await;
        self.call_while_guarded(move |connection| {
            let _state_guard = state_guard;
            work(connection)
        })
        .await
    }

    /// Run a query while the caller already holds a state gate guard.
    pub(crate) async fn call_while_guarded<T, F>(&self, work: F) -> Result<T, ApiError>
    where
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let connection = self.connection.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = connection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            work(&mut guard)
        })
        .await
        .map_err(|error| ApiError::internal(format!("Database task failed: {error}")))?
        .map_err(|error| ApiError::internal(format!("Database error: {error}")))
    }

    /// Run a closure inside a transaction, committing only if it succeeds.
    pub(crate) async fn transaction<T, F>(&self, work: F) -> Result<T, ApiError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        self.call(move |connection| {
            let transaction = connection.transaction()?;
            let outcome = work(&transaction)?;
            transaction.commit()?;
            Ok(outcome)
        })
        .await
    }

    /// `call` for a write to rows the library listing shows for `user_id`.
    /// The listener is restamped on the worker after the write, whatever its
    /// outcome, so a request timeout that drops this future cannot skip it.
    pub(crate) async fn call_for_listener<T, F>(
        &self,
        user_id: &str,
        work: F,
    ) -> Result<T, ApiError>
    where
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let listeners = self.listeners.clone();
        let user_id = user_id.to_owned();
        self.call(move |connection| {
            let outcome = work(connection);
            listeners.touch(&user_id);
            outcome
        })
        .await
    }

    /// `transaction` for a write to rows the library listing shows for
    /// `user_id`, restamped the same way as `call_for_listener`.
    pub(crate) async fn transaction_for_listener<T, F>(
        &self,
        user_id: &str,
        work: F,
    ) -> Result<T, ApiError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        self.call_for_listener(user_id, move |connection| {
            let transaction = connection.transaction()?;
            let outcome = work(&transaction)?;
            transaction.commit()?;
            Ok(outcome)
        })
        .await
    }

    /// The worker may return `(value, false)` if it made no writes. Only a
    /// successful commit of that case can leave the listener's stamp alone.
    pub(crate) async fn transaction_for_listener_if_changed<T, F>(
        &self,
        user_id: &str,
        work: F,
    ) -> Result<T, ApiError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<(T, bool)> + Send + 'static,
        T: Send + 'static,
    {
        let listeners = self.listeners.clone();
        let user_id = user_id.to_owned();
        self.call(move |connection| {
            let result = connection.transaction().and_then(|transaction| {
                let outcome = work(&transaction)?;
                transaction.commit()?;
                Ok(outcome)
            });
            if !matches!(result, Ok((_, false))) {
                listeners.touch(&user_id);
            }
            result.map(|(value, _)| value)
        })
        .await
    }
}

/// Read one JSON document, if it is there.
pub(crate) fn read_document(
    connection: &Connection,
    name: &str,
) -> rusqlite::Result<Option<String>> {
    connection
        .query_row(
            "SELECT payload FROM documents WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )
        .optional()
}

/// Remove one JSON document, if it is there.
pub(crate) fn delete_document(connection: &Connection, name: &str) -> rusqlite::Result<()> {
    connection.execute("DELETE FROM documents WHERE name = ?1", params![name])?;
    Ok(())
}

pub(crate) fn write_document(
    connection: &Connection,
    name: &str,
    payload: &str,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO documents (name, payload) VALUES (?1, ?2)
         ON CONFLICT (name) DO UPDATE SET payload = excluded.payload",
        params![name, payload],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn readers_share_a_committed_snapshot_while_the_writer_is_busy() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("wal.db")).unwrap();
        db.transaction(|tx| write_document(tx, "test", "before"))
            .await
            .unwrap();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let writer = db.clone();
        let writing = tokio::spawn(async move {
            writer
                .transaction(move |tx| {
                    write_document(tx, "test", "after")?;
                    started.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(10)).unwrap();
                    Ok(())
                })
                .await
        });
        ready.await.unwrap();
        let read = || db.read(|conn| read_document(conn, "test"));
        let before = tokio::time::timeout(Duration::from_secs(5), read()).await;
        finish.send(()).unwrap();
        writing.await.unwrap().unwrap();
        assert_eq!(before.unwrap().unwrap().as_deref(), Some("before"));
        assert_eq!(read().await.unwrap().as_deref(), Some("after"));
        assert!(
            db.read(|conn| write_document(conn, "test", "forbidden"))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_read_then_write_waits_for_another_program_to_finish_writing() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("shared.db");
        let db = Database::open(&path).unwrap();
        db.transaction(|tx| write_document(tx, "test", "before"))
            .await
            .unwrap();
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        write_document(&other, "test", "theirs").unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            other.execute_batch("COMMIT").unwrap();
        });
        let seen = db
            .transaction(|tx| {
                let seen = read_document(tx, "test")?;
                write_document(tx, "test", "ours")?;
                Ok(seen)
            })
            .await
            .unwrap();
        release.join().unwrap();
        assert_eq!(seen.as_deref(), Some("theirs"));
    }

    #[tokio::test]
    async fn cancelled_reader_holds_restore_gate_until_worker_finishes() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("gate.db")).unwrap();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let reader = db.clone();
        let reading = tokio::spawn(async move {
            reader
                .read(move |_| {
                    started.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(10)).unwrap();
                    Ok(())
                })
                .await
        });
        ready.await.unwrap();
        reading.abort();
        let _ = reading.await;
        tokio::time::timeout(Duration::from_secs(5), db.read(|_| Ok(())))
            .await
            .unwrap()
            .unwrap();
        assert!(db.state_gate.try_write().is_err());
        finish.send(()).unwrap();
        let _restore = tokio::time::timeout(Duration::from_secs(5), db.quiesce_state())
            .await
            .unwrap();
    }
}

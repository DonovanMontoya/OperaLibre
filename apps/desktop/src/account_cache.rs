//! Per-account data kept on disk so downloaded books keep working without the server:
//! the signed-in user and the catalogue entries of downloaded books (to open the library when
//! the server is unreachable at startup), and progress checkpoints and finished/unfinished
//! choices the server hasn't accepted yet (sent again, in the order they were made, once it is
//! reachable).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::models::{AuthUser, Book, CompletionWritePayload, ProgressWritePayload};

/// The account a cache belongs to: the server and the username on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub server_url: String,
    pub username: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub user: Option<AuthUser>,
    /// Downloaded books only.
    pub books: Vec<Book>,
}

/// The newest unsent checkpoint per book.
pub type PendingProgress = BTreeMap<String, ProgressWritePayload>;

/// A finished or unfinished choice the server hasn't taken yet.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCompletion {
    /// When the choice was made, on the same clock as checkpoints' `sent_at_ms`, so the two
    /// kinds of write can be replayed in the order they happened.
    pub made_at_ms: u64,
    pub payload: CompletionWritePayload,
}

/// The newest unsent completion per book.
pub type PendingCompletions = BTreeMap<String, PendingCompletion>;

/// A kept write of either kind, for replaying them in order.
#[derive(Clone, Debug)]
pub enum PendingWrite {
    Progress(String, ProgressWritePayload),
    Completion(String, PendingCompletion),
}

impl PendingWrite {
    pub fn book_id(&self) -> &str {
        match self {
            Self::Progress(book_id, _) | Self::Completion(book_id, _) => book_id,
        }
    }

    pub fn made_at_ms(&self) -> u64 {
        match self {
            Self::Progress(_, payload) => payload.sent_at_ms,
            Self::Completion(_, pending) => pending.made_at_ms,
        }
    }
}

/// Serializes read-modify-write of the pending files between the UI thread and sync tasks.
static PENDING_LOCK: Mutex<()> = Mutex::new(());
/// Serializes catalogue writes: the UI thread saves it and sync tasks patch saved progress in.
static CATALOG_LOCK: Mutex<()> = Mutex::new(());

const CATALOG_FILE: &str = "catalog.json";
// Separate files, so a build that only knows checkpoints still reads its file.
const PENDING_FILE: &str = "pending-progress.json";
const COMPLETIONS_FILE: &str = "pending-completions.json";
/// Near-zero restarts a newer checkpoint would otherwise have replaced (see `queue_progress_in`).
const RESTARTS_FILE: &str = "pending-restarts.json";

/// The server's restart rule: an intentional seek below this many seconds clears a finished
/// choice (`PROGRESS_NEAR_ZERO_SECONDS` in `apps/server/src/progress.rs`).
pub const RESTART_NEAR_ZERO_SECONDS: f64 = 60.0;

/// Whether a checkpoint is a restart the server would treat as clearing "finished".
fn is_restart(checkpoint: &ProgressWritePayload) -> bool {
    checkpoint.intentional_seek && checkpoint.book_position_seconds < RESTART_NEAR_ZERO_SECONDS
}

fn lock(mutex: &'static Mutex<()>) -> std::sync::MutexGuard<'static, ()> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn account_dir(root: &Path, account: &Account) -> PathBuf {
    // FNV-1a: a stable, dependency-free folder name that doesn't put the URL or name on disk.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let key = format!(
        "{}\n{}",
        account.server_url.trim_end_matches('/'),
        account.username
    );
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    root.join("accounts").join(format!("{hash:016x}"))
}

fn root() -> Option<PathBuf> {
    crate::offline::offline_root()
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec(value) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

pub fn save_catalog(account: &Account, catalog: &Catalog) {
    if let Some(root) = root() {
        save_catalog_in(&root, account, catalog);
    }
}

pub fn load_catalog(account: &Account) -> Option<Catalog> {
    root().map(|root| load_catalog_in(&root, account))
}

/// Changes a downloaded book's saved catalogue entry in place, so offline startup sees progress
/// the server took after the catalogue was last saved. Books not in the catalogue are skipped.
pub fn update_catalog_book(account: &Account, book_id: &str, update: impl FnOnce(&mut Book)) {
    if let Some(root) = root() {
        update_catalog_book_in(&root, account, book_id, update);
    }
}

fn save_catalog_in(root: &Path, account: &Account, catalog: &Catalog) {
    let _guard = lock(&CATALOG_LOCK);
    write_json(&account_dir(root, account).join(CATALOG_FILE), catalog);
}

fn load_catalog_in(root: &Path, account: &Account) -> Catalog {
    let _guard = lock(&CATALOG_LOCK);
    read_json(&account_dir(root, account).join(CATALOG_FILE))
}

fn update_catalog_book_in(
    root: &Path,
    account: &Account,
    book_id: &str,
    update: impl FnOnce(&mut Book),
) {
    let _guard = lock(&CATALOG_LOCK);
    let path = account_dir(root, account).join(CATALOG_FILE);
    // Only an existing, readable catalogue is patched; a missing one stays missing.
    let Some(mut catalog) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Catalog>(&raw).ok())
    else {
        return;
    };
    let Some(book) = catalog.books.iter_mut().find(|b| b.id == book_id) else {
        return;
    };
    update(book);
    write_json(&path, &catalog);
}

/// Keeps a checkpoint the server didn't take, unless a newer one for that book is already kept.
pub fn queue_progress(account: &Account, book_id: &str, payload: &ProgressWritePayload) {
    if let Some(root) = root() {
        queue_progress_in(&root, account, book_id, payload);
    }
}

pub fn pending_progress(account: &Account) -> PendingProgress {
    root().map_or_else(PendingProgress::new, |root| pending_in(&root, account))
}

/// Drops kept checkpoints the server has now taken (or refused for good): those for `book_id`
/// sent no later than `sent_at_ms`.
pub fn settle_progress(account: &Account, book_id: &str, sent_at_ms: u64) {
    if let Some(root) = root() {
        settle_progress_in(&root, account, book_id, sent_at_ms);
    }
}

/// Keeps a finished/unfinished choice until the server takes it, unless a newer one for that
/// book is already kept.
pub fn queue_completion(account: &Account, book_id: &str, pending: &PendingCompletion) {
    if let Some(root) = root() {
        queue_completion_in(&root, account, book_id, pending);
    }
}

pub fn pending_completions(account: &Account) -> PendingCompletions {
    root().map_or_else(PendingCompletions::new, |root| {
        completions_in(&root, account)
    })
}

/// Drops the kept completion for `book_id` if it was made no later than `made_at_ms`.
pub fn settle_completion(account: &Account, book_id: &str, made_at_ms: u64) {
    if let Some(root) = root() {
        settle_completion_in(&root, account, book_id, made_at_ms);
    }
}

/// Every kept write, oldest first.
pub fn pending_writes(account: &Account) -> Vec<PendingWrite> {
    root().map_or_else(Vec::new, |root| pending_writes_in(&root, account))
}

fn pending_writes_in(root: &Path, account: &Account) -> Vec<PendingWrite> {
    let restarts: PendingProgress = {
        let _guard = lock(&PENDING_LOCK);
        read_json(&account_dir(root, account).join(RESTARTS_FILE))
    };
    let mut writes: Vec<PendingWrite> = pending_in(root, account)
        .into_iter()
        .chain(restarts)
        .map(|(book_id, payload)| PendingWrite::Progress(book_id, payload))
        .chain(
            completions_in(root, account)
                .into_iter()
                .map(|(book_id, pending)| PendingWrite::Completion(book_id, pending)),
        )
        .collect();
    writes.sort_by_key(PendingWrite::made_at_ms);
    writes
}

fn queue_progress_in(
    root: &Path,
    account: &Account,
    book_id: &str,
    payload: &ProgressWritePayload,
) {
    let _guard = lock(&PENDING_LOCK);
    let path = account_dir(root, account).join(PENDING_FILE);
    let mut pending: PendingProgress = read_json(&path);
    let mut payload = payload.clone();
    if let Some(kept) = pending.get(book_id) {
        if kept.sent_at_ms > payload.sent_at_ms {
            return;
        }
        // Only a seek near the start clears "finished" on the server, so a kept restart can't
        // be folded into a later position: it is kept on its own and sent first.
        if is_restart(kept) && !is_restart(&payload) {
            let restarts_path = account_dir(root, account).join(RESTARTS_FILE);
            let mut restarts: PendingProgress = read_json(&restarts_path);
            if restarts
                .get(book_id)
                .is_none_or(|older| older.sent_at_ms < kept.sent_at_ms)
            {
                restarts.insert(book_id.to_owned(), kept.clone());
                write_json(&restarts_path, &restarts);
            }
        }
        carry_seek_intent(kept, &mut payload);
    }
    pending.insert(book_id.to_owned(), payload);
    write_json(&path, &pending);
}

/// Copies the seek flags of a kept checkpoint the server hasn't taken onto a newer one for the
/// same book. The newer position follows the user's rewind, so without the flags the server would
/// refuse it as a regression and the rewind would be lost.
fn carry_seek_intent(kept: &ProgressWritePayload, payload: &mut ProgressWritePayload) {
    if kept.sent_at_ms <= payload.sent_at_ms {
        payload.intentional_seek |= kept.intentional_seek;
        payload.intentional_regression |= kept.intentional_regression;
    }
}

/// Adds the seek flags of an older kept checkpoint for `book_id` to `payload` before it is sent,
/// since sending it settles (drops) the kept one.
pub fn with_pending_seek_intent(
    account: &Account,
    book_id: &str,
    payload: &ProgressWritePayload,
) -> ProgressWritePayload {
    let mut payload = payload.clone();
    if let Some(kept) = pending_progress(account).get(book_id) {
        carry_seek_intent(kept, &mut payload);
    }
    payload
}

fn queue_completion_in(root: &Path, account: &Account, book_id: &str, pending: &PendingCompletion) {
    let _guard = lock(&PENDING_LOCK);
    let path = account_dir(root, account).join(COMPLETIONS_FILE);
    let mut kept: PendingCompletions = read_json(&path);
    let mut pending = pending.clone();
    if let Some(older) = kept.get(book_id) {
        if older.made_at_ms > pending.made_at_ms {
            return;
        }
        // A checkpoint kept from after the older choice (a restart, say) is newer than the
        // position that choice ended at, so that position is not carried past it.
        let checkpoints: PendingProgress =
            read_json(&account_dir(root, account).join(PENDING_FILE));
        let moved_since = checkpoints
            .get(book_id)
            .is_some_and(|checkpoint| checkpoint.sent_at_ms > older.made_at_ms);
        if !moved_since {
            carry_final_position(&older.payload, &mut pending.payload);
        }
    }
    kept.insert(book_id.to_owned(), pending);
    write_json(&path, &kept);
}

/// A newer choice replaces an unsent older one for the same book. If the older one carried the
/// position where the book ended and the newer one carries none (a later "mark as unfinished"),
/// keep that position so the server still gets it.
fn carry_final_position(older: &CompletionWritePayload, newer: &mut CompletionWritePayload) {
    if newer.track_id.is_none() && newer.position_seconds.is_none() {
        newer.track_id.clone_from(&older.track_id);
        newer.position_seconds = older.position_seconds;
        newer.book_position_seconds = older.book_position_seconds;
        newer.duration_seconds = older.duration_seconds;
        newer.tz_offset_minutes = newer.tz_offset_minutes.or(older.tz_offset_minutes);
    }
}

fn completions_in(root: &Path, account: &Account) -> PendingCompletions {
    let _guard = lock(&PENDING_LOCK);
    read_json(&account_dir(root, account).join(COMPLETIONS_FILE))
}

fn settle_completion_in(root: &Path, account: &Account, book_id: &str, made_at_ms: u64) {
    let _guard = lock(&PENDING_LOCK);
    let path = account_dir(root, account).join(COMPLETIONS_FILE);
    let mut kept: PendingCompletions = read_json(&path);
    if !kept
        .get(book_id)
        .is_some_and(|older| older.made_at_ms <= made_at_ms)
    {
        return;
    }
    kept.remove(book_id);
    if kept.is_empty() {
        let _ = std::fs::remove_file(path);
    } else {
        write_json(&path, &kept);
    }
}

fn pending_in(root: &Path, account: &Account) -> PendingProgress {
    let _guard = lock(&PENDING_LOCK);
    read_json(&account_dir(root, account).join(PENDING_FILE))
}

fn settle_progress_in(root: &Path, account: &Account, book_id: &str, sent_at_ms: u64) {
    let _guard = lock(&PENDING_LOCK);
    let dir = account_dir(root, account);
    drop_kept_checkpoint(&dir.join(PENDING_FILE), book_id, sent_at_ms);
    drop_kept_checkpoint(&dir.join(RESTARTS_FILE), book_id, sent_at_ms);
}

/// Removes `book_id`'s checkpoint from one pending file if it was sent no later than
/// `sent_at_ms`. Call with `PENDING_LOCK` held.
fn drop_kept_checkpoint(path: &Path, book_id: &str, sent_at_ms: u64) {
    let mut pending: PendingProgress = read_json(path);
    if !pending
        .get(book_id)
        .is_some_and(|kept| kept.sent_at_ms <= sent_at_ms)
    {
        return;
    }
    pending.remove(book_id);
    if pending.is_empty() {
        let _ = std::fs::remove_file(path);
    } else {
        write_json(path, &pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "operalibre-account-cache-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn account(username: &str) -> Account {
        Account {
            server_url: "https://books.example/".into(),
            username: username.into(),
        }
    }

    fn checkpoint(position: f64, sent_at_ms: u64) -> ProgressWritePayload {
        ProgressWritePayload {
            track_id: "t1".into(),
            position_seconds: position,
            book_position_seconds: position,
            duration_seconds: None,
            sent_at_ms,
            intentional_seek: false,
            intentional_regression: false,
            tz_offset_minutes: 0,
            speed: 1.0,
            client: "test".into(),
        }
    }

    #[test]
    fn keeps_the_newest_unsent_checkpoint_per_book_and_account() {
        let root = scratch("pending");
        let (a, b) = (account("ada"), account("bo"));
        queue_progress_in(&root, &a, "book", &checkpoint(10.0, 100));
        queue_progress_in(&root, &a, "book", &checkpoint(40.0, 300));
        queue_progress_in(&root, &a, "book", &checkpoint(20.0, 200));
        let pending = pending_in(&root, &a);
        assert_eq!(pending["book"].book_position_seconds, 40.0);
        assert!(pending_in(&root, &b).is_empty(), "other accounts see none");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_offline_rewind_survives_later_checkpoints() {
        let root = scratch("rewind");
        let a = account("ada");
        let rewind = ProgressWritePayload {
            intentional_seek: true,
            intentional_regression: true,
            ..checkpoint(120.0, 100)
        };
        queue_progress_in(&root, &a, "book", &rewind);
        queue_progress_in(&root, &a, "book", &checkpoint(140.0, 200));
        let kept = &pending_in(&root, &a)["book"];
        assert_eq!(kept.book_position_seconds, 140.0);
        assert!(kept.intentional_seek && kept.intentional_regression);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_kept_restart_survives_listening_past_the_restart_window() {
        let root = scratch("restart");
        let a = account("ada");
        let restart = ProgressWritePayload {
            intentional_seek: true,
            intentional_regression: true,
            ..checkpoint(0.0, 100)
        };
        queue_progress_in(&root, &a, "book", &restart);
        queue_progress_in(&root, &a, "book", &checkpoint(300.0, 200));
        queue_progress_in(&root, &a, "book", &checkpoint(400.0, 300));
        let writes: Vec<(u64, f64)> = pending_writes_in(&root, &a)
            .iter()
            .map(|w| match w {
                PendingWrite::Progress(_, c) => (c.sent_at_ms, c.book_position_seconds),
                PendingWrite::Completion(..) => unreachable!(),
            })
            .collect();
        assert_eq!(
            writes,
            [(100, 0.0), (300, 400.0)],
            "restart first, then the newest"
        );

        // Sending the restart settles only it; the later checkpoint stays.
        settle_progress_in(&root, &a, "book", 100);
        assert_eq!(pending_writes_in(&root, &a).len(), 1);
        settle_progress_in(&root, &a, "book", 300);
        assert!(pending_writes_in(&root, &a).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settling_drops_only_checkpoints_the_server_has_seen() {
        let root = scratch("settle");
        let a = account("ada");
        queue_progress_in(&root, &a, "book", &checkpoint(40.0, 300));
        settle_progress_in(&root, &a, "book", 200);
        assert_eq!(
            pending_in(&root, &a).len(),
            1,
            "an older write settles nothing"
        );
        settle_progress_in(&root, &a, "book", 300);
        assert!(pending_in(&root, &a).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    fn completion(finished: bool, position: Option<f64>, made_at_ms: u64) -> PendingCompletion {
        PendingCompletion {
            made_at_ms,
            payload: CompletionWritePayload {
                finished,
                track_id: position.map(|_| "t9".to_owned()),
                position_seconds: position,
                book_position_seconds: position,
                duration_seconds: None,
                tz_offset_minutes: Some(0),
            },
        }
    }

    #[test]
    fn keeps_the_newest_completion_and_the_position_the_book_ended_at() {
        let root = scratch("completion");
        let a = account("ada");
        queue_completion_in(&root, &a, "book", &completion(true, Some(3600.0), 100));
        queue_completion_in(&root, &a, "book", &completion(false, None, 200));
        queue_completion_in(&root, &a, "book", &completion(true, None, 150));
        let kept = &completions_in(&root, &a)["book"];
        assert_eq!(kept.made_at_ms, 200);
        assert!(!kept.payload.finished, "the newer choice wins");
        assert_eq!(kept.payload.position_seconds, Some(3600.0));
        assert_eq!(kept.payload.track_id.as_deref(), Some("t9"));

        // Not carried past a checkpoint kept after it.
        let b = account("bo");
        queue_completion_in(&root, &b, "book", &completion(true, Some(3600.0), 100));
        queue_progress_in(&root, &b, "book", &checkpoint(5.0, 150));
        queue_completion_in(&root, &b, "book", &completion(true, None, 200));
        assert_eq!(
            completions_in(&root, &b)["book"].payload.position_seconds,
            None
        );

        settle_completion_in(&root, &a, "book", 150);
        assert_eq!(
            completions_in(&root, &a).len(),
            1,
            "an older send settles nothing"
        );
        settle_completion_in(&root, &a, "book", 200);
        assert!(completions_in(&root, &a).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn saved_progress_patches_only_downloaded_catalogue_books() {
        let root = scratch("catalog-patch");
        let a = account("ada");
        let books: Vec<Book> = crate::demo::demo_books().into_iter().take(2).collect();
        let (kept, absent) = (books[0].id.clone(), books[1].id.clone());
        update_catalog_book_in(&root, &a, &kept, |_| panic!("no catalogue yet"));
        save_catalog_in(
            &root,
            &a,
            &Catalog {
                user: None,
                books: books[..1].to_vec(),
            },
        );
        update_catalog_book_in(&root, &a, &kept, |book| book.title = "patched".into());
        update_catalog_book_in(&root, &a, &absent, |_| panic!("not downloaded"));
        let loaded = load_catalog_in(&root, &a);
        assert_eq!(loaded.books.len(), 1);
        assert_eq!(loaded.books[0].title, "patched");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn catalog_round_trips_per_account() {
        let root = scratch("catalog");
        let a = account("ada");
        assert!(load_catalog_in(&root, &a).books.is_empty());
        let catalog = Catalog {
            user: None,
            books: crate::demo::demo_books().into_iter().take(2).collect(),
        };
        save_catalog_in(&root, &a, &catalog);
        let loaded = load_catalog_in(&root, &a);
        assert_eq!(loaded.books.len(), 2);
        assert_eq!(loaded.books[0].id, catalog.books[0].id);
        assert!(load_catalog_in(&root, &account("bo")).books.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}

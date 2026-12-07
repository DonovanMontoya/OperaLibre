//! Per-account data kept on disk so downloaded books keep working without the server:
//! the signed-in user and the catalogue entries of downloaded books (to open the library when
//! the server is unreachable at startup), and progress checkpoints the server hasn't accepted
//! yet (sent again once it is reachable).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::models::{AuthUser, Book, ProgressWritePayload};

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

/// Serializes read-modify-write of the pending file between the UI thread and sync tasks.
static PENDING_LOCK: Mutex<()> = Mutex::new(());

const CATALOG_FILE: &str = "catalog.json";
const PENDING_FILE: &str = "pending-progress.json";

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

fn save_catalog_in(root: &Path, account: &Account, catalog: &Catalog) {
    write_json(&account_dir(root, account).join(CATALOG_FILE), catalog);
}

fn load_catalog_in(root: &Path, account: &Account) -> Catalog {
    read_json(&account_dir(root, account).join(CATALOG_FILE))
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

fn queue_progress_in(
    root: &Path,
    account: &Account,
    book_id: &str,
    payload: &ProgressWritePayload,
) {
    let _guard = PENDING_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = account_dir(root, account).join(PENDING_FILE);
    let mut pending: PendingProgress = read_json(&path);
    let mut payload = payload.clone();
    if let Some(kept) = pending.get(book_id) {
        if kept.sent_at_ms > payload.sent_at_ms {
            return;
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

fn pending_in(root: &Path, account: &Account) -> PendingProgress {
    let _guard = PENDING_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    read_json(&account_dir(root, account).join(PENDING_FILE))
}

fn settle_progress_in(root: &Path, account: &Account, book_id: &str, sent_at_ms: u64) {
    let _guard = PENDING_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = account_dir(root, account).join(PENDING_FILE);
    let mut pending: PendingProgress = read_json(&path);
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
        write_json(&path, &pending);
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

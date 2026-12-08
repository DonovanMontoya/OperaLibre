use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineManifest {
    pub book_id: String,
    pub track_files: Vec<String>,
    pub has_reading_file: bool,
    pub has_sync_file: bool,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct OfflineStore {
    pub downloaded_ids: HashSet<String>,
    pub total_bytes_by_book: HashMap<String, u64>,
    /// Active download progress `0.0..=1.0` per book ID.
    pub downloading: HashMap<String, f32>,
}

impl OfflineStore {
    pub fn scan_disk() -> Self {
        let mut store = Self::default();
        let Some(root) = offline_root() else {
            return store;
        };
        let Ok(entries) = std::fs::read_dir(root) else {
            return store;
        };
        for entry in entries.flatten() {
            let manifest_path = entry.path().join("manifest.json");
            if let Ok(raw) = std::fs::read_to_string(&manifest_path)
                && let Ok(manifest) = serde_json::from_str::<OfflineManifest>(&raw)
            {
                store.downloaded_ids.insert(manifest.book_id.clone());
                store
                    .total_bytes_by_book
                    .insert(manifest.book_id, manifest.total_bytes);
            }
        }
        store
    }

    pub fn is_downloaded(&self, book_id: &str) -> bool {
        self.downloaded_ids.contains(book_id)
    }

    pub fn progress(&self, book_id: &str) -> Option<f32> {
        self.downloading.get(book_id).copied()
    }
}

#[cfg(test)]
thread_local! {
    /// A scratch folder a test can point the offline store at; tests otherwise get none.
    pub static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub fn offline_root() -> Option<PathBuf> {
    #[cfg(test)]
    {
        TEST_ROOT.with(|root| root.borrow().clone())
    }
    #[cfg(not(test))]
    offline_root_on_disk()
}

#[cfg(not(test))]
fn offline_root_on_disk() -> Option<PathBuf> {
    if rune::is_headless() {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("OperaLibreDesktop")
                .join("offline"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("OperaLibreDesktop")
                .join("offline"),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("operalibre-desktop")
                .join("offline"),
        )
    }
}

fn safe_book_key(book_id: &str) -> String {
    book_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn book_dir(book_id: &str) -> Option<PathBuf> {
    Some(offline_root()?.join(safe_book_key(book_id)))
}

pub fn local_track_file_url(book_id: &str, track_index: usize) -> Option<String> {
    let dir = book_dir(book_id)?;
    let raw = std::fs::read_to_string(dir.join("manifest.json")).ok()?;
    let manifest: OfflineManifest = serde_json::from_str(&raw).ok()?;
    let file_name = manifest.track_files.get(track_index)?;
    let path = dir.join(file_name);
    path.is_file().then(|| format!("file://{}", path.display()))
}

/// Writes a book's manifest through a temporary file, so a failed write (a full disk) leaves no
/// half-written manifest that looks like a finished download.
pub fn write_manifest(dir: &std::path::Path, manifest: &OfflineManifest) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(manifest).map_err(|e| e.to_string())?;
    let tmp = dir.join("manifest.json.tmp");
    std::fs::write(&tmp, json)
        .and_then(|()| std::fs::rename(&tmp, dir.join("manifest.json")))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
}

type CancelFlag = std::sync::Arc<std::sync::atomic::AtomicBool>;

/// Download workers still running, by book, with the flag that asks each one to stop.
static ACTIVE_DOWNLOADS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, CancelFlag>>> =
    std::sync::LazyLock::new(Default::default);

fn active_downloads() -> std::sync::MutexGuard<'static, HashMap<String, CancelFlag>> {
    ACTIVE_DOWNLOADS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A book's claim on its offline folder while one worker downloads into it. Dropping it frees
/// the book for the next download.
pub struct DownloadSlot {
    book_id: String,
    cancel: CancelFlag,
}

impl DownloadSlot {
    /// Whether sign-out asked this download to stop.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for DownloadSlot {
    fn drop(&mut self) {
        let mut active = active_downloads();
        if active
            .get(&self.book_id)
            .is_some_and(|flag| std::sync::Arc::ptr_eq(flag, &self.cancel))
        {
            active.remove(&self.book_id);
        }
    }
}

/// Claims `book_id`'s folder for a new download. `None` while an earlier worker for that book is
/// still running, since two workers share the folder and its `.part` files.
pub fn claim_download(book_id: &str) -> Option<DownloadSlot> {
    let mut active = active_downloads();
    if active.contains_key(book_id) {
        return None;
    }
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    active.insert(book_id.to_owned(), cancel.clone());
    Some(DownloadSlot {
        book_id: book_id.to_owned(),
        cancel,
    })
}

/// Asks every running download to stop after its current file.
pub fn cancel_all_downloads() {
    for flag in active_downloads().values() {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub fn remove_offline_book(book_id: &str) -> Result<(), String> {
    let Some(dir) = book_dir(book_id) else {
        return Ok(());
    };
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("Could not remove offline copy: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_that_cannot_be_written_is_reported() {
        let dir = std::env::temp_dir().join(format!("operalibre-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let manifest = OfflineManifest {
            book_id: "b".into(),
            track_files: vec!["track_000.mp3".into()],
            has_reading_file: false,
            has_sync_file: false,
            total_bytes: 1,
        };
        assert!(
            write_manifest(&dir, &manifest).is_err(),
            "no folder to write into"
        );
        std::fs::create_dir_all(&dir).unwrap();
        write_manifest(&dir, &manifest).unwrap();
        assert!(dir.join("manifest.json").is_file());
        assert!(!dir.join("manifest.json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_book_has_one_download_until_the_earlier_worker_stops() {
        let first = claim_download("slot-test-book").expect("free book");
        assert!(
            claim_download("slot-test-book").is_none(),
            "a retry must wait for the running worker"
        );
        assert!(!first.cancelled());
        cancel_all_downloads();
        assert!(first.cancelled());
        drop(first);
        let again = claim_download("slot-test-book").expect("freed when the worker stops");
        assert!(!again.cancelled());
    }
}

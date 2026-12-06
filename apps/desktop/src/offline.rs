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

pub fn local_reading_bytes(book_id: &str, sync_map: bool) -> Option<Vec<u8>> {
    let dir = book_dir(book_id)?;
    let path = if sync_map {
        dir.join("sync.json")
    } else {
        dir.join("reading.bin")
    };
    std::fs::read(path).ok()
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

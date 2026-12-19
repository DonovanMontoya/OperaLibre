pub mod achievements;
mod events;
mod soundtrack;
pub mod story;
mod video;
pub mod wrapped;

use crate::{
    api,
    models::{Book, ProfileRecentBook, ProfileStats},
    state::{AppState, update_for_session},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct History {
    reporter: events::Reporter,
    pub selected_day: Option<String>,
    pub earned: Option<bool>,
    pub cached_at: Option<u64>,
    pub device_only: bool,
    pub error: Option<String>,
    pub loading: bool,
    pub review: Option<Result<story::Story, String>>,
    pub invitation: Option<wrapped::Summary>,
    checked_year: Option<i32>,
    pub fetching_year: Option<i32>,
    pub slide: usize,
}

#[derive(Deserialize, Serialize)]
struct Snapshot {
    at: u64,
    stats: ProfileStats,
}

fn cache_path(root: &Path, server: &str, user: &str) -> PathBuf {
    let key = Sha256::digest(format!("{server}\0{user}"));
    root.join("history").join(format!("{key:x}.json"))
}

fn save(path: &Path, snapshot: &Snapshot) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec(snapshot)?)?;
    fs::rename(tmp, path)
}

fn device_stats(books: &[Book]) -> ProfileStats {
    let mut recent: Vec<_> = books
        .iter()
        .filter(|b| b.is_in_progress() || b.is_finished())
        .collect();
    recent.sort_by_key(|book| std::cmp::Reverse(book.progress_updated_ms()));
    let hours = |book: &Book| book.position_seconds().max(0.) / 3600.;
    ProfileStats {
        books_finished: recent.iter().filter(|b| b.is_finished()).count() as u64,
        total_hours_read: recent.iter().map(|book| hours(book)).sum(),
        last_listened_at: recent
            .first()
            .and_then(|b| b.progress.as_ref())
            .map(|p| p.updated_at.clone()),
        recent_books: recent
            .into_iter()
            .take(8)
            .map(|b| ProfileRecentBook {
                id: b.id.clone(),
                title: b.title.clone(),
                cover_art_url: b.cover_art_url.clone(),
                hours_read: hours(b),
                finished: b.is_finished(),
                updated_at: b
                    .progress
                    .as_ref()
                    .map_or_else(String::new, |p| p.updated_at.clone()),
            })
            .collect(),
        ..Default::default()
    }
}

impl AppState {
    pub fn load_history(&mut self) {
        if self.demo_mode {
            self.refresh_stats();
            return;
        }
        if self.sources.active() {
            self.history.device_only = true;
            self.stats = Some(device_stats(&self.books));
            return;
        }
        if self.history.loading {
            return;
        }
        let (Some(session), Some(user), Some(handle)) =
            (self.session.clone(), &self.user, self.handle.clone())
        else {
            return;
        };
        let path = crate::offline::offline_root()
            .map(|root| cache_path(&root, &session.normalized_base(), &user.id));
        self.history.loading = true;
        self.history.error = None;
        let epoch = self.auth_epoch;
        let _ = rune::task::spawn("operalibre history", move || {
            let result = api::get_profile_stats(&session);
            let offline = matches!(&result,Err(err) if err.starts_with("Could not fetch stats:") || err.starts_with("Failed reading server response:"));
            let cached: Option<Snapshot> = path
                .as_ref()
                .filter(|_| offline)
                .and_then(|p| fs::read(p).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok());
            if let (Ok(stats), Some(path)) = (&result, &path) {
                let _ = save(
                    path,
                    &Snapshot {
                        at: api::now_unix_ms(),
                        stats: stats.clone(),
                    },
                );
            }
            update_for_session(&handle, session, move |s, _| {
                if epoch != s.auth_epoch {
                    return;
                }
                s.history.loading = false;
                s.history.device_only = false;
                s.history.cached_at = None;
                match result {
                    Ok(stats) => s.stats = Some(stats),
                    Err(_) if offline => {
                        if let Some(snapshot) = cached {
                            s.history.cached_at = Some(snapshot.at);
                            s.stats = Some(snapshot.stats);
                        } else {
                            s.history.device_only = true;
                            s.stats = Some(device_stats(&s.books));
                        }
                    }
                    Err(error) => s.history.error = Some(error),
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_history_is_scoped_to_the_server_and_reader() {
        let root = std::env::temp_dir().join(format!(
            "rune-stats-{}-{}",
            std::process::id(),
            api::now_unix_ms()
        ));
        let path = cache_path(&root, "https://one", "reader");
        save(
            &path,
            &Snapshot {
                at: 10,
                stats: crate::demo::demo_stats(),
            },
        )
        .unwrap();
        let snapshot: Snapshot = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(snapshot.stats.books_finished, 14);
        assert!(!cache_path(&root, "https://one", "other").exists());
        assert!(!cache_path(&root, "https://two", "reader").exists());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn offline_positions_do_not_imply_streaks() {
        let books=serde_json::from_value::<Vec<Book>>(serde_json::json!([
            {"id":"a","title":"One","progress":{"status":"finished","bookPositionSeconds":3600,"updatedAt":"1720000000"}},
            {"id":"b","title":"Two","progress":{"status":"inProgress","bookPositionSeconds":1800,"updatedAt":"1730000000123"}},
            {"id":"c","title":"New"}
        ])).unwrap();
        let stats = device_stats(&books);
        assert_eq!(stats.recent_books[0].id, "b");
        assert_eq!(stats.total_hours_read, 1.5);
        assert_eq!(stats.books_finished, 1);
        assert!(stats.streak_calendar.is_empty());
    }
}

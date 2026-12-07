//! Listener actions from Settings and the book page: the Up next queue, account preferences and
//! offline downloads.

use crate::account_api;
use crate::state::{AppState, update_for_session};

impl AppState {
    pub fn queue_add(&mut self, book_id: String) {
        if !self.prefs.queue_book_ids.contains(&book_id) {
            self.prefs.queue_book_ids.push(book_id);
            self.persist_prefs();
            self.show_toast("Added to Up next queue", false);
        } else {
            self.show_toast("Already in Up next queue", false);
        }
    }

    pub fn queue_remove(&mut self, book_id: &str) {
        self.prefs.queue_book_ids.retain(|id| id != book_id);
        self.persist_prefs();
    }

    pub fn queue_move(&mut self, index: usize, delta: isize) {
        let len = self.prefs.queue_book_ids.len();
        let target = index as isize + delta;
        if index < len && target >= 0 && (target as usize) < len {
            self.prefs.queue_book_ids.swap(index, target as usize);
            self.persist_prefs();
        }
    }

    pub fn update_progress_sharing(
        &mut self,
        share_progress: bool,
        announce_finishes: bool,
        notify_finishes: bool,
    ) {
        if let Some(u) = &mut self.user {
            u.share_progress = Some(share_progress);
            u.announce_finishes = Some(announce_finishes);
            u.notify_finishes = Some(notify_finishes);
        }
        if self.demo_mode {
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre sharing prefs", move || {
            let res = account_api::update_progress_sharing(
                &session,
                share_progress,
                announce_finishes,
                notify_finishes,
            );
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(user) => s.user = Some(user),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn change_own_password(&mut self) {
        let current = self.current_pw_input.text.clone();
        let new_pw = self.new_own_pw_input.text.clone();
        if current.is_empty() || new_pw.len() < 4 {
            self.show_toast(
                "Enter your current password and a new password (4+ chars)",
                true,
            );
            return;
        }
        if self.demo_mode {
            self.current_pw_input = rune::TextEdit::new("");
            self.new_own_pw_input = rune::TextEdit::new("");
            self.show_toast("Password updated", false);
            return;
        }
        let (Some(session), Some(handle), Some(user_id)) = (
            self.session.clone(),
            self.handle.clone(),
            self.user.as_ref().map(|u| u.id.clone()),
        ) else {
            return;
        };
        let _ = rune::task::spawn("operalibre change pw", move || {
            let res = account_api::change_own_password(&session, &user_id, &current, &new_pw);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.current_pw_input = rune::TextEdit::new("");
                    s.new_own_pw_input = rune::TextEdit::new("");
                    s.show_toast("Password updated", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn download_book_offline(&mut self, book_id: &str) {
        let Some(book) = self.book_by_id(book_id).cloned() else {
            return;
        };
        if self.offline.is_downloaded(book_id) || self.offline.downloading.contains_key(book_id) {
            return;
        }
        if self.demo_mode {
            self.offline.downloaded_ids.insert(book.id.clone());
            self.offline
                .total_bytes_by_book
                .insert(book.id.clone(), 168_000_000);
            self.show_toast(
                format!("Saved “{}” for offline listening", book.title),
                false,
            );
            return;
        }
        let (Some(session), Some(handle), Some(dir)) = (
            self.session.clone(),
            self.handle.clone(),
            crate::offline::book_dir(&book.id),
        ) else {
            return;
        };
        let Some(slot) = crate::offline::claim_download(&book.id) else {
            self.show_toast(
                format!(
                    "Still stopping the earlier download of “{}”. Try again in a moment.",
                    book.title
                ),
                true,
            );
            return;
        };
        let bid = book.id.clone();
        self.offline.downloading.insert(bid.clone(), 0.02);
        self.show_toast(
            format!("Downloading “{}” for offline use…", book.title),
            false,
        );
        let _ = rune::task::spawn("operalibre offline download", move || {
            let total_steps = book.tracks.len();
            let mut done = 0usize;
            let mut total_bytes = 0u64;
            let mut track_files = Vec::new();

            for (i, track) in book.tracks.iter().enumerate() {
                if slot.cancelled() {
                    // Signed out: the account's state is gone, so just drop the partial copy.
                    let _ = crate::offline::remove_offline_book(&bid);
                    return;
                }
                let ext = std::path::Path::new(&track.file_name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("m4b");
                let fname = format!("track_{i:03}.{ext}");
                let result = session
                    .resolve_media_url(&track.stream_url)
                    .ok_or_else(|| "This track is not on the signed-in server".to_owned())
                    .and_then(|url| {
                        account_api::download_stream_to_file(&session, &url, &dir.join(&fname))
                    });
                match result {
                    Ok(bytes) => {
                        total_bytes += bytes;
                        track_files.push(fname);
                        done += 1;
                        let frac = (done as f32 / total_steps.max(1) as f32).clamp(0.05, 0.98);
                        let bid_p = bid.clone();
                        update_for_session(&handle, session.clone(), move |s, _| {
                            s.offline.downloading.insert(bid_p, frac);
                        });
                    }
                    Err(e) => {
                        let _ = crate::offline::remove_offline_book(&bid);
                        let bid_e = bid.clone();
                        update_for_session(&handle, session.clone(), move |s, _| {
                            s.offline.downloading.remove(&bid_e);
                            s.show_toast(e, true);
                        });
                        return;
                    }
                }
            }

            if slot.cancelled() {
                let _ = crate::offline::remove_offline_book(&bid);
                return;
            }
            let manifest = crate::offline::OfflineManifest {
                book_id: bid.clone(),
                track_files,
                // Kept so manifests stay readable by builds that also save the ebook.
                has_reading_file: false,
                has_sync_file: false,
                total_bytes,
            };
            if let Ok(json) = serde_json::to_string_pretty(&manifest) {
                let _ = std::fs::write(dir.join("manifest.json"), json);
            }
            let title = book.title.clone();
            update_for_session(&handle, session.clone(), move |s, _| {
                s.offline.downloading.remove(&bid);
                s.offline.downloaded_ids.insert(bid.clone());
                s.save_offline_catalog();
                s.offline.total_bytes_by_book.insert(bid, total_bytes);
                s.show_toast(format!("Downloaded “{title}” for offline playback"), false);
            });
        });
    }

    pub fn remove_offline_book(&mut self, book_id: &str) {
        if !self.demo_mode
            && let Err(e) = crate::offline::remove_offline_book(book_id)
        {
            self.show_toast(e, true);
            return;
        }
        self.offline.downloaded_ids.remove(book_id);
        self.save_offline_catalog();
        self.offline.total_bytes_by_book.remove(book_id);
        self.show_toast("Removed offline copy", false);
    }

    pub fn set_color_vision(&mut self, mode: &str) {
        self.prefs.color_vision = mode.to_owned();
        self.persist_prefs();
    }

    pub fn set_avatar(&mut self, avatar: Option<&str>) {
        let av = avatar.map(str::to_owned);
        if let Some(u) = &mut self.user {
            u.avatar = av.clone();
        }
        if self.demo_mode {
            self.show_toast("Updated reader emblem", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre avatar", move || {
            let res = account_api::update_avatar(&session, av.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(user) => {
                    s.user = Some(user);
                    s.show_toast("Updated reader emblem", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }
}

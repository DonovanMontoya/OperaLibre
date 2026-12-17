//! Listener actions from Settings and the book page: the Up next queue, account preferences and
//! offline downloads.

use crate::admin_api;
use crate::progress_queue::SETTINGS;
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
        self.sharing_write_seq += 1;
        let seq = self.sharing_write_seq;
        // Each write sends all three switches, so sending them in order leaves the server with
        // the newest choice.
        SETTINGS.submit(move || {
            let res = admin_api::update_progress_sharing(
                &session,
                share_progress,
                announce_finishes,
                notify_finishes,
            );
            update_for_session(&handle, session.clone(), move |s, _| {
                // A reply to an older write would put back switches changed since.
                if seq != s.sharing_write_seq {
                    return;
                }
                match res {
                    Ok(user) => s.apply_sharing_reply(&user),
                    Err(e) => s.show_toast(e, true),
                }
            });
        });
    }

    /// Takes the sharing switches from the server's reply. Only those: the rest of the account
    /// snapshot can be older than an emblem change made while the request was in flight.
    fn apply_sharing_reply(&mut self, reply: &crate::models::AuthUser) {
        if let Some(user) = &mut self.user {
            user.share_progress = reply.share_progress;
            user.announce_finishes = reply.announce_finishes;
            user.notify_finishes = reply.notify_finishes;
        }
    }

    pub fn change_own_password(&mut self) {
        let current = self.admin.current_pw_input.text.clone();
        let new_pw = self.admin.new_own_pw_input.text.clone();
        if current.is_empty() {
            self.show_toast("Enter your current password", true);
            return;
        }
        if let Err(problem) = check_new_password(&new_pw) {
            self.show_toast(problem, true);
            return;
        }
        if self.demo_mode {
            self.admin.current_pw_input = rune::TextEdit::new("");
            self.admin.new_own_pw_input = rune::TextEdit::new("");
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
            let res = admin_api::change_own_password(&session, &user_id, &current, &new_pw);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.admin.current_pw_input = rune::TextEdit::new("");
                    s.admin.new_own_pw_input = rune::TextEdit::new("");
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
        if self.download_source(&book) {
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
        let Some(account) = self.account() else {
            return;
        };
        let cover = book.cover_art_url.clone().and_then(|url| {
            crate::downloads::cover_path(&account, &book.id, &url).map(|path| (url, path))
        });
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
            let total_steps = book.tracks.len()
                + usize::from(book.reading_file.is_some())
                + usize::from(book.sync_file.is_some());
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
                    .filter(|e| {
                        e.len() <= 8
                            && e.bytes().all(|c| c.is_ascii_alphanumeric())
                            && !matches!(*e, "partial" | "checkpoint")
                    })
                    .unwrap_or("m4b");
                let fname = format!("track_{i:03}.{ext}");
                let result = crate::downloads::track(
                    &session,
                    &account,
                    &bid,
                    track,
                    &dir.join(&fname),
                    || slot.cancelled(),
                );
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
                        if slot.cancelled() {
                            let _ = crate::offline::remove_offline_book(&bid);
                            return;
                        }
                        let bid_e = bid.clone();
                        update_for_session(&handle, session.clone(), move |s, _| {
                            s.offline.downloading.remove(&bid_e);
                            s.show_toast(e, true);
                        });
                        return;
                    }
                }
            }

            let result = (|| {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                for (needed, sync, name) in [
                    (book.reading_file.is_some(), false, "reading.bin"),
                    (book.sync_file.is_some(), true, "sync.json"),
                ] {
                    if needed && !slot.cancelled() {
                        let bytes = crate::api::get_reader_file(&session, &bid, sync)?;
                        std::fs::write(dir.join(name), &bytes).map_err(|e| e.to_string())?;
                        total_bytes += bytes.len() as u64;
                    }
                }
                if slot.cancelled() {
                    return Err("Cancelled".to_owned());
                }
                if let Some((url, path)) = cover
                    && !path.is_file()
                {
                    let _ = crate::downloads::cover(Some(&path), false, || {
                        crate::api::fetch_cover_bytes(&session, &url)
                    });
                }
                if slot.cancelled() {
                    return Err("Cancelled".into());
                }
                crate::offline::write_manifest(
                    &dir,
                    &crate::offline::OfflineManifest {
                        book_id: bid.clone(),
                        track_files,
                        has_reading_file: book.reading_file.is_some(),
                        has_sync_file: book.sync_file.is_some(),
                        total_bytes,
                    },
                )
            })();
            if let Err(e) = result {
                if slot.cancelled() {
                    let _ = crate::offline::remove_offline_book(&bid);
                    return;
                }
                let message = format!("Couldn't finish downloading “{}”: {e}", book.title);
                update_for_session(&handle, session.clone(), move |s, _| {
                    s.offline.downloading.remove(&bid);
                    s.show_toast(message, true);
                });
                return;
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
        if self.sources.local {
            return;
        }
        if !self.demo_mode
            && let Err(e) = crate::offline::remove_offline_book(book_id)
        {
            self.show_toast(e, true);
            return;
        }
        self.offline.downloaded_ids.remove(book_id);
        self.save_jellyfin_catalog();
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
        SETTINGS.submit(move || {
            let res = admin_api::update_avatar(&session, av.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(user) => {
                    // Only the emblem: the rest of this snapshot can be older than a sharing
                    // switch flipped while it was in flight. A reply to an emblem choice
                    // replaced since is skipped.
                    if let Some(current) = &mut s.user
                        && current.avatar == av
                    {
                        current.avatar = user.avatar;
                    }
                    s.show_toast("Updated reader emblem", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }
}

/// The server's password length rule (`MIN_PASSWORD_CHARS`/`MAX_PASSWORD_CHARS` in
/// `apps/server/src/auth.rs`), counted in characters as the server counts them.
const MIN_PASSWORD_CHARS: usize = 12;
const MAX_PASSWORD_CHARS: usize = 1_024;

pub(crate) fn check_new_password(password: &str) -> Result<(), String> {
    let length = password.chars().count();
    if length < MIN_PASSWORD_CHARS {
        Err(format!(
            "Choose a new password of at least {MIN_PASSWORD_CHARS} characters"
        ))
    } else if length > MAX_PASSWORD_CHARS {
        Err(format!(
            "Choose a new password of at most {MAX_PASSWORD_CHARS} characters"
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::check_new_password;
    use crate::state::AppState;

    #[test]
    fn a_sharing_reply_changes_only_the_sharing_switches() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let user = state.user.as_mut().unwrap();
        user.avatar = Some("newer-emblem".into());
        user.share_progress = Some(true);
        let mut reply = user.clone();
        reply.avatar = Some("older-emblem".into());
        reply.share_progress = Some(false);
        state.apply_sharing_reply(&reply);
        let user = state.user.as_ref().unwrap();
        assert_eq!(user.share_progress, Some(false));
        assert_eq!(user.avatar.as_deref(), Some("newer-emblem"));
    }

    #[test]
    fn new_passwords_follow_the_server_length_rule() {
        for (length, accepted) in [(11, false), (12, true), (1_024, true), (1_025, false)] {
            for letter in ["a", "é"] {
                assert_eq!(check_new_password(&letter.repeat(length)).is_ok(), accepted);
            }
        }
    }
}

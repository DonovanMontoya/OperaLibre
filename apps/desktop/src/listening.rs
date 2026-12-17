use crate::{
    admin_api::{auth_get, auth_post_json, auth_put_json},
    api::{self, Session},
    models::{Clip, FinishFeed},
    state::{AppState, update_for_session},
    theme::{Palette, ty},
    views::secondary_button,
};
use rune::{El, TextEdit, row, text, text_input};
use serde_json::json;
use std::collections::HashMap;
use urlencoding::encode;

#[derive(Default)]
pub struct Listening {
    pub demo_clips: Option<bool>,
    ratings: HashMap<String, Option<String>>,
    pub editing: Option<Clip>,
    pub start: TextEdit,
    pub end: TextEdit,
    pub resume: Option<(String, u64)>,
    pub last_feed: Option<std::time::Instant>,
    pub removing: Option<String>,
}

pub fn rating(
    sess: &Session,
    id: &str,
    change: Option<Option<&str>>,
) -> Result<Option<String>, String> {
    #[derive(serde::Deserialize)]
    struct Response {
        rating: Option<String>,
    }
    let path = format!("/api/books/{}/rating", encode(id));
    let result: Response = match change {
        None => auth_get(sess, &path, 8)?,
        Some(value) => auth_put_json(sess, &path, &json!({"rating":value}), 8)?,
    };
    Ok(result.rating)
}

pub fn update_clip(sess: &Session, clip: &Clip) -> Result<Clip, String> {
    auth_put_json(
        sess,
        &format!(
            "/api/books/{}/clips/{}",
            encode(&clip.book_id),
            encode(&clip.id)
        ),
        clip,
        12,
    )
}

pub fn mark_seen(sess: &Session, id: &str) -> Result<FinishFeed, String> {
    auth_post_json(
        sess,
        "/api/activity/finishes/seen",
        &json!({"eventId":id}),
        10,
    )
}

impl AppState {
    pub fn clips_enabled(&self) -> bool {
        if self.sources.active() {
            return false;
        }
        if self.demo_mode {
            self.listening.demo_clips.unwrap_or(true)
        } else {
            self.prefs.clips_enabled
        }
    }
    pub fn rate(&mut self, id: String, change: Option<Option<&'static str>>) {
        if self.demo_mode {
            if let Some(value) = change {
                self.listening.ratings.insert(id, value.map(String::from));
            }
            return;
        }
        let (Some(sess), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        crate::progress_queue::SETTINGS.submit(move || {
            let result = rating(&sess, &id, change);
            update_for_session(&handle, sess, move |s, _| match result {
                Ok(value) => {
                    s.listening.ratings.insert(id, value);
                }
                Err(e) if change.is_some() => s.show_toast(e, true),
                _ => {}
            });
        });
    }
    pub fn refresh_feed(&mut self, seen: bool) {
        let latest = self.finish_feed.latest_id.clone();
        if self.demo_mode && seen {
            self.finish_feed.unseen_count = 0;
            for e in &mut self.finish_feed.entries {
                e.unseen = false;
            }
            return;
        }
        let (Some(sess), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        self.listening.last_feed = Some(std::time::Instant::now());
        crate::progress_queue::SETTINGS.submit(move || {
            let result = match latest.filter(|_| seen) {
                Some(id) => mark_seen(&sess, &id),
                None => api::get_finish_feed(&sess),
            };
            update_for_session(&handle, sess, move |s, _| match result {
                Ok(feed) => s.receive_feed(feed),
                Err(e) if seen => s.show_toast(e, true),
                _ => {}
            });
        });
    }
    pub fn receive_feed(&mut self, feed: FinishFeed) {
        if feed.latest_id != self.finish_feed.latest_id
            && feed.unseen_count > 0
            && self.user.as_ref().and_then(|u| u.notify_finishes) != Some(false)
            && let Some(e) = feed.entries.iter().find(|e| e.unseen)
        {
            self.show_toast(format!("{} finished {}", e.username, e.book_title), false);
        }
        self.finish_feed = feed;
        self.listening.last_feed = Some(std::time::Instant::now());
    }
    pub fn edit_clip(&mut self, clip: Option<Clip>) {
        let c = clip.as_ref();
        self.clip_title_input = TextEdit::new(c.and_then(|c| c.title.clone()).unwrap_or_default());
        self.clip_note_input = TextEdit::new(c.and_then(|c| c.note.clone()).unwrap_or_default());
        self.listening.start =
            TextEdit::new(c.map(|c| c.start_seconds.to_string()).unwrap_or_default());
        self.listening.end =
            TextEdit::new(c.map(|c| c.end_seconds.to_string()).unwrap_or_default());
        self.listening.editing = clip;
    }
    fn replace_clip(&mut self, clip: Clip) {
        if let Some(existing) = self
            .clips_by_book
            .get_mut(&clip.book_id)
            .and_then(|l| l.clips.iter_mut().find(|c| c.id == clip.id))
        {
            *existing = clip;
        }
    }
    pub fn save_edited_clip(&mut self) {
        let Some(mut clip) = self.listening.editing.clone() else {
            return;
        };
        let a = self.listening.start.text.parse::<f64>().unwrap_or(-1.);
        let b = self.listening.end.text.parse::<f64>().unwrap_or(-1.);
        if a < 0.
            || !(1.0..=300.0).contains(&(b - a))
            || self
                .book_by_id(&clip.book_id)
                .is_some_and(|book| book.total_duration() > 0. && b > book.total_duration())
        {
            self.show_toast("Choose a range of 1 to 300 seconds inside the book", true);
            return;
        }
        clip.start_seconds = a;
        clip.end_seconds = b;
        let field = |v: &str| (!v.trim().is_empty()).then(|| v.trim().to_owned());
        clip.title = field(&self.clip_title_input.text);
        clip.note = field(&self.clip_note_input.text);
        if self.demo_mode {
            self.replace_clip(clip);
            self.edit_clip(None);
            return;
        }
        let (Some(sess), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        crate::progress_queue::SETTINGS.submit(move || {
            let result = update_clip(&sess, &clip);
            update_for_session(&handle, sess, move |s, _| match result {
                Ok(saved) => {
                    if s.listening
                        .editing
                        .as_ref()
                        .is_some_and(|e| e.id == saved.id && e.book_id == saved.book_id)
                    {
                        s.edit_clip(None);
                    }
                    s.replace_clip(saved)
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }
}

pub fn controls(s: &AppState, id: &str, p: &Palette) -> El {
    let current = s.listening.ratings.get(id).and_then(|v| v.as_deref());
    let mut bar = row()
        .w_full()
        .flex_wrap()
        .gap(8.)
        .center_y()
        .child(text("My rating").font(ty::body_medium()).color(p.primary));
    for (label, value) in [
        ("Loved", Some("loved")),
        ("Liked", Some("liked")),
        ("Fine", Some("fine")),
        ("Clear", None),
    ] {
        if value.is_none() && current.is_none() {
            continue;
        }
        let id = id.to_owned();
        bar = bar.child(secondary_button(
            format!("rate-{label}"),
            label,
            None,
            value == current,
            p,
            move |s| s.rate(id.clone(), Some(value)),
        ));
    }
    if s.session.is_some()
        && let Some(book) = s.book_by_id(id)
    {
        bar = bar.child(export(s, p, id, &book.title, None));
        if s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner) {
            bar = bar.child(removal(s, id, p));
        }
    }
    bar
}

pub fn edit_range(s: &AppState, p: &Palette) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            text("Start (seconds)")
                .color(p.secondary)
                .font(ty::caption()),
        )
        .child(
            text_input(&s.listening.start, ty::body())
                .key("clip-start")
                .w(100.)
                .h(36.)
                .color(p.primary)
                .fill(p.input_bg)
                .on_edit(|s: &mut AppState| &mut s.listening.start),
        )
        .child(text("End (seconds)").color(p.secondary).font(ty::caption()))
        .child(
            text_input(&s.listening.end, ty::body())
                .key("clip-end")
                .w(100.)
                .h(36.)
                .color(p.primary)
                .fill(p.input_bg)
                .on_edit(|s: &mut AppState| &mut s.listening.end),
        )
        .child(secondary_button(
            "clip-cancel",
            "Cancel",
            None,
            false,
            p,
            |s| s.edit_clip(None),
        ))
}

pub fn export(s: &AppState, p: &Palette, id: &str, title: &str, clip: Option<&str>) -> El {
    let (kind, ext, path) = if let Some(cid) = clip {
        (
            "Export audio",
            "m4a",
            format!("/api/books/{}/clips/{}/audio", encode(id), encode(cid)),
        )
    } else {
        (
            "Export book",
            "zip",
            format!("/api/books/{}/download", encode(id)),
        )
    };
    let name: String = title
        .chars()
        .take(80)
        .map(|ch| {
            if ch.is_alphanumeric() || ch == ' ' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let original = s.session.clone();
    secondary_button(
        format!("export-{}", clip.unwrap_or("book")),
        kind,
        None,
        false,
        p,
        |_| {},
    )
    .on_press_tx(move |_: &mut AppState, tx| {
        let Some(sess) = original.clone() else { return };
        let path = path.clone();
        let opts = rune::FileDialogOptions {
            title: kind.into(),
            file_name: Some(format!("{name}.{ext}")),
            ..Default::default()
        }
        .filter(kind, &[ext]);
        tx.save_file(opts, move |s: &mut AppState, result, _| {
            let (Ok(Some(dest)), Some(handle)) = (result, s.handle.clone()) else {
                return;
            };
            if s.session.as_ref() != Some(&sess) {
                return;
            }
            s.show_toast("Preparing export…", false);
            let sess = sess.clone();
            let url = format!("{}{path}", sess.normalized_base());
            let _ = rune::task::spawn("export audio", move || {
                let result = export_file(&sess, &url, &dest);
                update_for_session(&handle, sess, move |s, _| match result {
                    Ok(()) => s.show_toast("Export saved", false),
                    Err(e) => s.show_toast(e, true),
                });
            });
        });
    })
}

pub fn export_file(sess: &Session, url: &str, dest: &std::path::Path) -> Result<(), String> {
    let parent = dest.parent().ok_or("Choose a destination folder")?;
    let temp = parent.join(format!(".operalibre-export-{}", api::next_write_ms()));
    std::fs::create_dir(&temp).map_err(|e| e.to_string())?;
    let file = temp.join("export");
    let result = crate::admin_api::download_stream_to_file(sess, url, &file)
        .and_then(|_| std::fs::rename(&file, dest).map_err(|e| e.to_string()));
    let _ = std::fs::remove_dir_all(temp);
    result
}

pub fn remove_from_server(sess: &Session, id: &str) -> Result<(), String> {
    crate::admin_api::auth_delete_ok(sess, &format!("/api/books/{}/download", encode(id)), 120)
}

fn removal(s: &AppState, id: &str, p: &Palette) -> El {
    let confirm = s.listening.removing.as_deref() == Some(id);
    let id = id.to_owned();
    let mut bar = row().gap(8.).flex_wrap();
    if confirm {
        bar = bar
            .child(
                text("Permanently delete the book and its files for everyone?")
                    .font(ty::body())
                    .color(p.negative),
            )
            .child(secondary_button(
                "cancel-delete-book",
                "Cancel",
                None,
                false,
                p,
                |s| s.listening.removing = None,
            ));
    }
    bar.child(secondary_button(
        "remove-server-book",
        if confirm {
            "Delete permanently"
        } else {
            "Remove from server…"
        },
        None,
        false,
        p,
        move |s| {
            if !confirm {
                s.listening.removing = Some(id.clone());
                return;
            }
            if s.listening.removing.take().as_ref() != Some(&id) {
                return;
            }
            let (Some(sess), Some(handle)) = (s.session.clone(), s.handle.clone()) else {
                return;
            };
            let id = id.clone();
            let _ = rune::task::spawn("remove server book", move || {
                let result = remove_from_server(&sess, &id);
                update_for_session(&handle, sess, move |s, _| match result {
                    Ok(()) => {
                        if s.audio.active_book_id.as_ref() == Some(&id) {
                            s.audio.stop();
                        }
                        s.books.retain(|b| b.id != id);
                        if s.screen == crate::state::Screen::BookDetail(id) {
                            s.navigate(crate::state::Screen::Library);
                        }
                        s.save_offline_catalog();
                        s.show_toast("Removed from server", false);
                    }
                    Err(e) => s.show_toast(e, true),
                });
            });
        },
    ))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumePoint {
    book_id: String,
    book_position_seconds: f64,
    updated_at: String,
    finished_override: Option<bool>,
}
pub fn fetch_resume(sess: &Session, id: &str) -> Result<Option<ResumePoint>, String> {
    auth_get(sess, &format!("/api/books/{}/progress", encode(id)), 3)
}

impl ResumePoint {
    fn apply(self, book: &mut crate::models::Book) -> bool {
        let updated = crate::models::timestamp_millis(&self.updated_at);
        let pos = self.book_position_seconds;
        if self.book_id != book.id
            || updated <= book.progress_updated_ms()
            || !pos.is_finite()
            || pos < 0.
            || (book.total_duration() > 0. && pos > book.total_duration())
        {
            return false;
        }
        book.progress = Some(book.local_progress(pos, self.finished_override, updated));
        true
    }
}

impl AppState {
    pub fn check_resume(&mut self, id: &str) -> bool {
        let (Some(sess), Some(handle), Some(account)) =
            (self.session.clone(), self.handle.clone(), self.account())
        else {
            return false;
        };
        if self.server_reachable == Some(false) || self.book_by_id(id).is_none() {
            return false;
        }
        let serial = api::next_write_ms();
        let id = id.to_owned();
        self.listening.resume = Some((id.clone(), serial));
        crate::progress_queue::submit(move || {
            let pending = crate::account_cache::pending_writes(&account)
                .iter()
                .any(|write| write.book_id() == id);
            let remote = if pending {
                None
            } else {
                fetch_resume(&sess, &id).ok().flatten()
            };
            update_for_session(&handle, sess, move |s, _| {
                if !s
                    .listening
                    .resume
                    .as_ref()
                    .is_some_and(|(_, v)| *v == serial)
                {
                    return;
                }
                s.listening.resume = None;
                let changed =
                    remote.is_some_and(|r| s.book_by_id_mut(&id).is_some_and(|b| r.apply(b)));
                if changed
                    && s.audio.active_book_id.as_ref() == Some(&id)
                    && let Some(book) = s.book_by_id(&id).cloned()
                {
                    s.audio
                        .load_book(&book, book.position_seconds(), false, s.session.as_ref());
                }
                s.play_resolved(&id, None);
            })
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_accepts_newer_rewinds_and_rejects_stale_positions() {
        let mut book = crate::demo::demo_books().remove(0);
        book.progress = Some(book.local_progress(100., None, 1_700_000_000_000));
        let id = book.id.clone();
        let point = |time: &str, pos| ResumePoint {
            book_id: id.clone(),
            book_position_seconds: pos,
            updated_at: time.into(),
            finished_override: None,
        };
        assert!(point("1700000001000", 45.).apply(&mut book));
        assert!(!point("1700000000000", 95.).apply(&mut book));
        assert!(!point("1700000002000", -1.).apply(&mut book));
        assert_eq!(book.position_seconds(), 45.);
    }
    #[test]
    fn ratings_clips_and_seen_state_are_account_local() {
        let mut s = AppState::default();
        s.enter_demo_mode();
        let mut c = s
            .clips_by_book
            .values()
            .find_map(|l| l.clips.first())
            .unwrap()
            .clone();
        let id = c.book_id.clone();
        s.rate(id.clone(), Some(Some("liked")));
        assert_eq!(s.listening.ratings[&id].as_deref(), Some("liked"));
        s.rate(id.clone(), Some(None));
        assert!(s.listening.ratings[&id].is_none());
        s.edit_clip(Some(c.clone()));
        s.clip_title_input = TextEdit::new("Revised");
        s.listening.start = TextEdit::new("8");
        s.listening.end = TextEdit::new("4");
        s.save_edited_clip();
        assert!(s.listening.editing.is_some());
        s.listening.end = TextEdit::new("15");
        s.save_edited_clip();
        c = s.clips_by_book[&id].clips[0].clone();
        assert_eq!(c.title.as_deref(), Some("Revised"));
        assert_eq!(c.end_seconds, 15.);
        s.refresh_feed(true);
        assert!(s.finish_feed.entries.iter().all(|e| !e.unseen));
        assert_eq!(s.finish_feed.unseen_count, 0);
        s.clear_account_state();
        assert!(s.listening.ratings.is_empty());
    }
}

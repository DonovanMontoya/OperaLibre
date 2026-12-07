use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use rune::{AppHandle, ColorScheme, TextEdit, Tx, Waker};

use crate::account_cache::{self, Account};
use crate::api::{self, Session};
use crate::audio::{AudioEngine, AudioTickEvent};
use crate::covers::CoverStore;
use crate::demo;
use crate::models::{
    AuthUser, Book, BookChapterNotes, BookProgress, Clip, ClipList, CompletionWritePayload,
    FinishFeed, ProgressWritePayload, SPEED_STEP, normalize_speed,
};
use crate::storage::{self, DesktopPrefs, SavedSessionSecret};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    ListenNow,
    Library,
    BookDetail(String),
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Chapters,
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailTab {
    Chapters,
    Overview,
    Clips,
    Notes,
    Tracks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryFilter {
    All,
    InProgress,
    Unstarted,
    Finished,
    ReadAlong,
    Downloaded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibrarySort {
    Recent,
    Title,
    Author,
    Added,
    Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenPopover {
    None,
    Speed,
    Sleep,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthMode {
    SignIn,
    SetupOwner { token_required: bool },
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub message: String,
    pub is_error: bool,
    pub created: Instant,
}

pub enum NotesStatus {
    Loading,
    Ready,
    Failed(String),
}

pub struct ChapterNotes {
    pub cached: Option<Arc<BookChapterNotes>>,
    pub status: NotesStatus,
}

pub struct DockScrubPreview {
    pub book_id: String,
    pub chapter_index: Option<usize>,
    pub book_seconds: f64,
}

pub struct AppState {
    pub handle: Option<AppHandle<AppState>>,
    pub prefs: DesktopPrefs,
    pub appearance: ColorScheme,

    // Connection & auth
    pub session: Option<Session>,
    pub user: Option<AuthUser>,
    pub demo_mode: bool,
    pub auth_mode: AuthMode,
    pub server_input: TextEdit,
    pub username_input: TextEdit,
    pub password_input: TextEdit,
    pub setup_token_input: TextEdit,
    pub auth_busy: bool,
    pub auth_error: Option<String>,
    pub server_reachable: Option<bool>,
    pub restoring_session: bool,
    /// Bumped by every sign-in, sign-out, demo entry and saved-session restore, so a slow
    /// response from an earlier one can't replace the account chosen after it.
    pub auth_epoch: u64,

    // Navigation & layout
    pub screen: Screen,
    pub prev_screen: Screen,
    pub detail_tab: DetailTab,
    pub sidebar_open: bool,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub popover: OpenPopover,
    /// Settings' change-password fields.
    pub current_pw_input: TextEdit,
    pub new_own_pw_input: TextEdit,
    pub offline: crate::offline::OfflineStore,

    // Library & filtering
    pub books: Vec<Book>,
    pub library_loading: bool,
    pub rescanning: bool,
    pub search_input: TextEdit,
    pub filter: LibraryFilter,
    pub sort: LibrarySort,
    pub grid_view: bool,

    // Book details auxiliary data
    pub clips_by_book: HashMap<String, ClipList>,
    pub notes_by_book: HashMap<String, ChapterNotes>,
    pub show_spoilers: bool,
    pub clip_title_input: TextEdit,
    pub clip_note_input: TextEdit,

    // Profile & activity
    pub finish_feed: FinishFeed,

    // Playback & covers
    pub audio: AudioEngine,
    pub covers: CoverStore,
    pub scrub_preview: Option<DockScrubPreview>,

    // Transient feedback
    pub toast: Option<Toast>,
}

impl Default for AppState {
    fn default() -> Self {
        let prefs = storage::load_prefs();
        let appearance = prefs.color_scheme();
        let mut audio = AudioEngine::default();
        audio.set_speed(prefs.playback_speed);
        audio.set_master_volume(prefs.master_volume);
        let grid_view = prefs.library_grid;
        let server_url = prefs.last_server_url.clone();

        Self {
            handle: None,
            prefs,
            appearance,
            session: None,
            user: None,
            demo_mode: false,
            auth_mode: AuthMode::SignIn,
            server_input: TextEdit::new(server_url),
            username_input: TextEdit::new(""),
            password_input: TextEdit::new(""),
            setup_token_input: TextEdit::new(""),
            auth_busy: false,
            auth_error: None,
            server_reachable: None,
            restoring_session: false,
            auth_epoch: 0,
            screen: Screen::ListenNow,
            prev_screen: Screen::ListenNow,
            detail_tab: DetailTab::Chapters,
            sidebar_open: true,
            inspector_open: false,
            inspector_tab: InspectorTab::Chapters,
            popover: OpenPopover::None,
            current_pw_input: TextEdit::new(""),
            new_own_pw_input: TextEdit::new(""),
            offline: crate::offline::OfflineStore::scan_disk(),
            books: Vec::new(),
            library_loading: false,
            rescanning: false,
            search_input: TextEdit::new(""),
            filter: LibraryFilter::All,
            sort: LibrarySort::Recent,
            grid_view,
            clips_by_book: HashMap::new(),
            notes_by_book: HashMap::new(),
            show_spoilers: false,
            clip_title_input: TextEdit::new(""),
            clip_note_input: TextEdit::new(""),
            finish_feed: FinishFeed::default(),
            audio,
            covers: CoverStore::default(),
            scrub_preview: None,
            toast: None,
        }
    }
}

impl AppState {
    pub fn is_authenticated(&self) -> bool {
        self.demo_mode || (self.session.is_some() && self.user.is_some())
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.audio.set_waker(waker.clone());
        self.covers.set_waker(waker);
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            message: msg.into(),
            is_error,
            created: Instant::now(),
        });
    }

    pub fn persist_prefs(&mut self) {
        self.prefs.set_color_scheme(self.appearance);
        self.prefs.playback_speed = self.audio.speed;
        self.prefs.master_volume = self.audio.master_volume;
        self.prefs.library_grid = self.grid_view;
        self.prefs.last_book_id = self.audio.active_book_id.clone();
        let trimmed = self.server_input.text.trim();
        if !trimmed.is_empty() {
            self.prefs.last_server_url = trimmed.to_owned();
        }
        storage::save_prefs(&self.prefs);
    }

    pub fn set_appearance(&mut self, scheme: ColorScheme, tx: &mut Tx) {
        self.appearance = scheme;
        tx.set_color_scheme(scheme);
        if let Some(h) = &self.handle {
            h.set_color_scheme(scheme);
        }
        self.persist_prefs();
    }

    pub fn book_by_id(&self, id: &str) -> Option<&Book> {
        self.books.iter().find(|b| b.id == id)
    }

    pub fn book_by_id_mut(&mut self, id: &str) -> Option<&mut Book> {
        self.books.iter_mut().find(|b| b.id == id)
    }

    pub fn active_book(&self) -> Option<&Book> {
        let id = self.audio.active_book_id.as_deref()?;
        self.book_by_id(id)
    }

    pub fn navigate(&mut self, next: Screen) {
        if self.screen != next {
            if !matches!(self.screen, Screen::BookDetail(_)) {
                self.prev_screen = self.screen.clone();
            }
            self.screen = next.clone();
            self.popover = OpenPopover::None;
            if let Screen::BookDetail(ref book_id) = next {
                self.detail_tab = DetailTab::Chapters;
                self.fetch_book_extras(book_id.clone());
            }
        }
    }

    pub fn open_book(&mut self, book_id: String) {
        self.navigate(Screen::BookDetail(book_id));
    }

    pub fn go_back(&mut self) {
        let target = if matches!(self.prev_screen, Screen::BookDetail(_)) {
            Screen::Library
        } else {
            self.prev_screen.clone()
        };
        self.screen = target;
    }

    /// Enter built-in Demo Library immediately without requiring a server.
    pub fn enter_demo_mode(&mut self) {
        self.auth_epoch += 1;
        self.restoring_session = false;
        self.demo_mode = true;
        self.session = None;
        self.user = Some(demo::demo_user());
        self.auth_error = None;
        self.auth_busy = false;
        self.books = demo::demo_books();
        self.clips_by_book = demo::demo_clips();
        self.notes_by_book = demo::demo_chapter_notes()
            .into_iter()
            .map(|(id, notes)| {
                (
                    id,
                    ChapterNotes {
                        cached: Some(Arc::new(notes)),
                        status: NotesStatus::Ready,
                    },
                )
            })
            .collect();
        self.finish_feed = demo::demo_finish_feed();
        self.offline.downloaded_ids.insert("piranesi".into());
        self.offline
            .total_bytes_by_book
            .insert("piranesi".into(), 182_400_000);
        if !self
            .prefs
            .queue_book_ids
            .iter()
            .any(|id| self.books.iter().any(|b| b.id == *id))
        {
            self.prefs.queue_book_ids = vec!["left-hand".into(), "invisible-cities".into()];
        }
        self.screen = Screen::ListenNow;
        self.popover = OpenPopover::None;
        if let Some(first) = self.books.first().cloned() {
            let pos = first.position_seconds();
            self.audio.load_book(&first, pos, false, None);
        }
    }

    /// Startup hook: attempt to restore a saved Keychain/Credential Manager session off-thread.
    pub fn restore_saved_session(&mut self) {
        if rune::is_headless() || self.is_authenticated() {
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.restoring_session = true;
        self.auth_epoch += 1;
        let epoch = self.auth_epoch;
        let _ = rune::task::spawn("operalibre restore session", move || {
            let saved = storage::load_saved_session();
            let Some(secret) = saved else {
                handle.update(move |s, tx| {
                    if s.auth_epoch != epoch {
                        return;
                    }
                    s.restoring_session = false;
                    tx.instant();
                    s.probe_server();
                });
                return;
            };
            let result = api::auth_status(&secret.server_url, Some(&secret.token));
            handle.update(move |s, tx| {
                // Signed in, entered the demo or signed out while this was in flight.
                if s.auth_epoch != epoch {
                    return;
                }
                s.restoring_session = false;
                s.server_input = TextEdit::new(secret.server_url.clone());
                match result {
                    Ok(status) if status.user.is_some() => {
                        let user = status.user.unwrap();
                        let session = Session {
                            server_url: secret.server_url.clone(),
                            token: secret.token.clone(),
                            media_token: status.media_token.or(secret.media_token),
                        };
                        s.demo_mode = false;
                        s.session = Some(session);
                        s.user = Some(user);
                        s.server_reachable = Some(true);
                        tx.instant();
                        s.refresh_library();
                    }
                    Ok(status) => {
                        s.server_reachable = Some(true);
                        s.auth_mode = if status.setup_required {
                            AuthMode::SetupOwner {
                                token_required: status.setup_token_required,
                            }
                        } else {
                            AuthMode::SignIn
                        };
                        s.username_input = TextEdit::new(secret.username);
                    }
                    Err(_) => {
                        s.server_reachable = Some(false);
                        if !s.open_offline_library(&secret) {
                            s.username_input = TextEdit::new(secret.username);
                        }
                    }
                }
            });
        });
    }

    /// With the server unreachable at startup, opens the saved account on its downloaded books
    /// so they still play. Returns `false` when nothing was downloaded for that account.
    fn open_offline_library(&mut self, secret: &SavedSessionSecret) -> bool {
        let account = Account {
            server_url: secret.server_url.clone(),
            username: secret.username.clone(),
        };
        let Some(catalog) = account_cache::load_catalog(&account) else {
            return false;
        };
        let books: Vec<Book> = catalog
            .books
            .into_iter()
            .filter(|b| self.offline.is_downloaded(&b.id))
            .collect();
        let Some(user) = catalog.user.filter(|_| !books.is_empty()) else {
            return false;
        };
        self.demo_mode = false;
        self.session = Some(Session {
            server_url: secret.server_url.clone(),
            token: secret.token.clone(),
            media_token: secret.media_token.clone(),
        });
        self.user = Some(user);
        self.books = books;
        self.apply_pending_progress(&account);
        if !self.audio.has_book() {
            self.restore_initial_player_book();
        }
        self.show_toast(
            "Can't reach the server. Showing your downloaded books.",
            false,
        );
        true
    }

    /// The signed-in account, for its on-disk cache.
    fn account(&self) -> Option<Account> {
        Some(Account {
            server_url: self.session.as_ref()?.server_url.clone(),
            username: self.user.as_ref()?.username.clone(),
        })
    }

    /// Shows checkpoints the server hasn't taken yet over the progress it last reported.
    fn apply_pending_progress(&mut self, account: &Account) {
        for (book_id, checkpoint) in account_cache::pending_progress(account) {
            self.apply_local_book_progress(
                &book_id,
                checkpoint.book_position_seconds,
                LocalFinish::Keep,
            );
        }
    }

    /// Saves the user and the downloaded books' catalogue entries for offline startup.
    pub fn save_offline_catalog(&self) {
        let Some(account) = self.account() else {
            return;
        };
        let catalog = account_cache::Catalog {
            user: self.user.clone(),
            books: self
                .books
                .iter()
                .filter(|b| self.offline.is_downloaded(&b.id))
                .cloned()
                .collect(),
        };
        account_cache::save_catalog(&account, &catalog);
    }

    pub fn probe_server(&mut self) {
        let url = self.server_input.text.trim().to_owned();
        if url.is_empty() {
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.auth_busy = true;
        self.auth_error = None;
        let _ = rune::task::spawn("operalibre probe server", move || {
            let health = api::check_health(&url);
            let status = health
                .as_ref()
                .ok()
                .and_then(|_| api::auth_status(&url, None).ok());
            handle.update(move |s, _| {
                s.auth_busy = false;
                match (health, status) {
                    (Ok(_), Some(st)) => {
                        s.server_reachable = Some(true);
                        s.auth_mode = if st.setup_required {
                            AuthMode::SetupOwner {
                                token_required: st.setup_token_required,
                            }
                        } else {
                            AuthMode::SignIn
                        };
                        if st.setup_local_only && st.setup_required {
                            s.auth_error = Some(
                                "This server requires first-run owner setup from the server machine."
                                    .into(),
                            );
                        }
                    }
                    (Ok(_), None) => {
                        s.server_reachable = Some(true);
                    }
                    (Err(err), _) => {
                        s.server_reachable = Some(false);
                        s.auth_error = Some(err);
                    }
                }
            });
        });
    }

    pub fn submit_auth(&mut self) {
        if self.auth_busy {
            return;
        }
        let url = api::normalize_server_url(&self.server_input.text);
        let username = self.username_input.text.trim().to_owned();
        let password = self.password_input.text.clone();
        let setup_token = self.setup_token_input.text.trim().to_owned();

        if url.is_empty() {
            self.auth_error = Some("Enter your OperaLibre server URL.".into());
            return;
        }
        if username.is_empty() || password.is_empty() {
            self.auth_error = Some("Enter both username and password.".into());
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.auth_busy = true;
        self.auth_error = None;
        self.restoring_session = false;
        self.auth_epoch += 1;
        let epoch = self.auth_epoch;
        let is_setup = matches!(self.auth_mode, AuthMode::SetupOwner { .. });

        let _ = rune::task::spawn("operalibre auth", move || {
            let result = if is_setup {
                api::setup_admin(&url, &username, &password, Some(&setup_token))
            } else {
                api::login(&url, &username, &password)
            };
            handle.update(move |s, _| {
                // Signed out, entered the demo or signed in again while this was in flight. The
                // Keychain write happens below, so a superseded sign-in never saves its token.
                if s.auth_epoch != epoch {
                    return;
                }
                s.auth_busy = false;
                match result {
                    Ok(resp) => {
                        storage::save_session(&SavedSessionSecret {
                            server_url: url.clone(),
                            token: resp.token.clone(),
                            media_token: resp.media_token.clone(),
                            username: resp.user.username.clone(),
                        });
                        s.demo_mode = false;
                        s.server_input = TextEdit::new(url.clone());
                        s.password_input = TextEdit::new("");
                        s.setup_token_input = TextEdit::new("");
                        s.session = Some(Session {
                            server_url: url,
                            token: resp.token,
                            media_token: resp.media_token,
                        });
                        s.user = Some(resp.user);
                        s.server_reachable = Some(true);
                        s.auth_error = None;
                        s.screen = Screen::ListenNow;
                        s.persist_prefs();
                        s.refresh_library();
                    }
                    Err(err) => {
                        s.auth_error = Some(err);
                    }
                }
            });
        });
    }

    pub fn sign_out(&mut self) {
        self.sync_active_progress(false, false);
        self.auth_epoch += 1;
        self.restoring_session = false;
        self.auth_busy = false;
        let prev_session = self.clear_account_state();
        let _ = rune::task::spawn("operalibre logout", move || {
            // Clear first: a slow logout request must not delete a newer login's saved session.
            storage::clear_saved_session();
            if let Some(sess) = prev_session {
                let _ = api::logout(&sess);
            }
        });
    }

    /// Drops everything that belongs to the signed-in account and returns its session.
    fn clear_account_state(&mut self) -> Option<Session> {
        self.audio.stop();
        // Their callbacks are dropped once the session changes, so nothing else would clear them.
        // The workers stop after their current file; a retry waits until they have.
        self.offline.downloading.clear();
        crate::offline::cancel_all_downloads();
        self.scrub_preview = None;
        self.covers.clear();
        let prev_session = self.session.take();
        self.user = None;
        self.demo_mode = false;
        self.books.clear();
        self.clips_by_book.clear();
        self.notes_by_book.clear();
        self.finish_feed = FinishFeed::default();
        // Typed passwords belong to this account.
        self.current_pw_input = TextEdit::new("");
        self.new_own_pw_input = TextEdit::new("");
        self.screen = Screen::ListenNow;
        self.popover = OpenPopover::None;
        prev_session
    }

    /// Removes and returns the first queued book this account can play, dropping entries for
    /// books it no longer has (the queue outlives account changes and removed books).
    fn take_next_queued_book(&mut self) -> Option<String> {
        let before = self.prefs.queue_book_ids.len();
        let next = loop {
            if self.prefs.queue_book_ids.is_empty() {
                break None;
            }
            let id = self.prefs.queue_book_ids.remove(0);
            if self.book_by_id(&id).is_some() {
                break Some(id);
            }
        };
        if self.prefs.queue_book_ids.len() != before {
            self.persist_prefs();
        }
        next
    }

    pub fn refresh_library(&mut self) {
        if self.demo_mode {
            self.show_toast("Demo library is up to date", false);
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.library_loading = true;
        let account = self.account();
        let _ = rune::task::spawn("operalibre books", move || {
            // Send unsaved listening first, so the fetched library already includes it.
            if let Some(account) = account.clone() {
                let sess = sess.clone();
                crate::progress_queue::run(move || send_pending_progress(&sess, &account));
            }
            let books = api::get_books(&sess);
            let feed = api::get_finish_feed(&sess).unwrap_or_default();
            handle.update(move |s, _| {
                if s.session.as_ref() != Some(&sess) {
                    return;
                }
                s.library_loading = false;
                match books {
                    Ok(list) => {
                        s.books = list;
                        s.finish_feed = feed;
                        s.server_reachable = Some(true);
                        if let Some(account) = &account {
                            s.apply_pending_progress(account);
                        }
                        s.save_offline_catalog();
                        if !s.audio.has_book() {
                            s.restore_initial_player_book();
                        }
                    }
                    Err(err) => {
                        s.show_toast(err, true);
                    }
                }
            });
        });
    }

    pub fn rescan_library(&mut self) {
        if self.demo_mode {
            self.show_toast("Demo library refreshed", false);
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.rescanning = true;
        self.show_toast("Rescanning audiobook library on server", false);
        let _ = rune::task::spawn("operalibre rescan", move || {
            let res = api::rescan_library(&sess);
            handle.update(move |s, _| {
                if s.session.as_ref() != Some(&sess) {
                    return;
                }
                s.rescanning = false;
                match res {
                    Ok(list) => {
                        let count = list.len();
                        s.books = list;
                        // Refetch covers that were loaded (and may be on screen); the rest
                        // load when they next come on screen.
                        for book_id in s.covers.take_loaded() {
                            s.cover_shown(&book_id);
                        }
                        s.show_toast(format!("Library rescanned ({count} titles)"), false);
                    }
                    Err(err) => s.show_toast(err, true),
                }
            });
        });
    }

    fn restore_initial_player_book(&mut self) {
        // Prefer the last played book, or the most recently updated in-progress book.
        let candidate = self
            .prefs
            .last_book_id
            .as_deref()
            .and_then(|id| self.book_by_id(id))
            .cloned()
            .or_else(|| {
                self.books
                    .iter()
                    .filter(|b| b.is_in_progress())
                    .max_by(|a, b| {
                        let ta = a.progress.as_ref().map_or("", |p| p.updated_at.as_str());
                        let tb = b.progress.as_ref().map_or("", |p| p.updated_at.as_str());
                        ta.cmp(tb)
                    })
                    .cloned()
            });
        if let Some(book) = candidate {
            let pos = book.position_seconds();
            let sess = self.session.clone();
            self.audio.load_book(&book, pos, false, sess.as_ref());
        }
    }

    /// Called when a book's cover comes on screen: fetches it if it isn't loaded yet.
    pub fn cover_shown(&mut self, book_id: &str) {
        self.covers.note_shown(book_id);
        if self.demo_mode {
            return;
        }
        let Some(url) = self
            .book_by_id(book_id)
            .and_then(|b| self.covers.needs_fetch(b))
        else {
            return;
        };
        let (Some(sess), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let book_id = book_id.to_owned();
        self.covers.mark_in_flight(book_id.clone());
        let _ = rune::task::spawn("operalibre cover", move || {
            let res = api::fetch_cover_bytes(&sess, &url);
            handle.update(move |s, _| {
                if s.session.as_ref() != Some(&sess) {
                    return;
                }
                match res {
                    Ok(bytes) => {
                        let playing = s.audio.active_book_id.clone();
                        s.covers.store_bytes(book_id, bytes, playing.as_deref());
                    }
                    Err(_) => s.covers.mark_failed(book_id),
                }
            });
        });
    }

    pub fn fetch_book_extras(&mut self, book_id: String) {
        self.fetch_chapter_notes(&book_id);
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre clips", move || {
            if let Ok(clips) = api::list_clips(&session, &book_id) {
                handle.update(move |s, _| {
                    if s.session.as_ref() == Some(&session) {
                        s.clips_by_book.insert(book_id, clips);
                    }
                });
            }
        });
    }

    pub fn fetch_chapter_notes(&mut self, book_id: &str) {
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let entry = self
            .notes_by_book
            .entry(book_id.to_owned())
            .or_insert(ChapterNotes {
                cached: None,
                status: NotesStatus::Ready,
            });
        if matches!(entry.status, NotesStatus::Loading) {
            return;
        }
        entry.status = NotesStatus::Loading;
        let book_id = book_id.to_owned();
        if rune::task::spawn("operalibre chapter notes", move || {
            let result = api::get_chapter_notes(&session, &book_id);
            handle.update(move |s, _| {
                if s.session.as_ref() != Some(&session) {
                    return;
                }
                if let Some(entry) = s.notes_by_book.get_mut(&book_id) {
                    match result {
                        Ok(notes) => {
                            entry.cached = notes.map(Arc::new);
                            entry.status = NotesStatus::Ready;
                        }
                        Err(error) => entry.status = NotesStatus::Failed(error),
                    }
                }
            });
        })
        .is_err()
        {
            entry.status = NotesStatus::Failed("Could not start the notes request".into());
        }
    }

    // --- Playback Actions ---

    pub fn play_book(&mut self, book_id: &str, start_seconds: Option<f64>) {
        if self.audio.active_book_id.as_deref() == Some(book_id) && start_seconds.is_none() {
            self.audio.toggle();
            if !self.audio.is_playing() {
                self.sync_active_progress(false, false);
            }
            return;
        }
        if self.audio.has_book() {
            self.sync_active_progress(false, false);
        }
        let Some(book) = self.book_by_id(book_id).cloned() else {
            return;
        };
        let pos = start_seconds.unwrap_or_else(|| {
            if book.is_finished() {
                0.0
            } else {
                book.position_seconds()
            }
        });
        let previous = book.position_seconds();
        let restarting_finished = book.is_finished() && pos < RESTART_NEAR_ZERO_SECONDS;
        let sess = self.session.clone();
        self.scrub_preview = None;
        self.audio.load_book(&book, pos, true, sess.as_ref());
        let finish = if restarting_finished {
            LocalFinish::Set(None)
        } else {
            LocalFinish::Keep
        };
        self.apply_local_book_progress(book_id, pos, finish);
        // An explicit start (replay, chapter, track or clip) is a user choice: save it as an
        // intentional seek so the server accepts a backward jump and clears a finished override.
        if start_seconds.is_some() || restarting_finished {
            self.sync_active_progress(true, self.audio.book_position < previous);
        }
        self.persist_prefs();
    }

    pub fn toggle_playback(&mut self) {
        if !self.audio.has_book() {
            if let Some(first) = self
                .books
                .iter()
                .find(|b| b.is_in_progress())
                .or_else(|| self.books.first())
                .map(|b| b.id.clone())
            {
                self.play_book(&first, None);
            }
            return;
        }
        self.audio.toggle();
        if !self.audio.is_playing() {
            self.sync_active_progress(false, false);
        }
    }

    pub fn seek_active(&mut self, target_book_seconds: f64) {
        let Some(book) = self.active_book().cloned() else {
            return;
        };
        let prev = self.audio.book_position;
        let sess = self.session.clone();
        self.audio
            .seek_book(&book, target_book_seconds, sess.as_ref());
        let pos = self.audio.book_position;
        self.apply_local_book_progress(&book.id, pos, LocalFinish::Keep);
        self.sync_active_progress(true, pos < prev - 5.0);
    }

    pub fn skip_active(&mut self, delta: f64) {
        let Some(book) = self.active_book().cloned() else {
            return;
        };
        let prev = self.audio.book_position;
        let sess = self.session.clone();
        self.audio.skip_by(&book, delta, sess.as_ref());
        let pos = self.audio.book_position;
        self.apply_local_book_progress(&book.id, pos, LocalFinish::Keep);
        self.sync_active_progress(true, pos < prev);
    }

    pub fn jump_chapter_delta(&mut self, delta: isize) {
        let Some(book) = self.active_book().cloned() else {
            return;
        };
        if book.chapters.is_empty() {
            self.skip_active(if delta < 0 { -60.0 } else { 60.0 });
            return;
        }
        let cur = book.chapter_index_at(self.audio.book_position).unwrap_or(0);
        // Pressing Previous Chapter > 4s into a chapter restarts that chapter first.
        if delta < 0
            && let Some(ch) = book.chapters.get(cur)
            && self.audio.book_position - ch.start_seconds > 4.0
        {
            self.seek_active(ch.start_seconds);
            return;
        }
        let next = (cur as isize + delta).clamp(0, book.chapters.len().saturating_sub(1) as isize)
            as usize;
        if let Some(ch) = book.chapters.get(next) {
            self.seek_active(ch.start_seconds);
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.audio.set_speed(speed);
        self.persist_prefs();
    }

    pub fn bump_speed(&mut self, steps: i32) {
        let next = normalize_speed(self.audio.speed + steps as f32 * SPEED_STEP);
        self.set_speed(next);
    }

    pub fn set_master_volume(&mut self, volume: f32) {
        self.audio.set_master_volume(volume);
        self.persist_prefs();
    }

    fn apply_local_book_progress(&mut self, book_id: &str, position: f64, finish: LocalFinish) {
        if let Some(book) = self.book_by_id_mut(book_id) {
            let finished_override = match finish {
                LocalFinish::Keep => book.progress.as_ref().and_then(|p| p.finished_override),
                LocalFinish::Set(value) => value,
            };
            let finished = finished_override == Some(true);
            let total = book.total_duration();
            let remaining = (total - position).max(0.0);
            let pct = if finished {
                100.0
            } else if total > 0.0 {
                (position / total * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let status = if finished {
                "finished"
            } else if position > 1.0 {
                "inProgress"
            } else {
                "notStarted"
            };
            book.progress = Some(BookProgress {
                status: status.to_owned(),
                finished_override,
                book_position_seconds: position,
                duration_seconds: Some(total),
                remaining_seconds: Some(remaining),
                percent_complete: Some(pct),
                updated_at: chrono::Utc::now().to_rfc3339(),
            });
        }
    }

    pub fn sync_active_progress(&mut self, intentional_seek: bool, intentional_regression: bool) {
        self.send_progress(intentional_seek, intentional_regression, false);
    }

    /// Saves the current position before the app exits. The checkpoint is written to disk first,
    /// because the send runs on a background thread that quitting doesn't wait for; the next
    /// launch sends it if the server never took it.
    pub fn save_progress_for_quit(&mut self) {
        self.send_progress(false, false, true);
    }

    fn send_progress(
        &mut self,
        intentional_seek: bool,
        intentional_regression: bool,
        keep_on_disk_first: bool,
    ) {
        if self.demo_mode {
            if let Some(id) = self.audio.active_book_id.clone() {
                self.apply_local_book_progress(&id, self.audio.book_position, LocalFinish::Keep);
            }
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(book_id) = self.audio.active_book_id.clone() else {
            return;
        };
        let Some(track_id) = self.audio.track_id.clone() else {
            return;
        };
        let pos = self.audio.book_position;
        self.apply_local_book_progress(&book_id, pos, LocalFinish::Keep);

        let payload = ProgressWritePayload {
            track_id,
            position_seconds: self.audio.track_position,
            book_position_seconds: pos,
            duration_seconds: (self.audio.track_duration > 0.0)
                .then_some(self.audio.track_duration),
            sent_at_ms: api::now_unix_ms(),
            intentional_seek,
            intentional_regression,
            tz_offset_minutes: api::local_tz_offset_minutes(),
            speed: f64::from(self.audio.speed),
            client: "operalibre-desktop-rune".into(),
        };
        let account = self.account();
        if keep_on_disk_first && let Some(account) = &account {
            account_cache::queue_progress(account, &book_id, &payload);
        }
        let handle = self.handle.clone();
        // Queued behind earlier writes, so an older checkpoint can't land after a later seek.
        crate::progress_queue::submit(move || {
            let payload = match &account {
                Some(account) => {
                    account_cache::with_pending_seek_intent(account, &book_id, &payload)
                }
                None => payload,
            };
            let result = api::save_progress(&sess, &book_id, &payload);
            let Some(account) = account else {
                return;
            };
            match result {
                Ok(_) => {
                    account_cache::settle_progress(&account, &book_id, payload.sent_at_ms);
                    // Reachable again: send what was kept while offline, then reload the
                    // library if startup had to open it from downloads.
                    send_pending_progress(&sess, &account);
                    if let Some(handle) = handle {
                        update_for_session(&handle, sess, |s, _| {
                            if s.server_reachable == Some(false) {
                                s.refresh_library();
                            }
                        });
                    }
                }
                Err(api::ProgressSaveError::Retry) => {
                    account_cache::queue_progress(&account, &book_id, &payload);
                }
                Err(api::ProgressSaveError::Refused) => {
                    account_cache::settle_progress(&account, &book_id, payload.sent_at_ms);
                }
            }
        });
    }

    pub fn toggle_book_finished(&mut self, book_id: String, finished: bool) {
        self.write_completion(book_id, finished, None);
    }

    /// Records the active book as finished at its final playback position, so the server
    /// stores that position and logs a completion in reading history.
    fn complete_active_book(&mut self, book_id: String) {
        let final_position = self.audio.track_id.clone().map(|track_id| {
            let track_position = if self.audio.track_duration > 0.0 {
                self.audio.track_duration
            } else {
                self.audio.track_position
            };
            CompletionWritePayload {
                finished: true,
                track_id: Some(track_id),
                position_seconds: Some(track_position),
                book_position_seconds: Some(self.audio.book_position),
                duration_seconds: (self.audio.track_duration > 0.0)
                    .then_some(self.audio.track_duration),
                tz_offset_minutes: Some(api::local_tz_offset_minutes()),
            }
        });
        self.write_completion(book_id, true, final_position);
    }

    fn write_completion(
        &mut self,
        book_id: String,
        finished: bool,
        final_position: Option<CompletionWritePayload>,
    ) {
        let total = self.book_by_id(&book_id).map_or(0.0, Book::total_duration);
        let pos = if finished {
            total
        } else {
            self.book_by_id(&book_id)
                .map_or(0.0, Book::position_seconds)
        };
        self.apply_local_book_progress(&book_id, pos, LocalFinish::Set(Some(finished)));
        if self.demo_mode {
            self.show_toast(
                if finished {
                    "Marked as finished"
                } else {
                    "Marked as unfinished"
                },
                false,
            );
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let payload = final_position.unwrap_or(CompletionWritePayload {
            finished,
            track_id: None,
            position_seconds: None,
            book_position_seconds: None,
            duration_seconds: None,
            tz_offset_minutes: None,
        });
        let _ = rune::task::spawn("operalibre completion", move || {
            let res = api::set_completion(&sess, &book_id, &payload);
            handle.update(move |s, _| match res {
                _ if s.session.as_ref() != Some(&sess) => {}
                Ok(prog) => {
                    if let Some(book) = s.book_by_id_mut(&book_id) {
                        book.progress = Some(prog);
                    }
                    s.show_toast(
                        if finished {
                            "Marked as finished"
                        } else {
                            "Marked as unfinished"
                        },
                        false,
                    );
                }
                Err(err) => s.show_toast(err, true),
            });
        });
    }

    pub fn set_book_volume_gain(&mut self, book_id: String, gain: f64) {
        let clamped = gain.clamp(0.5, 4.0);
        if let Some(book) = self.book_by_id_mut(&book_id) {
            book.volume_gain = Some(clamped);
            book.volume_gain_source = Some("manual".into());
            book.auto_volume = Some(false);
        }
        if self.audio.active_book_id.as_deref() == Some(book_id.as_str()) {
            self.set_active_book_gain(clamped as f32);
        }
        if self.demo_mode {
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let _ = rune::task::spawn("operalibre book volume", move || {
            let _ = api::set_book_volume(&sess, &book_id, clamped);
        });
    }

    /// Applies a new gain to the playing book. Crossing 1 reopens the track at the same
    /// position and play state on the player that can apply it (see `boost_player`).
    fn set_active_book_gain(&mut self, gain: f32) {
        self.audio.set_book_gain(gain);
        if !self.audio.needs_reload_for_gain() {
            return;
        }
        let Some(book) = self.active_book().cloned() else {
            return;
        };
        let was_playing = self.audio.is_playing();
        let (track, position) = (self.audio.track_index, self.audio.track_position);
        let sess = self.session.clone();
        self.audio
            .load_track_internal(&book, track, position, was_playing, sess.as_ref());
    }

    pub fn toggle_book_auto_volume(&mut self, book_id: String) {
        let next = !self
            .book_by_id(&book_id)
            .and_then(|b| b.auto_volume)
            .unwrap_or(false);
        if let Some(book) = self.book_by_id_mut(&book_id) {
            book.auto_volume = Some(next);
            if next {
                book.volume_gain = None;
                book.volume_gain_source = Some("auto".into());
            } else {
                book.volume_gain_source = Some("default".into());
            }
            let gain = book.effective_gain();
            if self.audio.active_book_id.as_deref() == Some(book_id.as_str()) {
                self.set_active_book_gain(gain);
            }
        }
        if self.demo_mode {
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let _ = rune::task::spawn("operalibre auto volume", move || {
            let res = api::set_book_auto_volume(&sess, &book_id, next);
            handle.update(move |s, _| {
                if s.session.as_ref() != Some(&sess) {
                    return;
                }
                if let Ok(updated) = res
                    && let Some(slot) = s.book_by_id_mut(&book_id)
                {
                    *slot = updated;
                }
            });
        });
    }

    /// Saves a clip from a book's detail page, only when that book is the one playing.
    pub fn save_clip_for_book(
        &mut self,
        book_id: &str,
        custom_title: Option<String>,
        custom_note: Option<String>,
    ) {
        if self.audio.active_book_id.as_deref() != Some(book_id) {
            self.show_toast("Play this book to save a clip", true);
            return;
        }
        self.quick_save_clip(custom_title, custom_note);
    }

    pub fn quick_save_clip(&mut self, custom_title: Option<String>, custom_note: Option<String>) {
        let Some(book) = self.active_book().cloned() else {
            self.show_toast("Start playing a book to save a clip", true);
            return;
        };
        let pos = self.audio.book_position;
        let start = (pos - 10.0).max(0.0);
        let end = (start + 30.0).min(book.total_duration().max(start + 15.0));
        let title = custom_title
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                book.chapter_at(pos)
                    .map(|c| format!("{} · {}", c.title, crate::models::format_clock(pos)))
            })
            .or_else(|| Some(format!("Clip at {}", crate::models::format_clock(pos))));
        let note = custom_note.filter(|n| !n.trim().is_empty());

        if self.demo_mode {
            let clip = Clip {
                id: format!("demo-clip-{}", api::now_unix_ms()),
                book_id: book.id.clone(),
                start_seconds: start,
                end_seconds: end,
                title,
                note,
                created_at: "Just now".into(),
                updated_at: "Just now".into(),
            };
            self.clips_by_book
                .entry(book.id)
                .or_insert_with(|| ClipList {
                    clips: Vec::new(),
                    can_export_audio: false,
                })
                .clips
                .push(clip);
            self.clip_title_input = TextEdit::new("");
            self.clip_note_input = TextEdit::new("");
            self.show_toast("Clip saved", false);
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let book_id = book.id.clone();
        self.clip_title_input = TextEdit::new("");
        self.clip_note_input = TextEdit::new("");
        let _ = rune::task::spawn("operalibre create clip", move || {
            let res = api::create_clip(&sess, &book_id, start, end, title, note);
            handle.update(move |s, _| match res {
                _ if s.session.as_ref() != Some(&sess) => {}
                Ok(clip) => {
                    s.clips_by_book
                        .entry(book_id)
                        .or_insert_with(|| ClipList {
                            clips: Vec::new(),
                            can_export_audio: false,
                        })
                        .clips
                        .push(clip);
                    s.show_toast("Clip saved", false);
                }
                Err(err) => s.show_toast(err, true),
            });
        });
    }

    pub fn remove_clip(&mut self, book_id: String, clip_id: String) {
        if let Some(list) = self.clips_by_book.get_mut(&book_id) {
            list.clips.retain(|c| c.id != clip_id);
        }
        if self.demo_mode {
            self.show_toast("Clip removed", false);
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let _ = rune::task::spawn("operalibre delete clip", move || {
            let _ = api::delete_clip(&sess, &book_id, &clip_id);
        });
    }

    /// Frame poll: updates playback clock, auto-advances tracks, ticks sleep timer, expires toasts.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;

        if let Some(t) = &self.toast
            && t.created.elapsed().as_secs_f32() >= 4.2
        {
            self.toast = None;
            changed = true;
        }

        let active = self.active_book().cloned();
        let (audio_changed, event) = self.audio.poll(active.as_ref());
        if audio_changed {
            changed = true;
            if let Some(b) = &active {
                self.apply_local_book_progress(&b.id, self.audio.book_position, LocalFinish::Keep);
            }
        }

        match event {
            AudioTickEvent::None => {}
            AudioTickEvent::ShouldSyncCheckpoint => {
                self.sync_active_progress(false, false);
            }
            AudioTickEvent::SleepTimerExpired => {
                self.sync_active_progress(false, false);
                self.show_toast("Sleep timer finished, playback paused", false);
                changed = true;
            }
            AudioTickEvent::TrackEnded => {
                if let Some(book) = active {
                    let next_track = self.audio.track_index + 1;
                    if next_track < book.tracks.len() {
                        let sess = self.session.clone();
                        self.audio
                            .load_track_internal(&book, next_track, 0.0, true, sess.as_ref());
                        self.sync_active_progress(false, false);
                    } else {
                        // Finished final track of the book — advance to Up Next queue if populated.
                        self.complete_active_book(book.id.clone());
                        if let Some(next_id) = self.take_next_queued_book() {
                            self.play_book(&next_id, None);
                            self.show_toast(
                                format!("Finished “{}” · playing next in queue", book.title),
                                false,
                            );
                        } else {
                            self.show_toast(format!("Finished “{}”", book.title), false);
                        }
                    }
                    changed = true;
                }
            }
        }

        if self.audio.is_playing() || self.audio.is_seeking() || self.audio.buffering {
            tx.wake_after(std::time::Duration::from_millis(200));
        } else if self.toast.is_some() {
            tx.wake_after(std::time::Duration::from_millis(500));
        }

        changed
    }
}

/// Mirrors the server's restart rule: an intentional seek near zero clears a finished override.
const RESTART_NEAR_ZERO_SECONDS: f64 = 60.0;

/// How a local progress update treats the book's finished override.
#[derive(Clone, Copy)]
enum LocalFinish {
    /// Keep whatever override the book already has.
    Keep,
    /// Replace the override (`Some(true)` finished, `Some(false)` unfinished, `None` cleared).
    Set(Option<bool>),
}

/// Sends the checkpoints kept while the server was unreachable, oldest first, stopping at the first
/// one it still can't take. Blocking; call from a background task.
fn send_pending_progress(session: &Session, account: &Account) {
    let mut pending: Vec<_> = account_cache::pending_progress(account)
        .into_iter()
        .collect();
    pending.sort_by_key(|(_, checkpoint)| checkpoint.sent_at_ms);
    for (book_id, checkpoint) in pending {
        match api::save_progress(session, &book_id, &checkpoint) {
            Ok(_) | Err(api::ProgressSaveError::Refused) => {
                account_cache::settle_progress(account, &book_id, checkpoint.sent_at_ms);
            }
            Err(api::ProgressSaveError::Retry) => return,
        }
    }
}

/// Applies a background request's result only if `session` is still the signed-in session, so a
/// response that arrives after sign-out (or after signing in to another account) is dropped.
pub(crate) fn update_for_session(
    handle: &AppHandle<AppState>,
    session: Session,
    f: impl FnOnce(&mut AppState, &mut Tx) + Send + 'static,
) {
    handle.update(move |s, tx| {
        if s.session.as_ref() == Some(&session) {
            f(s, tx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_state() -> (AppState, String) {
        let mut state = AppState {
            demo_mode: true,
            books: demo::demo_books(),
            ..AppState::default()
        };
        let id = state.books[0].id.clone();
        state.book_by_id_mut(&id).unwrap().progress = None;
        (state, id)
    }

    #[test]
    fn library_requests_covers_only_for_rows_on_screen() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let template = state.books[0].clone();
        state.books = (0..200)
            .map(|i| {
                let mut book = template.clone();
                book.id = format!("book-{i:03}");
                book.title = format!("Book {i:03}");
                book.cover_art_url = Some(format!("/covers/{i}.jpg"));
                book
            })
            .collect();
        state.screen = Screen::Library;
        state.grid_view = false;

        let mut rt = rune::Runtime::new(
            state,
            crate::views::root_view,
            (1280.0, 820.0),
            rune::Env::new(true, 1.0),
        );
        for _ in 0..3 {
            rt.frame(0.0);
        }
        let shown = rt.state.covers.shown_count();
        assert!(shown > 0, "rows on screen should request their covers");
        assert!(
            shown < 100,
            "{shown} of 200 covers requested before scrolling"
        );
    }

    /// Points the offline store at a fresh scratch folder for this test thread.
    fn scratch_offline_root(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("operalibre-desktop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::offline::TEST_ROOT.with(|root| *root.borrow_mut() = Some(dir.clone()));
        dir
    }

    /// A one-request-per-connection HTTP server answering with `statuses` in order, recording
    /// each request line.
    fn mock_server(statuses: Vec<u16>) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for status in statuses {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream);
                let mut request_line = String::new();
                let _ = reader.read_line(&mut request_line);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let _ = tx.send(format!(
                    "{} {}",
                    request_line.trim(),
                    String::from_utf8_lossy(&body)
                ));
                let reply = if status == 200 {
                    r#"{"bookId":"b","trackId":"t1","positionSeconds":1,"bookPositionSeconds":1}"#
                } else {
                    r#"{"error":"no"}"#
                };
                let _ = reader.get_mut().write_all(
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                );
            }
        });
        (url, rx)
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

    fn session_for(url: &str) -> Session {
        Session {
            server_url: url.into(),
            token: "tok".into(),
            media_token: None,
        }
    }

    #[test]
    fn progress_writes_say_whether_to_retry() {
        let (url, _requests) = mock_server(vec![200, 503, 401, 429, 404, 400]);
        let session = session_for(&url);
        let send = || api::save_progress(&session, "b", &checkpoint(5.0, 1));
        assert!(send().is_ok());
        for _ in 0..3 {
            assert!(matches!(send(), Err(api::ProgressSaveError::Retry)));
        }
        for _ in 0..2 {
            assert!(matches!(send(), Err(api::ProgressSaveError::Refused)));
        }
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let unreachable = session_for(&format!("http://{}", closed.local_addr().unwrap()));
        drop(closed);
        assert!(matches!(
            api::save_progress(&unreachable, "b", &checkpoint(5.0, 1)),
            Err(api::ProgressSaveError::Retry)
        ));
    }

    #[test]
    fn kept_checkpoints_are_sent_oldest_first_until_the_server_stops_taking_them() {
        let root = scratch_offline_root("pending-send");
        // Takes the first, refuses the second for good, then is unreachable again.
        let (url, requests) = mock_server(vec![200, 404, 503]);
        let account = Account {
            server_url: url.clone(),
            username: "ada".into(),
        };
        account_cache::queue_progress(&account, "first", &checkpoint(10.0, 100));
        account_cache::queue_progress(&account, "second", &checkpoint(20.0, 200));
        account_cache::queue_progress(&account, "third", &checkpoint(30.0, 300));
        send_pending_progress(&session_for(&url), &account);
        let sent: Vec<String> = requests.try_iter().collect();
        assert_eq!(sent.len(), 3);
        assert!(sent[0].starts_with("PUT /api/books/first/progress"));
        assert!(sent[2].starts_with("PUT /api/books/third/progress"));
        let left = account_cache::pending_progress(&account);
        assert_eq!(
            left.keys().collect::<Vec<_>>(),
            ["third"],
            "only the retryable one stays"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unreachable_server_at_startup_opens_downloaded_books_with_unsent_progress() {
        let root = scratch_offline_root("offline-start");
        let mut books = demo::demo_books();
        for book in &mut books {
            book.tracks.clear();
        }
        let (kept, other) = (books[0].id.clone(), books[1].id.clone());
        let secret = SavedSessionSecret {
            server_url: "https://books.example".into(),
            token: "tok".into(),
            media_token: None,
            username: "ada".into(),
        };
        let mut user = demo::demo_user();
        user.username = "ada".into();

        let mut online = AppState {
            session: Some(session_for(&secret.server_url)),
            user: Some(user),
            books: books.clone(),
            ..AppState::default()
        };
        online.offline.downloaded_ids.insert(kept.clone());
        online.save_offline_catalog();
        let account = online.account().unwrap();
        account_cache::queue_progress(&account, &kept, &checkpoint(1234.0, 1));

        let mut restarted = AppState::default();
        restarted.offline.downloaded_ids.insert(kept.clone());
        assert!(restarted.open_offline_library(&secret));
        assert!(restarted.is_authenticated());
        assert_eq!(restarted.books.len(), 1, "only downloaded books");
        assert!(restarted.book_by_id(&other).is_none());
        let position = restarted.book_by_id(&kept).unwrap().position_seconds();
        assert!(
            (position - 1234.0).abs() < 1e-6,
            "unsent progress shows: {position}"
        );

        let mut other_account = AppState::default();
        other_account.offline.downloaded_ids.insert(kept);
        let stranger = SavedSessionSecret {
            username: "bo".into(),
            ..secret
        };
        assert!(!other_account.open_offline_library(&stranger));
        assert!(!other_account.is_authenticated());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn quitting_keeps_the_last_position_on_disk_before_sending_it() {
        let root = scratch_offline_root("quit-checkpoint");
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.demo_mode = false;
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        state.session = Some(session_for(&url));
        let book_id = state.audio.active_book_id.clone().expect("a loaded book");
        state.audio.book_position = 321.0;
        state.save_progress_for_quit();
        let account = state.account().unwrap();
        let kept = account_cache::pending_progress(&account);
        assert_eq!(kept[&book_id].book_position_seconds, 321.0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_queue_skips_books_this_account_no_longer_has() {
        let (mut state, id) = demo_state();
        state.prefs.queue_book_ids = vec!["gone".into(), id.clone(), "also-gone".into()];
        assert_eq!(state.take_next_queued_book(), Some(id));
        assert_eq!(state.prefs.queue_book_ids, ["also-gone"]);
        assert_eq!(state.take_next_queued_book(), None);
        assert!(state.prefs.queue_book_ids.is_empty());
    }

    #[test]
    fn signing_out_forgets_typed_passwords() {
        let mut state = AppState {
            session: Some(Session {
                server_url: "https://a.example".into(),
                token: "account-a".into(),
                media_token: None,
            }),
            ..AppState::default()
        };
        state.current_pw_input = TextEdit::new("account-a-password");
        state.offline.downloading.insert("book".into(), 0.4);
        let previous = state.clear_account_state();
        assert!(
            state.offline.downloading.is_empty(),
            "a download cut off by sign-out can be started again"
        );
        assert_eq!(previous.map(|s| s.token), Some("account-a".into()));
        assert!(state.current_pw_input.text.is_empty());
        assert!(state.session.is_none());
    }

    #[test]
    fn position_updates_keep_a_finished_choice() {
        let (mut state, id) = demo_state();
        state.toggle_book_finished(id.clone(), true);
        state.apply_local_book_progress(&id, 12.0, LocalFinish::Keep);
        let progress = state.book_by_id(&id).unwrap().progress.clone().unwrap();
        assert_eq!(progress.finished_override, Some(true));
        assert_eq!(progress.status, "finished");
    }

    #[test]
    fn marking_unfinished_and_restarting_replace_the_override() {
        let (mut state, id) = demo_state();
        state.toggle_book_finished(id.clone(), false);
        state.apply_local_book_progress(&id, 120.0, LocalFinish::Keep);
        let progress = state.book_by_id(&id).unwrap().progress.clone().unwrap();
        assert_eq!(progress.finished_override, Some(false));
        assert_eq!(progress.status, "inProgress");

        state.toggle_book_finished(id.clone(), true);
        state.apply_local_book_progress(&id, 0.0, LocalFinish::Set(None));
        let progress = state.book_by_id(&id).unwrap().progress.clone().unwrap();
        assert_eq!(progress.finished_override, None);
        assert_eq!(progress.status, "notStarted");
    }
}

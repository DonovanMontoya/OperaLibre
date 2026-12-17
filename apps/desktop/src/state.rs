use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use rune::{AppHandle, ColorScheme, TextEdit, Tx, Waker};

use crate::account_cache::{
    self, Account, PendingCompletion, PendingWrite, RESTART_NEAR_ZERO_SECONDS,
};
use crate::api::{self, Session};
use crate::audio::{AudioEngine, AudioTickEvent};
use crate::covers::CoverStore;
use crate::demo;
use crate::models::{
    AuthUser, Book, BookChapterNotes, BookProgress, Clip, ClipList, CompletionWritePayload,
    FinishFeed, ProfileStats, Progress, ProgressWritePayload, SPEED_STEP, normalize_speed,
    timestamp_millis,
};
use crate::storage::{self, DesktopPrefs, SavedSessionSecret};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    ListenNow,
    Library,
    Games,
    Series,
    Stats,
    GetBooks,
    BookDetail(String),
    Reader,
    Admin,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LibraryFilter {
    All,
    InProgress,
    Unstarted,
    Finished,
    ReadAlong,
    Downloaded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    pub sources: crate::sources::Sources,
    pub incoming_gift: Option<String>,
    pub gifts: crate::gifts::GiftState,
    pub history: crate::history::History,
    pub shelf_open: bool,
    pub preview: Option<crate::reader::Preview>,
    pub games: crate::games::Games,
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
    pub reader: Option<crate::reader::Reader>,
    pub sidebar_open: bool,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub popover: OpenPopover,
    pub admin: crate::admin_state::AdminState,
    pub offline: crate::offline::OfflineStore,

    // Library & filtering
    pub books: Vec<Book>,
    pub library_loading: bool,
    pub rescanning: bool,
    pub search_input: TextEdit,
    pub filter: LibraryFilter,
    pub sort: LibrarySort,
    pub grid_view: bool,
    pub selected_series: Option<String>,

    // Book details auxiliary data
    pub clips_by_book: HashMap<String, ClipList>,
    pub notes_by_book: HashMap<String, ChapterNotes>,
    pub show_spoilers: bool,
    pub clip_title_input: TextEdit,
    pub clip_note_input: TextEdit,

    // Profile & activity
    pub stats: Option<ProfileStats>,
    pub listening: crate::listening::Listening,
    pub finish_feed: FinishFeed,

    // Playback & covers
    pub audio: AudioEngine,
    pub window_modes: crate::window_modes::WindowModes,
    pub covers: CoverStore,
    pub scrub_preview: Option<DockScrubPreview>,

    // Transient feedback
    pub toast: Option<Toast>,

    /// The newest progress or completion write made for each book, by its write timestamp. A
    /// reply to an older write is not applied over a newer local change (a late "finished"
    /// reply must not re-finish a book the listener has since restarted).
    pub latest_write_ms: HashMap<String, u64>,
    /// Counts progress-sharing writes, so only the newest one's reply is applied.
    pub sharing_write_seq: u64,
    /// The newest volume change (hand-set gain or auto volume) made for each book, so a reply to
    /// an older one doesn't replace it.
    pub latest_volume_write: HashMap<String, u64>,
    pub show_updates: bool,
    pub update_status: crate::updates::UpdateStatus,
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
            sources: Default::default(),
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
            reader: None,
            sidebar_open: true,
            inspector_open: false,
            inspector_tab: InspectorTab::Chapters,
            popover: OpenPopover::None,
            admin: crate::admin_state::AdminState::default(),
            offline: crate::offline::OfflineStore::scan_disk(),
            books: Vec::new(),
            library_loading: false,
            rescanning: false,
            search_input: TextEdit::new(""),
            filter: LibraryFilter::All,
            sort: LibrarySort::Recent,
            grid_view,
            selected_series: None,
            clips_by_book: HashMap::new(),
            notes_by_book: HashMap::new(),
            show_spoilers: false,
            clip_title_input: TextEdit::new(""),
            clip_note_input: TextEdit::new(""),
            stats: None,
            listening: Default::default(),
            incoming_gift: None,
            gifts: Default::default(),
            history: Default::default(),
            shelf_open: false,
            preview: None,
            games: Default::default(),
            finish_feed: FinishFeed::default(),
            audio,
            window_modes: Default::default(),
            covers: CoverStore::default(),
            scrub_preview: None,
            toast: None,
            latest_write_ms: HashMap::new(),
            sharing_write_seq: 0,
            latest_volume_write: HashMap::new(),
            show_updates: false,
            update_status: crate::updates::UpdateStatus::default(),
        }
    }
}

impl AppState {
    pub fn is_authenticated(&self) -> bool {
        self.demo_mode || self.sources.active() || (self.session.is_some() && self.user.is_some())
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.games.waker = Some(waker.clone());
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
        if let Ok(address) = crate::sources::checked_url(&self.server_input.text) {
            self.prefs.last_server_url = address;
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
        self.window_modes.desk = false;
        if self.screen != next {
            self.preview = None;
            if self.screen == Screen::Reader {
                self.reader = None;
            } else if !matches!(self.screen, Screen::BookDetail(_)) {
                self.prev_screen = self.screen.clone();
            }
            self.edit_clip(None);
            self.sources.disarm_removal();
            self.listening.removing = None;
            self.screen = next.clone();
            self.popover = OpenPopover::None;
            if let Screen::BookDetail(ref book_id) = next {
                self.detail_tab = DetailTab::Chapters;
                self.fetch_book_extras(book_id.clone());
            } else if matches!(next, Screen::Stats) {
                self.load_history();
            } else if matches!(next, Screen::Admin) {
                self.load_admin_data(false);
            } else if matches!(next, Screen::GetBooks) {
                self.load_get_books();
            } else if matches!(next, Screen::Settings) {
                self.load_agent_tokens();
            }
        }
    }

    pub fn open_book(&mut self, book_id: String) {
        self.navigate(Screen::BookDetail(book_id));
    }

    pub fn go_back(&mut self) {
        if let Some(reader) = self.reader.take() {
            self.screen = Screen::BookDetail(reader.book_id);
            return;
        }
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
        self.listening = Default::default();
        self.demo_mode = true;
        self.gifts = Default::default();
        self.history = Default::default();
        self.shelf_open = false;
        self.preview = None;
        self.games.reset();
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
        self.stats = Some(demo::demo_stats());
        self.finish_feed = demo::demo_finish_feed();
        self.admin = crate::admin_state::AdminState::demo();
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
        if rune::is_headless() || self.is_authenticated() || self.restore_source() {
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
            let server_id = api::check_health(&secret.server_url)
                .ok()
                .and_then(|h| h.server_id);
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
                        s.remember_source(server_id);
                        s.server_reachable = Some(true);
                        tx.instant();
                        s.refresh_library();
                        s.refresh_stats();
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
    pub(crate) fn open_offline_library(&mut self, secret: &SavedSessionSecret) -> bool {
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
        self.apply_pending_writes(&account);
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
    pub(crate) fn account(&self) -> Option<Account> {
        Some(Account {
            server_url: self.session.as_ref()?.server_url.clone(),
            username: self.user.as_ref()?.username.clone(),
        })
    }

    /// Shows checkpoints and finished/unfinished choices the server hasn't taken yet over the
    /// progress it last reported, in the order they were made.
    fn apply_pending_writes(&mut self, account: &Account) {
        for write in account_cache::pending_writes(account) {
            match write {
                PendingWrite::Progress(book_id, checkpoint) => {
                    let previous = self
                        .book_by_id(&book_id)
                        .and_then(|b| b.progress.as_ref())
                        .and_then(|p| p.finished_override);
                    let finished_override = carried_finished_override(
                        previous,
                        checkpoint.book_position_seconds,
                        checkpoint.intentional_seek,
                    );
                    self.apply_local_book_progress_at(
                        &book_id,
                        checkpoint.book_position_seconds,
                        LocalFinish::Set(finished_override),
                        checkpoint.sent_at_ms,
                    );
                }
                PendingWrite::Completion(book_id, pending) => {
                    let finished = pending.payload.finished;
                    let position = self.completion_position(
                        &book_id,
                        finished,
                        pending.payload.book_position_seconds,
                    );
                    self.apply_local_book_progress_at(
                        &book_id,
                        position,
                        LocalFinish::Set(Some(finished)),
                        pending.made_at_ms,
                    );
                }
            }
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
        if self.auth_busy || self.probe_source() {
            return;
        }
        let epoch = self.auth_epoch;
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
                if s.auth_epoch != epoch {return;}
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
        if self.auth_busy || self.submit_source() {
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
            let server_id = result
                .as_ref()
                .ok()
                .and_then(|_| api::check_health(&url).ok()?.server_id);
            handle.update(move |s, _| {
                // Signed out, entered the demo or signed in again while this was in flight. The
                // Keychain write happens below, so a superseded sign-in never saves its token.
                if s.auth_epoch != epoch {
                    return;
                }
                s.auth_busy = false;
                match result {
                    Ok(resp) => {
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
                        s.remember_source(server_id);
                        s.server_reachable = Some(true);
                        s.auth_error = None;
                        s.screen = Screen::ListenNow;
                        s.persist_prefs();
                        s.refresh_library();
                        s.refresh_stats();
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
        self.leave_source();
        let prev_session = self.clear_account_state();
        let _ = rune::task::spawn("operalibre logout", move || {
            if let Some(sess) = prev_session {
                let _ = api::logout(&sess);
            }
        });
    }

    /// Drops everything that belongs to the signed-in account and returns its session.
    pub(crate) fn clear_account_state(&mut self) -> Option<Session> {
        self.clear_source();
        self.window_modes.reset();
        self.audio.stop();
        // Their callbacks are dropped once the session changes, so nothing else would clear them.
        // The workers stop after their current file; a retry waits until they have.
        crate::offline::cancel_downloads(self.offline.downloading.keys().map(String::as_str));
        self.offline.downloading.clear();
        self.scrub_preview = None;
        self.covers.clear();
        let prev_session = self.session.take();
        self.user = None;
        self.demo_mode = false;
        self.books.clear();
        self.clips_by_book.clear();
        self.notes_by_book.clear();
        self.reader = None;
        self.stats = None;
        self.listening = Default::default();
        self.edit_clip(None);
        self.finish_feed = FinishFeed::default();
        self.gifts = Default::default();
        self.history = Default::default();
        self.shelf_open = false;
        self.preview = None;
        self.games.reset();
        // Admin data is per account and can hold a just-created assistant token in plain text.
        self.admin = crate::admin_state::AdminState::default();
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
        if self.refresh_source() {
            return;
        }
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
        let use_imports = self.prefs.connections.use_imports;
        let _ = rune::task::spawn("operalibre books", move || {
            let copies = if use_imports {
                crate::sources::local::books()
            } else {
                vec![]
            };
            // Send unsaved listening first, so the fetched library already includes it.
            if let Some(account) = account.clone() {
                let sess = sess.clone();
                let before_ms = api::next_write_ms();
                crate::progress_queue::run(move || send_pending_writes(&sess, &account, before_ms));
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
                        s.attach_editions(copies);
                        s.sources.retry = None;
                        s.receive_feed(feed);
                        s.server_reachable = Some(true);
                        if let Some(account) = &account {
                            s.apply_pending_writes(account);
                        }
                        s.save_offline_catalog();
                        if !s.audio.has_book() {
                            s.restore_initial_player_book();
                        }
                    }
                    Err(err) => {
                        s.source_failed();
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

    pub fn refresh_stats(&mut self) {
        if self.demo_mode {
            self.stats = Some(demo::demo_stats());
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let _ = rune::task::spawn("operalibre stats", move || {
            let res = api::get_profile_stats(&sess);
            handle.update(move |s, _| {
                if s.session.as_ref() != Some(&sess) {
                    return;
                }
                if let Ok(stats) = res {
                    s.stats = Some(stats);
                }
            });
        });
    }

    pub(crate) fn restore_initial_player_book(&mut self) {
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
                    .max_by_key(|b| b.progress_updated_ms())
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
        if crate::gifts::load_local_cover(self, book_id) {
            return;
        }
        if self.source_cover(book_id) {
            return;
        }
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
        let path = self
            .account()
            .and_then(|a| crate::downloads::cover_path(&a, &book_id, &url));
        let offline = self.server_reachable == Some(false);
        self.covers.mark_in_flight(book_id.clone());
        let _ = rune::task::spawn("operalibre cover", move || {
            let res = crate::downloads::cover(path.as_deref(), offline, || {
                api::fetch_cover_bytes(&sess, &url)
            });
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
        self.rate(book_id.clone(), None);
        self.fetch_chapter_notes(&book_id);
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let gift_session = session.clone();
        let gift_handle = handle.clone();
        let _ = rune::task::spawn("operalibre gift availability", move || {
            let status = crate::admin_api::get_book_gifts(&gift_session).ok();
            update_for_session(&gift_handle, gift_session, move |s, _| {
                s.admin.book_gifts = status
            });
        });
        if !self.clips_enabled() {
            return;
        }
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
        self.preview = None;
        self.window_modes.cancel_resume();
        let cancelled = self.listening.resume.take();
        if start_seconds.is_none()
            && !(self.audio.active_book_id.as_deref() == Some(book_id) && self.audio.is_playing())
            && (cancelled.as_ref().is_some_and(|(id, _)| id == book_id)
                || self.resume_jellyfin(book_id)
                || self.check_resume(book_id))
        {
            return;
        }
        self.play_resolved(book_id, start_seconds);
    }

    pub(crate) fn play_resolved(&mut self, book_id: &str, start_seconds: Option<f64>) {
        // A finished book that is loaded but not playing (it just ended, or startup restored it)
        // restarts from the beginning like any other finished book, rather than resuming at the
        // end.
        let restarts_loaded_finished_book =
            !self.audio.is_playing() && self.book_by_id(book_id).is_some_and(Book::is_finished);
        if self.audio.active_book_id.as_deref() == Some(book_id)
            && start_seconds.is_none()
            && !restarts_loaded_finished_book
        {
            if self.audio.last_error.is_some() && !self.audio.is_playing() {
                self.retry_active_track();
            } else {
                self.audio.toggle();
            }
            if !self.audio.is_playing() {
                self.listening_stop("paused");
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
        let id = self.audio.active_book_id.clone().or_else(|| {
            self.books
                .iter()
                .find(|b| b.is_in_progress())
                .or_else(|| self.books.first())
                .map(|b| b.id.clone())
        });
        if let Some(id) = id {
            self.play_book(&id, None);
        }
    }

    pub fn seek_active(&mut self, target_book_seconds: f64) {
        self.seek_from(
            target_book_seconds,
            if self.screen == Screen::Reader {
                "readAlong"
            } else {
                "scrub"
            },
        );
    }
    fn seek_from(&mut self, target_book_seconds: f64, source: &'static str) {
        self.listening.resume = None;
        let Some(book) = self.active_book().cloned() else {
            return;
        };
        let prev = self.audio.book_position;
        let sess = self.session.clone();
        self.audio
            .seek_book(&book, target_book_seconds, sess.as_ref());
        let pos = self.audio.book_position;
        self.apply_local_book_progress(&book.id, pos, LocalFinish::Keep);
        self.listening_skip(prev, pos, source);
        self.sync_active_progress(true, pos < prev - 5.0);
    }

    pub fn skip_active(&mut self, delta: f64) {
        self.listening.resume = None;
        let Some(book) = self.active_book().cloned() else {
            return;
        };
        let prev = self.audio.book_position;
        let sess = self.session.clone();
        self.audio.skip_by(&book, delta, sess.as_ref());
        let pos = self.audio.book_position;
        self.apply_local_book_progress(&book.id, pos, LocalFinish::Keep);
        self.listening_skip(prev, pos, "button");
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
            self.seek_from(ch.start_seconds, "chapter");
            return;
        }
        let next = (cur as isize + delta).clamp(0, book.chapters.len().saturating_sub(1) as isize)
            as usize;
        if let Some(ch) = book.chapters.get(next) {
            self.seek_from(ch.start_seconds, "chapter");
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
        self.apply_local_book_progress_at(book_id, position, finish, api::now_unix_ms());
    }

    fn apply_local_book_progress_at(
        &mut self,
        book_id: &str,
        position: f64,
        finish: LocalFinish,
        updated_at_ms: u64,
    ) {
        if let Some(book) = self.book_by_id_mut(book_id) {
            let finished_override = match finish {
                LocalFinish::Keep => book.progress.as_ref().and_then(|p| p.finished_override),
                LocalFinish::Set(value) => value,
            };
            book.progress = Some(book.local_progress(position, finished_override, updated_at_ms));
        }
    }

    pub fn sync_active_progress(&mut self, intentional_seek: bool, intentional_regression: bool) {
        self.send_progress(intentional_seek, intentional_regression, false);
    }

    /// Saves the current position before the app exits. The checkpoint is written to disk first,
    /// because the send runs on a background thread that quitting doesn't wait for; the next
    /// launch sends it if the server never took it.
    pub fn save_progress_for_quit(&mut self) {
        self.listening.resume = None;
        self.close_listening();
        self.send_progress(false, false, true);
        // Also the offline catalogue, so starting offline resumes here even if the kept
        // checkpoint is sent and dropped before the app closes.
        self.save_offline_catalog();
    }

    /// What a checkpoint does to the book's finished choice, by the server's rule: a seek into the
    /// first minute of a finished book restarts it and clears the choice; anything else keeps it.
    fn checkpoint_finish(
        &self,
        book_id: &str,
        position: f64,
        intentional_seek: bool,
    ) -> LocalFinish {
        let previous = self
            .book_by_id(book_id)
            .and_then(|b| b.progress.as_ref())
            .and_then(|p| p.finished_override);
        LocalFinish::Set(carried_finished_override(
            previous,
            position,
            intentional_seek,
        ))
    }

    fn send_progress(
        &mut self,
        intentional_seek: bool,
        intentional_regression: bool,
        keep_on_disk_first: bool,
    ) {
        if self.sync_source(keep_on_disk_first, intentional_seek) {
            return;
        }
        if self.demo_mode {
            if let Some(id) = self.audio.active_book_id.clone() {
                let finish =
                    self.checkpoint_finish(&id, self.audio.book_position, intentional_seek);
                self.apply_local_book_progress(&id, self.audio.book_position, finish);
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
        let sent_at_ms = api::next_write_ms();
        self.latest_write_ms.insert(book_id.clone(), sent_at_ms);
        let finish = self.checkpoint_finish(&book_id, pos, intentional_seek);
        self.apply_local_book_progress_at(&book_id, pos, finish, sent_at_ms);

        let payload = ProgressWritePayload {
            track_id,
            position_seconds: self.audio.track_position,
            book_position_seconds: pos,
            duration_seconds: (self.audio.track_duration > 0.0)
                .then_some(self.audio.track_duration),
            sent_at_ms,
            intentional_seek,
            intentional_regression,
            tz_offset_minutes: api::local_tz_offset_minutes(),
            speed: f64::from(self.audio.speed),
            client: "operalibre-desktop-rune".into(),
        };
        let account = self.account();
        // A seek is also kept first: if the app quits before it is sent, the quit checkpoint
        // inherits its flags from the kept copy, and without them the server would refuse the
        // backward position as an automatic regression.
        let keep_on_disk_first = keep_on_disk_first || intentional_seek || intentional_regression;
        if keep_on_disk_first && let Some(account) = &account {
            account_cache::queue_progress(account, &book_id, &payload);
        }
        let handle = self.handle.clone();
        // Queued behind earlier writes, so an older checkpoint can't land after a later seek.
        crate::progress_queue::submit(move || {
            let saved = deliver_progress(&sess, account.as_ref(), &book_id, &payload).is_ok();
            if saved && let Some(account) = &account {
                resume_after_reconnect(&sess, account, handle.as_ref(), payload.sent_at_ms);
            }
        });
    }

    pub fn toggle_book_finished(&mut self, book_id: String, finished: bool) {
        self.listening.resume = None;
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
        let pos = self.completion_position(&book_id, finished, None);
        let made_at_ms = api::next_write_ms();
        self.latest_write_ms.insert(book_id.clone(), made_at_ms);
        self.apply_local_book_progress_at(
            &book_id,
            pos,
            LocalFinish::Set(Some(finished)),
            made_at_ms,
        );
        if finished
            && self.prefs.reading.remove_finished
            && !self.sources.local
            && !book_id.starts_with("local-")
            && self.offline.is_downloaded(&book_id)
        {
            self.remove_offline_book(&book_id);
        }
        if self.complete_source(&book_id, finished) {
            return;
        }
        let done_message = if finished {
            "Marked as finished"
        } else {
            "Marked as unfinished"
        };
        if self.demo_mode {
            self.show_toast(done_message, false);
            return;
        }
        let Some(sess) = self.session.clone() else {
            return;
        };
        let pending = PendingCompletion {
            made_at_ms,
            payload: final_position.unwrap_or(CompletionWritePayload {
                finished,
                track_id: None,
                position_seconds: None,
                book_position_seconds: None,
                duration_seconds: None,
                tz_offset_minutes: None,
            }),
        };
        // On disk before it is sent, so a choice made offline (or a send cut off by quitting)
        // is sent again later instead of lost.
        let account = self.account();
        if let Some(account) = &account {
            account_cache::queue_completion(account, &book_id, &pending);
        }
        let handle = self.handle.clone();
        // Through the same queue as checkpoints, so a slow "finished" can't land after a
        // restart made later.
        crate::progress_queue::submit(move || {
            let sent = deliver_completion(&sess, account.as_ref(), &book_id, &pending);
            if matches!(sent, CompletionSent::Saved(_))
                && let Some(account) = &account
            {
                resume_after_reconnect(&sess, account, handle.as_ref(), pending.made_at_ms);
            }
            let Some(handle) = handle else {
                return;
            };
            update_for_session(&handle, sess, move |s, _| match sent {
                CompletionSent::Saved(progress) => {
                    s.apply_saved_completion(&book_id, made_at_ms, progress);
                    s.show_toast(done_message, false);
                }
                CompletionSent::Kept => s.show_toast(
                    format!("{done_message}. It will sync when the server is reachable."),
                    false,
                ),
                CompletionSent::Refused(err) => s.show_toast(err, true),
                CompletionSent::Superseded => {}
            });
        });
    }

    /// Where a finished/unfinished choice leaves the book locally: the end when finished,
    /// otherwise `kept_position` (the position a kept choice carries) or where the book is now.
    fn completion_position(
        &self,
        book_id: &str,
        finished: bool,
        kept_position: Option<f64>,
    ) -> f64 {
        let book = self.book_by_id(book_id);
        if finished {
            book.map_or(0.0, Book::total_duration)
        } else {
            kept_position.unwrap_or_else(|| book.map_or(0.0, Book::position_seconds))
        }
    }

    /// Shows the progress the server reports for a completion, unless a newer write for the book
    /// was made since (a restart after "finished" must not be re-finished by the late reply).
    fn apply_saved_completion(&mut self, book_id: &str, made_at_ms: u64, progress: BookProgress) {
        if self.latest_write_ms.get(book_id) != Some(&made_at_ms) {
            return;
        }
        if let Some(book) = self.book_by_id_mut(book_id) {
            book.progress = Some(progress);
        }
    }

    pub fn set_book_volume_gain(&mut self, book_id: String, gain: f64) {
        let clamped = gain.clamp(0.5, 4.0);
        self.latest_volume_write
            .insert(book_id.clone(), api::next_write_ms());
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
        // In order with auto-volume changes too, since a hand-set gain turns auto volume off.
        crate::progress_queue::SETTINGS.submit(move || {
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
        let made_at_ms = api::next_write_ms();
        self.latest_volume_write.insert(book_id.clone(), made_at_ms);
        if let Some(book) = self.book_by_id_mut(&book_id) {
            book.auto_volume = Some(next);
            if next {
                book.volume_gain = None;
                book.volume_gain_source = Some("auto".into());
            } else if book.volume_gain_source.as_deref() != Some("manual") {
                // The gain the server resolved from auto volume goes with it; a hand-set one stays.
                book.volume_gain = None;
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
        crate::progress_queue::SETTINGS.submit(move || {
            let res = api::set_book_auto_volume(&sess, &book_id, next);
            update_for_session(&handle, sess, move |s, _| {
                if let Ok(updated) = res {
                    s.apply_volume_reply(&book_id, made_at_ms, &updated);
                }
            });
        });
    }

    /// Takes the volume settings the server resolved after an auto-volume change and plays the
    /// active book at that gain. Only the volume fields are copied, so the reply can't replace
    /// newer local progress, and it is skipped if a newer volume change was made since (another
    /// toggle, or a hand-set gain).
    fn apply_volume_reply(&mut self, book_id: &str, made_at_ms: u64, updated: &Book) {
        if self.latest_volume_write.get(book_id) != Some(&made_at_ms) {
            return;
        }
        let Some(book) = self.book_by_id_mut(book_id) else {
            return;
        };
        book.volume_gain = updated.volume_gain;
        book.volume_gain_source
            .clone_from(&updated.volume_gain_source);
        book.auto_volume = updated.auto_volume;
        book.audio_analysis.clone_from(&updated.audio_analysis);
        let gain = book.effective_gain();
        if self.audio.active_book_id.as_deref() == Some(book_id) {
            self.set_active_book_gain(gain);
        }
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
        self.poll_source(tx);
        let mut changed = self.poll_preview(tx) | self.poll_games(tx);
        changed |= self.poll_review(tx);
        changed |= self.poll_turn(tx);

        if self.session.is_some()
            && !self.library_loading
            && self
                .listening
                .last_feed
                .is_none_or(|t| t.elapsed().as_secs() >= 60)
        {
            self.refresh_feed(false);
        }
        if self.session.is_some() {
            tx.wake_after(std::time::Duration::from_secs(60));
        }
        if let Some(t) = &self.toast
            && t.created.elapsed().as_secs_f32() >= 4.2
        {
            self.toast = None;
            changed = true;
        }

        let active = self.active_book().cloned();
        let before_poll = (
            self.audio.book_position,
            self.audio.track_position,
            self.audio.is_playing(),
        );
        let (audio_changed, event) = self.audio.poll(active.as_ref());
        if !matches!(
            event,
            AudioTickEvent::SleepTimerExpired | AudioTickEvent::TrackEnded
        ) {
            self.recover_playback(before_poll);
        }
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
                self.listening_stop("sleepTimer");
                self.sync_active_progress(false, false);
                self.show_toast("Sleep timer finished, playback paused", false);
                changed = true;
            }
            AudioTickEvent::TrackEnded => {
                if let Some(book) = active {
                    // An end-of-chapter sleep timer whose chapter ended with this track stops
                    // here, before the next track or queued book starts.
                    let sleep_stop = self.audio.take_sleep_stop_at_track_end(&book);
                    if sleep_stop {
                        self.listening_stop("sleepTimer");
                    }
                    let next_track = self.audio.track_index + 1;
                    if next_track < book.tracks.len() {
                        let sess = self.session.clone();
                        // Loaded paused on a sleep stop, so pressing play carries on from here.
                        self.audio.load_track_internal(
                            &book,
                            next_track,
                            0.0,
                            !sleep_stop,
                            sess.as_ref(),
                        );
                        self.sync_active_progress(false, false);
                        if sleep_stop {
                            self.show_toast("Sleep timer finished, playback paused", false);
                        }
                    } else {
                        // Finished final track of the book — advance to Up Next queue if populated.
                        if !sleep_stop {
                            self.listening_stop("bookEnd");
                        }
                        self.complete_active_book(book.id.clone());
                        if !sleep_stop && let Some(next_id) = self.take_next_queued_book() {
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

        if let Some(delay) = self.track_listening() {
            tx.wake_after(delay);
        }
        self.sync_player_windows(tx);
        self.update_reader_position(tx) || changed
    }
}

/// How a local progress update treats the book's finished override.
#[derive(Clone, Copy)]
enum LocalFinish {
    /// Keep whatever override the book already has.
    Keep,
    /// Replace the override (`Some(true)` finished, `Some(false)` unfinished, `None` cleared).
    Set(Option<bool>),
}

/// The server's rule for a checkpoint's effect on a finished/unfinished choice: an intentional seek
/// near the start of a finished book is a restart and clears it; anything else keeps it.
fn carried_finished_override(
    previous: Option<bool>,
    book_position: f64,
    intentional_seek: bool,
) -> Option<bool> {
    let restarting =
        intentional_seek && previous == Some(true) && book_position < RESTART_NEAR_ZERO_SECONDS;
    if restarting { None } else { previous }
}

/// What became of a finished/unfinished choice after trying to send it.
enum CompletionSent {
    /// The server took it and reports this progress.
    Saved(BookProgress),
    /// The server can't take it now; it stays on disk and is sent again later.
    Kept,
    /// The server refused it for good, with its reason.
    Refused(String),
    /// A newer choice for the book replaced it before it went out; that one is sent instead.
    Superseded,
}

/// Sends a checkpoint, after any older kept write for its book, so the server sees one book's
/// writes in the order they were made. A checkpoint that can't go is kept on disk. Blocking; runs
/// on the progress queue.
fn deliver_progress(
    session: &Session,
    account: Option<&Account>,
    book_id: &str,
    payload: &ProgressWritePayload,
) -> Result<Progress, api::ProgressSaveError> {
    let Some(account) = account else {
        return api::save_progress(session, book_id, payload);
    };
    if !send_pending_for_book(session, account, book_id, payload.sent_at_ms) {
        account_cache::queue_progress(account, book_id, payload);
        return Err(api::ProgressSaveError::Retry);
    }
    let payload = account_cache::with_pending_seek_intent(account, book_id, payload);
    let result = api::save_progress(session, book_id, &payload);
    match &result {
        Ok(saved) => {
            record_saved_progress(account, book_id, &payload, saved);
            account_cache::settle_progress(account, book_id, payload.sent_at_ms);
        }
        Err(api::ProgressSaveError::Retry) => {
            account_cache::queue_progress(account, book_id, &payload);
        }
        Err(api::ProgressSaveError::Refused) => {
            account_cache::settle_progress(account, book_id, payload.sent_at_ms);
        }
    }
    result
}

/// Sends a finished/unfinished choice, after any older kept write for its book. It was kept on
/// disk before it was queued and stays there until the server takes or refuses it. Blocking; runs
/// on the progress queue.
fn deliver_completion(
    session: &Session,
    account: Option<&Account>,
    book_id: &str,
    pending: &PendingCompletion,
) -> CompletionSent {
    let Some(account) = account else {
        return match api::set_completion(session, book_id, &pending.payload) {
            Ok(saved) => CompletionSent::Saved(saved),
            Err(api::CompletionSaveError::Retry) => {
                CompletionSent::Refused("Could not reach the server to save this.".into())
            }
            Err(api::CompletionSaveError::Refused(err)) => CompletionSent::Refused(err),
        };
    };
    if !send_pending_for_book(session, account, book_id, pending.made_at_ms) {
        account_cache::queue_completion(account, book_id, pending);
        return CompletionSent::Kept;
    }
    // The kept copy can carry the position an earlier choice ended at (see
    // `account_cache::queue_completion`), so send that one.
    let pending = match account_cache::pending_completions(account).remove(book_id) {
        Some(kept) if kept.made_at_ms > pending.made_at_ms => return CompletionSent::Superseded,
        Some(kept) if kept.made_at_ms == pending.made_at_ms => kept,
        _ => pending.clone(),
    };
    match api::set_completion(session, book_id, &pending.payload) {
        Ok(saved) => {
            record_saved_completion(account, book_id, &saved);
            account_cache::settle_completion(account, book_id, pending.made_at_ms);
            CompletionSent::Saved(saved)
        }
        Err(api::CompletionSaveError::Retry) => {
            account_cache::queue_completion(account, book_id, &pending);
            CompletionSent::Kept
        }
        Err(api::CompletionSaveError::Refused(err)) => {
            account_cache::settle_completion(account, book_id, pending.made_at_ms);
            CompletionSent::Refused(err)
        }
    }
}

/// After the write made at `sent_ms` gets through: send what was kept from before it while
/// offline, then reload the library if startup had to open it from downloads. Later kept writes
/// are left to their own queued jobs, so they aren't sent ahead of writes queued before them.
fn resume_after_reconnect(
    session: &Session,
    account: &Account,
    handle: Option<&AppHandle<AppState>>,
    sent_ms: u64,
) {
    send_pending_writes(session, account, sent_ms);
    if let Some(handle) = handle {
        update_for_session(handle, session.clone(), |s, _| {
            if s.server_reachable == Some(false) {
                s.refresh_library();
            }
        });
    }
}

/// Sends one kept write and drops it once the server has taken or refused it. Returns `false`
/// when the server can't take it now (it stays kept).
fn send_kept_write(session: &Session, account: &Account, write: &PendingWrite) -> bool {
    match write {
        PendingWrite::Progress(book_id, checkpoint) => {
            match api::save_progress(session, book_id, checkpoint) {
                Ok(saved) => record_saved_progress(account, book_id, checkpoint, &saved),
                Err(api::ProgressSaveError::Refused) => {}
                Err(api::ProgressSaveError::Retry) => return false,
            }
            account_cache::settle_progress(account, book_id, checkpoint.sent_at_ms);
        }
        PendingWrite::Completion(book_id, pending) => {
            match api::set_completion(session, book_id, &pending.payload) {
                Ok(saved) => record_saved_completion(account, book_id, &saved),
                Err(api::CompletionSaveError::Refused(_)) => {}
                Err(api::CompletionSaveError::Retry) => return false,
            }
            account_cache::settle_completion(account, book_id, pending.made_at_ms);
        }
    }
    true
}

/// Sends the writes kept while the server was unreachable that were made before `before_ms`,
/// oldest first, stopping at the first one it still can't take. Blocking; call from a background
/// task.
fn send_pending_writes(session: &Session, account: &Account, before_ms: u64) {
    for write in account_cache::pending_writes(account) {
        if write.made_at_ms() >= before_ms {
            return;
        }
        if !send_kept_write(session, account, &write) {
            return;
        }
    }
}

/// Sends the kept writes for `book_id` made before `before_ms`, oldest first. Returns `false` if
/// one of them still can't go, in which case a newer write for the book must wait behind it.
fn send_pending_for_book(
    session: &Session,
    account: &Account,
    book_id: &str,
    before_ms: u64,
) -> bool {
    account_cache::pending_writes(account)
        .iter()
        .filter(|write| write.book_id() == book_id && write.made_at_ms() < before_ms)
        .all(|write| send_kept_write(session, account, write))
}

/// Copies progress the server took into the saved offline catalogue before the kept copy is
/// dropped, so starting offline later resumes from it, not from when the catalogue was saved.
fn record_saved_progress(
    account: &Account,
    book_id: &str,
    checkpoint: &ProgressWritePayload,
    saved: &Progress,
) {
    // A refused write leaves the server's older position, which must not move the catalogue
    // back from what this app saved itself.
    if saved.accepted == Some(false) {
        return;
    }
    let updated_at_ms = match timestamp_millis(&saved.updated_at) {
        0 => checkpoint.sent_at_ms,
        ms => ms,
    };
    let position = checkpoint.book_position_seconds;
    account_cache::update_catalog_book(account, book_id, |book| {
        let previous = book.progress.as_ref().and_then(|p| p.finished_override);
        let finished_override =
            carried_finished_override(previous, position, checkpoint.intentional_seek);
        book.progress = Some(book.local_progress(position, finished_override, updated_at_ms));
    });
}

fn record_saved_completion(account: &Account, book_id: &str, saved: &BookProgress) {
    account_cache::update_catalog_book(account, book_id, |book| {
        book.progress = Some(saved.clone());
    });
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

    /// Read back by both progress and completion writes.
    const SAVED_REPLY: &str = r#"{"bookId":"b","trackId":"t1","positionSeconds":1,"bookPositionSeconds":1,"status":"inProgress"}"#;

    /// A one-request-per-connection HTTP server answering with `statuses` in order, recording
    /// each request line.
    fn mock_server(statuses: Vec<u16>) -> (String, std::sync::mpsc::Receiver<String>) {
        mock_server_replying(
            statuses
                .into_iter()
                .map(|status| (status, SAVED_REPLY.to_owned()))
                .collect(),
        )
    }

    /// Like `mock_server`, with the body of each successful reply.
    fn mock_server_replying(
        replies: Vec<(u16, String)>,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (status, reply_body) in replies {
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
                    reply_body.as_str()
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
        send_pending_writes(&session_for(&url), &account, u64::MAX);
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

    fn kept_completion(finished: bool, made_at_ms: u64) -> PendingCompletion {
        PendingCompletion {
            made_at_ms,
            payload: CompletionWritePayload {
                finished,
                track_id: Some("t1".into()),
                position_seconds: Some(3600.0),
                book_position_seconds: Some(3600.0),
                duration_seconds: None,
                tz_offset_minutes: Some(0),
            },
        }
    }

    fn restart(sent_at_ms: u64) -> ProgressWritePayload {
        ProgressWritePayload {
            intentional_seek: true,
            intentional_regression: true,
            ..checkpoint(0.0, sent_at_ms)
        }
    }

    fn test_account(url: &str) -> Account {
        Account {
            server_url: url.into(),
            username: "ada".into(),
        }
    }

    #[test]
    fn a_kept_completion_reaches_the_server_before_a_later_restart() {
        let root = scratch_offline_root("completion-then-restart");
        let (url, requests) = mock_server(vec![200, 200]);
        let account = test_account(&url);
        account_cache::queue_completion(&account, "b", &kept_completion(true, 100));
        let sent = deliver_progress(&session_for(&url), Some(&account), "b", &restart(200));
        assert!(sent.is_ok());
        let sent: Vec<String> = requests.try_iter().collect();
        assert_eq!(sent.len(), 2);
        assert!(
            sent[0].starts_with("PUT /api/books/b/completion"),
            "{sent:?}"
        );
        assert!(sent[1].starts_with("PUT /api/books/b/progress"), "{sent:?}");
        assert!(account_cache::pending_writes(&account).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_restart_waits_behind_a_completion_the_server_cannot_take_yet() {
        let root = scratch_offline_root("restart-waits");
        // Down while the restart is made, back up later.
        let (url, requests) = mock_server(vec![503]);
        let account = test_account(&url);
        account_cache::queue_completion(&account, "b", &kept_completion(true, 100));
        let sent = deliver_progress(&session_for(&url), Some(&account), "b", &restart(200));
        assert!(matches!(sent, Err(api::ProgressSaveError::Retry)));
        let sent: Vec<String> = requests.try_iter().collect();
        assert_eq!(
            sent.len(),
            1,
            "the restart is not sent ahead of the completion"
        );
        let kept: Vec<u64> = account_cache::pending_writes(&account)
            .iter()
            .map(PendingWrite::made_at_ms)
            .collect();
        assert_eq!(kept, [100, 200], "both kept, in order");

        let (url, requests) = mock_server(vec![200, 200]);
        let moved = test_account(&url);
        account_cache::queue_completion(&moved, "b", &kept_completion(true, 100));
        account_cache::queue_progress(&moved, "b", &restart(200));
        send_pending_writes(&session_for(&url), &moved, u64::MAX);
        let sent: Vec<String> = requests.try_iter().collect();
        assert!(
            sent[0].starts_with("PUT /api/books/b/completion"),
            "{sent:?}"
        );
        assert!(
            sent[1].starts_with("PUT /api/books/b/progress") && sent[1].contains("intentionalSeek"),
            "{sent:?}"
        );
        assert!(account_cache::pending_writes(&moved).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_completion_replaced_by_a_newer_choice_is_not_sent() {
        let root = scratch_offline_root("completion-superseded");
        let (url, requests) = mock_server(vec![200]);
        let account = test_account(&url);
        account_cache::queue_completion(&account, "b", &kept_completion(false, 300));
        let sent = deliver_completion(
            &session_for(&url),
            Some(&account),
            "b",
            &kept_completion(true, 100),
        );
        assert!(matches!(sent, CompletionSent::Superseded));
        assert_eq!(requests.try_iter().count(), 0);
        assert_eq!(
            account_cache::pending_completions(&account)["b"].made_at_ms,
            300
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn finishing_a_book_offline_is_kept_until_the_server_takes_it() {
        let root = scratch_offline_root("offline-completion");
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.demo_mode = false;
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        state.session = Some(session_for(&url));
        let book_id = state.audio.active_book_id.clone().expect("a loaded book");
        state.offline.downloaded_ids.insert(book_id.clone());
        state.save_offline_catalog();
        state.complete_active_book(book_id.clone());

        let account = state.account().unwrap();
        let kept = &account_cache::pending_completions(&account)[&book_id];
        assert!(kept.payload.finished);
        assert!(
            kept.payload.track_id.is_some(),
            "with the position it ended at"
        );

        // Starting again without the server shows the book finished.
        let secret = SavedSessionSecret {
            server_url: url,
            token: "tok".into(),
            media_token: None,
            username: account.username.clone(),
        };
        let mut restarted = AppState::default();
        restarted.offline.downloaded_ids.insert(book_id.clone());
        assert!(restarted.open_offline_library(&secret));
        assert!(restarted.book_by_id(&book_id).unwrap().is_finished());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn saved_progress_reaches_the_offline_catalogue_before_the_kept_copy_is_dropped() {
        let root = scratch_offline_root("catalogue-after-save");
        let reply =
            r#"{"bookId":"b","trackId":"t1","positionSeconds":777,"bookPositionSeconds":777}"#;
        // A refused late checkpoint: the server answers with the position it kept.
        let refused = r#"{"bookId":"b","trackId":"t1","positionSeconds":777,"bookPositionSeconds":777,"accepted":false}"#;
        let (url, _requests) =
            mock_server_replying(vec![(200, reply.into()), (200, refused.into())]);
        let account = test_account(&url);
        let mut book = demo::demo_books().remove(0);
        book.id = "b".into();
        book.progress = Some(book.local_progress(10.0, None, 1));
        account_cache::save_catalog(
            &account,
            &account_cache::Catalog {
                user: None,
                books: vec![book],
            },
        );
        account_cache::queue_progress(&account, "b", &checkpoint(777.0, 50));
        let sent = deliver_progress(
            &session_for(&url),
            Some(&account),
            "b",
            &checkpoint(777.0, 50),
        );
        assert!(sent.is_ok());
        assert!(account_cache::pending_writes(&account).is_empty());
        let catalog = account_cache::load_catalog(&account).unwrap();
        assert_eq!(catalog.books[0].position_seconds(), 777.0);

        let late = checkpoint(5.0, 60);
        assert!(deliver_progress(&session_for(&url), Some(&account), "b", &late).is_ok());
        let catalog = account_cache::load_catalog(&account).unwrap();
        assert_eq!(
            catalog.books[0].position_seconds(),
            777.0,
            "a refused write doesn't move the catalogue"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_late_completion_reply_does_not_refinish_a_restarted_book() {
        let (mut state, id) = demo_state();
        state.toggle_book_finished(id.clone(), true);
        let finished_at = state.latest_write_ms[&id];
        let finished = state.book_by_id(&id).unwrap().progress.clone().unwrap();
        // The listener restarts the book before the server's reply arrives.
        state.latest_write_ms.insert(id.clone(), finished_at + 1);
        state.apply_local_book_progress(&id, 0.0, LocalFinish::Set(None));
        state.apply_saved_completion(&id, finished_at, finished.clone());
        assert!(!state.book_by_id(&id).unwrap().is_finished());

        state.latest_write_ms.insert(id.clone(), finished_at);
        state.apply_saved_completion(&id, finished_at, finished);
        assert!(state.book_by_id(&id).unwrap().is_finished());
    }

    #[test]
    fn turning_auto_volume_off_drops_its_gain_from_the_playing_book() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let id = state.audio.active_book_id.clone().expect("a loaded book");
        let book = state.book_by_id_mut(&id).unwrap();
        book.auto_volume = Some(true);
        book.volume_gain = Some(0.6);
        book.volume_gain_source = Some("auto".into());
        state.set_active_book_gain(0.6);

        state.toggle_book_auto_volume(id.clone());
        assert!((state.audio.book_gain - 1.0).abs() < 1e-6);

        // The server's reply sets what is heard.
        let toggled_at = state.latest_volume_write[&id];
        let mut reply = state.book_by_id(&id).unwrap().clone();
        reply.volume_gain = Some(0.8);
        reply.volume_gain_source = Some("manual".into());
        state.apply_volume_reply(&id, toggled_at, &reply);
        assert!((state.audio.book_gain - 0.8).abs() < 1e-6);

        // A gain set by hand after the toggle isn't undone by the toggle's reply.
        state.set_book_volume_gain(id.clone(), 0.7);
        reply.volume_gain = Some(1.0);
        reply.volume_gain_source = Some("default".into());
        state.apply_volume_reply(&id, toggled_at, &reply);
        assert!((state.audio.book_gain - 0.7).abs() < 1e-6);
        assert_eq!(state.book_by_id(&id).unwrap().volume_gain, Some(0.7));
    }

    #[test]
    fn transport_restarts_a_restored_finished_book() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let id = state.audio.active_book_id.clone().unwrap();
        state.audio.pause();
        state.toggle_book_finished(id.clone(), true);
        state.audio.book_position = state.audio.book_duration - 1.0;
        state.toggle_playback();
        assert!(state.audio.is_playing());
        assert!(state.audio.book_position < 1.0);
        assert!(!state.book_by_id(&id).unwrap().is_finished());
    }

    #[test]
    fn offline_scan_requires_every_manifest_file() {
        let root = scratch_offline_root("scan");
        let dir = crate::offline::book_dir("book").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = crate::offline::OfflineManifest {
            book_id: "book".into(),
            track_files: vec!["track_000.mp3".into(), "track_001.mp3".into()],
            has_reading_file: true,
            has_sync_file: true,
            total_bytes: 4,
        };
        for name in ["track_000.mp3", "track_001.mp3", "reading.bin", "sync.json"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let reading = || crate::offline::local_reading_bytes("book", false);
        assert!(reading().is_none());
        crate::offline::write_manifest(&dir, &manifest).unwrap();
        assert_eq!(reading().unwrap(), b"x");
        let ready = || crate::offline::OfflineStore::scan_disk().is_downloaded("book");
        assert!(ready());
        for name in ["track_001.mp3", "reading.bin", "sync.json"] {
            std::fs::remove_file(dir.join(name)).unwrap();
            assert!(!ready(), "missing {name}");
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn listening_to_the_loaded_finished_book_restarts_it() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let id = state.audio.active_book_id.clone().expect("a loaded book");
        state.audio.pause();
        state.toggle_book_finished(id.clone(), true);
        assert!(state.book_by_id(&id).unwrap().is_finished());
        state.play_book(&id, None);
        assert!(state.audio.is_playing());
        assert!(
            state.audio.book_position < 1.0,
            "{}",
            state.audio.book_position
        );
        assert!(!state.book_by_id(&id).unwrap().is_finished());

        // While it plays, the same button pauses as before.
        state.play_book(&id, None);
        assert!(!state.audio.is_playing());
    }

    #[test]
    fn a_rewind_keeps_its_intent_when_the_app_quits_before_sending_it() {
        let root = scratch_offline_root("rewind-then-quit");
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.demo_mode = false;
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        state.session = Some(session_for(&url));
        let book_id = state.audio.active_book_id.clone().expect("a loaded book");
        state.audio.book_position = 100.0;
        state.sync_active_progress(true, true);
        state.audio.book_position = 110.0;
        state.save_progress_for_quit();
        let account = state.account().unwrap();
        let kept = &account_cache::pending_progress(&account)[&book_id];
        assert_eq!(kept.book_position_seconds, 110.0);
        assert!(kept.intentional_seek && kept.intentional_regression);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn seeking_to_the_start_of_a_finished_book_clears_finished_locally() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let id = state.audio.active_book_id.clone().expect("a loaded book");
        state.toggle_book_finished(id.clone(), true);
        state.seek_active(1_800.0);
        assert!(
            state.book_by_id(&id).unwrap().is_finished(),
            "a seek elsewhere keeps the choice"
        );
        state.seek_active(10.0);
        let progress = state.book_by_id(&id).unwrap().progress.clone().unwrap();
        assert_eq!(progress.finished_override, None);
        assert_eq!(progress.status, "inProgress");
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
    fn signing_out_forgets_the_accounts_admin_secrets() {
        let mut state = AppState {
            session: Some(Session {
                server_url: "https://a.example".into(),
                token: "account-a".into(),
                media_token: None,
            }),
            ..AppState::default()
        };
        state.admin.current_pw_input = TextEdit::new("account-a-password");
        state.admin.revealed_agent_token = Some("olagent_secret_for_a".into());
        state.offline.downloading.insert("book".into(), 0.4);
        let previous = state.clear_account_state();
        assert!(
            state.offline.downloading.is_empty(),
            "a download cut off by sign-out can be started again"
        );
        assert_eq!(previous.map(|s| s.token), Some("account-a".into()));
        assert!(state.admin.revealed_agent_token.is_none());
        assert!(state.admin.current_pw_input.text.is_empty());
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

mod jellyfin;
pub(crate) mod local;
use crate::{
    api::{self, Session},
    models::{AuthUser, Book},
    state::{AppState, AuthMode, Screen},
    storage::{self, SavedSessionSecret},
    theme::{Palette, ty},
    views::secondary_button,
};
pub use jellyfin::Jellyfin;
use rune::{El, TextEdit, Tx, col, row, text};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Sources {
    pub jellyfin_login: bool,
    pub local: bool,
    remove: Option<String>,
    jellyfin: bool,
    pub(crate) retry: Option<Instant>,
    playing: Option<(String, f64)>,
    importing: bool,
    attempt: u64,
}
impl Sources {
    pub fn disarm_removal(&mut self) {
        self.remove = None;
    }
    pub fn active(&self) -> bool {
        self.local || self.jellyfin
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Connections {
    profiles: Vec<Profile>,
    active: Option<u64>,
    local: bool,
    device: u64,
    pub(crate) use_imports: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Profile {
    key: u64,
    url: String,
    username: String,
    jellyfin: bool,
    server_id: Option<String>,
}
impl Connections {
    pub fn has_profiles(&self) -> bool {
        !self.profiles.is_empty()
    }
}
impl Profile {
    fn alias(&self, other: &Self) -> bool {
        self.key != other.key
            && self.jellyfin == other.jellyfin
            && self.username == other.username
            && self.server_id.as_deref().is_some_and(|id| !id.is_empty())
            && self.server_id == other.server_id
    }
    fn credentials(&self) -> Option<SavedSessionSecret> {
        storage::read_profile(self.key)
            .filter(|s| self.url == s.server_url && self.username == s.username)
    }
    fn connect(&self, device: u64) -> Result<Connected, String> {
        checked_url(&self.url)?;
        let secret = self.credentials().ok_or("Sign in again for this address")?;
        let (actual, user, token, can_download) = if self.jellyfin {
            let mut client = jelly(&self.url, device, String::new());
            let actual = Some(client.identity()?);
            self.check_identity(&actual)?;
            client.token = secret.token.clone();
            (actual, client.user(None)?, None, client.can_download)
        } else {
            let actual = api::check_health(&self.url)?.server_id;
            self.check_identity(&actual)?;
            let status = api::auth_status(&self.url, Some(&secret.token))?;
            (
                actual,
                status.user.ok_or("This session expired. Sign in again.")?,
                status.media_token,
                false,
            )
        };
        if user.username != self.username {
            return Err("The saved account changed. Sign in again.".into());
        }
        Ok(Connected {
            profile: Profile {
                server_id: actual,
                ..self.clone()
            },
            secret: SavedSessionSecret {
                media_token: token.or(secret.media_token),
                ..secret
            },
            user,
            can_download,
        })
    }
    fn check_identity(&self, actual: &Option<String>) -> Result<(), String> {
        if self.server_id.is_some() && self.server_id != *actual {
            Err("The server identity changed. Sign in again to use this address.".into())
        } else {
            Ok(())
        }
    }
}
struct Connected {
    profile: Profile,
    secret: SavedSessionSecret,
    user: AuthUser,
    can_download: bool,
}
fn jelly(base: &str, device: u64, token: String) -> Jellyfin {
    Jellyfin {
        base: base.into(),
        can_download: false,
        token,
        device: format!("opera-mac-{device}"),
    }
}
fn hash(value: &str) -> u64 {
    value
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |a, b| {
            (a ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        })
}
pub(crate) fn checked_url(raw: &str) -> Result<String, String> {
    let url = api::normalize_server_url(raw);
    let uri = url
        .parse::<ureq::http::Uri>()
        .map_err(|_| "Enter a valid server address")?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || uri.host().is_none()
        || url.contains(['@', '?', '#', '\\'])
    {
        return Err("Use a server address without a password, query or fragment.".into());
    }
    let host = uri
        .host()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    let private = match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_private()
                || ip.is_link_local()
                || ip.is_loopback()
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        Err(_) => {
            !host.contains('.')
                || [
                    ".local",
                    ".lan",
                    ".internal",
                    ".home.arpa",
                    ".localhost",
                    ".ts.net",
                ]
                .iter()
                .any(|suffix| host.ends_with(suffix))
        }
    };
    if !private && uri.scheme_str() != Some("https") {
        return Err("Use HTTPS for a public server address.".into());
    }
    Ok(url)
}

impl AppState {
    fn active_profile(&self) -> Option<&Profile> {
        let c = &self.prefs.connections;
        c.profiles.iter().find(|p| Some(p.key) == c.active)
    }
    fn device_id(&mut self) -> u64 {
        let id = &mut self.prefs.connections.device;
        if *id == 0 {
            *id = api::next_write_ms();
        }
        *id
    }
    pub fn choose_login(&mut self, jellyfin: bool) {
        self.sources.retry = None;
        self.auth_epoch += 1;
        self.auth_mode = AuthMode::SignIn;
        self.auth_error = None;
        self.sources.jellyfin_login = jellyfin;
        self.auth_busy = false;
        self.restoring_session = false;
        self.server_reachable = None;
        self.password_input = TextEdit::new("");
        self.setup_token_input = TextEdit::new("");
    }
    pub fn remember_source(&mut self, server_id: Option<String>) {
        let (Some(user), Some(sess)) = (&self.user, &self.session) else {
            return;
        };
        let secret = SavedSessionSecret {
            username: user.username.clone(),
            server_url: sess.server_url.clone(),
            token: sess.token.clone(),
            media_token: sess.media_token.clone(),
        };
        self.remember(secret, server_id, false);
    }
    fn remember(&mut self, secret: SavedSessionSecret, server_id: Option<String>, jellyfin: bool) {
        let c = &mut self.prefs.connections;
        let key = c
            .profiles
            .iter()
            .find(|p| {
                p.url == secret.server_url
                    && p.username == secret.username
                    && p.jellyfin == jellyfin
            })
            .map_or_else(api::next_write_ms, |p| p.key);
        c.active = None;
        c.local = false;
        if storage::save_profile(key, &secret) {
            c.profiles.retain(|p| p.key != key);
            c.profiles.push(Profile {
                key,
                url: secret.server_url,
                username: secret.username,
                jellyfin,
                server_id,
            });
            c.active = Some(key);
            storage::clear_saved_session();
        } else {
            self.show_toast(
                "Keychain unavailable. Sign in again after restarting.",
                true,
            );
        }
        storage::save_prefs(&self.prefs);
    }
    fn forget_profile(&mut self, key: u64) {
        if self.restoring_session {
            self.sources.attempt += 1;
            self.restoring_session = false;
        }
        self.prefs.connections.profiles.retain(|p| p.key != key);
        if self.prefs.connections.active == Some(key) {
            self.prefs.connections.active = None;
        }
        storage::forget_profile(key);
        storage::save_prefs(&self.prefs);
    }
    fn switch_source(&mut self) {
        if self.is_authenticated() {
            self.sync_active_progress(false, false);
            self.stop_jellyfin();
        }
        self.auth_epoch += 1;
        self.clear_account_state();
        self.auth_busy = false;
        self.restoring_session = false;
        self.auth_mode = AuthMode::SignIn;
        self.server_reachable = None;
        self.auth_error = None;
        self.prefs.connections.active = None;
        self.prefs.connections.local = false;
        self.password_input = TextEdit::new("");
        self.setup_token_input = TextEdit::new("");
        self.prefs.queue_book_ids.clear();
        self.prefs.last_book_id = None;
        self.prev_screen = Screen::ListenNow;
        storage::save_prefs(&self.prefs);
    }
    pub fn clear_source(&mut self) {
        self.sources = Sources::default();
        self.latest_volume_write.clear();
        self.latest_write_ms.clear();
        self.search_input = TextEdit::new("");
        self.selected_series = None;
        self.prev_screen = Screen::ListenNow;
        self.audio.jellyfin = None;
        self.audio.device_editions.clear();
        self.library_loading = false;
        self.rescanning = false;
    }
    fn stop_jellyfin(&mut self) {
        if let (Some(j), Some((id, pos))) =
            (self.audio.jellyfin.clone(), self.sources.playing.take())
        {
            crate::progress_queue::submit(move || {
                let _ = j.report("/Stopped", &id, pos, true);
            });
        }
    }
    pub fn leave_source(&mut self) {
        self.stop_jellyfin();
        self.prefs.queue_book_ids.clear();
        self.prefs.last_book_id = None;
        if self.demo_mode || cfg!(test) || rune::is_headless() {
            return;
        }
        if let Some(j) = self.audio.jellyfin.clone() {
            crate::progress_queue::submit(move || j.logout());
        }
        if let Some(key) = self.prefs.connections.active {
            self.forget_profile(key);
        }
        self.prefs.connections.local = false;
        storage::save_prefs(&self.prefs);
        storage::clear_saved_session();
    }
    pub fn restore_source(&mut self) -> bool {
        if self.prefs.connections.local {
            self.open_local();
            return true;
        }
        if let Some(profile) = self.active_profile().cloned() {
            self.connect_profile(profile, true);
            return true;
        }
        !self.prefs.connections.profiles.is_empty()
    }
    fn connect_profile(&mut self, profile: Profile, reconnect: bool) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let device = self.device_id();
        if !self.is_authenticated() {
            self.auth_epoch += 1;
        }
        let epoch = self.auth_epoch;
        self.sources.attempt += 1;
        let attempt = self.sources.attempt;
        self.auth_busy = false;
        self.restoring_session = true;
        let aliases = self
            .prefs
            .connections
            .profiles
            .iter()
            .filter(|p| reconnect && profile.alias(p))
            .cloned()
            .collect::<Vec<_>>();
        let _ = rune::task::spawn("restore address", move || {
            let mut result = profile.connect(device);
            if result.as_ref().is_err_and(|e| api_unreachable(e)) && !aliases.is_empty() {
                let (tx, rx) = std::sync::mpsc::channel();
                for alias in aliases {
                    let sender = tx.clone();
                    let _ = rune::task::spawn("check saved address", move || {
                        if let Ok(c) = alias.connect(device) {
                            let _ = sender.send(c);
                        }
                    });
                }
                drop(tx);
                if let Ok(c) = rx.recv() {
                    result = Ok(c)
                }
            }
            handle.update(move |s, _| {
                if s.auth_epoch != epoch || s.sources.attempt != attempt {
                    return;
                }
                s.restoring_session = false;
                match result {
                    Ok(connected) => {
                        if !s
                            .prefs
                            .connections
                            .profiles
                            .iter()
                            .any(|p| p.key == connected.profile.key)
                        {
                            return;
                        }
                        if s.is_authenticated() && !reconnect {
                            s.switch_source();
                        }
                        s.activate(connected);
                    }
                    Err(e) => {
                        if s.is_authenticated() {
                            s.show_toast(e, true);
                            if reconnect {
                                s.source_failed();
                            }
                            return;
                        }
                        s.sources.jellyfin_login = profile.jellyfin;
                        s.server_input = TextEdit::new(&profile.url);
                        s.username_input = TextEdit::new(&profile.username);
                        if reconnect
                            && api_unreachable(&e)
                            && let Some(secret) = profile.credentials()
                            && if profile.jellyfin {
                                s.open_offline_jellyfin(&profile, &secret)
                            } else {
                                s.open_offline_library(&secret)
                            }
                        {
                            s.source_failed();
                        } else {
                            s.auth_error = Some(e);
                            if reconnect && s.auth_error.as_deref().is_some_and(api_unreachable) {
                                s.source_failed();
                            }
                        }
                    }
                }
            });
        });
    }
    fn activate(&mut self, c: Connected) {
        self.sources.retry = None;
        self.server_reachable = Some(true);
        self.auth_error = None;
        self.demo_mode = false;
        self.server_input = TextEdit::new(c.profile.url.clone());
        self.username_input = TextEdit::new(c.profile.username.clone());
        self.password_input = TextEdit::new("");
        self.user = Some(c.user);
        if c.profile.jellyfin {
            self.sources.jellyfin = true;
            let mut client = jelly(&c.profile.url, self.device_id(), c.secret.token.clone());
            client.can_download = c.can_download;
            self.audio.jellyfin = Some(client);
        } else {
            self.session = Some(Session {
                server_url: c.profile.url,
                token: c.secret.token.clone(),
                media_token: c.secret.media_token.clone(),
            });
        }
        self.remember(c.secret, c.profile.server_id, c.profile.jellyfin);
        self.refresh_library();
        if !c.profile.jellyfin {
            self.refresh_stats();
        }
    }
    pub fn source_failed(&mut self) {
        self.server_reachable = Some(false);
        self.sources.retry = Some(Instant::now());
    }
    pub fn poll_source(&mut self, tx: &mut Tx) {
        if self.sources.retry.is_some()
            && !self.auth_busy
            && !self.restoring_session
            && !self.demo_mode
            && let Some(profile) = self.active_profile().cloned()
        {
            tx.wake_after(Duration::from_secs(2));
            if self
                .sources
                .retry
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(25))
            {
                self.sources.retry = None;
                self.connect_profile(profile, true);
            }
        }
        let Some(j) = self.audio.jellyfin.clone() else {
            return;
        };
        let track = self
            .audio
            .track_id
            .clone()
            .filter(|_| self.audio.is_playing());
        if self.sources.playing.as_ref().map(|p| &p.0) != track.as_ref() {
            let old = self.sources.playing.take();
            let position = self.audio.track_position;
            self.sources.playing = track.clone().map(|id| (id, position));
            crate::progress_queue::submit(move || {
                if let Some((id, prev)) = old {
                    let _ = j.report("/Stopped", &id, prev, true);
                }
                if let Some(id) = track {
                    let _ = j.report("", &id, position, false);
                }
            })
        } else if let Some((_, pos)) = &mut self.sources.playing {
            *pos = self.audio.track_position;
        }
    }
    pub fn probe_source(&mut self) -> bool {
        if !self.sources.jellyfin_login {
            return false;
        }
        let Some(h) = self.handle.clone() else {
            return true;
        };
        let url = checked_url(&self.server_input.text);
        let device = self.device_id();
        self.auth_epoch += 1;
        let epoch = self.auth_epoch;
        self.auth_busy = true;
        let _ = rune::task::spawn("check Jellyfin", move || {
            let result = url.and_then(|u| jelly(&u, device, String::new()).identity());
            h.update(move |s, _| {
                if s.auth_epoch == epoch {
                    s.auth_busy = false;
                    s.server_reachable = Some(result.is_ok());
                    s.auth_error = result.err();
                }
            });
        });
        true
    }
    pub fn submit_source(&mut self) -> bool {
        let base = match checked_url(&self.server_input.text) {
            Ok(url) => url,
            Err(e) => {
                self.auth_error = Some(e);
                return true;
            }
        };
        self.sources.retry = None;
        if !self.sources.jellyfin_login {
            return false;
        }
        let Some(h) = self.handle.clone() else {
            return true;
        };
        let username = self.username_input.text.trim().to_owned();
        let pw = self.password_input.text.clone();
        if username.is_empty() || pw.is_empty() {
            self.auth_error = Some("Enter a username and password".into());
            return true;
        }
        let device = self.device_id();
        self.auth_busy = true;
        self.restoring_session = false;
        self.auth_epoch += 1;
        let epoch = self.auth_epoch;
        let _ = rune::task::spawn("sign in to Jellyfin", move || {
            let mut client = jelly(&base, device, String::new());
            let result = client.identity().and_then(|server_id| {
                let user = client.user(Some((&username, &pw)))?;
                Ok(Connected {
                    profile: Profile {
                        key: 0,
                        url: base.clone(),
                        username: user.username.clone(),
                        server_id: Some(server_id),
                        jellyfin: true,
                    },
                    secret: SavedSessionSecret {
                        token: client.token,
                        username: user.username.clone(),
                        server_url: base,
                        media_token: None,
                    },
                    user,
                    can_download: client.can_download,
                })
            });
            h.update(move |s, _| {
                if s.auth_epoch == epoch {
                    s.auth_busy = false;
                    match result {
                        Ok(c) => s.activate(c),
                        Err(e) => s.auth_error = Some(e),
                    }
                }
            });
        });
        true
    }
    pub fn resume_jellyfin(&mut self, id: &str) -> bool {
        let (Some(client), Some(handle), Some(user)) = (
            self.audio.jellyfin.clone(),
            self.handle.clone(),
            self.user.as_ref(),
        ) else {
            return false;
        };
        if self.server_reachable == Some(false) {
            return false;
        }
        let Some(book) = self.book_by_id(id).cloned() else {
            return false;
        };
        let user = user.id.clone();
        let serial = api::next_write_ms();
        let id = id.to_owned();
        self.listening.resume = Some((id.clone(), serial));
        crate::progress_queue::submit(move || {
            let point = client.resume(&user, &book);
            handle.update(move |s, _| {
                if !s
                    .listening
                    .resume
                    .as_ref()
                    .is_some_and(|(_, n)| *n == serial)
                {
                    return;
                }
                s.listening.resume = None;
                let active = s.audio.active_book_id.as_ref() == Some(&id);
                if let Some(point) = point
                    && let Some(book) = s.book_by_id_mut(&id)
                    && (book.progress.is_none()
                        || crate::models::timestamp_millis(&point.updated_at)
                            > book.progress_updated_ms())
                {
                    book.progress = Some(point);
                    if active {
                        let book = book.clone();
                        s.audio
                            .load_book(&book, book.position_seconds(), false, None);
                    }
                }
                s.play_resolved(&id, None);
            });
        });
        true
    }
    pub fn source_cover(&mut self, id: &str) -> bool {
        let Some(client) = self.audio.jellyfin.clone() else {
            return self.sources.local;
        };
        let Some(path) = self.book_by_id(id).and_then(|b| self.covers.needs_fetch(b)) else {
            return true;
        };
        let Some(handle) = self.handle.clone() else {
            return true;
        };
        let cache = self
            .jellyfin_account()
            .and_then(|account| crate::downloads::cover_path(&account, id, &path));
        let offline = self.server_reachable == Some(false);
        let id = id.to_owned();
        self.covers.mark_in_flight(id.clone());
        let epoch = self.auth_epoch;
        let _ = rune::task::spawn("Jellyfin cover", move || {
            let result = crate::downloads::cover(cache.as_deref(), offline, || client.cover(&path));
            handle.update(move |s, _| {
                if s.auth_epoch == epoch {
                    match result {
                        Ok(data) => {
                            s.covers
                                .store_bytes(id, data, s.audio.active_book_id.as_deref())
                        }
                        Err(_) => s.covers.mark_failed(id),
                    }
                }
            });
        });
        true
    }
    pub(crate) fn open_local(&mut self) {
        if self.is_authenticated() || !self.prefs.connections.local {
            self.switch_source();
        }
        self.sources.local = true;
        self.prefs.connections.local = true;
        self.user = Some(AuthUser {
            id: "local".into(),
            username: "On this Mac".into(),
            is_admin: false,
            is_owner: false,
            created_at: String::new(),
            avatar: None,
            share_progress: None,
            announce_finishes: None,
            notify_finishes: None,
        });
        storage::save_prefs(&self.prefs);
        self.refresh_library();
        self.screen = Screen::Library;
    }
    fn import_local(&self, tx: &mut Tx) {
        let epoch = self.auth_epoch;
        let opts = rune::FileDialogOptions {
            title: "Choose tracks for one book and an optional reading file".into(),
            ..Default::default()
        }
        .filter(
            "Audiobooks and reading files",
            &[
                "mp3", "m4b", "m4a", "aac", "flac", "wav", "ogg", "opus", "aiff", "epub", "pdf",
                "html", "txt",
            ],
        );
        tx.open_files(opts, move |s: &mut AppState, result, _| {
            if epoch != s.auth_epoch || s.sources.importing {
                return;
            }
            let (Ok(Some(paths)), Some(handle)) = (result, s.handle.clone()) else {
                return;
            };
            s.sources.importing = true;
            let _ = rune::task::spawn("import local files", move || {
                let result = local::import(&paths);
                handle.update(move |s, _| {
                    if epoch == s.auth_epoch {
                        s.sources.importing = false;
                        match result {
                            Ok(b) => {
                                s.show_toast(format!("Imported {}", b.title), false);
                                s.refresh_library();
                            }
                            Err(e) => s.show_toast(e, true),
                        }
                    }
                });
            });
        });
    }
    pub fn attach_editions(&mut self, copies: Vec<Book>) {
        self.audio.device_editions = local::editions(&mut self.books, &copies);
    }
    pub fn refresh_source(&mut self) -> bool {
        if !self.sources.active() {
            return false;
        }
        let (Some(handle), Some(user)) = (self.handle.clone(), self.user.as_ref()) else {
            return true;
        };
        if self.library_loading {
            return true;
        }
        self.library_loading = true;
        let epoch = self.auth_epoch;
        let user_id = user.id.clone();
        let j = self.audio.jellyfin.clone();
        let local = j.is_none();
        let server = self
            .active_profile()
            .and_then(|p| p.server_id.clone())
            .unwrap_or_default();
        let use_imports = self.prefs.connections.use_imports;
        let _ = rune::task::spawn("load library", move || {
            let books = if let Some(client) = j {
                client.library(&user_id, &server)
            } else {
                Ok(local::books())
            };
            let copies = if !local && use_imports {
                local::books()
            } else {
                vec![]
            };
            let offline = local.then(crate::offline::OfflineStore::scan_disk);
            handle.update(move |s, _| {
                if epoch == s.auth_epoch {
                    s.library_loading = false;
                    match books {
                        Ok(books) => {
                            if let Some(offline) = offline {
                                s.offline = offline;
                            }
                            s.books = books;
                            s.attach_editions(copies);
                            s.save_jellyfin_catalog();
                            s.sources.retry = None;
                            if !local {
                                s.server_reachable = Some(true);
                            }
                            if !s.audio.has_book() {
                                s.restore_initial_player_book();
                            }
                        }
                        Err(e) => {
                            s.show_toast(e, true);
                            s.source_failed();
                        }
                    }
                }
            });
        });
        true
    }
    pub fn sync_source(&mut self, quitting: bool, seek: bool) -> bool {
        let Some(id) = self.audio.active_book_id.clone() else {
            return self.sources.active();
        };
        if self.sources.local || self.audio.device_editions.contains_key(&id) {
            let key = self.audio.device_editions.get(&id).unwrap_or(&id);
            if let Some(book) = self.active_book() {
                let flag = book
                    .progress
                    .as_ref()
                    .and_then(|p| p.finished_override)
                    .filter(|_| !seek || self.audio.book_position >= 60.);
                let progress =
                    book.local_progress(self.audio.book_position, flag, api::next_write_ms());
                if let Err(e) = local::save_progress(key, &progress) {
                    self.show_toast(e, true);
                }
                if self.sources.local
                    && let Some(b) = self.book_by_id_mut(&id)
                {
                    b.progress = Some(progress);
                }
            }
        }
        self.save_jellyfin_catalog();
        if let (Some(j), Some(track)) = (self.audio.jellyfin.clone(), self.audio.track_id.clone()) {
            let position = self.audio.track_position;
            let paused = !self.audio.is_playing();
            let restart = seek && self.audio.book_position < 60.;
            let report = move || {
                if restart {
                    let _ = j.completion(std::slice::from_ref(&track), false);
                }
                let _ = j.report(
                    if quitting { "/Stopped" } else { "/Progress" },
                    &track,
                    position,
                    paused,
                );
            };
            if quitting {
                crate::progress_queue::run(report)
            } else {
                crate::progress_queue::submit(report)
            }
        }
        self.sources.active()
    }
    pub fn complete_source(&mut self, id: &str, finished: bool) -> bool {
        if !self.sources.active() {
            return false;
        }
        self.save_jellyfin_catalog();
        let Some(book) = self.book_by_id(id) else {
            return true;
        };
        if let (Some(j), Some(handle)) = (self.audio.jellyfin.clone(), self.handle.clone()) {
            let ids = book.tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
            let epoch = self.auth_epoch;
            crate::progress_queue::submit(move || {
                if let Err(e) = j.completion(&ids, finished) {
                    handle.update(move |s, _| {
                        if s.auth_epoch == epoch {
                            s.show_toast(e, true);
                            s.refresh_library()
                        }
                    });
                }
            });
        } else if let Some(progress) = &book.progress
            && let Err(e) = local::save_progress(id, progress)
        {
            self.show_toast(e, true);
        }
        true
    }
}
fn api_unreachable(e: &str) -> bool {
    e.starts_with("Could not reach") || e.starts_with("Jellyfin request failed")
}

pub fn profiles(s: &AppState, p: &Palette) -> El {
    let mut list = col().w_full().gap(6.);
    for profile in &s.prefs.connections.profiles {
        if s.prefs.connections.active == Some(profile.key) && s.is_authenticated() {
            continue;
        }
        let key = profile.key;
        let target = profile.clone();
        list = list.child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.)
                .center_y()
                .child(
                    text(format!(
                        "{} · {}",
                        profile.username,
                        if profile.jellyfin {
                            "Jellyfin"
                        } else {
                            "OperaLibre"
                        }
                    ))
                    .color(p.primary)
                    .font(ty::caption()),
                )
                .child(
                    text(profile.url.clone())
                        .font(ty::meta())
                        .color(p.muted)
                        .truncate()
                        .min_w(0.)
                        .grow(1.),
                )
                .child(secondary_button(
                    format!("switch-{key}"),
                    "Connect",
                    None,
                    false,
                    p,
                    move |s| s.connect_profile(target.clone(), false),
                ))
                .child(secondary_button(
                    format!("forget-{key}"),
                    "Forget",
                    None,
                    false,
                    p,
                    move |s| s.forget_profile(key),
                )),
        );
    }
    list
}
pub fn settings(s: &AppState, p: &Palette) -> El {
    let mut controls = row().w_full().flex_wrap().gap(8.).child(secondary_button(
        "add-source",
        "Sign in at another address",
        None,
        false,
        p,
        |s| s.switch_source(),
    ));
    if s.sources.local {
        controls = controls.child(import_button(s, p))
    } else {
        controls = controls.child(secondary_button(
            "local-books",
            "On this Mac",
            None,
            false,
            p,
            |s| s.open_local(),
        ));
        if !s.demo_mode {
            controls = controls.child(secondary_button(
                "use-imports",
                "Use matching local audio",
                None,
                s.prefs.connections.use_imports,
                p,
                |s| {
                    s.prefs.connections.use_imports = !s.prefs.connections.use_imports;
                    s.persist_prefs();
                    s.refresh_library()
                },
            ));
        }
    }
    col().w_full().padding(20.).gap(12.).radius(12.).fill(p.card_bg).border(1.,p.hairline)
        .child(text("Libraries").font(ty::section_title()).color(p.primary))
        .child(text("Sign in once at each address. When a server is unreachable, OperaLibre checks saved addresses for the same server and account.").font(ty::caption()).color(p.secondary).wrap())
        .child(controls).child(profiles(s,p))
}
fn import_button(s: &AppState, p: &Palette) -> El {
    secondary_button(
        "pick-local",
        if s.sources.importing {
            "Importing…"
        } else {
            "Import a book"
        },
        None,
        false,
        p,
        |_| {},
    )
    .on_press_tx(|s: &mut AppState, tx| s.import_local(tx))
}
pub fn import_bar(s: &AppState, p: &Palette) -> Option<El> {
    s.sources.local.then(||row().w_full().gap(12.).padding(16.).center_y().flex_wrap()
        .child(import_button(s,p))
        .child(text("Select the audio tracks for one book, a reading file, or both. Your originals stay where they are.").font(ty::caption()).color(p.secondary).wrap().grow(1.).min_w(0.)))
}
pub fn local_button(p: &Palette) -> El {
    secondary_button(
        "enter-local",
        "On this Mac",
        None,
        false,
        p,
        AppState::open_local,
    )
}

impl AppState {
    fn jellyfin_account(&self) -> Option<crate::account_cache::Account> {
        let p = self.active_profile().filter(|_| self.sources.jellyfin)?;
        Some(crate::account_cache::Account {
            server_url: format!("jellyfin:{}", p.server_id.as_deref()?),
            username: p.username.clone(),
        })
    }
    pub fn save_jellyfin_catalog(&self) {
        if let Some(account) = self.jellyfin_account() {
            let books = self
                .books
                .iter()
                .filter(|b| self.offline.is_downloaded(&b.id))
                .cloned()
                .collect();
            crate::account_cache::save_catalog(
                &account,
                &crate::account_cache::Catalog {
                    user: self.user.clone(),
                    books,
                },
            );
        }
    }
    fn open_offline_jellyfin(&mut self, profile: &Profile, secret: &SavedSessionSecret) -> bool {
        let Some(server) = profile.server_id.as_ref() else {
            return false;
        };
        let account = crate::account_cache::Account {
            server_url: format!("jellyfin:{server}"),
            username: profile.username.clone(),
        };
        let Some(mut catalog) = crate::account_cache::load_catalog(&account) else {
            return false;
        };
        catalog.books.retain(|b| self.offline.is_downloaded(&b.id));
        if catalog.books.is_empty() || catalog.user.is_none() {
            return false;
        }
        self.sources.jellyfin = true;
        self.audio.jellyfin = Some(jelly(&profile.url, self.device_id(), secret.token.clone()));
        self.user = catalog.user;
        self.books = catalog.books;
        self.restore_initial_player_book();
        self.show_toast("Showing downloaded Jellyfin books", false);
        true
    }
    pub fn download_source(&mut self, book: &Book) -> bool {
        let Some(client) = self.audio.jellyfin.clone() else {
            return self.sources.local;
        };
        let (Some(handle), Some(dir), Some(slot)) = (
            self.handle.clone(),
            crate::offline::book_dir(&book.id),
            crate::offline::claim_download(&book.id),
        ) else {
            return true;
        };
        let book = book.clone();
        let epoch = self.auth_epoch;
        self.offline.downloading.insert(book.id.clone(), 0.);
        let _ = rune::task::spawn("download Jellyfin audiobook", move || {
            let result = client.download(&book, &dir, &slot, |frac| {
                let id = book.id.clone();
                handle.update(move |s, _| {
                    if s.auth_epoch == epoch {
                        s.offline.downloading.insert(id, frac);
                    }
                });
            });
            handle.update(move |s, _| {
                if s.auth_epoch == epoch {
                    s.offline.downloading.remove(&book.id);
                    match result {
                        Ok(size) => {
                            s.offline.downloaded_ids.insert(book.id.clone());
                            s.offline.total_bytes_by_book.insert(book.id, size);
                            s.save_jellyfin_catalog();
                            s.show_toast("Saved for offline listening", false);
                        }
                        Err(e) => s.show_toast(e, true),
                    }
                }
            });
        });
        true
    }
}
pub fn remove_import(s: &AppState, book: &Book, p: &Palette) -> Option<El> {
    if !s.sources.local {
        return None;
    }
    let id = book.id.clone();
    let armed = s.sources.remove.as_ref() == Some(&id);
    Some(
        row()
            .gap(8.)
            .child(secondary_button(
                "remove-local",
                if armed {
                    "Confirm removal"
                } else {
                    "Remove imported copy"
                },
                None,
                false,
                p,
                move |s| {
                    if !armed {
                        s.sources.remove = Some(id.clone());
                        return;
                    }
                    if s.sources.remove.take().as_ref() != Some(&id) || !s.sources.local {
                        return;
                    }
                    if s.audio.active_book_id.as_ref() == Some(&id) {
                        s.audio.stop();
                    }
                    if let Err(e) = crate::offline::remove_offline_book(&id) {
                        s.show_toast(e, true);
                        return;
                    }
                    s.books.retain(|b| b.id != id);
                    s.offline.downloaded_ids.remove(&id);
                    s.offline.total_bytes_by_book.remove(&id);
                    s.queue_remove(&id);
                    s.navigate(Screen::Library);
                    s.show_toast("Removed the app copy. The original file was kept.", false);
                },
            ))
            .children(armed.then(|| {
                secondary_button("cancel-remove-local", "Cancel", None, false, p, |s| {
                    s.sources.remove = None
                })
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_addresses_cannot_cross_accounts_or_servers() {
        let first = Profile {
            url: "https://one.example".into(),
            key: 1,
            jellyfin: false,
            server_id: Some("first".into()),
            username: "reader".into(),
        };
        let mut second = Profile {
            url: "https://two.example".into(),
            key: 2,
            ..first.clone()
        };
        assert!(first.alias(&second));
        assert!(!first.alias(&first));
        second.jellyfin = true;
        assert!(!first.alias(&second));
        second.jellyfin = false;
        second.username = "owner".into();
        assert!(!first.alias(&second));
        second.username = first.username.clone();
        second.server_id = None;
        assert!(!first.alias(&second));
        assert!(first.check_identity(&None).is_err());
        assert!(first.check_identity(&Some("another".into())).is_err());
        assert!(checked_url("http://example.com").is_err());
        assert!(checked_url("https://user@server").is_err());
        assert!(checked_url("https://host?token=test").is_err());
        assert_eq!(
            checked_url("localhost:8096").unwrap(),
            "http://localhost:8096"
        );
    }
    #[test]
    fn native_source_selector_and_local_library_open_without_session() {
        let mut rt = rune::Runtime::new(
            AppState::default(),
            crate::views::root_view,
            (1280., 820.),
            rune::Env::new(true, 2.),
        );
        rt.frame(0.);
        let (x, y) = rt.find("source-jelly").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.sources.jellyfin_login);
        let (x, y) = rt.find("enter-local").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert!(rt.state.is_authenticated());
        assert!(rt.state.session.is_none());
        assert!(rt.find("pick-local").is_some());
        assert!(rt.find("nav-get-books").is_none());
        rt.state.switch_source();
        rt.frame(0.3);
        assert!(!rt.state.is_authenticated());
    }
}

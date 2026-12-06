use std::time::{Duration, Instant};

use rune::{Player, PlayerState, Waker};

use crate::api::Session;
use crate::models::{Book, normalize_speed};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SleepTimer {
    Off,
    Minutes { remaining_secs: f64 },
    EndOfChapter { target_chapter_idx: usize },
}

impl SleepTimer {
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn label(&self) -> String {
        match self {
            Self::Off => "Sleep".to_owned(),
            Self::Minutes { remaining_secs } => {
                let total = remaining_secs.max(0.0).ceil() as u64;
                let m = total / 60;
                let s = total % 60;
                format!("{m}:{s:02}")
            }
            Self::EndOfChapter { .. } => "End ch.".to_owned(),
        }
    }
}

/// Native audio playback controller backed by `rune::Player::audio` (AVFoundation + Ogg/Opus on
/// macOS, Media Foundation/WASAPI on Windows) with a built-in virtual clock fallback for Demo Mode.
pub struct AudioEngine {
    pub active_book_id: Option<String>,
    pub track_index: usize,
    pub track_id: Option<String>,
    /// Book-absolute position in seconds.
    pub book_position: f64,
    /// Track-local position in seconds.
    pub track_position: f64,
    pub book_duration: f64,
    pub track_duration: f64,
    pub speed: f32,
    pub master_volume: f32,
    pub book_gain: f32,
    pub muted: bool,
    pub sleep_timer: SleepTimer,
    pub last_error: Option<String>,
    pub buffering: bool,

    /// Real platform player when streaming from a server.
    player: Option<Player>,
    /// Virtual demo playback clock when playing a demo book without audio files.
    demo_playing: bool,
    last_tick_instant: Option<Instant>,
    /// Pending seek applied once a freshly loaded `Player` becomes ready.
    pending_seek: Option<f64>,
    /// Tracks whether we already triggered end-of-track handling for the current player.
    handled_end: bool,
    /// Last book position synced to the server.
    pub last_synced_position: f64,
    pub last_sync_instant: Option<Instant>,
    waker: Option<Waker>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self {
            active_book_id: None,
            track_index: 0,
            track_id: None,
            book_position: 0.0,
            track_position: 0.0,
            book_duration: 0.0,
            track_duration: 0.0,
            speed: 1.0,
            master_volume: 0.9,
            book_gain: 1.0,
            muted: false,
            sleep_timer: SleepTimer::Off,
            last_error: None,
            buffering: false,
            player: None,
            demo_playing: false,
            last_tick_instant: None,
            pending_seek: None,
            handled_end: false,
            last_synced_position: -1.0,
            last_sync_instant: None,
            waker: None,
        }
    }
}

pub enum AudioTickEvent {
    None,
    /// Track reached its end; caller should advance to the next track or mark book finished.
    TrackEnded,
    /// Sleep timer expired and paused playback.
    SleepTimerExpired,
    /// A periodic progress checkpoint should be persisted to the server.
    ShouldSyncCheckpoint,
}

impl AudioEngine {
    pub fn set_waker(&mut self, waker: Waker) {
        if let Some(p) = &self.player {
            p.set_waker(waker.clone());
        }
        self.waker = Some(waker);
    }

    pub fn is_playing(&self) -> bool {
        if let Some(p) = &self.player {
            p.is_playing()
        } else {
            self.demo_playing
        }
    }

    pub fn is_seeking(&self) -> bool {
        self.player.as_ref().is_some_and(Player::is_seeking)
    }

    pub fn has_book(&self) -> bool {
        self.active_book_id.is_some()
    }

    pub fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            (self.master_volume * self.book_gain).clamp(0.0, 1.0)
        }
    }

    fn apply_player_settings(&self) {
        if let Some(p) = &self.player {
            p.set_rate(self.speed);
            p.set_volume(self.effective_volume());
            p.set_muted(self.muted);
        }
    }

    /// Load a book at `start_book_seconds` (whole-book timestamp) and optionally start playback.
    pub fn load_book(
        &mut self,
        book: &Book,
        start_book_seconds: f64,
        autoplay: bool,
        session: Option<&Session>,
    ) {
        self.last_error = None;
        self.handled_end = false;
        self.book_duration = book.total_duration();
        let clamped_book_pos = if self.book_duration > 0.0 {
            start_book_seconds.clamp(0.0, (self.book_duration - 1.0).max(0.0))
        } else {
            start_book_seconds.max(0.0)
        };
        let (track_idx, track_pos) = book.locate_track(clamped_book_pos);
        self.active_book_id = Some(book.id.clone());
        self.book_gain = book.effective_gain();
        self.load_track_internal(book, track_idx, track_pos, autoplay, session);
    }

    pub fn load_track_internal(
        &mut self,
        book: &Book,
        track_idx: usize,
        track_pos: f64,
        autoplay: bool,
        session: Option<&Session>,
    ) {
        self.track_index = track_idx;
        self.track_position = track_pos.max(0.0);
        self.book_position = book.track_start_offset(track_idx) + self.track_position;
        self.handled_end = false;
        self.last_error = None;

        let Some(track) = book.tracks.get(track_idx) else {
            self.player = None;
            self.track_id = None;
            self.track_duration = 0.0;
            self.demo_playing = false;
            return;
        };

        self.track_id = Some(track.id.clone());
        self.track_duration = track.duration_seconds.unwrap_or(self.book_duration);

        let local_url = crate::offline::local_track_file_url(&book.id, track_idx);
        if let Some(file_url) = local_url {
            let player = Player::request(file_url).audio();
            if let Some(waker) = &self.waker {
                player.set_waker(waker.clone());
            }
            player.set_rate(self.speed);
            player.set_volume(self.effective_volume());
            player.set_muted(self.muted);
            if track_pos > 0.5 {
                player.seek(track_pos);
                self.pending_seek = Some(track_pos);
            } else {
                self.pending_seek = None;
            }
            if autoplay {
                player.play();
            } else {
                player.preload();
            }
            self.player = Some(player);
            self.demo_playing = false;
            self.buffering = false;
        } else if let Some(sess) = session
            && !track.stream_url.is_empty()
        {
            let url = sess.resolve_media_url(&track.stream_url);
            let player = Player::request(url)
                .header("Authorization", format!("Bearer {}", sess.token))
                .audio();
            if let Some(waker) = &self.waker {
                player.set_waker(waker.clone());
            }
            player.set_rate(self.speed);
            player.set_volume(self.effective_volume());
            player.set_muted(self.muted);
            if track_pos > 0.5 {
                player.seek(track_pos);
                self.pending_seek = Some(track_pos);
            } else {
                self.pending_seek = None;
            }
            if autoplay {
                player.play();
            } else {
                player.preload();
            }
            self.player = Some(player);
            self.demo_playing = false;
            self.buffering = autoplay;
        } else {
            // Demo mode / offline preview clock.
            self.player = None;
            self.pending_seek = None;
            self.demo_playing = autoplay;
            self.buffering = false;
        }
        self.last_tick_instant = Some(Instant::now());
        self.last_synced_position = self.book_position;
        self.last_sync_instant = Some(Instant::now());
    }

    pub fn play(&mut self) {
        if self.active_book_id.is_none() {
            return;
        }
        self.handled_end = false;
        self.last_tick_instant = Some(Instant::now());
        if let Some(p) = &self.player {
            p.set_rate(self.speed);
            p.set_volume(self.effective_volume());
            p.set_muted(self.muted);
            p.play();
        } else {
            self.demo_playing = true;
        }
    }

    pub fn pause(&mut self) {
        if let Some(p) = &self.player {
            p.pause();
        }
        self.demo_playing = false;
        self.buffering = false;
    }

    pub fn toggle(&mut self) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn stop(&mut self) {
        if let Some(p) = &self.player {
            p.pause();
        }
        self.player = None;
        self.demo_playing = false;
        self.buffering = false;
        self.active_book_id = None;
        self.track_id = None;
        self.sleep_timer = SleepTimer::Off;
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = normalize_speed(speed);
        self.apply_player_settings();
    }

    pub fn set_master_volume(&mut self, volume: f32) {
        self.master_volume = volume.clamp(0.0, 1.0);
        if self.master_volume > 0.01 {
            self.muted = false;
        }
        self.apply_player_settings();
    }

    pub fn set_book_gain(&mut self, gain: f32) {
        self.book_gain = gain.clamp(0.5, 4.0);
        self.apply_player_settings();
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.apply_player_settings();
    }

    /// Seek to an absolute book timestamp (in seconds), switching tracks if needed.
    pub fn seek_book(&mut self, book: &Book, target_book_seconds: f64, session: Option<&Session>) {
        let total = book.total_duration();
        let clamped = if total > 0.0 {
            target_book_seconds.clamp(0.0, (total - 0.5).max(0.0))
        } else {
            target_book_seconds.max(0.0)
        };
        let (target_track, target_offset) = book.locate_track(clamped);
        let was_playing = self.is_playing();
        if target_track != self.track_index
            || self.active_book_id.as_deref() != Some(book.id.as_str())
        {
            self.active_book_id = Some(book.id.clone());
            self.book_duration = total;
            self.load_track_internal(book, target_track, target_offset, was_playing, session);
        } else {
            self.track_position = target_offset;
            self.book_position = clamped;
            self.handled_end = false;
            self.pending_seek = None;
            if let Some(p) = &self.player {
                p.seek(target_offset);
            }
        }
    }

    pub fn skip_by(&mut self, book: &Book, delta_seconds: f64, session: Option<&Session>) {
        self.seek_book(book, self.book_position + delta_seconds, session);
    }

    pub fn set_sleep_minutes(&mut self, minutes: u32) {
        if minutes == 0 {
            self.sleep_timer = SleepTimer::Off;
        } else {
            self.sleep_timer = SleepTimer::Minutes {
                remaining_secs: f64::from(minutes) * 60.0,
            };
        }
    }

    pub fn set_sleep_end_of_chapter(&mut self, book: &Book) {
        let idx = book.chapter_index_at(self.book_position).unwrap_or(0);
        self.sleep_timer = SleepTimer::EndOfChapter {
            target_chapter_idx: idx,
        };
    }

    /// Polled on every active frame; returns `(ui_changed, event)`.
    pub fn poll(&mut self, active_book: Option<&Book>) -> (bool, AudioTickEvent) {
        let now = Instant::now();
        let dt = self
            .last_tick_instant
            .map_or(0.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f64()
            })
            .min(1.0);
        self.last_tick_instant = Some(now);

        let mut changed = false;
        let prev_book_pos = self.book_position;

        if let Some(player) = &self.player {
            let state = player.state();
            let new_buffering = matches!(state, PlayerState::Loading);
            if new_buffering != self.buffering {
                self.buffering = new_buffering;
                changed = true;
            }
            if let PlayerState::Failed(msg) = &state {
                if self.last_error.as_deref() != Some(msg.as_str()) {
                    self.last_error = Some(msg.clone());
                    changed = true;
                }
            } else if self.last_error.is_some() {
                self.last_error = None;
                changed = true;
            }

            if let Some(seek_to) = self.pending_seek
                && matches!(state, PlayerState::Ready | PlayerState::Playing)
            {
                player.seek(seek_to);
                self.pending_seek = None;
            }

            if let Some(dur) = player.duration().filter(|d| d.is_finite() && *d > 0.0)
                && (dur - self.track_duration).abs() > 0.5
            {
                self.track_duration = dur;
                changed = true;
            }

            let t = player.time();
            if t.is_finite() && t >= 0.0 && self.pending_seek.is_none() {
                self.track_position = t;
                let offset = active_book.map_or(0.0, |b| b.track_start_offset(self.track_index));
                self.book_position = offset + t;
            }

            if matches!(state, PlayerState::Ended) && !self.handled_end {
                self.handled_end = true;
                return (true, AudioTickEvent::TrackEnded);
            }
        } else if self.demo_playing && dt > 0.0 {
            // Advance virtual demo clock smoothly so the UI responds live in Demo Mode.
            let step = dt * f64::from(self.speed);
            self.track_position += step;
            self.book_position += step;
            if self.book_duration > 0.0 && self.book_position >= self.book_duration {
                self.book_position = self.book_duration;
                self.demo_playing = false;
                return (true, AudioTickEvent::TrackEnded);
            }
        }

        if (self.book_position - prev_book_pos).abs() >= 0.15 {
            changed = true;
        }

        // Sleep timer tick while playing.
        if self.is_playing() {
            match self.sleep_timer {
                SleepTimer::Off => {}
                SleepTimer::Minutes { remaining_secs } => {
                    let next = remaining_secs - dt;
                    if next <= 0.0 {
                        self.sleep_timer = SleepTimer::Off;
                        self.pause();
                        return (true, AudioTickEvent::SleepTimerExpired);
                    }
                    if (remaining_secs.ceil() as u64) != (next.ceil() as u64) {
                        changed = true;
                    }
                    self.sleep_timer = SleepTimer::Minutes {
                        remaining_secs: next,
                    };
                }
                SleepTimer::EndOfChapter { target_chapter_idx } => {
                    if let Some(book) = active_book {
                        let end = book.chapter_end(target_chapter_idx);
                        if end > 0.0 && self.book_position >= end - 0.35 {
                            self.sleep_timer = SleepTimer::Off;
                            self.pause();
                            return (true, AudioTickEvent::SleepTimerExpired);
                        }
                    }
                }
            }

            // Periodic server checkpoint sync every 15 seconds when position moved.
            let sync_due = self
                .last_sync_instant
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(15));
            if sync_due && (self.book_position - self.last_synced_position).abs() >= 3.0 {
                self.last_sync_instant = Some(now);
                self.last_synced_position = self.book_position;
                return (changed, AudioTickEvent::ShouldSyncCheckpoint);
            }
        }

        (changed, AudioTickEvent::None)
    }
}

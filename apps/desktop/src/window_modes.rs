use rune::{ColorScheme, Key, SharedWindowSpec, Tx, WindowHandle, WindowOptions};

use crate::state::{AppState, OpenPopover};
use crate::theme::Palette;
use crate::views::player_dock;

#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "MediaPlayer commands and NSWorkspace notification callbacks"
)]
mod macos;

impl crate::models::Book {
    pub fn playback_range(&self, chapter_index: Option<usize>) -> Option<(f64, f64)> {
        let index = chapter_index?;
        let chapter = self.chapters.get(index)?;
        let total = self.total_duration();
        let start = chapter.start_seconds;
        let mut end = self.chapter_end(index);
        if let Some(next) = self.chapters.get(index + 1) {
            end = end.min(next.start_seconds);
        }
        if total > 0.0 {
            end = end.min(total);
        }
        (start.is_finite() && start >= 0.0 && end.is_finite() && end > start)
            .then_some((start, end))
    }
}

#[derive(Default)]
pub struct WindowModes {
    pub desk: bool,
    keeping_awake: bool,
    player: Option<WindowHandle>,
    resume: Option<(String, f64)>,
    retry_at: Option<(String, f64)>,
    playing_track: Option<(String, usize)>,
    #[cfg(target_os = "macos")]
    controls: Option<macos::Controls>,
}

impl WindowModes {
    pub fn reset(&mut self) {
        self.desk = false;
        self.cancel_resume();
        if let Some(player) = self.player.take() {
            player.close();
        }
        #[cfg(target_os = "macos")]
        {
            self.controls = None;
        }
    }

    pub fn cancel_resume(&mut self) {
        self.resume = None;
        self.retry_at = None;
        self.playing_track = None;
    }
}

impl AppState {
    pub fn toggle_desk(&mut self) {
        self.window_modes.desk = !self.window_modes.desk && self.active_book().is_some();
        self.popover = OpenPopover::None;
        self.scrub_preview = None;
    }

    pub fn open_player(&mut self, tx: &mut Tx) {
        if self.active_book().is_none() {
            return;
        }
        if let Some(player) = &self.window_modes.player {
            player.open();
        } else {
            self.window_modes.player = Some(tx.open_shared_window(player_spec()));
        }
    }

    pub fn return_to_app(&mut self) {
        if let Some(player) = &self.window_modes.player {
            player.close();
        }
        if let Some(handle) = &self.handle {
            handle.open();
        }
    }

    pub fn sync_player_windows(&mut self, tx: &mut Tx) {
        if self.active_book().is_none() {
            self.window_modes.reset();
        }
        let playing = self.audio.is_playing();
        let track = &mut self.window_modes.playing_track;
        if !playing {
            *track = None;
        } else if let Some(id) = &self.audio.active_book_id
            && track
                .as_ref()
                .is_none_or(|(book, index)| book != id || *index != self.audio.track_index)
        {
            *track = Some((id.clone(), self.audio.track_index));
        }
        let awake = self.window_modes.desk && playing;
        if awake != self.window_modes.keeping_awake {
            tx.set_keep_awake(awake);
            self.window_modes.keeping_awake = awake;
        }
        #[cfg(target_os = "macos")]
        if !cfg!(test) && !rune::is_headless() {
            macos::sync(self);
        }
    }

    pub fn retry_active_track(&mut self) {
        if let Some(book) = self.active_book().cloned() {
            self.audio.load_track_internal(
                &book,
                self.audio.track_index,
                self.audio.track_position,
                true,
                self.session.as_ref(),
            );
        }
    }

    pub fn recover_playback(&mut self, (position, track_position, playing): (f64, f64, bool)) {
        let Some(id) = self.audio.active_book_id.as_ref() else {
            return;
        };
        if self.audio.last_error.is_none() {
            if let Some((book, at)) = &self.window_modes.retry_at
                && (book != id || self.audio.book_position > at + 5.0)
            {
                self.window_modes.retry_at = None;
            }
            return;
        }
        // A failed backend can report zero for its clock. Keep the last good checkpoint.
        self.audio.track_position = track_position;
        self.audio.book_position = position;
        // Rune can transition to Failed between polls, clearing is_playing before we see it.
        let interrupted = self
            .window_modes
            .playing_track
            .take()
            .is_some_and(|(book, index)| book == *id && index == self.audio.track_index);
        if playing || interrupted {
            let id = id.clone();
            self.audio.pause();
            if self.window_modes.retry_at.is_none() {
                self.window_modes.retry_at = Some((id, position));
                self.retry_active_track();
            } else {
                self.show_toast("Playback interrupted. Press Play to retry.", true);
            }
        }
    }
}

fn player_spec() -> SharedWindowSpec<AppState> {
    SharedWindowSpec::new(
        "floating-player",
        "OperaLibre Player",
        (352.0, 460.0),
        player_view,
    )
    .min_size((304.0, 204.0))
    .options(WindowOptions {
        always_on_top: true,
        ..Default::default()
    })
    .on_close(|s, _| {
        s.window_modes.player = None;
        s.scrub_preview = None;
    })
    .on_key(|s, ev, tx| {
        match ev.key {
            Key::Escape => s.return_to_app(),
            Key::Left => s.skip_active(-15.0),
            Key::Right => s.skip_active(30.0),
            _ => return crate::on_key(s, ev, tx),
        }
        true
    })
}

fn player_view(s: &AppState, cx: &mut rune::Cx<AppState>) -> rune::El {
    let dark = match s.appearance {
        ColorScheme::Dark => true,
        ColorScheme::Light => false,
        ColorScheme::System => cx.system_dark(),
    };
    let p = Palette::desktop(dark, &s.prefs);
    let (width, height) = cx.window_size();
    player_dock::player_view(s, &p, width, height, false)
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy)]
enum Command {
    Play,
    Pause,
    Toggle,
    Skip(f64),
    Seek(f64),
    Chapter(isize),
    Rate(f32),
    Bookmark,
    Sleep,
    Wake,
}

#[cfg(any(target_os = "macos", test))]
impl AppState {
    fn media_command(&mut self, command: Command) {
        let Some(id) = self.audio.active_book_id.clone() else {
            return;
        };
        let playing = self.audio.is_playing();
        match command {
            Command::Play if !playing && self.listening.resume.is_none() => self.toggle_playback(),
            Command::Pause => {
                self.listening.resume = None;
                self.window_modes.resume = None;
                if playing {
                    self.toggle_playback();
                }
            }
            Command::Toggle => self.toggle_playback(),
            Command::Skip(delta) if delta.is_finite() => self.skip_active(delta),
            Command::Seek(position) if position.is_finite() => {
                if let Some(book) = self.active_book() {
                    let (start, end) = book
                        .playback_range(book.chapter_index_at(self.audio.book_position))
                        .unwrap_or((0.0, book.total_duration().max(0.0)));
                    self.seek_active((start + position).clamp(start, end));
                }
            }
            Command::Chapter(delta) => self.jump_chapter_delta(delta),
            Command::Rate(speed) if speed.is_finite() => self.set_speed(speed),
            Command::Bookmark if self.clips_enabled() => self.quick_save_clip(None, None),
            Command::Sleep => {
                self.listening.resume = None;
                if !playing {
                    return;
                }
                self.window_modes.playing_track = None;
                self.audio.pause();
                self.window_modes.resume = Some((id, self.audio.book_position));
                self.sync_active_progress(false, false);
            }
            Command::Wake => {
                if let Some((book, at)) = self.window_modes.resume.take()
                    && !playing
                    && book == id
                    && (at - self.audio.book_position).abs() < 1.0
                {
                    self.audio.play();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{App, AppSpec, Env, Runtime};

    fn demo() -> AppState {
        let mut s = AppState::default();
        s.enter_demo_mode();
        s
    }

    fn press(rt: &mut Runtime<AppState>, key: &str, time: f64) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(time);
    }

    #[test]
    fn desk_and_floating_player_share_playback_and_restore_the_library() {
        let size = (960.0, 600.0);
        let mut rt = App::new(AppSpec::new("Main", size, demo, crate::views::root_view))
            .headless_runtime(size, Env::new(true, 1.0));
        rt.frame(0.0);
        press(&mut rt, "dock-desk", 0.1);
        assert!(rt.find("desk-mode").is_some());
        assert!(rt.find("app-shell").is_none());
        press(&mut rt, "desk-float", 0.2);
        assert_eq!(rt.shared_window_keys(), ["floating-player"]);
        let pos = rt.state.audio.book_position;
        rt.with_window("floating-player", |player| {
            player.frame(0.0);
            press(player, "dock-play-pause", 0.1);
            press(player, "dock-fwd-30", 0.2);
            press(player, "player-speed", 0.3);
        })
        .unwrap();
        assert!(rt.state.audio.is_playing());
        assert_eq!(rt.state.audio.book_position, pos + 30.0);
        assert_eq!(rt.state.audio.speed, 1.25);
        rt.update(AppState::sync_player_windows);
        assert!(rt.state.window_modes.keeping_awake);
        assert!(rt.request_close_window("floating-player"));
        assert!(rt.state.window_modes.player.is_none());
        rt.frame(0.4);
        press(&mut rt, "desk-float", 0.5);
        rt.with_window("floating-player", |player| {
            player.frame(0.0);
            press(player, "player-return", 0.1);
        })
        .unwrap();
        rt.frame(0.6);
        assert!(rt.shared_window_keys().is_empty());
        press(&mut rt, "desk-close", 0.7);
        rt.update(AppState::sync_player_windows);
        assert!(!rt.state.window_modes.keeping_awake);
        assert!(rt.find("app-shell").is_some());
        assert!(rt.state.audio.is_playing());
    }

    #[test]
    fn floating_player_scrubs_chapter_at_small_and_wide_sizes() {
        for size in [(304.0, 204.0), (580.0, 210.0), (352.0, 460.0)] {
            let mut s = demo();
            s.seek_active(15_210.0);
            let mut rt = Runtime::new(s, player_view, size, Env::new(false, 1.0));
            rt.frame(0.0);
            for key in [
                "dock-back-15",
                "dock-play-pause",
                "dock-fwd-30",
                "dock-next-ch",
                "dock-scrubber",
            ] {
                let (x, y) = rt.find(key).unwrap();
                assert!(
                    x > 0.0 && y > 0.0 && x < size.0 && y < size.1,
                    "{key} at {x}, {y} outside {size:?}"
                );
            }
            press(&mut rt, "dock-scrubber", 0.1);
            assert!((rt.state.audio.book_position - 15_690.0).abs() <= 1.0);
        }
    }

    #[test]
    fn remote_commands_control_book_time_speed_chapters_and_bookmarks() {
        let mut s = demo();
        s.media_command(Command::Play);
        s.media_command(Command::Play);
        assert!(s.audio.is_playing());
        s.seek_active(15_000.0);
        s.media_command(Command::Seek(1_250.0));
        s.media_command(Command::Skip(-15.0));
        assert_eq!(s.audio.book_position, 15_195.0);
        s.media_command(Command::Seek(f64::NAN));
        assert_eq!(s.audio.book_position, 15_195.0);
        s.media_command(Command::Chapter(-1));
        assert_eq!(s.audio.book_position, 13_960.0);
        s.media_command(Command::Rate(1.5));
        assert_eq!(s.audio.speed, 1.5);
        let clips = s.clips_by_book["piranesi"].clips.len();
        s.media_command(Command::Bookmark);
        assert_eq!(s.clips_by_book["piranesi"].clips.len(), clips + 1);
        s.media_command(Command::Toggle);
        assert!(!s.audio.is_playing());
    }

    #[test]
    fn wake_resumes_only_the_interrupted_book_unless_paused_or_moved() {
        let mut s = demo();
        s.media_command(Command::Sleep);
        s.media_command(Command::Wake);
        assert!(!s.audio.is_playing());
        s.audio.play();
        s.media_command(Command::Sleep);
        assert!(!s.audio.is_playing());
        s.media_command(Command::Wake);
        assert!(s.audio.is_playing());
        s.media_command(Command::Sleep);
        s.media_command(Command::Pause);
        s.media_command(Command::Wake);
        assert!(!s.audio.is_playing());
        s.audio.play();
        s.media_command(Command::Sleep);
        s.seek_active(100.0);
        s.media_command(Command::Wake);
        assert!(!s.audio.is_playing());
        s.audio.play();
        s.media_command(Command::Sleep);
        let other = s.books[1].clone();
        s.audio.load_book(&other, 100.0, false, None);
        s.media_command(Command::Wake);
        assert!(!s.audio.is_playing());
    }

    #[test]
    fn failed_player_retries_once_at_checkpoint_then_waits_for_play() {
        let mut s = demo();
        s.seek_active(100.0);
        s.audio.play();
        for retry in [true, false] {
            s.window_modes.playing_track = Some(("piranesi".into(), s.audio.track_index));
            s.audio.pause();
            s.audio.book_position = 0.0;
            s.audio.track_position = 0.0;
            s.audio.last_error = Some("interrupted".into());
            s.recover_playback((100.0, 100.0, false));
            assert_eq!(s.audio.is_playing(), retry);
            assert_eq!(s.audio.book_position, 100.0);
        }
        s.toggle_playback();
        assert!(s.audio.is_playing());
        assert!(s.audio.last_error.is_none());
        assert_eq!(s.audio.book_position, 100.0);
    }
}

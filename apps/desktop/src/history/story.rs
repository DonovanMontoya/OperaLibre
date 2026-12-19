use super::{
    History, cache_path,
    soundtrack::Soundtrack,
    wrapped::{self, Card, Summary},
};
use crate::{
    offline,
    state::{AppState, Screen, update_for_session},
};
use rune::Tx;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

pub struct Story {
    pub year: i32,
    pub available_years: Vec<i32>,
    pub cards: Vec<Card>,
    elapsed: Duration,
    last_tick: Option<Instant>,
    music: Option<Soundtrack>,
}

impl Story {
    fn new(summary: Summary) -> Self {
        let cards = summary.cards();
        Self {
            year: summary.year,
            available_years: summary.available_years,
            last_tick: (!cards.is_empty()).then(Instant::now),
            cards,
            elapsed: Duration::ZERO,
            music: None,
        }
    }

    pub fn playing(&self) -> bool {
        self.last_tick.is_some()
    }

    pub fn music_on(&self) -> bool {
        self.music.is_some()
    }

    fn duration(&self, slide: usize) -> Duration {
        Duration::from_secs(match self.cards[slide].label {
            "Most compelling" | "Top genre" | "Finished books" => 9,
            "Book of the year" | "Most listened" | "Most time spent" | "Listening rhythm"
            | "Listening type" => 8,
            _ => 7,
        })
    }

    pub fn progress(&self, slide: usize) -> f32 {
        self.elapsed.as_secs_f32() / self.duration(slide).as_secs_f32()
    }

    fn set_playing(&mut self, playing: bool) {
        self.last_tick = playing.then(Instant::now);
        if let Some(track) = &self.music {
            track.play(playing);
        }
    }

    fn advance(&mut self, slide: &mut usize, now: Instant) {
        let Some(last) = self.last_tick else { return };
        self.last_tick = Some(now);
        // A sleeping computer should not skip the rest of the story on wake.
        self.elapsed += now
            .saturating_duration_since(last)
            .min(Duration::from_millis(250));
        if self.elapsed >= self.duration(*slide) {
            if *slide + 1 < self.cards.len() {
                *slide += 1;
                self.elapsed = Duration::ZERO;
            } else {
                self.elapsed = self.duration(*slide);
                self.set_playing(false);
            }
        }
    }
}

impl History {
    pub(super) fn start_review(&mut self, result: Result<Summary, String>) {
        self.fetching_year = None;
        self.review = Some(result.map(Story::new));
        self.slide = 0;
    }

    pub fn select_card(&mut self, index: usize) {
        if let Some(Ok(story)) = &mut self.review
            && index < story.cards.len()
        {
            self.slide = index;
            story.elapsed = Duration::ZERO;
            if story.playing() {
                story.last_tick = Some(Instant::now());
            }
        }
    }

    pub fn next_card(&mut self) {
        let Some(Ok(story)) = &self.review else {
            return;
        };
        if self.slide + 1 == story.cards.len() {
            let paused = !story.playing();
            self.select_card(0);
            if paused {
                self.toggle_story();
            }
        } else {
            self.select_card(self.slide + 1);
        }
    }

    pub fn toggle_story(&mut self) {
        if let Some(Ok(story)) = &mut self.review
            && !story.cards.is_empty()
        {
            if story.progress(self.slide) >= 1. {
                self.slide = 0;
                story.elapsed = Duration::ZERO;
            }
            story.set_playing(!story.playing());
        }
    }
}

impl AppState {
    pub fn close_review(&mut self) {
        self.history.review = None;
        self.history.fetching_year = None;
        self.history.slide = 0;
    }

    pub fn toggle_story_music(&mut self) {
        let Some(Ok(story)) = &mut self.history.review else {
            return;
        };
        if story.music.take().is_some() {
            return;
        }
        let Ok(track) = Soundtrack::new() else {
            self.show_toast("Could not prepare music", true);
            return;
        };
        if self.audio.is_playing() {
            self.toggle_playback();
        }
        if let Some(Ok(story)) = &mut self.history.review {
            track.play(story.playing());
            story.music = Some(track);
        }
    }

    fn invite_path(&self, year: i32) -> Option<PathBuf> {
        Some(
            cache_path(
                &offline::offline_root()?,
                &self.session.as_ref()?.normalized_base(),
                &self.user.as_ref()?.id,
            )
            .with_extension(format!("{year}.answered")),
        )
    }

    pub fn answer_invitation(&mut self, play: bool) {
        let Some(summary) = self.history.invitation.take() else {
            return;
        };
        if let Some(path) = self.invite_path(summary.year)
            && fs::write(path, []).is_err()
        {
            self.show_toast("Could not remember this choice on this device", true);
        }
        if play {
            self.navigate(Screen::Stats);
            self.history.start_review(Ok(summary));
        }
    }

    fn check_invitation(&mut self, year: i32) {
        if self.history.checked_year == Some(year)
            || self.demo_mode
            || self.sources.active()
            || self.restoring_session
            || self.library_loading
            || self.server_reachable != Some(true)
        {
            return;
        }
        let (Some(path), Some(session), Some(handle)) = (
            self.invite_path(year),
            self.session.clone(),
            self.handle.clone(),
        ) else {
            return;
        };
        self.history.checked_year = Some(year);
        let epoch = self.auth_epoch;
        let _ = rune::task::spawn("year in review invitation", move || {
            let Some(parent) = path.parent() else { return };
            if !matches!(path.try_exists(), Ok(false)) || fs::create_dir_all(parent).is_err() {
                return;
            }
            let Ok(summary) = wrapped::fetch(&session, year) else {
                return;
            };
            if !summary.has_year() {
                return;
            }
            update_for_session(&handle, session, move |s, _| {
                if s.auth_epoch == epoch
                    && s.history.review.is_none()
                    && s.history.fetching_year.is_none()
                    && !s.sources.active()
                    && wrapped::season() == Some(year)
                {
                    s.history.invitation = Some(summary);
                }
            });
        });
    }

    pub fn poll_review(&mut self, tx: &mut Tx) -> bool {
        if self.session.is_none()
            && self.history.review.is_none()
            && self.history.fetching_year.is_none()
        {
            return false;
        }
        let season = wrapped::season();
        if let Some(year) = season {
            self.check_invitation(year);
        }
        if self.screen != Screen::Stats || season.is_none() || self.sources.active() {
            let changed = self.history.review.is_some() || self.history.fetching_year.is_some();
            self.close_review();
            return changed;
        }
        let Some(Ok(story)) = &mut self.history.review else {
            return false;
        };
        let stopped_music = self.audio.is_playing() && story.music.take().is_some();
        if story.music.as_ref().is_some_and(Soundtrack::failed) {
            story.music = None;
            self.show_toast("Music unavailable on this device", true);
            return true;
        }
        if !story.playing() {
            return stopped_music;
        }
        let old = self.history.slide;
        story.advance(&mut self.history.slide, Instant::now());
        if old != self.history.slide {
            tx.animated();
        }
        tx.wake_after(Duration::from_millis(33));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Session, demo};

    fn summary() -> Summary {
        serde_json::from_value(serde_json::json!({"year":2026,"totalSeconds":600})).unwrap()
    }

    #[test]
    fn timed_review_pauses_stops_at_the_end_and_replays() {
        let mut history = History::default();
        history.start_review(Ok(summary()));
        let story = history.review.as_mut().unwrap().as_mut().unwrap();
        let start = story.last_tick.unwrap();
        for n in 1..=28 {
            story.advance(&mut history.slide, start + Duration::from_millis(n * 250));
        }
        assert_eq!(history.slide, 1);
        assert_eq!(story.progress(1), 0.);
        story.set_playing(false);
        story.advance(&mut history.slide, start + Duration::from_secs(20));
        assert_eq!(story.progress(1), 0.);
        story.set_playing(true);
        let resumed = story.last_tick.unwrap();
        for n in 1..=28 {
            story.advance(&mut history.slide, resumed + Duration::from_millis(n * 250));
        }
        assert!(!story.playing());
        assert_eq!(story.progress(1), 1.);
        history.toggle_story();
        assert_eq!(history.slide, 0);
        assert!(history.review.unwrap().unwrap().playing());
    }

    #[test]
    fn invitation_answers_are_scoped_and_play_reuses_the_summary() {
        let temp = tempfile::tempdir().unwrap();
        offline::TEST_ROOT.set(Some(temp.path().to_owned()));
        let mut s = AppState {
            session: Some(Session {
                server_url: "https://one.test".into(),
                token: String::new(),
                media_token: None,
            }),
            user: Some(demo::demo_user()),
            ..Default::default()
        };
        let path = s.invite_path(2026).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        s.history.invitation = Some(summary());
        s.answer_invitation(false);
        assert!(path.exists());
        assert!(s.history.invitation.is_none() && s.history.review.is_none());
        assert!(!s.invite_path(2025).unwrap().exists());
        s.session.as_mut().unwrap().server_url = "https://two.test".into();
        assert!(!s.invite_path(2026).unwrap().exists());
        s.history.invitation = Some(summary());
        s.answer_invitation(true);
        assert!(s.invite_path(2026).unwrap().exists());
        assert_eq!(s.screen, Screen::Stats);
        assert_eq!(
            s.history
                .review
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .cards
                .len(),
            2
        );
        s.user.as_mut().unwrap().id.push('2');
        assert!(!s.invite_path(2026).unwrap().exists());
        offline::TEST_ROOT.set(None);
    }
}

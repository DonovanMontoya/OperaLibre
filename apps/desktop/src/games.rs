mod folio;
mod orrery;
mod puzzles;

use crate::{
    state::{AppState, Screen},
    theme::{Palette, srgb, ty},
    views::secondary_button,
};
use rune::{Color, El, Key, KeyEvent, Tx, Waker, col, el, row, text};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const TABS: [&str; 5] = [
    "Chapter Match",
    "Shelf Sort",
    "Cover Grid",
    "Orrery",
    "Folio",
];

fn rand(n: usize) -> usize {
    thread_local! {static SEED:std::cell::Cell<u64>=std::cell::Cell::new(crate::api::now_unix_ms()|1);}
    SEED.with(|v| {
        let mut x = v.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.set(x);
        x as usize % n
    })
}
fn shuffle<T>(values: &mut [T]) {
    for i in (1..values.len()).rev() {
        values.swap(i, rand(i + 1));
    }
}
fn paint(n: usize) -> Color {
    let (r, g, b) = [
        (65, 119, 154),
        (173, 102, 37),
        (157, 74, 90),
        (70, 135, 89),
        (135, 80, 163),
        (54, 128, 133),
        (139, 94, 53),
        (67, 64, 142),
        (160, 73, 136),
        (213, 131, 36),
    ][n % 10];
    srgb(r, g, b, 1.)
}
fn info(t: impl Into<String>, p: &Palette) -> El {
    text(t.into()).font(ty::caption()).color(p.secondary).wrap()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Left,
    Right,
    Down,
    Drop,
    Turn,
    Back,
    Hold,
}
fn control(action: Action, label: &str, p: &Palette) -> El {
    secondary_button(
        format!("game-{action:?}"),
        label,
        None,
        false,
        p,
        move |s| s.game_action(action),
    )
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SavedGames {
    matched: puzzles::Match,
    shelves: puzzles::Sort,
    grid: puzzles::Grid,
    orrery: orrery::Orrery,
    folio: folio::Folio,
    best: [u32; 2],
}
#[derive(Default)]
pub struct Games {
    pub waker: Option<Waker>,
    selected: usize,
    state: SavedGames,
    last: Option<Instant>,
    elapsed: f32,
    paused: bool,
    loaded: bool,
}
impl std::ops::Deref for Games {
    type Target = SavedGames;
    fn deref(&self) -> &SavedGames {
        &self.state
    }
}
impl std::ops::DerefMut for Games {
    fn deref_mut(&mut self) -> &mut SavedGames {
        &mut self.state
    }
}
impl Games {
    pub fn reset(&mut self) {
        *self = Self {
            waker: self.waker.clone(),
            ..Default::default()
        };
    }
    fn over(&self) -> bool {
        match self.selected {
            3 => self.orrery.over,
            4 => self.folio.over,
            _ => false,
        }
    }
    fn restart(&mut self) {
        self.elapsed = 0.;
        self.last = None;
        self.paused = false;
        match self.selected {
            0 => self.matched.restart(),
            1 => self.shelves.restart(),
            2 => self.grid.restart(),
            3 => self.orrery = Default::default(),
            _ => self.folio = Default::default(),
        }
    }
}

impl AppState {
    fn save_games(&mut self) {
        self.games.best = [
            self.games.best[0].max(self.games.orrery.score),
            self.games.best[1].max(self.games.folio.score),
        ];
        self.prefs.reading.games = Some(Box::new(self.games.state.clone()));
        self.persist_prefs();
    }
    fn game_action(&mut self, action: Action) {
        if self.games.paused || self.games.over() {
            return;
        }
        match self.games.selected {
            3 => self.games.orrery.action(action),
            4 => self.games.folio.action(action),
            _ => return,
        }
        self.save_games();
    }
    pub fn poll_games(&mut self, tx: &mut Tx) -> bool {
        if self.screen != Screen::Games {
            if self.games.last.take().is_some() {
                self.save_games();
            }
            return false;
        }
        if !self.games.loaded {
            self.games.loaded = true;
            if let Some(save) = &self.prefs.reading.games {
                self.games.state = (**save).clone();
            }
            return true;
        }
        if self.games.selected < 3 || self.games.paused || self.games.over() {
            self.games.last = None;
            return false;
        }
        let now = Instant::now();
        self.games.elapsed += self
            .games
            .last
            .replace(now)
            .map_or(0., |t| now.duration_since(t).as_secs_f32().min(0.1));
        let mut changed = false;
        let prev = self.games.orrery.score;
        if self.games.selected == 3 {
            while self.games.elapsed >= 1. / 120. {
                self.games.orrery.step();
                self.games.elapsed -= 1. / 120.;
                changed = true;
            }
            tx.wake_after(Duration::from_millis(16));
        } else {
            if self.games.elapsed >= self.games.folio.interval() {
                self.games.elapsed = 0.;
                self.games.folio.action(Action::Down);
                changed = true;
            }
            tx.wake_after(Duration::from_millis(80));
        }
        if self.games.over() || prev != self.games.orrery.score {
            self.save_games();
        }
        changed
    }
    pub fn game_key(&mut self, ev: &KeyEvent) -> bool {
        if self.screen != Screen::Games || self.games.selected < 2 || ev.mods.cmd || ev.mods.alt {
            return false;
        }
        if self.games.selected == 2 {
            if !self.games.grid.arrow(&ev.key) {
                return false;
            }
            self.save_games();
            return true;
        }
        let action = match &ev.key {
            Key::Left => Action::Left,
            Key::Right => Action::Right,
            Key::Down => Action::Down,
            Key::Up => Action::Turn,
            Key::Text(t) if t == " " => Action::Drop,
            Key::Text(t) if t.eq_ignore_ascii_case("c") => Action::Hold,
            Key::Text(t) if t.eq_ignore_ascii_case("z") => Action::Back,
            Key::Text(t) if t.eq_ignore_ascii_case("p") => {
                self.games.paused = !self.games.paused;
                return true;
            }
            _ => return false,
        };
        self.game_action(action);
        true
    }
}
pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let g = &s.games;
    let mut tabs = row().gap(6.).flex_wrap().w_full();
    for (i, name) in TABS.iter().enumerate() {
        tabs = tabs.child(secondary_button(
            format!("game-tab-{i}"),
            *name,
            None,
            g.selected == i,
            p,
            move |s| {
                s.games.selected = i;
                s.games.elapsed = 0.;
                s.games.last = None;
                s.games.paused = false;
            },
        ));
    }
    let mut bar = row().w_full().center_y().gap(10.).flex_wrap().child(
        text(TABS[g.selected])
            .font(ty::section_title())
            .color(p.primary),
    );
    if g.selected >= 3 {
        bar = bar
            .child(info(format!("Best  {}", g.best[g.selected - 3]), p))
            .child(secondary_button(
                "game-pause",
                if g.paused { "Resume" } else { "Pause" },
                None,
                false,
                p,
                |s| s.games.paused = !s.games.paused,
            ));
    }
    bar = bar.child(secondary_button(
        "game-reset",
        "New game",
        None,
        false,
        p,
        |s| {
            s.games.restart();
            s.save_games()
        },
    ));
    let space = (width - 96.).max(180.);
    let game = match g.selected {
        0 => g.matched.draw(p, space),
        1 => g.shelves.draw(p, space),
        2 => g.grid.draw(s, p, space),
        3 => g.orrery.draw(p, space),
        _ => g.folio.draw(p),
    };
    let mut stage = col()
        .w_full()
        .gap(14.)
        .padding(18.)
        .radius(14.)
        .fill(p.card_bg)
        .child(bar)
        .child(game);
    if g.selected >= 3 {
        if g.over() {
            stage = stage.child(info("Game over. Start a new game to play again.", p));
        } else {
            stage = stage.child(
                row()
                    .gap(8.)
                    .child(control(Action::Left, "←   Left", p))
                    .child(control(Action::Right, "Right   →", p)),
            );
        }
    }
    col()
        .w_full()
        .padding(24.)
        .gap(16.)
        .child(tabs)
        .child(stage)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn game_room_switches_native_boards_without_stopping_playback() {
        let mut s = AppState::default();
        s.enter_demo_mode();
        s.inspector_open = false;
        s.navigate(Screen::Games);
        let playing = s.audio.is_playing();
        let mut rt = rune::Runtime::new(
            s,
            crate::views::root_view,
            (1200., 880.),
            rune::Env::new(true, 1.),
        );
        rt.frame(0.);
        for i in 0..5 {
            let (x, y) = rt.find(&format!("game-tab-{i}")).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame((i + 1) as f64 * 0.1);
            assert_eq!(rt.state.games.selected, i);
            assert_eq!(rt.state.audio.is_playing(), playing);
        }
    }
}

use super::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Match {
    cells: [[usize; 7]; 7],
    selected: Option<usize>,
    score: u32,
    record: u32,
}
impl Default for Match {
    fn default() -> Self {
        let mut m = Self {
            cells: [[0; 7]; 7],
            selected: None,
            score: 0,
            record: 0,
        };
        m.deal();
        m
    }
}
impl Match {
    pub fn restart(&mut self) {
        self.selected = None;
        self.score = 0;
        self.deal();
    }
    fn deal(&mut self) {
        for _ in 0..24 {
            for y in 0..7 {
                for x in 0..7 {
                    let mut n = rand(6);
                    while (x >= 2 && self.cells[y][x - 1] == n && self.cells[y][x - 2] == n)
                        || (y >= 2 && self.cells[y - 1][x] == n && self.cells[y - 2][x] == n)
                    {
                        n = (n + 1) % 6;
                    }
                    self.cells[y][x] = n;
                }
            }
            if self.playable() {
                return;
            }
        }
    }
    fn runs(&self) -> [[bool; 7]; 7] {
        let mut clear = [[false; 7]; 7];
        for y in 0..7 {
            for x in 0..7 {
                let a = self.cells[y][x];
                if x >= 2 && self.cells[y][x - 1] == a && self.cells[y][x - 2] == a {
                    clear[y][x - 2..=x].fill(true)
                }
                if y >= 2 && self.cells[y - 1][x] == a && self.cells[y - 2][x] == a {
                    for row in &mut clear[y - 2..=y] {
                        row[x] = true
                    }
                }
            }
        }
        clear
    }
    fn playable(&mut self) -> bool {
        for a in 0..49 {
            for b in [a + 1, a + 7] {
                if b >= 49 || (b == a + 1 && b % 7 == 0) {
                    continue;
                }
                self.cells.as_flattened_mut().swap(a, b);
                let ok = self.runs().as_flattened().contains(&true);
                self.cells.as_flattened_mut().swap(a, b);
                if ok {
                    return true;
                }
            }
        }
        false
    }
    fn choose(&mut self, index: usize) {
        let Some(first) = self.selected.take() else {
            self.selected = Some(index);
            return;
        };
        if first == index {
            return;
        }
        if (first / 7).abs_diff(index / 7) + (first % 7).abs_diff(index % 7) != 1 {
            self.selected = Some(index);
            return;
        }
        self.cells.as_flattened_mut().swap(first, index);
        for cascade in 0..64 {
            let remove = self.runs();
            let count = remove.as_flattened().iter().filter(|&&v| v).count();
            if count == 0 {
                if cascade == 0 {
                    self.cells.as_flattened_mut().swap(first, index)
                }
                self.record = self.record.max(cascade);
                if !self.playable() {
                    self.deal();
                }
                return;
            }
            self.score += 10 * count as u32;
            for x in 0..7 {
                let mut dest = 7;
                for y in (0..7).rev() {
                    if !remove[y][x] {
                        dest -= 1;
                        self.cells[dest][x] = self.cells[y][x];
                    }
                }
                for row in self.cells.iter_mut().take(dest) {
                    row[x] = rand(6)
                }
            }
        }
        self.deal();
    }
    pub fn draw(&self, p: &Palette, size: f32) -> El {
        let mut panel = col().gap(4.).child(info(
            format!("{} points   ·   Best cascade ×{}", self.score, self.record),
            p,
        ));
        let w = (size / 7. - 4.).clamp(22., 46.);
        for (y, cells) in self.cells.iter().enumerate() {
            let mut r = row().gap(4.);
            for (x, &n) in cells.iter().enumerate() {
                let index = y * 7 + x;
                r = r.child(
                    el().key(format!("match-{index}"))
                        .size(w, w)
                        .center()
                        .radius(9.)
                        .fill(paint(n))
                        .border(
                            if self.selected == Some(index) { 3. } else { 0. },
                            p.primary,
                        )
                        .role("button")
                        .focusable(true)
                        .label(["Diamond", "Circle", "Star", "Square", "Triangle", "Heart"][n])
                        .on_press(move |s: &mut AppState| {
                            s.games.matched.choose(index);
                            s.save_games()
                        })
                        .child(
                            text(["◆", "●", "✦", "■", "▲", "♥"][n])
                                .font(ty::section_title())
                                .color(srgb(255, 255, 255, 1.)),
                        ),
                );
            }
            panel = panel.child(r);
        }
        panel.child(info("Swap neighbors to match three or more.", p))
    }
}
type Stacks = Vec<Vec<usize>>;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sort {
    stacks: Stacks,
    selected: Option<usize>,
    undo: Vec<Stacks>,
    level: usize,
}
impl Default for Sort {
    fn default() -> Self {
        Self::new(1)
    }
}
fn sorted(stacks: &Stacks) -> bool {
    stacks
        .iter()
        .all(|s| s.is_empty() || (s.len() == 4 && s.iter().all(|n| *n == s[0])))
}
fn pour(stacks: &Stacks, a: usize, b: usize) -> Option<Stacks> {
    let color = stacks[a].last()?;
    if a == b || stacks[b].len() >= 4 || stacks[b].last().is_some_and(|n| n != color) {
        return None;
    }
    let mut result = stacks.clone();
    while result[a].last() == Some(color) && result[b].len() < 4 {
        result[a].pop();
        result[b].push(*color);
    }
    Some(result)
}
fn hint(stacks: &Stacks) -> Option<(usize, usize)> {
    let mut pending = vec![(stacks.clone(), None)];
    let mut seen = std::collections::HashSet::new();
    while let Some((current, first)) = pending.pop() {
        if sorted(&current) {
            return first;
        }
        let mut key = current.clone();
        key.sort();
        if !seen.insert(key) {
            continue;
        }
        if seen.len() > 40000 {
            return None;
        }
        for empty in [true, false] {
            for (a, src) in current.iter().enumerate() {
                if src.is_empty() || (src.iter().all(|n| *n == src[0]) && (empty || src.len() == 4))
                {
                    continue;
                }
                for (b, dest) in current.iter().enumerate() {
                    if dest.is_empty() == empty
                        && let Some(next) = pour(&current, a, b)
                    {
                        pending.push((next, first.or(Some((a, b)))));
                        if empty {
                            break;
                        }
                    }
                }
            }
        }
    }
    None
}
impl Sort {
    pub fn restart(&mut self) {
        self.selected = None;
        if let Some(initial) = self.undo.drain(..).next() {
            self.stacks = initial;
        }
    }
    fn new(level: usize) -> Self {
        let colors = (4 + (level - 1) / 2).min(7);
        let mut books = (0..4 * colors).map(|n| n % colors).collect::<Vec<_>>();
        let mut stacks = vec![];
        for _ in 0..24 {
            shuffle(&mut books);
            stacks = books
                .as_chunks::<4>()
                .0
                .iter()
                .map(|s| s.to_vec())
                .collect::<Stacks>();
            stacks.extend([vec![], vec![]]);
            if hint(&stacks).is_some() {
                break;
            }
        }
        Self {
            stacks,
            level,
            undo: vec![],
            selected: None,
        }
    }
    fn choose(&mut self, i: usize) {
        if let Some(a) = self.selected.take() {
            if let Some(next) = pour(&self.stacks, a, i) {
                self.undo.push(std::mem::replace(&mut self.stacks, next));
            }
        } else if !self.stacks[i].is_empty() {
            self.selected = Some(i)
        }
    }
    pub fn draw(&self, p: &Palette, size: f32) -> El {
        let mut rack = row().gap(6.).w_full().flex_wrap();
        let w = (size / self.stacks.len() as f32 - 6.).clamp(32., 74.);
        for (i, stack) in self.stacks.iter().enumerate() {
            let mut slot = col()
                .key(format!("stack-{i}"))
                .gap(4.)
                .w(w)
                .role("button")
                .label(format!("Stack {}", i + 1))
                .focusable(true)
                .on_press(move |s: &mut AppState| {
                    s.games.shelves.choose(i);
                    s.save_games()
                });
            for j in (0..4).rev() {
                slot = slot.child(if let Some(&color) = stack.get(j) {
                    el().h(32.)
                        .w_full()
                        .center()
                        .radius(4.)
                        .fill(paint(color))
                        .child(
                            text(["◆", "●", "✦", "■", "▲", "♥", "☀"][color])
                                .font(ty::body_medium())
                                .color(srgb(255, 255, 255, 1.)),
                        )
                } else {
                    el().h(32.).w_full().radius(4.).fill(p.input_bg)
                });
            }
            rack = rack.child(
                slot.child(el().h(4.).w_full().fill(if self.selected == Some(i) {
                    p.accent
                } else {
                    p.hairline_strong
                }))
                .child(info((i + 1).to_string(), p)),
            );
        }
        let controls = row()
            .gap(8.)
            .child(secondary_button(
                "shelf-undo",
                "Undo",
                None,
                false,
                p,
                |s| {
                    let sort = &mut s.games.shelves;
                    if let Some(last) = sort.undo.pop() {
                        sort.stacks = last;
                        sort.selected = None;
                        s.save_games()
                    }
                },
            ))
            .child(secondary_button(
                "shelf-hint",
                "Hint",
                None,
                false,
                p,
                |s| {
                    if let Some((a, b)) = hint(&s.games.shelves.stacks) {
                        s.show_toast(format!("Move stack {} to {}", a + 1, b + 1), false)
                    } else {
                        s.show_toast("No move found. Try Undo.", false)
                    }
                },
            ))
            .children(sorted(&self.stacks).then(|| {
                secondary_button("shelf-next", "Next level", None, true, p, |s| {
                    s.games.shelves = Sort::new(s.games.shelves.level + 1);
                    s.save_games();
                })
            }));
        col()
            .gap(16.)
            .w_full()
            .child(info(
                format!("Level {}   ·   {} moves", self.level, self.undo.len()),
                p,
            ))
            .child(rack)
            .child(controls)
            .child(info("Move matching runs to an empty or matching stack.", p))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grid {
    size: usize,
    tiles: Vec<usize>,
    moves: usize,
    cover: usize,
}
impl Default for Grid {
    fn default() -> Self {
        Self::new(3, 0)
    }
}
impl Grid {
    pub fn restart(&mut self) {
        *self = Self::new(self.size, self.cover);
    }
    pub fn arrow(&mut self, key: &Key) -> bool {
        let Some(gap) = self.tiles.iter().position(|t| *t == self.tiles.len() - 1) else {
            return false;
        };
        let target = match key {
            Key::Right if !gap.is_multiple_of(self.size) => gap - 1,
            Key::Left if gap % self.size + 1 < self.size => gap + 1,
            Key::Up if gap + self.size < self.tiles.len() => gap + self.size,
            Key::Down if gap >= self.size => gap - self.size,
            _ => return false,
        };
        self.slide(target);
        true
    }
    fn solved(&self) -> bool {
        self.tiles.iter().enumerate().all(|(i, t)| i == *t)
    }
    fn new(size: usize, cover: usize) -> Self {
        let mut g = Self {
            size,
            cover,
            tiles: (0..size * size).collect(),
            moves: 0,
        };
        for _ in 0..size * size * 24 {
            g.slide(rand(size * size));
        }
        if g.solved() {
            g.slide(size * size - 2)
        }
        g.moves = 0;
        g
    }
    fn slide(&mut self, i: usize) {
        let mut gap = self
            .tiles
            .iter()
            .position(|t| *t == self.tiles.len() - 1)
            .unwrap();
        if gap == i {
            return;
        }
        let step = if gap / self.size == i / self.size {
            1
        } else if gap % self.size == i % self.size {
            self.size
        } else {
            return;
        };
        while gap != i {
            let next = if i > gap { gap + step } else { gap - step };
            self.tiles.swap(next, gap);
            gap = next;
        }
        self.moves += 1;
    }
    pub fn draw(&self, s: &AppState, p: &Palette, size: f32) -> El {
        let mut panel = col().gap(6.).child(info(
            if self.solved() {
                format!("Solved in {} moves", self.moves)
            } else {
                format!("{} moves", self.moves)
            },
            p,
        ));
        let mut controls = row().gap(6.).flex_wrap();
        for n in 3..=5 {
            controls = controls.child(secondary_button(
                format!("grid-{n}"),
                format!("{n} × {n}"),
                None,
                n == self.size,
                p,
                move |s| {
                    s.games.grid = Grid::new(n, s.games.grid.cover);
                    s.save_games();
                },
            ));
        }
        controls = controls.child(secondary_button(
            "puzzle-next",
            "Next cover",
            None,
            false,
            p,
            |s| {
                s.games.grid = Grid::new(s.games.grid.size, s.games.grid.cover + 1);
                s.save_games();
            },
        ));
        let book = s.books.get(self.cover % s.books.len().max(1));
        let width = (size.min(356.) / self.size as f32).floor();
        for (y, line) in self.tiles.chunks(self.size).enumerate() {
            let mut r = row().gap(3.);
            for (x, &tile) in line.iter().enumerate() {
                let i = y * self.size + x;
                let mut item = el()
                    .key(format!("tile-{i}"))
                    .role("button")
                    .label(format!("Tile {}", tile + 1))
                    .size(width, width)
                    .clip_rounded(4.)
                    .fill(p.input_bg)
                    .focusable(true)
                    .on_press(move |s: &mut AppState| {
                        if !s.games.grid.solved() {
                            s.games.grid.slide(i);
                            s.save_games()
                        }
                    });
                if tile + 1 != self.tiles.len() || self.solved() {
                    if let Some(b) = book {
                        let offset = (
                            -(tile as f32 % self.size as f32) * width,
                            -((tile / self.size) as f32) * width,
                        );
                        item = item.child(
                            crate::covers::cover_art(b, &s.covers, width * self.size as f32, 0.)
                                .absolute(offset.0, offset.1),
                        );
                    }
                    item = item.child(
                        el().absolute(3., 3.)
                            .size(24., 24.)
                            .radius(6.)
                            .center()
                            .fill(p.card_bg.alpha(0.9))
                            .child(info((tile + 1).to_string(), p)),
                    );
                }
                r = r.child(item);
            }
            panel = panel.child(r);
        }
        panel.child(controls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deals_can_be_played_and_undone() {
        let mut m = Match::default();
        assert!(!m.runs().as_flattened().contains(&true));
        assert!(m.playable());
        let mut board = Sort::default();
        let (a, b) = hint(&board.stacks).unwrap();
        board.choose(a);
        board.choose(b);
        assert_eq!(board.undo.len(), 1);
        let mut grid = Grid {
            size: 3,
            tiles: (0..9).collect(),
            moves: 0,
            cover: 0,
        };
        grid.slide(6);
        assert!(!grid.solved());
        grid.slide(8);
        assert!(grid.solved());
    }
}

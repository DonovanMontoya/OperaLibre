const CELLS: [[[(i8, i8); 4]; 4]; 7] = [
    [
        [(1, 0), (1, 1), (1, 2), (1, 3)],
        [(0, 2), (1, 2), (2, 2), (3, 2)],
        [(2, 0), (2, 1), (2, 2), (2, 3)],
        [(0, 1), (1, 1), (2, 1), (3, 1)],
    ],
    [
        [(0, 1), (0, 2), (1, 1), (1, 2)],
        [(0, 1), (0, 2), (1, 1), (1, 2)],
        [(0, 1), (0, 2), (1, 1), (1, 2)],
        [(0, 1), (0, 2), (1, 1), (1, 2)],
    ],
    [
        [(0, 1), (1, 0), (1, 1), (1, 2)],
        [(0, 1), (1, 1), (1, 2), (2, 1)],
        [(1, 0), (1, 1), (1, 2), (2, 1)],
        [(0, 1), (1, 0), (1, 1), (2, 1)],
    ],
    [
        [(0, 1), (0, 2), (1, 0), (1, 1)],
        [(0, 1), (1, 1), (1, 2), (2, 2)],
        [(1, 1), (1, 2), (2, 0), (2, 1)],
        [(0, 0), (1, 0), (1, 1), (2, 1)],
    ],
    [
        [(0, 0), (0, 1), (1, 1), (1, 2)],
        [(0, 2), (1, 1), (1, 2), (2, 1)],
        [(1, 0), (1, 1), (2, 1), (2, 2)],
        [(0, 1), (1, 0), (1, 1), (2, 0)],
    ],
    [
        [(0, 0), (1, 0), (1, 1), (1, 2)],
        [(0, 1), (0, 2), (1, 1), (2, 1)],
        [(1, 0), (1, 1), (1, 2), (2, 2)],
        [(0, 1), (1, 1), (2, 0), (2, 1)],
    ],
    [
        [(0, 2), (1, 0), (1, 1), (1, 2)],
        [(0, 1), (1, 1), (2, 1), (2, 2)],
        [(1, 0), (1, 1), (1, 2), (2, 0)],
        [(0, 0), (0, 1), (1, 1), (2, 1)],
    ],
];
use super::*;
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Piece {
    kind: usize,
    rotation: usize,
    x: i8,
    y: i8,
}
impl Piece {
    fn spawn(kind: usize) -> Self {
        Self {
            kind,
            rotation: 0,
            x: 3,
            y: if kind == 0 { -1 } else { 0 },
        }
    }
    fn cells(self) -> [(i8, i8); 4] {
        CELLS[self.kind % 7][self.rotation % 4].map(|(r, c)| (self.x + c, self.y + r))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folio {
    board: [[u8; 10]; 18],
    piece: Piece,
    bag: Vec<usize>,
    held: Option<usize>,
    can_hold: bool,
    lines: u32,
    combo: u32,
    pub score: u32,
    pub over: bool,
}
impl Default for Folio {
    fn default() -> Self {
        let mut bag = (0..7).collect::<Vec<_>>();
        shuffle(&mut bag);
        Self {
            board: [[0; 10]; 18],
            piece: Piece::spawn(bag.pop().unwrap()),
            bag,
            held: None,
            can_hold: true,
            lines: 0,
            combo: 0,
            score: 0,
            over: false,
        }
    }
}
impl Folio {
    fn next(&mut self) -> usize {
        if self.bag.len() < 7 {
            let mut more = (0..7).collect::<Vec<_>>();
            shuffle(&mut more);
            more.append(&mut self.bag);
            self.bag = more;
        }
        self.bag.pop().unwrap()
    }
    fn fits(&self, p: Piece) -> bool {
        p.cells().iter().all(|&(x, y)| {
            (0..10).contains(&x) && y < 18 && (y < 0 || self.board[y as usize][x as usize] == 0)
        })
    }
    fn shift(&mut self, dx: i8, dy: i8, rot: usize) -> bool {
        let mut p = self.piece;
        p.x += dx;
        p.y += dy;
        p.rotation = (p.rotation + rot) % 4;
        if !self.fits(p) {
            return false;
        }
        self.piece = p;
        true
    }
    fn ghost(&self) -> Piece {
        let mut p = self.piece;
        while self.fits(Piece { y: p.y + 1, ..p }) {
            p.y += 1;
        }
        p
    }
    pub fn interval(&self) -> f32 {
        (0.860 - (self.lines / 10) as f32 * 0.055).max(0.24)
    }
    fn lock(&mut self, bonus: u32) {
        for (x, y) in self.piece.cells() {
            if y < 0 {
                self.over = true;
                return;
            }
            self.board[y as usize][x as usize] = self.piece.kind as u8 + 1;
        }
        let mut result = [[0; 10]; 18];
        let mut row = 18;
        for cells in self.board.iter().rev().filter(|r| r.contains(&0)) {
            row -= 1;
            result[row] = *cells;
        }
        self.board = result;
        self.combo = if row > 0 { self.combo + 1 } else { 0 };
        self.score += bonus
            + ([0, 100, 300, 500, 800][row.min(4)] + 50 * self.combo.saturating_sub(1))
                * (1 + self.lines / 10);
        self.lines += row as u32;
        self.can_hold = true;
        self.piece = Piece::spawn(self.next());
        self.over = !self.fits(self.piece);
    }
    pub fn action(&mut self, a: Action) {
        if self.over {
            return;
        }
        match a {
            Action::Left => {
                self.shift(-1, 0, 0);
            }
            Action::Right => {
                self.shift(1, 0, 0);
            }
            Action::Turn | Action::Back => {
                for (x, y) in [
                    (0, 0),
                    (-1, 0),
                    (1, 0),
                    (-2, 0),
                    (2, 0),
                    (0, -1),
                    (0, -2),
                    (-1, -1),
                    (1, -1),
                ] {
                    if self.shift(x, y, if a == Action::Turn { 1 } else { 3 }) {
                        break;
                    }
                }
            }
            Action::Down => {
                if !self.shift(0, 1, 0) {
                    self.lock(0)
                }
            }
            Action::Drop => {
                let landing = self.ghost();
                let rows = landing.y - self.piece.y;
                self.piece = landing;
                self.lock(rows as u32 * 2);
            }
            Action::Hold => {
                if self.can_hold {
                    let kind = self
                        .held
                        .replace(self.piece.kind)
                        .unwrap_or_else(|| self.next());
                    self.piece = Piece::spawn(kind);
                    self.can_hold = false;
                    self.over = !self.fits(self.piece);
                }
            }
        }
    }
    pub fn draw(&self, p: &Palette) -> El {
        let mut board = col().padding(6.).radius(10.).gap(1.).fill(p.input_bg);
        let active = self.piece.cells();
        let ghost = self.ghost().cells();
        for (y, line) in self.board.iter().enumerate() {
            let mut r = row().gap(1.);
            for (x, &cell) in line.iter().enumerate() {
                let at = (x as i8, y as i8);
                let color = if active.contains(&at) {
                    paint(self.piece.kind)
                } else if cell > 0 {
                    paint(cell as usize - 1)
                } else if ghost.contains(&at) {
                    paint(self.piece.kind).alpha(0.24)
                } else {
                    p.raised_bg
                };
                r = r.child(el().size(17., 17.).radius(3.).fill(color));
            }
            board = board.child(r);
        }
        let name =
            |k: Option<usize>| k.map_or("—", |i| ["I", "O", "T", "S", "Z", "J", "L"][i % 7]);
        row().gap(18.).child(board).child(
            col()
                .gap(10.)
                .child(
                    text(format!(
                        "Level {}\n{} lines\n{} points",
                        self.lines / 10 + 1,
                        self.lines,
                        self.score
                    ))
                    .font(ty::body_medium())
                    .color(p.primary),
                )
                .child(
                    text(format!(
                        "Next  {}\nHeld  {}",
                        name(self.bag.last().copied()),
                        name(self.held)
                    ))
                    .font(ty::mono())
                    .color(p.secondary),
                )
                .child(control(Action::Hold, "C   Hold", p))
                .child(control(Action::Turn, "↑   Rotate", p))
                .child(control(Action::Back, "Z   Reverse", p))
                .child(control(Action::Down, "↓   Lower", p))
                .child(control(Action::Drop, "Space   Drop", p)),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bag_hold_and_clear() {
        let mut f = Folio::default();
        let mut kinds = f.bag.clone();
        kinds.push(f.piece.kind);
        kinds.sort();
        assert_eq!(kinds, (0..7).collect::<Vec<_>>());
        f.action(Action::Hold);
        let held = f.held;
        f.action(Action::Hold);
        assert_eq!(held, f.held);
        f.board[17] = [1, 1, 1, 0, 0, 0, 0, 1, 1, 1];
        f.piece = Piece::spawn(0);
        f.action(Action::Drop);
        assert_eq!(f.lines, 1);
        assert!(f.can_hold);
        assert!(f.score >= 100);
    }
}

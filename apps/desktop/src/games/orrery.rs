use super::*;
const RADII: [f32; 10] = [13., 17.5, 22.5, 28., 34., 40.5, 47.5, 55., 63., 72.];
const GLYPHS: [&str; 10] = ["•", "✧", "◒", "☾", "✛", "◉", "≋", "✥", "◍", "☀"];
const DT: f32 = 1. / 120.;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default)]
struct Orb {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    spin: f32,
    age: f32,
    tier: usize,
}
impl Orb {
    fn radius(self) -> f32 {
        RADII[self.tier % 10]
    }
    fn bounds(&mut self) {
        let r = self.radius();
        if self.x < 18. + r || self.x > 382. - r {
            self.x = self.x.clamp(18. + r, 382. - r);
            self.vx *= -0.16;
        }
        if self.y > 342. - r {
            self.y = 342. - r;
            self.vy = if self.vy > 65. { -0.16 * self.vy } else { 0. };
            let slip = (self.vx + self.spin * r) * 0.27;
            self.vx = (self.vx - slip) * 0.995;
            self.spin = (self.spin - 2. * slip / r) * 0.99;
        }
    }

    fn collide(&mut self, b: &mut Orb) {
        let (dx, dy) = (b.x - self.x, b.y - self.y);
        let (ra, rb) = (self.radius(), b.radius());
        let dist = dx.hypot(dy);
        if dist >= ra + rb {
            return;
        }
        let (nx, ny) = if dist < 0.0001 {
            (1., 0.)
        } else {
            (dx / dist, dy / dist)
        };
        let a_share = rb * rb / (ra * ra + rb * rb);
        let b_share = 1. - a_share;
        let gap = (ra + rb - dist) * 0.88;
        self.x -= a_share * gap * nx;
        self.y -= a_share * gap * ny;
        b.x += b_share * gap * nx;
        b.y += b_share * gap * ny;
        let (vx, vy) = (b.vx - self.vx, b.vy - self.vy);
        let closing = -(vx * nx + vy * ny);
        if closing <= 0. {
            return;
        }
        let impulse = if closing > 65. {
            1.16 * closing
        } else {
            closing
        };
        let friction = ((-vx * ny + vy * nx - self.spin * ra - b.spin * rb) / 3.)
            .clamp(-0.24 * impulse, 0.24 * impulse);
        let (ix, iy) = (nx * impulse + ny * friction, ny * impulse - nx * friction);
        self.vx -= a_share * ix;
        self.vy -= a_share * iy;
        self.spin += 2. * a_share * friction / ra;
        b.vx += b_share * ix;
        b.vy += b_share * iy;
        b.spin += 2. * b_share * friction / rb;
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Orrery {
    orbs: Vec<Orb>,
    aim: f32,
    current: usize,
    next: usize,
    swap: bool,
    delay: f32,
    combo: u32,
    combo_time: f32,
    overflow: f32,
    pub over: bool,
    pub score: u32,
}
impl Default for Orrery {
    fn default() -> Self {
        Self {
            orbs: vec![],
            aim: 200.,
            current: rand(3),
            next: rand(3),
            swap: true,
            delay: 0.,
            combo: 0,
            combo_time: 0.,
            overflow: 0.,
            over: false,
            score: 0,
        }
    }
}
impl Orrery {
    pub fn action(&mut self, a: Action) {
        if self.over {
            return;
        }
        match a {
            Action::Left => self.aim -= 12.,
            Action::Right => self.aim += 12.,
            Action::Drop | Action::Down if self.delay <= 0. => {
                self.orbs.push(Orb {
                    x: self.aim,
                    y: 38.,
                    tier: self.current,
                    ..Default::default()
                });
                self.current = self.next;
                self.next = rand(5);
                self.delay = 0.42;
                self.swap = true;
            }
            Action::Hold | Action::Turn if self.swap => {
                std::mem::swap(&mut self.current, &mut self.next);
                self.swap = false;
            }
            _ => {}
        }
        let r = RADII[self.current];
        self.aim = self.aim.clamp(18. + r, 382. - r);
    }
    fn merge(&mut self) {
        let mut i = 0;
        while i < self.orbs.len() {
            let a = self.orbs[i];
            let Some(j) = ((i + 1)..self.orbs.len()).find(|&j| {
                let b = self.orbs[j];
                a.tier == b.tier && (a.x - b.x).hypot(a.y - b.y) < 2. * a.radius() + 1.2
            }) else {
                i += 1;
                continue;
            };
            let b = self.orbs.swap_remove(j);
            let tier = a.tier + 1;
            self.combo = if self.combo_time > 0. {
                self.combo + 1
            } else {
                1
            };
            self.combo_time = 1.25;
            let base = if tier >= 10 { 2500 } else { 2 << tier };
            self.score += (base as f32 * (1. + (self.combo - 1) as f32 * 0.35)).round() as u32;
            if tier >= 10 {
                self.orbs.swap_remove(i);
            } else {
                self.orbs[i] = Orb {
                    x: (a.x + b.x) * 0.5,
                    y: (a.y + b.y) * 0.5,
                    vx: (a.vx + b.vx) * 0.35,
                    vy: ((a.vy + b.vy) * 0.35).min(0.),
                    tier,
                    ..Default::default()
                };
                i += 1;
            }
        }
    }
    pub fn step(&mut self) {
        if self.over {
            return;
        }
        self.combo_time -= DT;
        self.delay -= DT;
        for a in &mut self.orbs {
            a.age += DT;
            a.vy += 1750. * DT;
            a.vx *= 0.99817;
            a.vy *= 0.99817;
            a.spin *= 0.991;
            a.x += a.vx * DT;
            a.y += a.vy * DT;
            a.bounds();
        }
        self.merge();
        for _ in 0..8 {
            for i in 0..self.orbs.len() {
                let (before, current) = self.orbs.split_at_mut(i);
                for b in before {
                    current[0].collide(b);
                }
                current[0].bounds();
            }
        }
        if self
            .orbs
            .iter()
            .any(|a| a.age > 1.15 && a.y - a.radius() < 78. && a.vx.hypot(a.vy) < 110.)
        {
            self.overflow += DT;
        } else {
            self.overflow = (self.overflow - 2. * DT).max(0.)
        }
        self.over = self.overflow >= 2.8;
    }
    pub fn draw(&self, p: &Palette, width: f32) -> El {
        let scale = (width / 400.).clamp(0.5, 1.);
        let mut stage = el()
            .size(400. * scale, 352. * scale)
            .key("orrery-well")
            .on_drag(move |s: &mut AppState, d, _| {
                if s.games.paused || s.games.over() {
                    return;
                }
                let board = &mut s.games.orrery;
                if d.phase == rune::Phase::Down {
                    d.data = board.aim;
                }
                let r = RADII[board.current];
                board.aim = (d.x / scale).clamp(18. + r, 382. - r);
                if d.cancelled() {
                    board.aim = d.data;
                } else if d.phase == rune::Phase::Up {
                    s.game_action(Action::Drop);
                }
            })
            .radius(14.)
            .fill(p.input_bg)
            .child(
                el().absolute(18. * scale, 78. * scale)
                    .size(364. * scale, 2.)
                    .fill(if self.overflow > 0. {
                        p.negative
                    } else {
                        p.hairline_strong
                    }),
            );
        let aim = Orb {
            x: self.aim,
            y: 38.,
            tier: self.current,
            ..Default::default()
        };
        for a in self.orbs.iter().chain(std::iter::once(&aim)) {
            let r = a.radius() * scale;
            stage = stage.child(
                el().absolute(a.x * scale - r, a.y * scale - r)
                    .size(r * 2., r * 2.)
                    .radius(r)
                    .center()
                    .fill(paint(a.tier))
                    .border(1., p.hairline_strong)
                    .child(
                        text(GLYPHS[a.tier])
                            .font(ty::body_medium())
                            .color(srgb(255, 255, 255, 1.)),
                    ),
            );
        }
        col()
            .gap(10.)
            .child(stage)
            .child(
                text(format!(
                    "{} points   ·   Next {}    ·   ×{} combo",
                    self.score, GLYPHS[self.next], self.combo
                ))
                .color(p.secondary)
                .font(ty::caption()),
            )
            .child(
                row()
                    .gap(8.)
                    .child(control(Action::Drop, "Space   Drop", p))
                    .child(control(Action::Hold, "C   Swap", p)),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_orbs_merge_and_roll_inside_well() {
        let mut world = Orrery {
            current: 0,
            next: 0,
            ..Default::default()
        };
        for _ in 0..2 {
            world.action(Action::Drop);
            for _ in 0..90 {
                world.step()
            }
        }
        assert_eq!(world.orbs.len(), 1);
        assert_eq!(world.score, 4);
        assert_eq!(world.orbs[0].tier, 1);
        assert!(world.orbs[0].y <= 342. - world.orbs[0].radius());
    }
}

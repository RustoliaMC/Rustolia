//! EnderDragonPhase ids and waypoint transitions. Defer spawning the
//! projectile until the owner releases the actor lock.
use super::flight::{DEG, dot, normal};
use super::*;
use crate::terrain::trig::{cos, sin};

fn beyond(goal: Option<Point>, pos: Point) -> bool {
    goal.is_none_or(|p| !(100.0..=22500.).contains(&distance(p, pos)))
}

fn strafe_goal(pos: Point, [x, y, z]: Point) -> Point {
    let dist = ((x - pos[0]).powi(2) + (z - pos[2]).powi(2)).sqrt();
    [x, y + (f64::from(0.4f32) + dist / 80. - 1.).min(10.), z]
}

impl Actor {
    pub(super) fn change(&mut self, phase: i32) {
        if self.body.phase == phase {
            return;
        }
        self.body.phase = phase;
        self.target = None;
        self.path.clear();
        self.prey = None;
        self.phase_ticks = 0;
        self.charge = 0;
        if phase == 5 {
            self.flame_count += 1;
        }
    }

    fn advance(&mut self) {
        if let Some(mut p) = self.path.pop() {
            p[1] = f64::from(p[1] as f32 + self.random.next_float() * 20.);
            self.target = Some(p);
        }
    }

    fn around(&mut self, crystals: usize) {
        if self.path.is_empty() {
            let i = self.body.phase as usize;
            let current = self.route.closest(self.body.pose.pos, crystals);
            let mut next = current;
            if self.random.next_bounded(8) == 0 {
                self.clockwise[i] = !self.clockwise[i];
                next += 6;
            }
            next += if self.clockwise[i] { 1 } else { 23 };
            // HoldingPattern tests >= 0, StrafePlayer tests > 0.
            let to = if self.route.arena && (i == 0 || crystals > 0) {
                next % 12
            } else {
                12 + ((next + 4) & 7)
            };
            self.path = self.route.path(current, to, crystals);
        }
        self.advance();
    }

    pub(super) fn strafe(&mut self, player: Target, crystals: usize) {
        self.change(1);
        self.prey = Some(player.id);
        let pos = self.body.pose.pos;
        let from = self.route.closest(pos, crystals);
        let to = self.route.closest(player.pos, crystals);
        self.path = self.route.path(from, to, crystals);
        let [x, y, z] = player.pos;
        let goal = strafe_goal(pos, [x.floor(), y, z.floor()]);
        self.path.insert(0, goal.map(f64::floor));
        self.advance();
    }

    fn angle(&self, point: Point) -> f32 {
        let pose = self.body.pose;
        let aim = normal([point[0] - pose.pos[0], 0., point[2] - pose.pos[2]]);
        let dir = normal([
            f64::from(sin(pose.rotation[0] * DEG)),
            0.,
            -f64::from(cos(pose.rotation[0] * DEG)),
        ]);
        let cosine = dot(dir, aim) as f32;
        (f64::from(cosine).acos() * 180. / f64::from(std::f32::consts::PI)) as f32 + 0.5
    }

    fn scan(&mut self, players: &[Target], sight: &impl Fn(&Target) -> bool) {
        let pos = self.body.pose.pos;
        let visible = |range: f64, vertical: f64| {
            players
                .iter()
                .copied()
                .filter(|p| {
                    p.vulnerable
                        && (p.pos[1] - pos[1]).abs() <= vertical
                        && distance(p.pos, pos) <= range * range
                        && sight(p)
                })
                .min_by(|a, b| distance(a.pos, pos).total_cmp(&distance(b.pos, pos)))
        };
        if let Some(p) = visible(20., 10.) {
            if self.phase_ticks > 25 {
                self.change(7);
            } else if self.angle(p.pos) > 10. {
                let x = p.pos[0] - self.body.parts[0][0];
                let z = p.pos[2] - self.body.parts[0][2];
                let yaw = &mut self.body.pose.rotation[0];
                let a = 180. - crate::mobs::aim_degrees_f64(x, z) - f64::from(*yaw);
                let delta = ((a + 180.).rem_euclid(360.) - 180.).clamp(-100., 100.) as f32;
                let speed = (x * x + z * z).sqrt() as f32 + 1.;
                self.turn = self.turn * 0.8 + delta * (0.7 / speed.min(40.) / speed);
                *yaw += self.turn;
            }
        } else if self.phase_ticks >= 100 {
            self.change(4);
            if let Some(p) = visible(150., f64::INFINITY) {
                self.change(8);
                self.target = Some(p.pos);
            }
        }
    }

    pub(super) fn think(
        &mut self,
        players: &[Target],
        crystals: usize,
        sight: &impl Fn(&Target) -> bool,
        shot: &mut Option<Point>,
    ) {
        self.phase_ticks = self.phase_ticks.saturating_add(1);
        let pos = self.body.pose.pos;
        let mut center = self.route.podium;
        center[1] += 0.5;
        let egg = center.map(f64::floor);
        let near_egg = || nearest(players, egg, f64::INFINITY, f64::INFINITY);
        match self.body.phase {
            0 if beyond(self.target, pos) => {
                if self.path.is_empty() && self.target.is_some() {
                    if self.random.next_bounded(crystals as i32 + 3) == 0 {
                        self.change(2);
                        return;
                    }
                    if let Some(p) = near_egg() {
                        let bound = (distance(center, p.pos) / 512. + 2.) as i32;
                        if self.random.next_bounded(bound) == 0
                            || self.random.next_bounded(crystals as i32 + 2) == 0
                        {
                            self.strafe(p, crystals);
                            return;
                        }
                    }
                }
                self.around(crystals);
            }
            1 => {
                let Some(p) = players
                    .iter()
                    .find(|p| Some(p.id) == self.prey && p.vulnerable)
                else {
                    self.change(0);
                    return;
                };
                if self.path.is_empty() {
                    self.target = Some(strafe_goal(pos, p.pos));
                }
                if beyond(self.target, pos) {
                    self.around(crystals);
                }
                if distance(p.pos, pos) < 4096. && sight(p) {
                    self.charge += 1;
                    if self.charge >= 5 && (0.0..10.).contains(&self.angle(p.pos)) {
                        *shot = Some([p.pos[0], (p.body.min[1] + p.body.max[1]) * 0.5, p.pos[2]]);
                        self.change(0);
                    }
                } else {
                    self.charge = (self.charge - 1).max(0);
                }
            }
            2 if beyond(self.target, pos) => {
                if self.path.is_empty() {
                    let aim = near_egg().map_or([40., egg[1], 0.], |p| {
                        let dir = normal([p.pos[0], 0., p.pos[2]]);
                        [-dir[0] * 40., 105., -dir[2] * 40.]
                    });
                    self.path = self.route.path(
                        self.route.closest(pos, crystals),
                        self.route.closest(aim, crystals),
                        crystals,
                    );
                    self.path.insert(0, egg);
                }
                self.advance();
                if self.path.is_empty() {
                    self.change(3);
                }
            }
            3 => {
                self.target = Some(self.route.podium);
                if distance(pos, self.route.podium) < 1. {
                    self.flame_count = 0;
                    self.change(6);
                }
            }
            4 if self.target.is_none() => {
                let yaw = self.body.pose.rotation[0] * DEG;
                let scale = (distance(pos, center).sqrt() as f32 / 4.).max(1.);
                let h = cos((-6. / scale * 1.5 * 5.) * DEG);
                let aim = [
                    f64::from(sin(yaw) * h) * 40.,
                    105.,
                    -f64::from(cos(yaw) * h) * 40.,
                ];
                let i = self.route.closest(aim, crystals);
                let to = if crystals > 0 {
                    i % 12
                } else {
                    12 + ((i + 4) & 7)
                };
                self.path = self
                    .route
                    .path(self.route.closest(pos, crystals), to, crystals);
                self.advance();
            }
            4 if distance(pos, center) >= 100. => self.change(0),
            5 if self.phase_ticks >= 200 => self.change(if self.flame_count >= 4 { 4 } else { 6 }),
            6 => self.scan(players, sight),
            7 if self.phase_ticks > 40 => self.change(5),
            8 => {
                if self.target.is_none() || self.charge >= 10 {
                    self.change(0);
                } else {
                    if self.charge > 0 {
                        self.charge += 1;
                    }
                    if beyond(self.target, pos) {
                        self.charge += 1;
                    }
                }
            }
            9 => {
                self.target = Some(self.route.podium);
                self.body.health = if beyond(self.target, pos) { 0. } else { 1. };
            }
            _ => {}
        }
    }
}

//! LargeDripstoneFeature samples paired pillars, moving their roots back
//! into the rock independently. Both embedding checks precede any writes.
use super::*;
use crate::terrain::trig::{cos, sin};

struct Pillar {
    root: Pos,
    dy: i32,
    radius: i32,
    bluntness: f64,
    scale: f64,
}

#[derive(Default)]
struct Wind {
    y: i32,
    velocity: [f64; 2],
    limit: i32,
}

impl Wind {
    fn offset(&self, [x, y, z]: Pos) -> Pos {
        let [dx, dz] = self
            .velocity
            .map(|v| ((v * f64::from(self.y - y)).floor() as i32).clamp(-self.limit, self.limit));
        [x + dx, y, z + dz]
    }
}

fn uniform(random: &mut Random, min: f32, max: f32) -> f32 {
    random.next_float() * (max - min) + min
}

impl Speleothem {
    pub(super) fn large(&self, grid: &mut Grid, random: &mut Random, pos @ [x, y, z]: Pos) -> bool {
        let (Some(low), Some(high)) = (self.edge(grid, pos, -1, 30), self.edge(grid, pos, 1, 30))
        else {
            return false;
        };
        let height = high - low - 1;
        if height < 4
            || [low, high].into_iter().any(|yy| {
                let edge = [x, yy, z];
                !(self.is_base(grid, edge) || grid.state(edge).block == self.lava)
            })
        {
            return false;
        }
        let max = ((height as f32 * 0.33) as i32).clamp(3, 16);
        let radius = random.next_int_inclusive(3, max);
        let mut down = Pillar {
            root: [x, high - 1, z],
            dy: -1,
            radius,
            bluntness: f64::from(uniform(random, 0.3, 0.9)),
            scale: f64::from(uniform(random, 0.4, 2.0)),
        };
        let mut up = Pillar {
            root: [x, low + 1, z],
            dy: 1,
            radius,
            bluntness: f64::from(uniform(random, 0.4, 1.0)),
            scale: f64::from(uniform(random, 0.4, 2.0)),
        };
        let wind = if radius >= 4
            && down.bluntness >= f64::from(0.6f32)
            && up.bluntness >= f64::from(0.6f32)
        {
            let speed = uniform(random, 0., 0.3);
            let angle = uniform(random, 0., std::f32::consts::PI);
            Wind {
                y,
                velocity: [f64::from(cos(angle) * speed), f64::from(sin(angle) * speed)],
                limit: 16 - radius,
            }
        } else {
            Wind::default()
        };
        let hang = down.embed(self, grid, &wind);
        let rise = up.embed(self, grid, &wind);
        if hang {
            down.fill(self, grid, random, &wind);
        }
        if rise {
            up.fill(self, grid, random, &wind);
        }
        true
    }

    fn cavity(&self, grid: &Grid, p: Pos) -> bool {
        self.empty(grid, p) || grid.state(p).block == self.lava
    }
}

impl Pillar {
    fn height(&self, distance: f32) -> i32 {
        let radius = f64::from(self.radius);
        let r = f64::from(distance).max(self.bluntness) / radius * 0.384;
        let raw = self.scale * (0.75 * r.powf(4. / 3.) - r.powf(2. / 3.) - (1. / 3.) * r.ln());
        (raw.max(0.) / 0.384 * radius) as i32
    }

    fn embed(&mut self, blocks: &Speleothem, grid: &Grid, wind: &Wind) -> bool {
        while self.radius > 1 {
            let mut root = self.root;
            for _ in 0..self.height(0.).min(10) {
                if grid.state(root).block == blocks.lava {
                    return false;
                }
                if self.enclosed(blocks, grid, wind.offset(root)) {
                    self.root = root;
                    return true;
                }
                root[1] -= self.dy;
            }
            self.radius /= 2;
        }
        false
    }

    fn enclosed(&self, blocks: &Speleothem, grid: &Grid, pos @ [x, y, z]: Pos) -> bool {
        if blocks.cavity(grid, pos) {
            return false;
        }
        let radius = self.radius as f32;
        let mut angle = 0.;
        while angle < std::f32::consts::TAU {
            let dx = (cos(angle) * radius) as i32;
            let dz = (sin(angle) * radius) as i32;
            if blocks.cavity(grid, [x + dx, y, z + dz]) {
                return false;
            }
            angle += 6. / radius;
        }
        true
    }

    fn fill(&self, blocks: &Speleothem, grid: &mut Grid, random: &mut Random, wind: &Wind) {
        let [x, y, z] = self.root;
        for dx in -self.radius..=self.radius {
            for dz in -self.radius..=self.radius {
                let radius = ((dx * dx + dz * dz) as f32).sqrt();
                if radius > self.radius as f32 {
                    continue;
                }
                let mut height = self.height(radius);
                if height <= 0 {
                    continue;
                }
                if f64::from(random.next_float()) < 0.2 {
                    height = (height as f32 * uniform(random, 0.8, 1.)) as i32;
                }
                let mut p = [x + dx, y, z + dz];
                let max_y = if self.dy > 0 {
                    PlantMap::World
                        .top(grid, p[0], p[2])
                        .map_or(grid.decorator.min_y, |p| p[1])
                } else {
                    i32::MAX
                };
                let mut emerged = false;
                for _ in 0..height {
                    if p[1] >= max_y {
                        break;
                    }
                    let target = wind.offset(p);
                    if blocks.cavity(grid, target) {
                        emerged = true;
                        grid.set(target, blocks.base);
                    } else if emerged && blocks.stone.contains(&grid.state(target).block) {
                        break;
                    }
                    p[1] += self.dy;
                }
            }
        }
    }
}

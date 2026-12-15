//! Cave and canyon paths. Positions use doubles, while all rotations,
//! trigonometric samples and angular velocities round at float precision.
use super::*;
use crate::terrain::trig::{cos, sin};
use mask::Mask;
use params::{Canyon, Carver, Kind};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy)]
struct Path {
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    thickness: f32,
    distance: i32,
    y_scale: f64,
}

impl Path {
    fn advance(
        &mut self,
        random: &mut LegacyRandomSource,
        velocity: &mut [f32; 2],
        damp: f32,
        canyon: bool,
    ) {
        let cosine = cos(self.pitch);
        self.pos[0] += f64::from(cos(self.yaw) * cosine);
        self.pos[1] += f64::from(sin(self.pitch));
        self.pos[2] += f64::from(sin(self.yaw) * cosine);
        let scale = if canyon { 0.05 } else { 0.1 };
        self.pitch = self.pitch * damp + velocity[0] * scale;
        self.yaw += velocity[1] * scale;
        velocity[0] *= if canyon { 0.8 } else { 0.9 };
        velocity[1] *= if canyon { 0.5 } else { 0.75 };
        velocity[0] += (random.next_float() - random.next_float()) * random.next_float() * 2.;
        velocity[1] += (random.next_float() - random.next_float()) * random.next_float() * 4.;
    }
    fn radius(&self, step: i32) -> f64 {
        1.5 + f64::from(sin(PI * step as f32 / self.distance as f32) * self.thickness)
    }
}

struct CavePath {
    horizontal: f64,
    vertical: f64,
    floor: f64,
}

impl CavePath {
    fn carve(&self, mask: &mut Mask, point: [f64; 3], horizontal: f64, vertical: f64) {
        mask.ellipsoid(point, horizontal, vertical, |x, y, z, _| {
            y > self.floor && x * x + y * y + z * z < 1.
        });
    }

    fn tunnel(&self, mask: &mut Mask, seed: i64, mut path: Path, start: i32) {
        let mut random = LegacyRandomSource::new(seed);
        let split = random.next_bounded(path.distance / 2) + path.distance / 4;
        let damp = if random.next_bounded(6) == 0 {
            0.92
        } else {
            0.7
        };
        let mut velocity = [0.; 2];
        for i in start..path.distance {
            let radius = path.radius(i);
            path.advance(&mut random, &mut velocity, damp, false);
            if i == split && path.thickness > 1. {
                for turn in [-FRAC_PI_2, FRAC_PI_2] {
                    let seed = random.next_long();
                    let branch = Path {
                        thickness: random.next_float() * 0.5 + 0.5,
                        yaw: path.yaw + turn,
                        pitch: path.pitch / 3.,
                        y_scale: 1.,
                        ..path
                    };
                    self.tunnel(mask, seed, branch, i);
                }
                return;
            }
            if random.next_bounded(4) != 0 {
                if !mask.reachable(path.pos, path.distance - i, path.thickness) {
                    return;
                }
                self.carve(
                    mask,
                    path.pos,
                    radius * self.horizontal,
                    radius * path.y_scale * self.vertical,
                );
            }
        }
    }
}

impl Canyon {
    fn tunnel(&self, mask: &mut Mask, seed: i64, mut path: Path) {
        let mut random = LegacyRandomSource::new(seed);
        let mut widths = Vec::with_capacity(mask.settings.height);
        let mut factor = 1.;
        for y in 0..mask.settings.height {
            if y == 0 || random.next_bounded(self.smooth) == 0 {
                factor = 1. + random.next_float() * random.next_float();
            }
            widths.push(f64::from(factor * factor));
        }
        let mut velocity = [0.; 2];
        for i in 0..path.distance {
            let radius = path.radius(i);
            let horizontal = radius * f64::from(self.radius.sample(&mut random));
            let multiplier = 1. - (0.5 - i as f32 / path.distance as f32).abs() * 2.;
            let vertical = f64::from(self.default + self.center * multiplier)
                * (radius * path.y_scale)
                * f64::from(random.next_float() * 0.25 + 0.75);
            path.advance(&mut random, &mut velocity, 0.7, true);
            if random.next_bounded(4) != 0 {
                if !mask.reachable(path.pos, path.distance - i, path.thickness) {
                    return;
                }
                mask.ellipsoid(path.pos, horizontal, vertical, |x, y, z, index| {
                    (x * x + z * z) * widths[index - 1] + y * y / 6. < 1.
                });
            }
        }
    }
}

impl Carver {
    fn start(&self, rng: &mut impl RandomSource, [x, z]: [i32; 2]) -> [f64; 3] {
        [
            f64::from(x + rng.next_bounded(16)),
            f64::from(rng.next_int_inclusive(self.min_y, self.max_y)),
            f64::from(z + rng.next_bounded(16)),
        ]
    }

    pub fn carve(&self, mask: &mut Mask, rng: &mut impl RandomSource, origin: [i32; 2]) {
        match &self.kind {
            Kind::Cave(cave) => {
                let mut count = cave.count;
                for _ in 0..3 {
                    count = rng.next_bounded(count) + 1;
                }
                for _ in 0..count - 1 {
                    let pos = self.start(rng, origin);
                    let horizontal = f64::from(cave.horizontal.sample(rng));
                    let vertical = f64::from(cave.vertical.sample(rng));
                    let y_scale = f64::from(cave.initial.sample(rng));
                    let cave_path = CavePath {
                        horizontal,
                        vertical,
                        floor: f64::from(cave.floor.sample(rng)),
                    };
                    let mut tunnels = 1;
                    if rng.next_bounded(4) == 0 {
                        let scale = f64::from(cave.room.sample(rng));
                        let radius = 1.5 + f64::from(1. + rng.next_float() * 6.);
                        cave_path.carve(
                            mask,
                            [pos[0] + 1., pos[1], pos[2]],
                            radius,
                            radius * scale,
                        );
                        tunnels += rng.next_bounded(4);
                    }
                    for _ in 0..tunnels {
                        let yaw = rng.next_float() * TAU;
                        let pitch = (rng.next_float() - 0.5) / 4.;
                        let mut thickness = cave.thickness.sample(rng);
                        if cave.bias && rng.next_bounded(10) == 0 {
                            thickness *= rng.next_float() * rng.next_float() * 3. + 1.;
                        }
                        let distance = 112 - rng.next_bounded(28);
                        let path = Path {
                            pos,
                            yaw,
                            pitch,
                            thickness,
                            distance,
                            y_scale,
                        };
                        cave_path.tunnel(mask, rng.next_long(), path, 0);
                    }
                }
            }
            Kind::Canyon(canyon) => {
                let pos = self.start(rng, origin);
                let yaw = rng.next_float() * TAU;
                let pitch = canyon.rotation.sample(rng);
                let y_scale = f64::from(canyon.y_scale.sample(rng));
                let thickness = canyon.thickness.sample(rng);
                let distance = (112. * canyon.distance.sample(rng)) as i32;
                let path = Path {
                    pos,
                    yaw,
                    pitch,
                    thickness,
                    distance,
                    y_scale,
                };
                canyon.tunnel(mask, rng.next_long(), path);
            }
        }
    }
}

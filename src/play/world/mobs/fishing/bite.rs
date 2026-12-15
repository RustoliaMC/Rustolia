//! FishingHook.catchingFish. Only water ticks advance the three timers.
use super::*;
use crate::physics::sin_cos_degrees;
use crate::play::world::point_light::direct_sky;

impl Hook {
    pub(super) fn catch_tick(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        [x, y, z]: Pos,
    ) {
        let mut speed = 1;
        if self.random.next_float() < 0.25 && sim.raining_at(terrain, [x, y + 1, z]) {
            speed += 1;
        }
        if self.random.next_float() < 0.5 {
            let sky = sim.dimension != crate::level::BuiltinDimension::Nether
                && terrain.get(&self.bobber.pose.chunk()).is_some_and(|chunk| {
                    chunk.sky_light(x, y + 1, z).map_or_else(
                        || y + 1 >= direct_sky(chunk, &sim.registry, x, y + 1, z).sky,
                        |sky| sky == 15,
                    )
                });
            if !sky {
                speed -= 1;
            }
        }

        let [px, py, pz] = self.bobber.pose.pos;
        let surface = f64::from(y) + 1.;
        let water = |px: f64, pz: f64| {
            let (x, z) = (px.floor() as i32, pz.floor() as i32);
            terrain
                .get(&ChunkPos::new(x >> 4, z >> 4))
                .and_then(|chunk| chunk.block(x, y, z))
                .is_some_and(|s| *s.name() == "minecraft:water")
        };
        let emit = |name: &str, center: Point, count: usize, motion: [f32; 6]| {
            if let Some(id) = sim.registry.id("minecraft:particle_type", name) {
                farming::particle(&sim.players, id, center, motion, count);
            }
        };
        if self.nibble > 0 {
            self.nibble -= 1;
            if self.nibble == 0 {
                self.wait = 0;
                self.approach = 0;
                self.bobber.biting = false;
                let _ = self.event(sim, chunks, None, FishingAction::FailedAttempt);
            }
        } else if self.approach > 0 {
            self.approach -= speed;
            if self.approach > 0 {
                self.angle += self.random.triangle(0., 9.188) as f32;
                let (sin, cos) = sin_cos_degrees(self.angle);
                let fish_x = px + f64::from(sin * self.approach as f32 * 0.1);
                let fish_z = pz + f64::from(cos * self.approach as f32 * 0.1);
                if water(fish_x, fish_z) {
                    if self.random.next_float() < 0.15 {
                        emit(
                            "minecraft:bubble",
                            [fish_x, surface - 0.1, fish_z],
                            1,
                            [sin, 0.1, cos, 0., 0., 0.],
                        );
                    }
                    for d in [0.04, -0.04] {
                        emit(
                            "minecraft:fishing",
                            [fish_x, surface, fish_z],
                            0,
                            [d * cos, 0.01, -d * sin, 1., 1., 1.],
                        );
                    }
                }
            } else if self.event(sim, chunks, None, FishingAction::Bite).is_some() {
                let pitch = 1. + (self.random.next_float() - self.random.next_float()) * 0.4;
                sim.play_sound(
                    "minecraft:entity.fishing_bobber.splash",
                    6,
                    self.bobber.pose.pos,
                    0.25,
                    pitch,
                );
                for name in ["minecraft:bubble", "minecraft:fishing"] {
                    emit(name, [px, py + 0.5, pz], 6, [0.25, 0., 0.25, 0.2, 0.2, 0.2]);
                }
                self.nibble = 20 + self.random.next_bounded(21);
            }
        } else if self.wait > 0 {
            self.wait -= speed;
            let tease = 0.15
                + match self.wait {
                    ..20 => (20 - self.wait) as f32 * 0.05,
                    20..40 => (40 - self.wait) as f32 * 0.02,
                    40..60 => (60 - self.wait) as f32 * 0.01,
                    _ => 0.,
                };
            if self.random.next_float() < tease {
                let (sin, cos) = sin_cos_degrees(self.random.next_float() * 360.);
                let distance = 25. + self.random.next_float() * 35.;
                let fish_x = px + f64::from(sin * distance) * 0.1;
                let fish_z = pz + f64::from(cos * distance) * 0.1;
                if water(fish_x, fish_z) {
                    emit(
                        "minecraft:splash",
                        [fish_x, surface, fish_z],
                        2 + self.random.next_bounded(2) as usize,
                        [0.1, 0., 0.1, 0., 0., 0.],
                    );
                }
            }
            if self.wait <= 0 {
                self.angle = self.random.next_float() * 360.;
                self.approach = 20 + self.random.next_bounded(61);
                if self
                    .event(sim, chunks, None, FishingAction::Lured)
                    .is_none()
                {
                    self.approach = 0;
                }
            }
        } else {
            let wait = 100 + self.random.next_bounded(501);
            self.wait = if self.lure >= 600 {
                1
            } else {
                wait - self.lure
            };
        }
    }
}

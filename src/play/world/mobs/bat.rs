//! Bat.checkBatSpawnRules and the server bat's ceiling and flight AI.
use super::*;
use crate::mobs::Target;
use crate::random::RandomSource;

pub(super) fn can_spawn(
    sim: &Simulation,
    terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
    light: &mut point_light::Light,
    pos @ [x, y, z]: [i32; 3],
    random: &mut impl RandomSource,
    dark: u8,
) -> io::Result<bool> {
    let Some(chunk) = terrain.get(&ChunkPos::new(x >> 4, z >> 4)) else {
        return Ok(false);
    };
    if y >= natural::surface(chunk, sim, x, z)? || random.next_boolean() {
        return Ok(false);
    }
    let (sky, block) = light.sample(terrain, &sim.registry, pos)?;
    let brightness = if sim.dimension == crate::level::BuiltinDimension::Overworld {
        block.max(sky.saturating_sub(dark))
    } else {
        block
    };
    // #bats_spawnable_on delegates to #base_stone_overworld.
    Ok(i32::from(brightness) <= random.next_bounded(4)
        && chunk.block(x, y - 1, z).is_some_and(|s| {
            matches!(
                s.name().to_string_lossy().as_str(),
                "minecraft:stone"
                    | "minecraft:granite"
                    | "minecraft:diorite"
                    | "minecraft:andesite"
                    | "minecraft:tuff"
                    | "minecraft:deepslate"
            )
        }))
}

impl Simulation {
    fn toggle_bat(&self, chunks: &Chunks, mob: &mut Mob, awake: bool) -> bool {
        if let Some(callback) = &self.bat_events {
            let key = mob.pose.chunk();
            let Some(owner) = self.owner.upgrade().filter(|w| w.owns(key)) else {
                return false;
            };
            let Some(chunk) = chunks.get(&key).map(|c| c.chunk.read().unwrap().clone()) else {
                return false;
            };
            if !callback(crate::play::BatEvent {
                entity: mob.id,
                mob: crate::play::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                awake,
                chunk,
                owner,
            }) {
                return false;
            }
        }
        mob.bat_flags = (mob.bat_flags & !1) | i8::from(!awake);
        true
    }

    // Damage can be queued from outside the owner step. Handle the wake-up
    // outside publication locks and without the proximity liftoff sound.
    pub(super) fn disturb_bat(&self, chunks: &Chunks, mob: &mut Mob) {
        if std::mem::take(&mut mob.brain.bat_disturbed) && mob.bat_flags & 1 != 0 {
            self.toggle_bat(chunks, mob, true);
        }
    }

    pub(super) fn bat_ai(
        &self,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        mob: &mut Mob,
    ) -> [f32; 2] {
        let pos = mob.pose.pos;
        let at @ [x, y, z] = pos.map(|v| v.floor() as i32);
        let Some(loaded) = chunks.get(&mob.pose.chunk()) else {
            return [0.; 2];
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let ceiling = chunk
            .block(x, y + 1, z)
            .and_then(|s| self.registry.chunk_metadata(s))
            .is_some_and(|s| s.redstone_conductor);
        let mut rng = mob.brain.rng();
        if mob.bat_flags & 1 != 0 {
            if ceiling && rng.next_bounded(200) == 0 {
                mob.brain.head_yaw = rng.next_bounded(360) as f32;
            }
            let disturb = !ceiling
                || players.iter().any(|p| {
                    let distance: f64 = p
                        .pos
                        .into_iter()
                        .zip(pos)
                        .map(|(a, b)| (a - b).powi(2))
                        .sum();
                    distance <= 16.
                        && crate::targeting::clear_path(
                            &self.registry,
                            mob.eyes(),
                            [p.pos[0], p.eye, p.pos[2]],
                            |[x, y, z]| block(x, y, z),
                        ) == Some(true)
                });
            if disturb && self.toggle_bat(chunks, mob, true) && !mob.silent {
                loaded.effects.level_event_data(at, 1025, 0);
            }
            mob.brain.random = rng.state().seed;
            return [0.; 2];
        }

        let target = mob.brain.bat_target.filter(|&[x, y, z]| {
            y > self.dimension.build_range().start
                && chunks.get(&ChunkPos::new(x >> 4, z >> 4)).is_some_and(|c| {
                    c.chunk
                        .read()
                        .unwrap()
                        .block(x, y, z)
                        .is_some_and(|s| self.registry.is_air(s))
                })
        });
        let to = target
            .filter(|cell| {
                rng.next_bounded(30) != 0
                    && (0..3)
                        .map(|i| (f64::from(cell[i]) + 0.5 - pos[i]).powi(2))
                        .sum::<f64>()
                        >= 4.
            })
            .unwrap_or_else(|| {
                [
                    x + rng.next_bounded(7) - rng.next_bounded(7),
                    y + rng.next_bounded(6) - 2,
                    z + rng.next_bounded(7) - rng.next_bounded(7),
                ]
            });
        mob.brain.bat_target = Some(to);
        for axis in 0..3 {
            let (offset, speed) = if axis == 1 {
                (0.1, f64::from(0.7f32))
            } else {
                (0.5, 0.5)
            };
            let delta = f64::from(to[axis]) + offset - pos[axis];
            let desired = if delta == 0. {
                0.
            } else {
                delta.signum() * speed
            };
            let v = &mut mob.pose.motion[axis];
            *v += (desired - *v) * f64::from(0.1f32);
        }
        let yaw = crate::mobs::aim_degrees(mob.pose.motion[2], mob.pose.motion[0]) - 90.;
        mob.pose.rotation[0] += (yaw - mob.pose.rotation[0] + 180.).rem_euclid(360.) - 180.;
        mob.brain.head_yaw = mob.pose.rotation[0];
        if rng.next_bounded(100) == 0 && ceiling {
            self.toggle_bat(chunks, mob, false);
        }
        mob.brain.random = rng.state().seed;
        [0., 0.5]
    }
}

pub(super) fn after_travel(mob: &mut Mob) {
    if mob.bat_flags & 1 != 0 {
        mob.pose.motion = [0.; 3];
        mob.pose.pos[1] = mob.pose.pos[1].floor() + 1. - mob.dimensions()[1];
    } else {
        mob.pose.motion[1] *= 0.6;
    }
}

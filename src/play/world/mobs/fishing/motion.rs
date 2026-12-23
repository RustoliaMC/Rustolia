//! FishingHook.tick. Water entry consumes an entire tick before bobbing.
use super::*;
use crate::physics::{collide, sin_cos_degrees, sin_cos_radians};
use crate::random::LegacyRandomSource;
use crate::registry::CollisionBox;
use crate::thrown::{rotation, turn};

pub(super) fn cast(pose: Pose, eye: f64, random: &mut impl RandomSource) -> EntityPose {
    let [yaw, pitch] = pose.rotation;
    let (sy, cy) = sin_cos_radians(-yaw * (std::f32::consts::PI / 180.) - std::f32::consts::PI);
    let (sx, cx) = sin_cos_degrees(-pitch);
    let [x, y, z] = pose.pos;
    let dir = [-sy, (sx / cx).clamp(-5., 5.), -cy].map(f64::from);
    let scale = 0.6 / dir.into_iter().map(|n| n * n).sum::<f64>().sqrt();
    let motion = dir.map(|v| v * (scale + random.triangle(0.5, 0.0103365)));
    EntityPose {
        pos: [x + dir[0] * 0.3, y + eye, z + dir[2] * 0.3],
        rotation: rotation(motion),
        motion,
        grounded: false,
    }
}

impl Hook {
    pub(super) fn step(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<bool> {
        self.bobber.ticks = self.bobber.ticks.saturating_add(1);
        if self.bobber.pose.grounded {
            self.life += 1;
            if self.life >= 1200 {
                return Ok(false);
            }
        } else {
            self.life = 0;
        }
        if self.bobber.hooked != 0 {
            return Ok(self.follow(sim, chunks, live, ground));
        }
        let Some(fluids) = sim.fluids.as_ref() else {
            return Ok(false);
        };
        let key = self.bobber.pose.chunk();
        let terrain = grid(key)
            .filter(|at| (at.x - key.x).abs() <= 1 && (at.z - key.z).abs() <= 1)
            .filter_map(|at| {
                chunks
                    .get(&at)
                    .filter(|c| live.owns(at) && sim.gameplay_editable(c))
                    .map(|loaded| (at, loaded.chunk.read().unwrap().clone()))
            })
            .collect::<HashMap<_, _>>();
        let block = |[x, y, z]: Pos| {
            let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
            if !sim.dimension.build_range().contains(&y) {
                return Some(0);
            }
            sim.registry.block_id(chunk.block(x, y, z)?)
        };
        let pos = self.bobber.pose.pos;
        let [x, y, z] = pos.map(|n| n.floor() as i32);
        let water = |p| {
            block(p)
                .and_then(|id| fluids.state(id))
                .filter(|f| f.kind.water())
        };
        let height = water([x, y, z]).map_or(0., |fluid| {
            if water([x, y + 1, z]).is_some() {
                1.
            } else {
                f64::from(fluid.own_height())
            }
        });
        let wet = height > 0.;
        let [vx, vy, vz] = self.bobber.pose.motion;
        if !self.bobbing {
            if wet {
                self.bobber.pose.motion = [vx * 0.3, vy * 0.2, vz * 0.3];
                self.bobbing = true;
                return Ok(true);
            }
            let end = std::array::from_fn(|i| pos[i] + self.bobber.pose.motion[i]);
            let Some(hit) = crate::targeting::clip_path(&sim.registry, pos, end, block) else {
                return Ok(false);
            };
            let to = hit.as_ref().map_or(end, |b| b.location);
            if !self.intercept(sim, chunks, live, ground, to)
                && let Some(hit) = hit
            {
                self.bobber.pose.motion = std::array::from_fn(|i| hit.location[i] - pos[i]);
            }
        } else {
            let mut force = pos[1] + vy - f64::from(y) - height;
            if force.abs() < 0.01 && force != 0. {
                force += force.signum() * 0.1;
            }
            self.bobber.pose.motion = [
                vx * 0.9,
                vy - force * f64::from(self.random.next_float()) * 0.2,
                vz * 0.9,
            ];
            if self.nibble <= 0 && self.fishing.approach <= 0 {
                self.open_water = true;
            } else if self.open_water {
                self.open_water =
                    self.dry < 10 && open_water(&sim.registry, fluids, [x, y, z], block);
            }
            if wet {
                self.dry = (self.dry - 1).max(0);
                let seed = i64::from_be_bytes(self.bobber.uuid[8..].try_into().unwrap())
                    ^ sim.clock.game_time();
                let mut synced = LegacyRandomSource::new(seed);
                if self.bobber.biting {
                    self.bobber.pose.motion[1] -=
                        0.1 * f64::from(synced.next_float()) * f64::from(synced.next_float());
                }
                self.catch_tick(sim, chunks, ground, &terrain, [x, y, z]);
                if self.nibble > 0 && !self.bobber.biting {
                    self.bobber.biting = true;
                    self.bobber.pose.motion[1] =
                        f64::from(-0.4 * (0.6 + synced.next_float() * 0.4));
                }
            } else {
                self.dry = (self.dry + 1).min(10);
            }
        }
        let pose = &mut self.bobber.pose;
        if !wet && !pose.grounded && self.bobber.hooked == 0 {
            pose.motion[1] -= f64::from(0.03f32);
        }
        let [px, py, pz] = pos;
        let bounds = CollisionBox {
            min: [px - 0.125, py, pz - 0.125],
            max: [px + 0.125, py + 0.25, pz + 0.125],
        };
        let mut shapes = crate::drops::motion::Blocks {
            registry: &sim.registry,
            block: |x, y, z| block([x, y, z]),
        };
        let obstacles = shapes.obstacles(bounds.swept(pose.motion))?;
        let moved = collide(bounds, pose.motion, &obstacles);
        pose.pos = std::array::from_fn(|i| pos[i] + moved[i]);
        if pose.motion[1] != 0. {
            pose.grounded = moved[1] != pose.motion[1] && pose.motion[1] < 0.;
        }
        let side = moved[0] != pose.motion[0] || moved[2] != pose.motion[2];
        for (velocity, distance) in pose.motion.iter_mut().zip(moved) {
            if *velocity != distance {
                *velocity = 0.;
            }
        }
        let desired = rotation(pose.motion);
        pose.rotation = std::array::from_fn(|i| turn(pose.rotation[i], desired[i]));
        pose.motion = if !self.bobbing && (pose.grounded || side) {
            [0.; 3]
        } else {
            pose.motion.map(|value| value * 0.92)
        };
        let Some(loaded) = chunks
            .get(&pose.chunk())
            .filter(|c| live.owns(pose.chunk()) && sim.gameplay_editable(c))
        else {
            return Ok(false);
        };
        self.cell = Arc::downgrade(&loaded.chunk);
        Ok(true)
    }
}

// Each of the four horizontal layers must be uniform. At least the bottom
// one must be source water and no water can follow the first air layer.
fn open_water(
    registry: &RegistrySnapshot,
    fluids: &Fluids,
    [x, y, z]: Pos,
    block: impl Fn(Pos) -> Option<u32>,
) -> bool {
    let mut above = false;
    for dy in -1..=2 {
        let mut layer = None;
        for dx in -2..=2 {
            for dz in -2..=2 {
                let Some(id) = block([x + dx, y + dy, z + dz]) else {
                    return false;
                };
                let Some(meta) = registry.block_metadata(id) else {
                    return false;
                };
                let air = meta.is_air
                    || registry
                        .block_state(id)
                        .is_some_and(|b| b.name == "minecraft:lily_pad");
                if !air
                    && (!meta.collision.is_empty()
                        || !fluids
                            .state(id)
                            .is_some_and(|f| f.kind == crate::fluids::FluidKind::Water))
                {
                    return false;
                }
                if layer.replace(air).is_some_and(|value| value != air) {
                    return false;
                }
            }
        }
        if layer == Some(true) {
            if dy == -1 {
                return false;
            }
            above = true;
        } else if above {
            return false;
        }
    }
    true
}

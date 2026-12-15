//! ZombieAttackTurtleEggGoal and RemoveBlockGoal. Searches share a transient
//! section cache and use only the terrain held for this owner tick.
use super::*;
use crate::play::{HitMob, PlateEntity};
use crate::protocol::{Packet, put_varint};
use crate::random::RandomSource;
use farming::turtle::{self, EGGS};

type Pos = [i32; 3];
type Point = [f64; 3];
type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

#[derive(Default)]
pub(super) struct Targets {
    eggs: HashMap<(ChunkPos, i32), Vec<Pos>>,
    destroy: Vec<(i32, Pos)>,
}

fn exposed(sim: &Simulation, terrain: &Terrain, [x, y, z]: Pos) -> bool {
    let Some(chunk) = terrain.get(&ChunkPos::new(x >> 4, z >> 4)) else {
        return false;
    };
    chunk.block(x, y, z).is_some_and(|s| *s.name() == EGGS)
        && (1..=2).all(|dy| {
            chunk
                .block(x, y + dy, z)
                .is_some_and(|s| sim.registry.is_air(s))
        })
}

fn eggs(chunk: &ChunkData, key: ChunkPos, sy: i32) -> Vec<Pos> {
    let Some(section) = chunk.sections().iter().find(|s| i32::from(s.y()) == sy) else {
        return Vec::new();
    };
    let Some(palette) = section
        .block_palette()
        .filter(|p| p.iter().any(|s| *s.name() == EGGS))
    else {
        return Vec::new();
    };
    (0..4096)
        .filter_map(|i| {
            (*palette[section.block_index(i)?].name() == EGGS).then_some([
                (key.x << 4) + (i & 15) as i32,
                (sy << 4) + (i >> 8) as i32,
                (key.z << 4) + ((i >> 4) & 15) as i32,
            ])
        })
        .collect()
}

impl Targets {
    fn find(&mut self, sim: &Simulation, terrain: &Terrain, [x, y, z]: Pos) -> Option<Pos> {
        // MoveToBlockGoal enumerates 0,+1,-1,... offsets on square rings.
        let order = |v: i32| (v.abs(), v < 0);
        let mut best = None;
        for cx in (x - 23) >> 4..=(x + 23) >> 4 {
            for cz in (z - 23) >> 4..=(z + 23) >> 4 {
                let key = ChunkPos::new(cx, cz);
                let Some(chunk) = terrain.get(&key) else {
                    continue;
                };
                for sy in (y - 4) >> 4..=(y + 2) >> 4 {
                    let targets = self
                        .eggs
                        .entry((key, sy))
                        .or_insert_with(|| eggs(chunk, key, sy));
                    for &pos @ [ex, ey, ez] in targets.iter() {
                        let (dx, dy, dz) = (ex - x, ey - y + 1, ez - z);
                        let r = dx.abs().max(dz.abs());
                        if r >= 24 || dy.abs() > 3 || !exposed(sim, terrain, pos) {
                            continue;
                        }
                        let rank = (order(dy), r, order(dx), order(dz));
                        if best.is_none_or(|(old, _)| rank < old) {
                            best = Some((rank, pos));
                        }
                    }
                }
            }
        }
        best.map(|(_, pos)| pos)
    }

    pub(super) fn tick(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        mob: &mut Mob,
    ) -> io::Result<Option<(Point, Point)>> {
        let feet = mob.pose.pos;
        let at @ [x, y, z] = feet.map(|v| v.floor() as i32);
        let busy = mob.brain.prey.is_some() || mob.brain.pursuing || mob.brain.mob_mount.is_some();
        let mut random = mob.brain.rng();
        let goal = mob.brain.egg_goal.get_or_insert_with(Default::default);
        if let Some(target) = goal.target
            && (busy
                || goal.tries > 1200
                || goal.tries < -goal.max_stay
                || !exposed(sim, terrain, target)
                || !sim.clock.rules().mob_griefing)
        {
            goal.target = None;
            mob.fall_distance = 1.;
            if !busy {
                mob.brain.path.clear();
                mob.brain.target = None;
            }
        }
        if busy {
            return Ok(None);
        }
        if goal.target.is_none() {
            if goal.search_delay > 0 {
                goal.search_delay -= 1;
                return Ok(None);
            }
            if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0
                || !sim.clock.rules().mob_griefing
            {
                return Ok(None);
            }
            let Some(target) = self.find(sim, terrain, at) else {
                goal.search_delay = 200 + random.next_bounded(200);
                mob.brain.random = random.state().seed;
                return Ok(None);
            };
            goal.target = Some(target);
            goal.tries = 0;
            goal.reached = 0;
            let limit = random.next_bounded(1200) + 1200;
            goal.max_stay = random.next_bounded(limit) + 1200;
            goal.search_delay = 20;
        }
        let target = goal.target.unwrap();
        let mut center = target.map(|v| f64::from(v) + 0.5);
        center[1] += 1.;
        let distance: f64 = center
            .into_iter()
            .zip(feet)
            .map(|(a, b)| (a - b).powi(2))
            .sum();
        if distance >= 1.14 * 1.14 {
            goal.tries += 1;
        } else {
            goal.tries -= 1;
            let candidates = [
                at,
                [x, y - 1, z],
                [x - 1, y, z],
                [x + 1, y, z],
                [x, y, z - 1],
                [x, y, z + 1],
                [x, y - 2, z],
            ];
            if let Some(pos) = candidates.into_iter().find(|&[x, y, z]| {
                terrain
                    .get(&ChunkPos::new(x >> 4, z >> 4))
                    .and_then(|chunk| chunk.block(x, y, z))
                    .is_some_and(|s| *s.name() == EGGS)
            }) {
                if goal.reached > 0 {
                    chips(sim, pos, &mut random)?;
                }
                mob.pose.motion[1] = if goal.reached % 2 == 0 { -0.3 } else { 0.3 };
                if goal.reached % 6 == 0 {
                    sim.play_sound(
                        "minecraft:entity.zombie.destroy_egg",
                        5,
                        target.map(|v| f64::from(v) + 0.5),
                        0.5,
                        0.9 + random.next_float() * 0.2,
                    );
                }
                if goal.reached > 60 {
                    self.destroy.push((mob.id, pos));
                }
                goal.reached += 1;
            }
        }
        mob.brain.random = random.state().seed;
        Ok(Some((center, center)))
    }

    pub(super) fn finish(
        self,
        sim: &Simulation,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        for (id, pos) in self.destroy {
            let Some(mob) = next
                .values_mut()
                .flatten()
                .find(|m| m.id == id && m.health > 0.)
            else {
                continue;
            };
            let actor = PlateEntity::Mob(
                id,
                HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
            );
            if turtle::touch(
                sim,
                chunks,
                ground,
                flow,
                pos,
                actor,
                turtle::Contact::Destroy,
            )? && let Some(kind) = sim.registry.id("minecraft:particle_type", "minecraft:poof")
            {
                let [x, y, z] = pos.map(f64::from);
                let mut rng = mob.brain.rng();
                for _ in 0..20 {
                    let [dx, dy, dz] = std::array::from_fn(|_| (rng.next_gaussian() * 0.02) as f32);
                    farming::particle(
                        &sim.players,
                        kind,
                        [x + 0.5, y, z + 0.5],
                        [dx, dy, dz, 0.15, 0.15, 0.15],
                        1,
                    );
                }
                mob.brain.random = rng.state().seed;
            }
        }
        Ok(())
    }
}

fn chips(sim: &Simulation, pos: Pos, random: &mut impl RandomSource) -> io::Result<()> {
    let Some(id) = sim.registry.id("minecraft:particle_type", "minecraft:item") else {
        return Ok(());
    };
    let [x, y, z] = pos.map(f64::from);
    let origin = [x + 0.5, y + 0.7, z + 0.5];
    let mut payload = Vec::new();
    put_varint(&mut payload, id as usize);
    let egg = crate::player_data::Item::new("minecraft:egg", 1)?;
    crate::menu::write_stack(&mut payload, &sim.registry, Some(&egg))?;
    payload.extend([0, 0]);
    for coordinate in origin {
        payload.extend(coordinate.to_be_bytes());
    }
    for _ in 0..3 {
        payload.extend(((random.next_float() - 0.5) * 0.08).to_be_bytes());
    }
    for _ in 0..3 {
        payload.extend(0.15f32.to_be_bytes());
    }
    payload.extend([3, 0]);
    sim.players.broadcast(
        origin,
        32.,
        Packet {
            id: PlayerEntities::LEVEL_PARTICLES,
            payload,
        },
    );
    Ok(())
}

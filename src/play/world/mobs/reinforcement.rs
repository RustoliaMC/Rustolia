//! Zombie.hurtServer uses the caller's RNG for the chance and offsets,
//! the level RNG for placement, and the new mob's own attributes. Resolve
//! every attempt on existing owned chunk snapshots, never a loading lookup.
use super::*;
use crate::attributes::{Key, Modifier, Native};
use crate::mobs::{SpawnOrigin, TargetReason};
use crate::random::RandomSource;

const CALLER: &str = "minecraft:reinforcement_caller_charge";
const CALLEE: &str = "minecraft:reinforcement_callee_charge";
const LEADER: &str = "minecraft:leader_zombie_bonus";

impl Mob {
    fn spawn_modifier(&mut self, key: Key, id: &str, amount: f64, op: u8) {
        let Some(native) = self.native_attribute(key) else {
            return;
        };
        self.attributes.remove(key, id);
        self.attributes.add(
            key,
            native.base,
            Modifier {
                id: id.into(),
                amount,
                op,
            },
        );
    }

    /// Zombie.handleAttributes, after the equipment and baby rolls. Do not
    /// reapply random bonuses to an entity restored from its checkpoint.
    pub(super) fn zombie_attributes(&mut self, effective: f32) {
        let special = ((effective - 2.) / 2.).clamp(0., 1.);
        let mut random = self.brain.rng();
        let base = if self.kind == Kind::ZombifiedPiglin {
            0.
        } else {
            random.next_double() * f64::from(0.1f32)
        };
        self.attributes.set(Key::Reinforcement, base);
        self.spawn_modifier(
            Key::Resistance,
            "minecraft:random_spawn_bonus",
            random.next_double() * f64::from(0.05f32),
            0,
        );
        let range = random.next_double() * 1.5 * f64::from(special);
        if range > 1. {
            self.spawn_modifier(Key::Follow, "minecraft:zombie_random_spawn_bonus", range, 2);
        }
        if random.next_float() < special * 0.05 {
            self.spawn_modifier(
                Key::Reinforcement,
                LEADER,
                random.next_double() * 0.25 + 0.5,
                0,
            );
            self.spawn_modifier(Key::MaxHealth, LEADER, random.next_double() * 3. + 1., 2);
            self.health = self.max_health();
        }
        self.brain.random = random.state().seed;
    }
}

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

fn placement(
    sim: &Simulation,
    kind: Kind,
    point @ [x, y, z]: [i32; 3],
    chunk: &ChunkData,
    terrain: &Terrain,
    light: &mut point_light::Light,
) -> io::Result<bool> {
    let registry = &*sim.registry;
    if kind == Kind::Drowned {
        let meta = |h| {
            chunk
                .block(x, h, z)
                .and_then(|s| registry.chunk_metadata(s))
        };
        for h in [y, y - 1] {
            let Some(state) = meta(h) else {
                return Ok(false);
            };
            if !registry
                .fluid_properties(state)?
                .is_some_and(|(name, _)| name == "water")
            {
                return Ok(false);
            }
        }
        if meta(y + 1).is_none_or(|v| v.redstone_conductor) {
            return Ok(false);
        }
    } else if !population::valid_ground(
        chunk,
        registry,
        kind.id().trim_start_matches("minecraft:"),
        point,
    )? {
        return Ok(false);
    }
    if kind == Kind::ZombifiedPiglin {
        return Ok(chunk
            .block(x, y - 1, z)
            .is_some_and(|b| *b.name() != "minecraft:nether_wart_block"));
    }
    farming::precipitation::with_level_random(|level| {
        let sky = sim.monster_light(terrain, light, point, level, || {
            let (day, weather) = sim.clock.climate();
            if weather.is_thundering() {
                10
            } else {
                crate::mobs::sky_darkening(day, weather.rain, weather.thunder)
            }
        })?;
        // Drowned.checkDrownedSpawnRules skips the biome frequency roll
        // for valid reinforcements. Husk still requires open sky.
        if kind == Kind::Drowned && sky.is_none() {
            let river = natural::habitat::biome(sim, terrain, point)
                .is_some_and(|s| *s == "minecraft:river" || *s == "minecraft:frozen_river");
            level.next_bounded(if river { 15 } else { 40 });
        }
        Ok(sky.is_some_and(|value| kind != Kind::Husk || value == 15))
    })
}

impl Simulation {
    pub(super) fn reinforce(
        &self,
        chunks: &Chunks,
        caller: &mut Mob,
        spawned: &mut Vec<Mob>,
    ) -> io::Result<()> {
        let targets = std::mem::take(&mut caller.brain.reinforcement_targets);
        if self.difficulty() != Difficulty::Hard || !caller.kind.zombie() {
            return Ok(());
        }
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let center = caller.pose.chunk();
        if !live.owns(center) {
            return Ok(());
        }
        let rules = self.clock.rules();
        let mut rng = caller.brain.rng();
        for id in targets {
            let chance = caller
                .attributes
                .value(Key::Reinforcement, &Native::new(0.));
            if f64::from(rng.next_float()) >= chance || !rules.spawn_mobs || !rules.spawn_monsters {
                continue;
            }
            // 40 blocks plus a one-chunk light halo. Read the snapshots
            // once and release all publication locks before callbacks.
            let mut terrain = Terrain::new();
            for z in center.z - 4..=center.z + 4 {
                for x in center.x - 4..=center.x + 4 {
                    let key = ChunkPos::new(x, z);
                    if let Some(c) = chunks
                        .get(&key)
                        .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
                    {
                        terrain.insert(key, c.chunk.read().unwrap().clone());
                    }
                }
            }
            let groups = {
                let state = self.state.lock().unwrap();
                terrain
                    .keys()
                    .filter_map(|key| state.by_chunk.get(key).map(|v| (*key, v.clone())))
                    .collect::<Vec<_>>()
            };
            let players = self.players.mob_targets();
            let decisions = targeting::Decisions::new(self, &live, &terrain, &players, &groups);
            let proposed = decisions.resolve(id);
            if proposed.is_none() && !players.iter().any(|p| p.id == id) {
                continue;
            }
            let base = caller.pose.pos.map(|n| n.floor() as i32);
            let range = self.dimension.build_range();
            let mut light = point_light::Light::default();
            let kind = caller.kind;
            for _ in 0..50 {
                let point =
                    base.map(|n| n + (7 + rng.next_bounded(34)) * (rng.next_bounded(3) - 1));
                let [x, y, z] = point;
                let key = ChunkPos::new(x >> 4, z >> 4);
                let Some(chunk) = terrain.get(&key) else {
                    continue;
                };
                if !live.owns(key)
                    || !live
                        .chunk_state(key)
                        .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                    || !range.contains(&(y - 1))
                    || !range.contains(&(y + 1))
                    || !placement(self, kind, point, chunk, &terrain, &mut light)?
                {
                    continue;
                }
                let pos = point.map(f64::from);
                if players.iter().any(|p| {
                    p.pos
                        .into_iter()
                        .zip(pos)
                        .map(|(a, b)| (a - b) * (a - b))
                        .sum::<f64>()
                        < 49.
                }) {
                    continue;
                }
                let Some(dry) = spawner::checks::shape(self, &terrain, kind, pos)? else {
                    continue;
                };
                if !dry && kind != Kind::Drowned {
                    continue;
                }
                let bounds = kind.body(pos);
                if groups
                    .iter()
                    .flat_map(|(_, group)| group.iter())
                    .chain(spawned.iter())
                    .any(|mob| mob.health > 0. && bounds.intersects_entity(&mob.body(mob.pose.pos)))
                {
                    continue;
                }
                let mut mob = self.spawn(kind, pos, false)?;
                mob.spawn_origin = Some(SpawnOrigin::Reinforcements);
                if let Some(target) = proposed {
                    mob.brain.prey = decisions
                        .decide(&mob, None, Some(target), TargetReason::Reinforcement)
                        .flatten()
                        .map(|p| p.id);
                }
                if kind == Kind::ZombieVillager
                    && let Some(biome) = natural::habitat::biome(self, &terrain, point)
                {
                    mob.villager.biome = crate::mobs::Villager::for_biome(&biome.to_string_lossy());
                }
                farming::precipitation::with_level_random(|level| {
                    self.equip(&mut mob, level, None);
                    Ok(())
                })?;
                let accepted = self.approve_creature(
                    &mob,
                    events::CreatureSpawnReason::Reinforcements,
                    || chunk.clone(),
                );
                // Zombie.hurtServer charges the caller even when
                // addFreshEntityWithPassengers was vetoed.
                let prior = caller
                    .attributes
                    .amount(Key::Reinforcement, &Native::new(0.), CALLER)
                    .unwrap_or(0.);
                caller.spawn_modifier(Key::Reinforcement, CALLER, prior - 0.05, 0);
                if accepted {
                    mob.spawn_modifier(Key::Reinforcement, CALLEE, -f64::from(0.05f32), 0);
                    spawned.push(mob);
                }
                break;
            }
        }
        caller.brain.random = rng.state().seed;
        Ok(())
    }
}

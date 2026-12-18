//! Raid.RaiderType in enum order. Index zero is unused. A bonus wave
//! reuses the last regular column for the difficulty, but has its own rolls.
use super::*;
use std::f32::consts::{PI, TAU};

const WAVES: [(Kind, [i32; 8]); 5] = [
    (Kind::Vindicator, [0, 0, 2, 0, 1, 4, 2, 5]),
    (Kind::Evoker, [0, 0, 0, 0, 0, 1, 1, 2]),
    (Kind::Pillager, [0, 4, 3, 3, 4, 4, 4, 2]),
    (Kind::Witch, [0, 0, 0, 0, 3, 0, 0, 1]),
    (Kind::Ravager, [0, 0, 0, 1, 0, 1, 0, 2]),
];

impl Raid {
    fn bonus(&self, kind: Kind, difficulty: Difficulty, rng: &mut impl RandomSource) -> i32 {
        let easy = difficulty == Difficulty::Easy;
        let wave = self.groups + 1;
        let upper = match kind {
            Kind::Pillager | Kind::Vindicator => match difficulty {
                Difficulty::Easy => rng.next_bounded(2),
                Difficulty::Normal => 1,
                _ => 2,
            },
            Kind::Witch if !easy && wave > 2 && wave != 4 => 1,
            Kind::Ravager if !easy && self.groups == self.waves && self.omen > 1 => 1,
            _ => 0,
        };
        if upper > 0 {
            rng.next_bounded(upper + 1)
        } else {
            0
        }
    }

    pub(super) fn ticking(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        pos: Pos,
    ) -> bool {
        let key = cell(pos);
        chunks
            .get(&key)
            .is_some_and(|loaded| sim.gameplay_editable(loaded))
            && live.owns(key)
            && live
                .chunk_state(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
    }

    pub(super) fn find_spawn(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        sites: &[Pos],
        tries: i32,
    ) -> io::Result<Option<Pos>> {
        let mut rng = reward_random()?;
        let seconds = self.cooldown / 20;
        let radius = 0.22 * seconds as f32 - 0.24;
        let start = rng.next_float() * TAU;
        for i in 0..tries {
            let (sin, cos) = crate::physics::sin_cos_radians(start + PI * i as f32 / 8.);
            let mut offset = |a: f32| {
                (a * 32. * radius).floor() as i32 + rng.next_bounded(3) * radius.floor() as i32
            };
            let x = self.center[0] + offset(cos);
            let z = self.center[2] + offset(sin);
            let key = ChunkPos::new(x >> 4, z >> 4);
            if !self.ticking(sim, chunks, live, [x, 0, z]) {
                continue;
            }
            let loaded = &chunks[&key];
            let chunk = loaded.chunk.read().unwrap();
            let y = natural::surface(&chunk, sim, x, z)?;
            let pos = [x, y, z];
            if y.abs_diff(self.center[1]) > 96
                || (seconds > 7 && village::is_village(sites, pos))
                || !sim.dimension.build_range().contains(&(y - 1))
                || !sim.dimension.build_range().contains(&(y + 1))
            {
                continue;
            }
            if !((x - 10) >> 4..=(x + 10) >> 4).all(|cx| {
                ((z - 10) >> 4..=(z + 10) >> 4).all(|cz| {
                    let k = ChunkPos::new(cx, cz);
                    live.owns(k) && chunks.contains_key(&k)
                })
            }) {
                continue;
            }
            let snow = chunk
                .block(x, y - 1, z)
                .is_some_and(|s| *s.name() == "minecraft:snow")
                && chunk
                    .block(x, y, z)
                    .is_some_and(|s| *s.name() == "minecraft:air");
            if snow || population::valid_ground(&chunk, &sim.registry, "ravager", pos)? {
                return Ok(Some(pos));
            }
        }
        Ok(None)
    }

    fn create(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        kind: Kind,
        pos: Pos,
        leader: bool,
    ) -> io::Result<Option<Mob>> {
        let [x, y, z] = pos.map(f64::from);
        let mut mob = sim.spawn(kind, [x + 0.5, y + 1., z + 0.5], false)?;
        mob.pose.grounded = true;
        mob.brain.patrol_leader = leader;
        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::Raid);
        mob.brain.raid = Some(RaidMember {
            id: self.id,
            wave: self.groups + 1,
            leader,
        });
        // The four pinned raid enchantment providers are all single,
        // fixed levels. Pillagers have no provider before wave four.
        if matches!(kind, Kind::Vindicator | Kind::Pillager) {
            let odds = match self.omen {
                2 => 0.10,
                3 => 0.25,
                4 => 0.5,
                5 => 0.75,
                _ => 0.,
            };
            let mut random = mob.brain.rng();
            if random.next_float() <= odds && (kind == Kind::Vindicator || self.groups >= 3) {
                mob.brain.raid_enchant = if self.groups >= 5 { 2 } else { 1 };
            }
            mob.brain.random = random.state().seed;
        }
        if let Some(pillager) = mob.pillager.as_mut() {
            pillager.leader = leader;
            pillager.patrolling = false;
        }
        let loaded = &chunks[&cell(pos)];
        if !sim.approve_creature(&mob, events::CreatureSpawnReason::Raid, || {
            loaded.chunk.read().unwrap().clone()
        }) {
            return Ok(None);
        }
        Ok(Some(mob))
    }

    pub(super) fn spawn_wave(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        spawn: Pos,
    ) -> io::Result<()> {
        let wave = self.groups + 1;
        let column = wave.min(self.waves) as usize;
        let mut rng = reward_random()?;
        let mut mobs = Vec::new();
        let mut leader = 0;
        for (kind, base) in WAVES {
            let count = base[column] + self.bonus(kind, sim.difficulty(), &mut rng);
            for index in 0..count {
                let captain =
                    leader == 0 && matches!(kind, Kind::Vindicator | Kind::Pillager | Kind::Evoker);
                let Some(mut mob) = self.create(sim, chunks, kind, spawn, captain)? else {
                    continue;
                };
                if captain {
                    leader = mob.id;
                }
                let rider = match (kind, wave, index) {
                    (Kind::Ravager, 5, _) => Some(Kind::Pillager),
                    (Kind::Ravager, 7.., 0) => Some(Kind::Evoker),
                    (Kind::Ravager, 7.., _) => Some(Kind::Vindicator),
                    _ => None,
                };
                if let Some(kind) = rider
                    && let Some(mut passenger) = self.create(sim, chunks, kind, spawn, false)?
                {
                    mob.mount_raider(&mut passenger);
                    mobs.push(passenger);
                }
                mobs.push(mob);
            }
        }
        let ids = mobs.iter().map(|m| m.id).collect();
        self.groups = wave;
        self.total = mobs.iter().map(|m| m.health).sum();
        self.progress = if mobs.is_empty() { 0. } else { 1. };
        self.remaining = mobs.len() as i32;
        if mobs.is_empty() {
            // A wave that produced no raiders must not stall the raid: go
            // straight to the intermission before the next group.
            self.cooldown = 300;
            self.spawn = None;
        }
        {
            // Publish membership with the wave counter before invoking
            // RaidSpawnWaveEvent. Checkpoints take the exclusive guard.
            let _publication = sim.rewards.read().unwrap();
            {
                let mut state = sim.state.lock().unwrap();
                for mob in mobs {
                    state.insert(mob);
                }
            }
            let mut all = sim.raids.lock().unwrap();
            if let Some(raid) = all.raids.get_mut(&self.id) {
                for &hero in &raid.heroes {
                    if !self.heroes.contains(&hero) {
                        self.heroes.push(hero);
                    }
                }
                *raid = self.clone();
            }
        }
        self.dispatch(
            sim,
            chunks,
            self.members(sim, live),
            RaidAction::SpawnWave {
                leader,
                members: ids,
            },
        );
        Ok(())
    }
}

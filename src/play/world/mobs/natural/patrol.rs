//! PatrolSpawner uses the region's level stream and its own countdown.
//! It does not use the monster cap, sky darkness or ordinary group rolls.
use super::*;
use crate::commands::TimeQuery;
use crate::mobs::SpawnOrigin;
use crate::play::world::farming::precipitation::with_level_random;

type Pos = [i32; 3];

impl Simulation {
    pub(in crate::play::world) fn tick_patrol_spawner(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        if !self.populate
            || self.dimension != BuiltinDimension::Overworld
            || self.difficulty() == Difficulty::Peaceful
        {
            return Ok(());
        }
        let rules = self.clock.rules();
        if !rules.spawn_mobs || !rules.spawn_monsters || !rules.spawn_patrols {
            return Ok(());
        }
        let local = &mut chunks.patrol_players;
        self.players.patrol_players(live, local);
        if local.is_empty() {
            return Ok(());
        }
        let (center, spectator) =
            with_level_random(|rng| Ok(local[rng.next_bounded(local.len() as i32) as usize]))?;
        local.clear();
        if spectator {
            return Ok(());
        }
        chunks.patrol_spawn_delay -= 1;
        if chunks.patrol_spawn_delay > 0 {
            return Ok(());
        }
        chunks.patrol_spawn_delay += with_level_random(|rng| Ok(12000 + rng.next_bounded(1200)))?;
        if self.clock.query(TimeQuery::DayRepetition) < 5
            || self.clock.is_dark_outside()
            || !with_level_random(|rng| Ok(rng.next_double() < 0.2))?
            || village::population(self, chunks, center).0
        {
            return Ok(());
        }
        let [cx, cy, cz] = center;
        let mut origin = with_level_random(|rng| {
            let mut offset =
                || (24 + rng.next_bounded(24)) * if rng.next_boolean() { -1 } else { 1 };
            Ok([cx + offset(), cy, cz + offset()])
        })?;
        let [x, _, z] = origin;
        if !game::allowed(origin.map(f64::from)) {
            return Ok(());
        }
        // hasChunksAt is a read guard. A candidate outside the checked
        // square after a group step must still have a writable native owner.
        for cx in (x - 10) >> 4..=(x + 10) >> 4 {
            for cz in (z - 10) >> 4..=(z + 10) >> 4 {
                let key = ChunkPos::new(cx, cz);
                if !live.owns(key) || !chunks.contains_key(&key) {
                    return Ok(());
                }
            }
        }
        let mut terrain = Terrain::new();
        for cx in (x >> 4) - 2..=(x >> 4) + 2 {
            for cz in (z >> 4) - 2..=(z >> 4) + 2 {
                let key = ChunkPos::new(cx, cz);
                if let Some(c) = chunks.get(&key).filter(|_| live.owns(key)) {
                    terrain.insert(key, c.chunk.read().unwrap().clone());
                }
            }
        }
        if habitat::biome(self, &terrain, origin).is_none_or(|b| *b == "minecraft:mushroom_fields")
        {
            return Ok(());
        }
        let count = self.clock.effective_difficulty(self.difficulty()).ceil() as i32 + 1;
        for index in 0..count {
            let leader = index == 0;
            if !self.patrol_member(chunks, &terrain, origin, leader)? && leader {
                break;
            }
            with_level_random(|rng| {
                origin[0] += rng.next_bounded(5) - rng.next_bounded(5);
                origin[2] += rng.next_bounded(5) - rng.next_bounded(5);
                Ok(())
            })?;
        }
        Ok(())
    }

    fn patrol_member(
        &self,
        chunks: &Chunks,
        terrain: &Terrain,
        [x, _, z]: Pos,
        leader: bool,
    ) -> io::Result<bool> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(chunk) = terrain.get(&key) else {
            return Ok(false);
        };
        let loaded = &chunks[&key];
        if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
            return Ok(false);
        }
        let y = population::surface_without_leaves(chunk, &self.registry, x, z)?;
        let pos = [x, y, z];
        if !game::allowed(pos.map(f64::from))
            || !self.dimension.build_range().contains(&y)
            || !population::patrol_ground(chunk, &self.registry, pos)?
        {
            return Ok(false);
        }
        // A level 15 light source can disqualify this square up to six
        // blocks away. Never treat a missing chunk in that halo as dark.
        for cx in (x - 6) >> 4..=(x + 6) >> 4 {
            for cz in (z - 6) >> 4..=(z + 6) >> 4 {
                if !terrain.contains_key(&ChunkPos::new(cx, cz)) {
                    return Ok(false);
                }
            }
        }
        let (_, light) = point_light::above_threshold::<9>(terrain, &self.registry, pos, false)?;
        if light > 8 {
            return Ok(false);
        }
        let mut mob = self.spawn(Kind::Pillager, pos.map(f64::from), false)?;
        mob.spawn_origin = Some(SpawnOrigin::Patrol);
        let mut random = mob.brain.rng();
        let p = mob.pillager.as_deref_mut().expect("pillager state");
        p.patrolling = true;
        p.leader = leader;
        mob.brain.patrol_leader = leader;
        if leader {
            // findPatrolTarget is called before setPos on the new entity.
            p.target = Some([
                random.next_bounded(1000) - 500,
                0,
                random.next_bounded(1000) - 500,
            ]);
        }
        let _ = random.triangle(0., 0.11485000000000001);
        mob.gear.left = random.next_float() < 0.05;
        mob.brain.random = random.state().seed;
        if self.approve_creature(&mob, events::CreatureSpawnReason::Patrol, || chunk.clone()) {
            self.state.lock().unwrap().insert(mob);
        }
        // The first invalid site ends the group. A CreatureSpawnEvent veto
        // occurs after construction and does not suppress later members.
        Ok(true)
    }
}

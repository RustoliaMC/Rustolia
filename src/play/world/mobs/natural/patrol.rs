//! PatrolSpawner uses the region's level stream and a region or player countdown.
//! Patrols have their own chance roll and require daylight.
use super::*;
use crate::clocks::OVERWORLD;
use crate::commands::TimeQuery;
use crate::config::PillagerPatrols;
use crate::mobs::SpawnOrigin;
use crate::play::world::farming::precipitation::with_level_random;

type Pos = [i32; 3];

impl Simulation {
    pub(in crate::play::world) fn tick_patrol_spawner(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        let config = self.pillager_patrols;
        if !patrols_enabled(config)
            || !self.populate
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
        let player = with_level_random(|rng| {
            Ok(local.swap_remove(rng.next_bounded(local.len() as i32) as usize))
        })?;
        local.clear();
        if player.spectator {
            return Ok(());
        }
        if !patrol_countdown(config, &mut chunks.patrol_spawn_delay, &player.delay)? {
            return Ok(());
        }
        let day = patrol_day(
            config,
            || self.clock.query_clock(OVERWORLD, TimeQuery::DayRepetition).unwrap_or(0),
            || self.players.patrol_play_time(player.id).unwrap_or(0),
        );
        let center = player.center;
        if !patrol_roll(config, day, self.clock.is_dark_outside(), || {
            with_level_random(|rng| Ok(rng.next_double()))
        })?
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

fn patrols_enabled(config: PillagerPatrols) -> bool {
    !config.disable && config.spawn_chance != 0.0
}

fn patrol_day(
    config: PillagerPatrols,
    world_day: impl FnOnce() -> i64,
    play_time: impl FnOnce() -> i32,
) -> i64 {
    if config.start_per_player {
        i64::from(play_time() / 24_000)
    } else {
        world_day()
    }
}

fn patrol_roll(
    config: PillagerPatrols,
    day: i64,
    dark: bool,
    roll: impl FnOnce() -> io::Result<f64>,
) -> io::Result<bool> {
    Ok(day >= i64::from(config.start_day) && !dark && roll()? < config.spawn_chance)
}

fn patrol_countdown(config: PillagerPatrols, region: &mut i32, player: &Mutex<i32>) -> io::Result<bool> {
    let mut personal;
    let delay = if config.delay_per_player {
        personal = player.lock().unwrap();
        &mut *personal
    } else {
        region
    };
    *delay = delay.wrapping_sub(1);
    if *delay > 0 {
        return Ok(false);
    }
    let jitter = with_level_random(|rng| Ok(rng.next_bounded(1200)))?;
    *delay = delay.wrapping_add(config.delay_ticks).wrapping_add(jitter);
    Ok(true)
}

#[test]
fn paper_patrol_settings_control_attempt_timing_and_player_eligibility() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let world = root.join("world");
    std::fs::create_dir(root.join("config"))?;
    std::fs::create_dir(&world)?;
    std::fs::write(root.join("config/paper-world-defaults.yml"), "\
entities:
  behavior:
    pillager-patrols:
      disable: true
      spawn-chance: 0.75
      spawn-delay: {per-player: true, ticks: 2000}
      start: {per-player: true, day: 2}
")?;
    std::fs::write(world.join("paper-world.yml"), "\
entities:
  behavior:
    pillager-patrols:
      disable: false
      spawn-chance: 0.5
")?;
    let mut settings = crate::play::PlaySettings::default();
    settings.apply_overworld_settings(root, &world, "world")?;
    let mut patrols = settings.pillager_patrols;
    assert!(patrols_enabled(patrols));
    assert!(!patrols_enabled(PillagerPatrols { disable: true, ..patrols }));
    assert!(!patrols_enabled(PillagerPatrols { spawn_chance: 0.0, ..patrols }));
    assert!(patrols.delay_per_player);
    assert_eq!(patrols.delay_ticks, 2000);
    let mut region = 50;
    let first_player = Mutex::new(0);
    let second_player = Mutex::new(0);
    assert!(patrol_countdown(patrols, &mut region, &first_player)?);
    assert!((1999..=3198).contains(&*first_player.lock().unwrap()));
    assert!(!patrol_countdown(patrols, &mut region, &first_player)?);
    assert!(patrol_countdown(patrols, &mut region, &second_player)?);
    assert_eq!(region, 50);
    let first_remaining = *first_player.lock().unwrap();
    patrols.delay_per_player = false;
    assert!(!patrol_countdown(patrols, &mut region, &first_player)?);
    assert_eq!(region, 49);
    assert_eq!(*first_player.lock().unwrap(), first_remaining);

    let young = patrol_day(patrols, || panic!("world day"), || 47_999);
    let eligible = patrol_day(patrols, || panic!("world day"), || 48_000);
    assert!(!patrol_roll(patrols, young, false, || panic!("too early to roll"))?);
    assert!(!patrol_roll(patrols, eligible, true, || panic!("too dark to roll"))?);
    assert!(!patrol_roll(patrols, eligible, false, || Ok(0.5))?);
    assert!(patrol_roll(patrols, eligible, false, || Ok(0.49))?);
    patrols.start_per_player = false;
    assert_eq!(patrol_day(patrols, || 7, || panic!("play time")), 7);
    Ok(())
}

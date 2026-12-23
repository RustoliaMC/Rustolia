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

fn eligible_recruit(mob: &Mob) -> bool {
    mob.kind.raider()
        && mob.health > 0.
        && mob.brain.raid.is_none()
        && !mob.brain.cannot_join_raid
        && mob.brain.no_action_time <= 2400
}

impl Raid {
    fn recruit(&mut self, mob: &mut Mob) {
        mob.brain.raid = Some(RaidMember {
            id: self.id,
            wave: self.groups,
            // A patrol captain keeps its banner, but does not become the
            // raid's appointed wave captain by joining.
            leader: false,
        });
        self.total += mob.health;
    }
}

impl Simulation {
    pub(super) fn recruit_raiders(&self, chunks: &Chunks, live: &TickWorld, redstone_time: i64) {
        if redstone_time % 20 != 0 {
            return;
        }
        let _checkpoint = self.rewards.read().unwrap();
        let mut all = self.raids.lock().unwrap();
        if all.raids.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        for &key in chunks.entity_ticking_keys().iter() {
            if !chunks.ticks_entities(live, key) {
                continue;
            }
            let Some(group) = state.by_chunk.get_mut(&key) else {
                continue;
            };
            for index in 0..group.len() {
                let mob = &group[index];
                if !eligible_recruit(mob) {
                    continue;
                }
                let pos = mob.pose.pos.map(|coord| coord.floor() as i32);
                let Some(id) = all
                    .nearest(pos, Some(live))
                    .and_then(|raid| (raid.status == RaidStatus::Ongoing).then_some(raid.id))
                else {
                    continue;
                };
                all.raids
                    .get_mut(&id)
                    .unwrap()
                    .recruit(&mut Arc::make_mut(group)[index]);
            }
        }
    }
}

fn ravager_spawn_position(
    sim: &Simulation,
    chunk: &crate::chunk::ChunkData,
    pos: Pos,
) -> io::Result<bool> {
    Ok(snow_spawn_position(sim, chunk, pos)
        || (sim
            .border
            .at(sim.clock.game_time())
            .contains_block(sim.border.limit, pos)
            && population::valid_ground(chunk, &sim.registry, "ravager", pos)?))
}

fn snow_spawn_position(sim: &Simulation, chunk: &crate::chunk::ChunkData, pos: Pos) -> bool {
    let [x, y, z] = pos;
    chunk
        .block(x, y - 1, z)
        .is_some_and(|s| *s.name() == "minecraft:snow")
        && chunk.block(x, y, z).is_some_and(|s| sim.registry.is_air(s))
}

impl Raid {
    pub(super) fn cached_spawn_valid(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        pos: Pos,
    ) -> bool {
        self.ticking(sim, chunks, live, pos)
            && (sim
                .border
                .at(sim.clock.game_time())
                .contains_block(sim.border.limit, pos)
                || snow_spawn_position(sim, &chunks[&cell(pos)].chunk.read().unwrap(), pos))
    }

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
            if ravager_spawn_position(sim, &chunk, pos)? {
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

impl Mob {
    pub(in crate::play::world::mobs) fn leads_wave(&self, member: RaidMember) -> bool {
        self.health > 0.
            && self
                .brain
                .raid
                .is_some_and(|r| r.leader && r.id == member.id && r.wave == member.wave)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn banner_candidate(&self, mob: &Mob) -> bool {
        matches!(
            mob.kind,
            Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner
        ) && mob.health > 0.
            && !mob.no_ai
            && !mob.captain()
            && mob.brain.cart.is_none()
            && mob.brain.mob_mount.is_none()
            && mob.brain.casting.ticks == 0
            && self.clock.rules().mob_griefing
            && mob
                .brain
                .raid
                .and_then(|member| self.raid_destination(member))
                .is_some_and(|(_, lost)| !lost)
            && mob
                .equipped_item(5)
                .is_none_or(|i| i != crate::player_data::Item::ominous_banner())
    }

    pub(in crate::play::world::mobs) fn recover_banner(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        (id, uuid, drop): (i32, Uuid, crate::drops::GroundItem),
    ) -> io::Result<()> {
        let nearby = |mob: &Mob| {
            mob.id == id
                && mob.uuid == uuid
                && (0..3)
                    .map(|i| (mob.pose.pos[i] - drop.pos()[i]).powi(2))
                    .sum::<f64>()
                    < 1.414_f64.powi(2)
        };
        let mob = {
            let state = self.state.lock().unwrap();
            grid(drop.chunk())
                .filter(|key| chunks.contains_key(key))
                .filter_map(|key| state.by_chunk.get(&key))
                .flat_map(|g| g.iter())
                .find(|m| nearby(m))
                .cloned()
        };
        let Some(mob) = mob else { return Ok(()) };
        let Some(member) = mob.brain.raid else {
            return Ok(());
        };
        if !self.banner_candidate(&mob)
            || drop.pickup_delay() != 0
            || drop.item() != Some(&crate::player_data::Item::ominous_banner())
            || !ground.still_present(&drop)
            || !self.carrier_event(chunks, &mob, &drop, false, 0)
            || !self.banner_candidate(&mob)
        {
            return Ok(());
        }
        let mut rng = mob.brain.rng();
        let old = mob.equipped_item(5);
        let drops = if let Some(item) = &old
            && mob.replacement_drop(5, rng.next_float())
        {
            ground.prepare(
                chunks,
                ground::Source::Mob(mob.pose.pos),
                vec![item.clone()],
            )?
        } else {
            Vec::new()
        };
        // Serialize competing claimants with the wave membership and ground take.
        let _save = self.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        if state
            .by_chunk
            .values()
            .any(|group| group.iter().any(|m| m.leads_wave(member)))
        {
            return Ok(());
        }
        if let Some(group) = state.by_chunk.get_mut(&mob.pose.chunk())
            && let Some(actual) = Arc::make_mut(group).iter_mut().find(|m| nearby(m))
            && actual.health > 0.
            && !actual.no_ai
            && actual.equipped_item(5) == old
            && actual.brain.random == mob.brain.random
            && let Some(raid) = &mut actual.brain.raid
            && raid.id == member.id
            && raid.wave == member.wave
            && ground.villager_take(&drop, id, None)?
        {
            raid.leader = true;
            actual.brain.patrol_leader = true;
            actual.brain.random = rng.state().seed;
            actual.brain.path.clear();
            actual.brain.target = None;
            if let Some(slots) = actual.plugin_equipment.as_mut() {
                slots[5] = None;
            }
            if let Some(pillager) = actual.pillager.as_mut() {
                pillager.leader = true;
            }
            std::mem::drop(state);
            if !drops.is_empty() {
                ground.publish(drops);
            }
        }
        Ok(())
    }
}

#[test]
fn banner_recovery_requires_an_active_leaderless_wave_and_takes_once() -> io::Result<()> {
    use crate::player_data::Item;
    alerts::ground_test(false, |sim, live, chunks, key, ground| {
        let pos = [40.5, 64., 40.5];
        let mut raid = Raid::new([40, 64, 40], Difficulty::Normal);
        raid.id = 7;
        raid.started = true;
        raid.groups = 2;
        sim.raids.lock().unwrap().raids.insert(7, raid);
        let mut mob = sim.spawn(Kind::Pillager, pos, false)?;
        mob.brain.raid = Some(RaidMember {
            id: 7,
            wave: 2,
            leader: false,
        });
        let mut leader = sim.spawn(Kind::Vindicator, pos, false)?;
        leader.brain.raid = Some(RaidMember {
            id: 7,
            wave: 2,
            leader: true,
        });
        let mut drops = ground.prepare(
            chunks,
            ground::Source::Mob(pos),
            vec![Item::ominous_banner()],
        )?;
        drops[0].set_pickup_delay(0);
        ground.publish(drops);
        let items = ground.village_items(chunks);
        let drop = items[&key][0].clone();
        let mut takes = Vec::new();
        let air = sim.registry.default_block_state("minecraft:air");
        let stone = sim.registry.default_block_state("minecraft:stone");
        let block = |_, y, _| if y < 64 { stone } else { air };
        let groups = [(key, Arc::new(vec![leader.clone()]))];
        let goals = illagers::Goals::new(sim, live, &groups, &[], &block);
        assert!(goals.banner_step(&mut mob, &items, &mut takes).is_none());
        leader.health = 0.;
        let groups = [(key, Arc::new(vec![leader]))];
        let goals = illagers::Goals::new(sim, live, &groups, &[], &block);
        mob.pose.pos[0] += 6.;
        mob.pose.grounded = true;
        assert!(goals.banner_step(&mut mob, &items, &mut takes).is_some());
        assert!(!mob.brain.path.is_empty() && takes.is_empty());
        mob.pose.pos = pos;
        assert!(goals.banner_step(&mut mob, &items, &mut takes).is_some());
        assert_eq!(takes.len(), 1);
        sim.state.lock().unwrap().insert(mob);
        let take = takes.pop().unwrap();
        sim.recover_banner(chunks, ground, take.clone())?;
        sim.recover_banner(chunks, ground, take.clone())?;
        assert!(!ground.still_present(&drop));
        let state = sim.state.lock().unwrap();
        let promoted = state.by_chunk[&key]
            .iter()
            .find(|m| m.id == take.0)
            .unwrap();
        assert!(promoted.captain() && promoted.pillager.as_ref().unwrap().leader);
        assert_eq!(promoted.equipped_item(5), Some(Item::ominous_banner()));
        assert!(Mob::load(5, &promoted.save())?.captain());
        Ok(())
    })
}

#[test]
fn recruitment_joins_existing_raiders_on_the_redstone_boundary() -> io::Result<()> {
    alerts::ground_test(false, |sim, live, chunks, key, _| {
        let mut raid = Raid::new([40, 64, 40], Difficulty::Normal);
        raid.id = 7;
        raid.started = true;
        raid.groups = 2;
        raid.total = 24.;
        let mut patrol = sim.spawn(Kind::Pillager, [40.5, 64., 40.5], false)?;
        patrol.pillager.as_mut().unwrap().leader = true;
        patrol.pillager.as_mut().unwrap().patrolling = true;
        patrol.brain.patrol_leader = true;
        patrol.brain.no_action_time = 2400;
        patrol.health = 8.;
        let mut inactive = sim.spawn(Kind::Vindicator, patrol.pose.pos, false)?;
        inactive.brain.no_action_time = 2401;
        let mut disabled = sim.spawn(Kind::Vindicator, patrol.pose.pos, false)?;
        disabled.brain.cannot_join_raid = true;
        let mut dead = sim.spawn(Kind::Vindicator, patrol.pose.pos, false)?;
        dead.health = 0.;
        assert!(live.owns_teleport_area(key));

        let identity = (patrol.id, patrol.uuid, patrol.pose);
        let exclusions = [inactive.id, disabled.id, dead.id];
        {
            let mut state = sim.state.lock().unwrap();
            for mob in [patrol, inactive, disabled, dead] {
                state.insert(mob);
            }
        }
        let mut raids = sim.raids.lock().unwrap();
        raids.raids.insert(raid.id, raid);
        drop(raids);
        // Call the production enrollment path with the region's redstone time.
        sim.recruit_raiders(chunks, live, 19);
        assert_eq!(sim.raids.lock().unwrap().raids[&7].total, 24.);
        sim.recruit_raiders(chunks, live, 20);
        sim.recruit_raiders(chunks, live, 40);
        assert_eq!(sim.raids.lock().unwrap().raids[&7].total, 32.);
        let state = sim.state.lock().unwrap();
        let all = &state.by_chunk[&key];
        let joined = all.iter().find(|mob| mob.id == identity.0).unwrap();
        assert_eq!((joined.id, joined.uuid, joined.pose), identity);
        let member = joined.brain.raid.unwrap();
        assert_eq!((member.id, member.wave, member.leader), (7, 2, false));
        assert!(joined.captain() && joined.pillager.as_ref().unwrap().patrolling);
        let restored = Mob::load(joined.id, &joined.save())?;
        assert!(restored.captain() && !restored.brain.raid.unwrap().leader);
        assert!(
            all.iter()
                .filter(|mob| exclusions.contains(&mob.id))
                .all(|mob| mob.brain.raid.is_none())
        );
        Ok(())
    })
}

#[test]
fn ravager_spawn_checks_live_border_and_keeps_the_snow_exception() -> io::Result<()> {
    alerts::ground_test(false, |sim, _, chunks, key, _| {
        let pos @ [x, y, z] = [42, 71, 40];
        let mut chunk = chunks[&key].chunk.read().unwrap().as_ref().clone();
        let set_floor = |chunk: &mut crate::chunk::ChunkData, name| {
            let id = sim.registry.default_block_state(name).unwrap();
            chunk
                .set_block(
                    x,
                    y - 1,
                    z,
                    crate::play::world::liquid::state(&sim.registry, id)?,
                )
                .map_err(io::Error::other)
        };
        set_floor(&mut chunk, "minecraft:stone")?;
        let now = sim.clock.game_time();
        sim.border.edit(now, |border| {
            border.center_x = 40.;
            border.center_z = 40.;
            border.size = 6.;
            border.lerp_target = 6.;
        });
        assert!(ravager_spawn_position(sim, &chunk, pos)?);
        sim.border.edit(now - 10, |border| {
            border.size = 6.;
            border.lerp_target = 2.;
            border.lerp_time = 20;
        });
        assert!(!ravager_spawn_position(sim, &chunk, pos)?);
        set_floor(&mut chunk, "minecraft:snow")?;
        assert!(ravager_spawn_position(sim, &chunk, pos)?);
        Ok(())
    })
}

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

// Zombie and Vindicator navigation share the transient door breach timer.
// A goal may plan through a door, but never changes the collision shapes.
use crate::mobs::DoorBreach;
use crate::redstone::door;

#[derive(Default)]
pub(super) struct Doors(Vec<(i32, [u8; 16], DoorBreach)>);

fn enabled(mob: &Mob, difficulty: Difficulty, griefing: bool) -> bool {
    mob.breaks_wooden_doors()
        && difficulty == Difficulty::Hard
        && griefing
        && mob.health > 0.
        && !mob.no_ai
        && mob.brain.mob_mount.is_none()
        && mob.brain.cart.is_none()
}

fn close(mob: &Mob, upper: Pos) -> bool {
    (0..3)
        .map(|i| (mob.pose.pos[i] - f64::from(upper[i]) - 0.5).powi(2))
        .sum::<f64>()
        < 4.
}

fn obstruction(
    mob: &Mob,
    registry: &RegistrySnapshot,
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
) -> Option<(Pos, u32)> {
    if mob.brain.prey.is_none() || !mob.brain.pursuing || mob.brain.path.is_empty() {
        return None;
    }
    let feet = mob.pose.pos.map(|v| v.floor() as i32);
    let mut contact = mob.body(mob.pose.pos);
    // Motion clips flush against the door. Probe only a thin horizontal
    // margin, so passing a door on a parallel route cannot start a breach.
    for i in [0, 2] {
        contact.min[i] -= 0.001;
        contact.max[i] += 0.001;
    }
    mob.brain
        .path
        .iter()
        .rev()
        .take(2)
        .copied()
        .chain([feet])
        .find_map(|lower @ [x, y, z]| {
            let upper = [x, y + 1, z];
            if !close(mob, upper) {
                return None;
            }
            let id = block(x, y, z)?;
            let bottom = registry.block_state(id)?;
            if !door::mob_interactable(&bottom.name)
                || bottom.name.contains("copper")
                || door::upper(bottom)
                || door::open(bottom)
                || !registry
                    .block_metadata(id)?
                    .collision
                    .iter()
                    .any(|b| contact.intersects(&b.translated(lower.map(f64::from))))
            {
                return None;
            }
            let state = block(x, y + 1, z)?;
            door::aligned(bottom, registry.block_state(state)?).then_some((upper, state))
        })
}

fn advance(breach: &mut DoorBreach) -> Option<u8> {
    breach.elapsed += 1;
    (breach.elapsed == 1 || breach.elapsed % 24 == 0).then_some((breach.elapsed / 24) as u8)
}

fn cracks(sim: &Simulation, id: i32, pos: Pos, stage: u8) {
    let mut payload = Vec::with_capacity(14);
    put_varint(&mut payload, id as usize);
    payload.extend(crate::protocol::pack_position(pos).to_be_bytes());
    payload.push(stage);
    sim.players
        .broadcast(pos.map(f64::from), 32., Packet { id: 5, payload });
}

impl Doors {
    pub(super) fn prepare(sim: &Simulation, mob: &mut Mob) {
        if enabled(mob, sim.difficulty(), sim.clock.rules().mob_griefing) {
            mob.brain.march.get_or_insert_with(Default::default);
        } else if let Some(movement) = mob.brain.march.take() {
            if let Some(b) = movement.breach {
                cracks(sim, mob.id, b.upper, 255);
            }
            mob.brain.path.clear();
        }
    }

    pub(super) fn tick(
        &mut self,
        sim: &Simulation,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) {
        let Some(mut movement) = mob.brain.march.take() else {
            return;
        };
        // DoorInteractGoal needs a collision to start. BreakDoorGoal keeps
        // running across path refreshes while the same door is in reach.
        if let Some(b) = &movement.breach {
            let [x, y, z] = b.upper;
            if mob.brain.prey.is_none()
                || !close(mob, b.upper)
                || block(x, y, z) != Some(b.state)
                || !block(x, y - 1, z)
                    .and_then(|id| sim.registry.block_state(id))
                    .zip(sim.registry.block_state(b.state))
                    .is_some_and(|(lower, upper)| door::aligned(lower, upper))
            {
                cracks(sim, mob.id, b.upper, 255);
                movement.breach = None;
            }
        } else if let Some((upper, state)) = obstruction(mob, &sim.registry, block) {
            movement.breach = Some(DoorBreach {
                upper,
                state,
                elapsed: 0,
                swing: 0,
            });
        }
        if let Some(b) = &mut movement.breach {
            let upper = b.upper;
            let mut rng = mob.brain.rng();
            b.swing = b.swing.saturating_sub(1);
            if rng.next_bounded(20) == 0
                && let Some(loaded) = chunks.get(&ChunkPos::new(upper[0] >> 4, upper[2] >> 4))
            {
                loaded.effects.level_event(upper, 1019);
                if b.swing == 0 {
                    let mut payload = Vec::with_capacity(6);
                    put_varint(&mut payload, mob.id as usize);
                    payload.push(0);
                    sim.players
                        .broadcast(mob.pose.pos, 32., Packet { id: 2, payload });
                    b.swing = 6;
                }
            }
            mob.brain.random = rng.state().seed;
            if let Some(stage) = advance(b) {
                cracks(sim, mob.id, upper, stage);
            }
            if b.elapsed == 240 {
                self.0
                    .push((mob.id, mob.uuid, movement.breach.take().unwrap()));
            }
        }
        mob.brain.march = Some(movement);
    }

    pub(super) fn apply(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        for (id, uuid, b) in self.0 {
            let key = ChunkPos::new(b.upper[0] >> 4, b.upper[2] >> 4);
            if !live.owns(key)
                || !chunks
                    .get(&key)
                    .is_some_and(|l| sim.gameplay_editable(l) && l.writing.strong_count() == 0)
            {
                continue;
            }
            let actor = {
                let state = sim.state.lock().unwrap();
                grid(key)
                    .filter(|k| live.owns(*k))
                    .filter_map(|k| state.by_chunk.get(&k))
                    .flat_map(|group| group.iter())
                    .find(|m| {
                        m.id == id
                            && m.uuid == uuid
                            && close(m, b.upper)
                            && enabled(m, sim.difficulty(), sim.clock.rules().mob_griefing)
                            && m.brain.prey.is_some()
                    })
                    .map(|m| HitMob {
                        kind: m.kind.id(),
                        uuid,
                        pose: m.pose,
                        health: m.health,
                    })
            };
            if let Some(actor) = actor {
                farming::raid_door::breach(
                    sim,
                    chunks,
                    ground,
                    flow,
                    (id, actor),
                    b.upper,
                    b.state,
                )?;
            }
        }
        Ok(())
    }
}

#[test]
fn zombie_door_requires_hard_griefing_and_240_ticks() -> io::Result<()> {
    let mut mob = Mob::new(1, Kind::Zombie, EntityPose::default(), false)?;
    assert!(!enabled(&mob, Difficulty::Hard, true));
    mob.gear.break_doors = true;
    assert!(!enabled(&mob, Difficulty::Hard, false));
    assert!(!enabled(&mob, Difficulty::Normal, true));
    assert!(enabled(&mob, Difficulty::Hard, true));
    let mut b = DoorBreach {
        upper: [0, 65, 0],
        state: 7,
        elapsed: 0,
        swing: 0,
    };
    let stages: Vec<_> = (1..=240)
        .filter_map(|tick| advance(&mut b).map(|stage| (tick, stage)))
        .collect();
    assert_eq!(stages.len(), 11);
    assert_eq!(stages[0], (1, 0));
    assert_eq!(stages[9], (216, 9));
    assert_eq!(stages[10], (240, 10));
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn zombie_breaches_both_halves_on_live_chase_path() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    let (send, events) = mpsc::channel();
    let settings = PlaySettings {
        difficulty: Difficulty::Hard,
        target_events: Some(Arc::new(move |event| {
            if event.source.kind == "minecraft:zombie" && event.proposed.is_some() {
                send.send((event.reason, event.target_mob.unwrap().kind))
                    .unwrap();
            }
            Some(event.proposed)
        })),
        ..Default::default()
    };
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let key = ChunkPos::new(2, 2);
    let (view, _) = world.watch(key)?;
    let live = world.live.clone();
    let residents = world.mobs.clone();
    let items = world.ground.clone();
    world.call(key, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = items.get().unwrap();
        let lists = &mut chunks.tick_lists;
        lists.clear();
        let _scope = live
            .tick_columns(
                live.owner(key).unwrap(),
                chunks.visible.iter().map(|(&k, _)| (k, ())),
                |k, (), status, _| lists.record(k, status, false),
            )
            .unwrap();
        lists.ready = true;
        {
            let mut data = chunks[&key].chunk.write().unwrap();
            let chunk = Arc::make_mut(&mut data);
            for x in 36..=44 {
                for y in 63..=66 {
                    for z in 39..=41 {
                        let state = if z != 40 || y == 63 || y == 66 {
                            BlockState::new("minecraft:stone")
                        } else if x == 40 {
                            BlockState::new("minecraft:oak_door")
                                .with_property("facing", "east")
                                .with_property("hinge", "left")
                                .with_property("powered", "false")
                                .with_property("open", "false")
                                .with_property("half", if y == 64 { "lower" } else { "upper" })
                        } else {
                            BlockState::new("minecraft:air")
                        };
                        chunk.set_block(x, y, z, state).map_err(io::Error::other)?;
                    }
                }
            }
        }
        let mut zombie = sim.spawn(Kind::Zombie, [38.5, 64., 40.5], true)?;
        let mut victim = sim.spawn(Kind::Villager, [42.5, 64., 40.5], true)?;
        victim.no_ai = true;
        zombie.gear.break_doors = true;
        zombie.pose.grounded = true;
        zombie.brain.random = 12345;
        let id = zombie.id;
        {
            let mut state = sim.state.lock().unwrap();
            state.insert(zombie);
            state.insert(victim);
        }
        let mut first = None;
        for tick in 1..=400 {
            sim.tick(chunks, &live, ground, None)?;
            let state = sim.state.lock().unwrap();
            let zombie = state.by_chunk[&key].iter().find(|m| m.id == id).unwrap();
            if let Some(b) = zombie.brain.march.as_ref().and_then(|m| m.breach.as_ref()) {
                let start = *first.get_or_insert(tick);
                assert_eq!(b.elapsed, tick - start + 1);
            }
            if first.is_some_and(|t| tick == t + 239) {
                return Ok(());
            }
        }
        panic!("zombie never reached door")
    })??;
    assert_eq!(
        events.try_recv().unwrap(),
        (
            crate::mobs::TargetReason::ClosestEntity,
            "minecraft:villager"
        )
    );
    assert!(events.try_recv().is_err());
    for y in [64, 65] {
        assert_eq!(*view.block([40, y, 40]).unwrap().name(), "minecraft:air");
    }
    executor.shutdown().unwrap();
    Ok(())
}

//! EatBlockGoal for adult sheep. The goal owns MOVE, LOOK and JUMP ahead of
//! strolling and looking at players. Physics and environmental damage still run.
use super::{BlockState, ChunkData, ChunkPos, Chunks, Mob, RegistrySnapshot, Simulation};
use crate::chunk_wire::ChunkIds;
use crate::protocol::{Packet, invalid, pack_position};
use crate::random::RandomSource;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
mod garden;

type Pos = [i32; 3];

pub(super) struct Forage {
    plants: Vec<u32>,
    grass: u32,
}

struct Meal {
    pos: Pos,
    effect: u32,
    replacement: BlockState,
}

impl Forage {
    pub(super) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let tag = registry
            .tag_ids("minecraft:block", "minecraft:edible_for_sheep")?
            .unwrap_or_default();
        // All four plants in the pinned tag have an empty fluid state.
        // Level.destroyBlock(pos, false) leaves air and drops no items.
        let plants = registry
            .block_states()
            .iter()
            .enumerate()
            .filter_map(|(id, state)| {
                let block = registry.id("minecraft:block", &state.name)?;
                (tag.contains(&block) && !registry.block_metadata(id as u32)?.has_fluid)
                    .then_some(id as u32)
            })
            .collect();
        let grass = registry
            .default_block_state("minecraft:grass_block")
            .ok_or_else(|| invalid("missing grass block"))?;
        Ok(Self { plants, grass })
    }

    fn meal(&self, registry: &RegistrySnapshot, data: &ChunkData, [x, y, z]: Pos) -> Option<Meal> {
        if let Some(id) = data
            .block(x, y, z)
            .and_then(|state| registry.block_id(state))
            && self.plants.contains(&id)
        {
            return Some(Meal {
                pos: [x, y, z],
                effect: id,
                replacement: BlockState::new("minecraft:air"),
            });
        }
        let below = y.checked_sub(1)?;
        (*data.block(x, below, z)?.name() == "minecraft:grass_block").then(|| Meal {
            pos: [x, below, z],
            // EatBlockGoal uses the default grass state, even for snowy grass.
            effect: self.grass,
            replacement: BlockState::new("minecraft:dirt"),
        })
    }
}

struct Edit {
    meal: Meal,
    old: BlockState,
    revision: u64,
    actor: Option<crate::play::PlateEntity>,
}

/// Later sheep see earlier bites. Keep all edits private until every fallible
/// step of this region's mob tick has succeeded.
#[derive(Default)]
pub(super) struct Batch {
    staged: HashMap<ChunkPos, Arc<ChunkData>>,
    edits: Vec<Edit>,
}

impl Batch {
    pub(super) fn tick(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<bool> {
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        if !select && mob.brain.graze_ticks == 0 {
            return Ok(false);
        }
        // FloatGoal and PanicGoal have priority over grazing.
        let [water, lava] = mob.immersion(&sim.registry, block);
        if mob.hurt_ticks == 9
            || mob.brain.panic > 0
            || water > mob.fluid_jump_threshold()
            || lava > 0.
        {
            mob.brain.graze_ticks = 0;
            return Ok(false);
        }
        if !select {
            return Ok(mob.brain.graze_ticks > 0);
        }

        // Mob.serverAiStep runs the full selector every other tick. Goal's
        // adjustedTickDelay halves 50 (baby), 1000 (adult), 40 and 4.
        if mob.brain.graze_ticks == 0 {
            let mut rng = mob.brain.rng();
            let try_eating = rng.next_bounded(if mob.baby() { 25 } else { 500 }) == 0;
            mob.brain.random = rng.state().seed;
            if !try_eating {
                return Ok(false);
            }
        }
        let key = mob.pose.chunk();
        let loaded = &chunks[&key];
        if !loaded.editable || loaded.copied {
            mob.brain.graze_ticks = 0;
            return Ok(false);
        }
        // Probe only when starting and when taking the bite. A pushed sheep
        // can finish the animation over a completely different block.
        if matches!(mob.brain.graze_ticks, 0 | 3) {
            let pos = mob.pose.pos.map(|d| d.floor() as i32);
            let snapshot = self.staged.get(&key).cloned()
                .unwrap_or_else(|| loaded.chunk.read().unwrap().clone());
            let meal = sim.forage.meal(&sim.registry, &snapshot, pos);
            if mob.brain.graze_ticks == 0 {
                if meal.is_none() {
                    return Ok(false);
                }
                mob.brain.graze_ticks = 20;
                mob.brain.graze_sequence = mob.brain.graze_sequence.wrapping_add(1);
                mob.brain.path.clear();
                mob.brain.target = None;
                mob.brain.look_target = None;
                mob.brain.look_ticks = 0;
                mob.brain.looking_around = false;
                mob.pose.rotation[1] = 0.;
            } else if let Some(meal) = meal {
                let default_cancelled = !sim.clock.rules().mob_griefing;
                if !default_cancelled || sim.entity_change_block_events.is_some() {
                    // A connection worker still owns this snapshot. Retry on
                    // the next selector tick against the committed terrain.
                    if loaded.writing.strong_count() != 0 {
                        return Ok(true);
                    }
                    let [x, y, z] = meal.pos;
                    let approved = sim.entity_change_block_events.as_ref().is_none_or(|hook| {
                        sim.owner.upgrade().is_some_and(|owner| {
                            hook(crate::play::EntityChangeBlockEvent {
                                source: super::powder::source(mob),
                                default_cancelled,
                                pos: meal.pos,
                                old: snapshot.block(x, y, z).unwrap().clone(),
                                new: meal.replacement.clone(),
                                chunk: snapshot.clone(),
                                owner,
                            })
                        })
                    });
                    if approved {
                        let data = self.staged.entry(key).or_insert(snapshot);
                        let data = Arc::make_mut(data);
                        let old = data
                            .set_block(x, y, z, meal.replacement.clone())
                            .map_err(io::Error::other)?;
                        self.edits.push(Edit {
                            meal,
                            old,
                            revision: data.block_revision(),
                            // Sheep.ate only uses the actor in EntityChangeBlockEvent.
                            actor: None,
                        });
                    }
                }
                // Sheep.ate runs regardless of the block-change callback result.
                if sim.sheep_regrow.as_ref().is_none_or(|regrow| {
                    sim.owner.upgrade().is_some_and(|owner| {
                        regrow(Simulation::sheep_wool(chunks, mob, &owner))
                    })
                }) {
                    mob.sheared = false;
                    mob.graze_growth();
                }
            }
        }
        mob.brain.graze_ticks -= 1;
        Ok(true)
    }

    pub(super) fn publish(self, sim: &Simulation, chunks: &mut Chunks) {
        for (key, data) in self.staged {
            let loaded = chunks.get_mut(&key).unwrap();
            debug_assert_eq!(loaded.writing.strong_count(), 0);
            loaded.replace(data);
            sim.dirty.mark(key, loaded);
        }
        for Edit {
            meal,
            old,
            revision,
            actor,
        } in self.edits
        {
            let pos @ [x, _, z] = meal.pos;
            // A rabbit eating the last growth stage first replaces it with
            // air. The subsequent destroyBlock then has nothing to break.
            if actor.is_none() || *meal.replacement.name() != "minecraft:air" {
                if let Some(entity) = actor.as_ref()
                    && let Some(circuit) = sim.circuit.upgrade()
                    && let Some(circuit) = circuit.get()
                {
                    circuit.contact_event(chunks, sim, pos, "minecraft:block_change", Some(entity));
                }
                if actor.is_none() || *old.name() == "minecraft:carrots" {
                    let mut payload = 2001i32.to_be_bytes().to_vec();
                    payload.extend(pack_position(pos).to_be_bytes());
                    payload.extend(meal.effect.to_be_bytes());
                    payload.push(0);
                    sim.players
                        .broadcast(pos.map(f64::from), 64., Packet { id: 47, payload });
                }
            }
            let loaded = chunks.get_mut(&ChunkPos::new(x >> 4, z >> 4)).unwrap();
            loaded.broadcast_at(pos, &old, &meal.replacement, false, revision);
            // The owner flushes shape notifications after the mob pass.
            loaded.container_shape_changed(pos);
        }
    }
}

#[cfg(test)]
pub(super) fn with_wool_world(
    settings: &crate::play::PlaySettings,
    run: impl FnOnce(&super::World, &super::View, &super::Roster) -> io::Result<()>,
) -> io::Result<()> {
    use crate::play::world::*;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::configured(root.path(), settings)?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(root.path(), registry, roster.entities(), settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    world.live.control(CENTER).unwrap().post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    let result = run(&world, &view, &roster);
    executor.shutdown().unwrap();
    result
}

#[test]
fn sheep_regrowth_veto_preserves_coat_and_age_but_consumes_grass() -> io::Result<()> {
    use crate::mobs::Kind;
    use crate::play::world::*;

    let (send, receive) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        paper_events: crate::play::PaperEvents {
            sheep_regrow: Some(Arc::new(move |event| {
                send.send((event.id, event.baby, event.sheared, event.color)).unwrap();
                event.color == 10
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    with_wool_world(&settings, |world, _, _| {
        let simulation = world.mobs.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let sim = simulation.get().unwrap();
            assert!(sim.clock.rules().mob_griefing);
            let mut grazing = Batch::default();
            for (x, color) in [(40, 14), (44, 10)] {
                let mut sheep = sim.spawn(Kind::Sheep, [f64::from(x) + 0.5, 64., 40.5], false)?;
                sheep.sheared = true;
                sheep.age = -2400;
                sheep.wool_color = color;
                sheep.brain.graze_ticks = 3;
                assert!(grazing.tick(sim, chunks, &mut sheep, &|_, _, _| None)?);
                assert_eq!(receive.try_recv().unwrap(), (sheep.id, true, true, color));
                assert_eq!(sheep.brain.graze_ticks, 2);
                if color == 14 {
                    assert!(sheep.sheared);
                    assert_eq!(sheep.age, -2400);
                } else {
                    assert!(!sheep.sheared);
                    assert_eq!(sheep.age, -1200);
                }
                assert_eq!(sheep.wool_color, color);
                let block = grazing.staged[&CENTER].block(x, 63, 40).unwrap();
                assert_eq!(*block.name(), "minecraft:dirt");
            }
            grazing.publish(sim, chunks);
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
fn sheep_block_change_listeners_can_veto_and_allow_grazing_edits() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use crate::mobs::Kind;
    use crate::play::world::*;
    use crate::play::{EntityChangeSource, PlaySettings};

    let settings = PlaySettings {
        entity_change_block_events: Some(Arc::new(|event| {
            let EntityChangeSource::Mob(_, sheep) = event.source else { panic!("expected sheep") };
            assert_eq!(sheep.kind, "minecraft:sheep");
            let [x, y, z] = event.pos;
            assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
            if y == 64 {
                assert_eq!(*event.old.name(), "minecraft:short_grass");
                assert_eq!(*event.new.name(), "minecraft:air");
            } else {
                assert_eq!(*event.old.name(), "minecraft:grass_block");
                assert_eq!(*event.new.name(), "minecraft:dirt");
            }
            event.default_cancelled
        })),
        ..Default::default()
    };
    with_wool_world(&settings, |world, _, roster| {
        let player = roster.reserve(world, &Profile {
            id: [9; 16],
            name: "Grazer".into(),
            properties: Vec::new(),
        })?.unwrap();
        player.stage(Default::default(), Default::default(), GameMode::Creative, Default::default());
        for griefing in [true, false] {
            world.time.as_ref().unwrap().edit_rules(
                world, player.id, vec![(Rule::MobGriefing, Value::Bool(griefing))], true,
            )?;
            let simulation = world.mobs.clone();
            world.call(CENTER, move |chunks| -> io::Result<()> {
                let sim = simulation.get().unwrap();
                let plant = BlockState::new("minecraft:short_grass");
                let loaded = chunks.get_mut(&CENTER).unwrap();
                let mut data = loaded.chunk.read().unwrap().clone();
                Arc::make_mut(&mut data).set_block(44, 64, 40, plant).map_err(io::Error::other)?;
                loaded.replace(data);
                let mut grazing = Batch::default();
                for x in [40, 44] {
                    let mut sheep = sim.spawn(Kind::Sheep, [f64::from(x) + 0.5, 64., 40.5], false)?;
                    sheep.sheared = true;
                    sheep.age = -2400;
                    sheep.brain.graze_ticks = 3;
                    assert!(grazing.tick(sim, chunks, &mut sheep, &|_, _, _| None)?);
                    assert!(!sheep.sheared);
                    assert_eq!(sheep.age, -1200);
                }
                grazing.publish(sim, chunks);
                let data = chunks[&CENTER].chunk.read().unwrap();
                let grass = if griefing { "minecraft:grass_block" } else { "minecraft:dirt" };
                let plant = if griefing { "minecraft:short_grass" } else { "minecraft:air" };
                assert_eq!(*data.block(40, 63, 40).unwrap().name(), grass);
                assert_eq!(*data.block(44, 64, 40).unwrap().name(), plant);
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn sheep_grazing_regrows_wool_and_only_edits_grass_with_mob_griefing() {
    use crate::gamerules::{Rule, Value};
    use crate::mobs::Kind;
    use crate::play::world::*;
    use crate::random::LegacyRandomSource;
    use crate::registry::VANILLA_SNAPSHOT;

    const GROUND: Pos = [40, 63, 40];
    const PLANT: Pos = [44, 64, 40];
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    for griefing in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut chunk = crate::storage::flat_chunk(CENTER);
        let [x, y, z] = PLANT;
        chunk
            .set_block(x, y, z, BlockState::new("minecraft:short_grass"))
            .unwrap();
        Save::open(dir.path()).unwrap().write(&chunk).unwrap();
        let roster = Roster::default();
        let open = || {
            let (mut world, executor) =
                World::open(dir.path(), TickRate::new(80.).unwrap()).unwrap();
            world.registry = Some(registry.clone());
            world
                .install_ground(
                    dir.path(),
                    registry.clone(),
                    Default::default(),
                    Default::default(),
                )
                .unwrap();
            world.install_circuit(false, 1_000_000, None);
            world.time = Some(time::Time::start(dir.path(), &registry, &world, None).unwrap());
            world
                .install_mobs(
                    dir.path(),
                    registry.clone(),
                    roster.entities(),
                    &PlaySettings::default(),
                    false,
                )
                .unwrap();
            let (view, _) = world.watch(CENTER).unwrap();
            (world, executor, view)
        };
        let (world, executor, view) = open();
        let player = roster
            .reserve(
                &world,
                &Profile {
                    id: [9; 16],
                    name: "Alex".to_owned(),
                    properties: Vec::new(),
                },
            )
            .unwrap()
            .unwrap();
        player.stage(
            roster::Pose {
                pos: [36.5, 64., 40.5],
                ..Default::default()
            },
            Default::default(),
            GameMode::Creative,
            Default::default(),
        );
        world
            .time
            .as_ref()
            .unwrap()
            .edit_rules(
                &world,
                player.id,
                vec![(Rule::MobGriefing, Value::Bool(griefing))],
                true,
            )
            .unwrap();
        let simulation = world.mobs.clone();
        world
            .call(CENTER, move |_| {
                let sim = simulation.get().unwrap();
                for x in [40.5, 44.5] {
                    let mut mob = sim.spawn(Kind::Sheep, [x, 64., 40.5], false).unwrap();
                    mob.sheared = true;
                    mob.wool_color = 10;
                    // First ambient check yields 597, then EatBlockGoal draws 0.
                    mob.brain.random = LegacyRandomSource::new(238).state().seed;
                    sim.state.lock().unwrap().insert(mob);
                }
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            world.call(CENTER, |_| ()).unwrap();
            let herd = world.mob_snapshot(CENTER);
            if herd
                .iter()
                .flat_map(|group| group.iter())
                .all(|mob| !mob.sheared)
            {
                assert_eq!(herd[0].len(), 2);
                for sheep in herd[0].iter() {
                    assert_eq!(sheep.brain.graze_sequence, 1);
                    assert_eq!(sheep.wool_color, 10);
                    assert!(sheep.ticks >= 34);
                }
                break;
            }
            assert!(Instant::now() < deadline, "sheep never ate");
        }
        let check = |view: &View| {
            let name = |pos| view.block(pos).unwrap().name().to_string_lossy();
            assert_eq!(
                name(GROUND),
                if griefing {
                    "minecraft:dirt"
                } else {
                    "minecraft:grass_block"
                }
            );
            assert_eq!(
                name(PLANT),
                if griefing {
                    "minecraft:air"
                } else {
                    "minecraft:short_grass"
                }
            );
            assert_eq!(name([44, 63, 40]), "minecraft:grass_block");
        };
        check(&view);
        let positions: Vec<_> = view.changes().unwrap().map(|c| c.pos).collect();
        let effects = player.effects.drain(false).unwrap();
        let events: Vec<_> = effects.iter().filter(|p| p.id == 47).collect();
        if griefing {
            assert_eq!(positions, [GROUND, PLANT]);
            assert_eq!(events.len(), 2);
            for (event, pos, name) in [
                (events[0], GROUND, "minecraft:grass_block"),
                (events[1], PLANT, "minecraft:short_grass"),
            ] {
                let mut expected = 2001i32.to_be_bytes().to_vec();
                expected.extend(pack_position(pos).to_be_bytes());
                expected.extend(registry.default_block_state(name).unwrap().to_be_bytes());
                expected.push(0);
                assert_eq!(event.payload, expected);
            }
        } else {
            assert!(positions.is_empty() && events.is_empty());
        }
        drop((player, view));
        executor.shutdown().unwrap();
        world.save_chunks().unwrap();
        world.save_ground().unwrap();
        drop(world);

        let (world, executor, view) = open();
        check(&view);
        let herd = world.mob_snapshot(CENTER);
        assert_eq!(herd[0].len(), 2);
        assert!(
            herd[0]
                .iter()
                .all(|sheep| !sheep.sheared && sheep.wool_color == 10)
        );
        drop(view);
        executor.shutdown().unwrap();
    }
}

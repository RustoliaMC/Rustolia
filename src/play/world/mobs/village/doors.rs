//! InteractWithDoor records the previous door even when it was already
//! open. The next one is recorded only if the mob opened it.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::redstone::door;

pub(super) struct Step {
    entity: i32,
    actor: events::HitMob,
    path: Option<[Pos; 2]>,
    use_doors: bool,
    remembered: Vec<Pos>,
}

impl Village {
    pub(in crate::play::world::mobs) fn check_doors(
        &mut self,
        mob: &mut Mob,
        block: &Read<'_>,
        registry: &RegistrySnapshot,
    ) {
        if mob.health <= 0.
            || mob.villager.ai.sleeping.is_some()
            || mob.brain.cart.is_some()
            || mob.brain.mob_mount.is_some()
        {
            return;
        }
        let Some(memory) = mob.brain.door_path.as_deref_mut() else {
            return;
        };
        let next = mob.brain.path.last().copied();
        let path = memory
            .previous
            .zip(next)
            .map(|(from, to)| [from, to].map(|p| lower_door(p, block, registry).unwrap_or(p)));
        let near_door = path.is_some_and(|nodes| {
            nodes
                .into_iter()
                .any(|p| lower_door(p, block, registry).is_some())
        });
        if memory.doors.is_empty() && !near_door {
            return;
        }
        let mut use_doors = true;
        if let Some(to) = next {
            if memory.checked == Some(to) {
                memory.delay = 20;
            } else {
                memory.delay = memory.delay.saturating_sub(1);
                use_doors = memory.delay == 0;
            }
            if use_doors {
                memory.checked = Some(to);
            }
        }
        self.doors.push(Step {
            entity: mob.id,
            actor: events::HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            path,
            use_doors,
            remembered: memory.doors.clone(),
        });
    }

    pub(in crate::play::world::mobs) fn update_doors(
        &self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.doors.is_empty() {
            return Ok(());
        }
        let Some(queue) = sim.circuit.upgrade() else {
            return Ok(());
        };
        let Some(power) = queue.get() else {
            return Ok(());
        };
        'actor: for step in &self.doors {
            if !step.use_doors || !live.owns(step.actor.pose.chunk()) {
                continue;
            }
            let mut remembered = step.remembered.clone();
            let mut vetoed = false;
            if let Some(nodes) = step.path {
                for (n, p) in nodes.into_iter().enumerate() {
                    let Some(state) = current(sim, chunks, live, p) else {
                        continue;
                    };
                    if door::open(state) {
                        if n == 0 && !remembered.contains(&p) {
                            remembered.push(p)
                        }
                        continue;
                    }
                    // EntityInteractEvent is sent on opening only. Veto
                    // leaves the physical collision box in place.
                    if let Some(listener) = &sim.plate_events {
                        let Some(owner) = sim.owner.upgrade() else {
                            continue 'actor;
                        };
                        let chunk = chunks[&key(p)].chunk.read().unwrap().clone();
                        if !listener(events::PlateEvent {
                            owner,
                            chunk,
                            pos: p,
                            inside: false,
                            entity: events::PlateEntity::Mob(step.entity, step.actor.clone()),
                        }) {
                            vetoed = true;
                            break;
                        }
                    }
                    if power.villager_door(chunks, ground, p, true)? && !remembered.contains(&p) {
                        remembered.push(p)
                    }
                }
            }
            let mut keep = Vec::new();
            for p in remembered {
                if vetoed
                    || step.path.is_some_and(|nodes| nodes.contains(&p))
                    || step.actor.pose.pos.map(|v| v.floor() as i32) == p
                {
                    keep.push(p);
                    continue;
                }
                if distance(step.actor.pose.pos, p) >= 9.
                    || self.doors.iter().any(|other| {
                        other.entity != step.entity
                            && other.actor.kind == step.actor.kind
                            && distance(other.actor.pose.pos, p) < 4.
                            && other.path.is_some_and(|nodes| nodes.contains(&p))
                    })
                    || sim.mob_snapshot(key(p)).iter().any(|group| {
                        group.iter().any(|other| {
                            !live.owns(other.pose.chunk())
                                && other.kind.id() == step.actor.kind
                                && other.health > 0.
                                && distance(other.pose.pos, p) < 4.
                                && other.brain.path.last().is_some_and(|&node| {
                                    node == p
                                        || other
                                            .brain
                                            .door_path
                                            .as_ref()
                                            .is_some_and(|path| path.previous == Some(p))
                                })
                        })
                    })
                {
                    continue;
                }
                if current(sim, chunks, live, p).is_some_and(door::open) {
                    power.villager_door(chunks, ground, p, false)?;
                }
            }
            if keep != step.remembered {
                let mut state = sim.state.lock().unwrap();
                if let Some(group) = state.by_chunk.get_mut(&step.actor.pose.chunk())
                    && let Some(memory) = Arc::make_mut(group)
                        .iter_mut()
                        .find(|m| m.id == step.entity && m.uuid == step.actor.uuid)
                        .and_then(|mob| mob.brain.door_path.as_deref_mut())
                {
                    memory.doors = keep;
                }
            }
        }
        Ok(())
    }
}

fn lower_door(p @ [x, y, z]: Pos, block: &Read<'_>, registry: &RegistrySnapshot) -> Option<Pos> {
    let state = registry.block_state(block(x, y, z)?)?;
    door::mob_interactable(&state.name).then(|| if door::upper(state) { [x, y - 1, z] } else { p })
}

fn current<'a>(
    sim: &'a Simulation,
    chunks: &Chunks,
    live: &TickWorld,
    p @ [x, y, z]: Pos,
) -> Option<&'a crate::registry::BlockState> {
    let loaded = chunks.get(&key(p))?;
    if !live.owns(key(p)) || !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0
    {
        return None;
    }
    let data = loaded.chunk.read().unwrap();
    let state = sim
        .registry
        .block_state(sim.registry.block_id(data.block(x, y, z)?)?)?;
    (door::mob_interactable(&state.name) && !door::upper(state)).then_some(state)
}

#[test]
fn piglin_doors_follow_path_nodes_respect_veto_and_wait_for_same_species() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let opens = Arc::new(Mutex::new(Vec::new()));
    let seen = opens.clone();
    let settings = PlaySettings {
        plate_events: Some(Arc::new(move |event| {
            let events::PlateEntity::Mob(_, actor) = event.entity else {
                panic!("expected a mob door interaction");
            };
            let mut opens = seen.lock().unwrap();
            opens.push(actor.kind);
            opens.len() != 1
        })),
        ..Default::default()
    };
    let (world, executor, _) = live_loot_tests::world(root.path(), &[], settings)?;
    world.install_circuit(false, 100, None);
    let column = crate::play::CENTER;
    let (_view, _) = world.watch(column)?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    world.call(column, move |chunks| -> io::Result<()> {
        let _scope = live
            .tick_columns(
                live.owner(column).unwrap(),
                chunks.visible.keys().map(|&key| (key, ())),
                |_, (), _, _| {},
            )
            .unwrap();
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        let door_pos = [41, 64, 40];
        let before = [40, 64, 40];
        let after = [42, 64, 40];
        {
            let loaded = chunks.get_mut(&column).unwrap();
            let mut chunk = loaded.chunk.read().unwrap().clone();
            for (y, half) in [(64, "lower"), (65, "upper")] {
                Arc::make_mut(&mut chunk)
                    .set_block(
                        41,
                        y,
                        40,
                        crate::chunk::BlockState::new("minecraft:oak_door")
                            .with_property("facing", "east")
                            .with_property("half", half)
                            .with_property("hinge", "left")
                            .with_property("open", "false")
                            .with_property("powered", "false"),
                    )
                    .map_err(io::Error::other)?;
            }
            loaded.replace(chunk);
        }
        let check = |village: &mut Village, mob: &mut Mob, chunks: &Chunks| {
            let block = |x, y, z| {
                let loaded = chunks.get(&key([x, y, z]))?;
                sim.registry
                    .block_id(loaded.chunk.read().unwrap().block(x, y, z)?)
            };
            village.check_doors(mob, &block, &sim.registry);
        };
        let open = |chunks: &Chunks| current(sim, chunks, &live, door_pos).is_some_and(door::open);
        let mut pig = Mob::new(
            1,
            Kind::Piglin,
            EntityPose {
                pos: [40.5, 64., 40.5],
                ..Default::default()
            },
            false,
        )?;
        pig.brain.path = vec![after, door_pos];
        pig.brain
            .door_path
            .get_or_insert_with(Default::default)
            .previous = Some(before);
        for expected in [false, true] {
            let mut village = Village::default();
            check(&mut village, &mut pig, chunks);
            sim.state
                .lock()
                .unwrap()
                .by_chunk
                .insert(column, Arc::new(vec![pig.clone()]));
            village.update_doors(sim, chunks, &live, ground)?;
            assert_eq!(open(chunks), expected);
            pig = sim.state.lock().unwrap().by_chunk[&column][0].clone();
        }
        assert_eq!(pig.brain.door_path.as_ref().unwrap().doors, [door_pos]);

        pig.pose.pos = [42.5, 64., 40.5];
        pig.brain.path.clear();
        let mut follower = Mob::new(
            2,
            Kind::Piglin,
            EntityPose {
                pos: [41.5, 64., 40.5],
                ..Default::default()
            },
            false,
        )?;
        follower.brain.path = vec![after];
        follower
            .brain
            .door_path
            .get_or_insert_with(Default::default)
            .previous = Some(door_pos);
        let mut village = Village::default();
        check(&mut village, &mut pig, chunks);
        check(&mut village, &mut follower, chunks);
        sim.state
            .lock()
            .unwrap()
            .by_chunk
            .insert(column, Arc::new(vec![pig, follower]));
        village.update_doors(sim, chunks, &live, ground)?;
        assert!(open(chunks));
        let mut follower = sim.state.lock().unwrap().by_chunk[&column][1].clone();
        assert_eq!(follower.brain.door_path.as_ref().unwrap().doors, [door_pos]);
        follower.pose.pos = [42.5, 64., 40.5];
        follower.brain.path.clear();
        let mut village = Village::default();
        check(&mut village, &mut follower, chunks);
        village.update_doors(sim, chunks, &live, ground)?;
        assert!(!open(chunks));
        assert_eq!(*opens.lock().unwrap(), [Kind::Piglin.id(); 2]);
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

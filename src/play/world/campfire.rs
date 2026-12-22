//! CampfireBlock.useItemOn and CampfireBlockEntity.cookTick/cooldownTick.
//! Inventory and ticking are confined to the loaded chunk owner.
use super::*;
use crate::chunk::Campfire;
use crate::chunk_wire::ChunkIds;
use crate::player_data::Item;

type Pos = [i32; 3];

pub(in crate::play) enum CampfireUse {
    Pass,
    Consumed,
    Cooked,
    Doused,
}

impl World {
    pub(in crate::play) fn use_campfire(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
        slot: &roster::Slot,
        expected: BlockState,
        stack: Item,
    ) -> io::Result<CampfireUse> {
        use CampfireUse::*;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let center = view.center;
        if !Campfire::block(&expected) || !visible(center, key) || self.ground.get().is_none() {
            return Ok(Pass);
        }
        let id = slot.id;
        let uuid = slot.profile_id;
        let live = self.live.clone();
        let actors = self.mobs.clone();
        let circuits = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        let cooking = self.live_pack_table(|tables| Some(tables.campfire.clone()));
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let recipe = cooking
                .get()
                .and_then(|recipes| recipes.get(&stack.id).cloned());
            if recipe.is_none() && !(Campfire::lit(&expected) && Campfire::douses(&stack)) {
                return claim.respond(Pass);
            }
            let (Some(loaded), Some(sim)) = (chunks.get(&key), actors.get()) else {
                return claim.respond(Consumed);
            };
            if !loaded.editable
                || !live.owns(key)
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, uuid))
                || sim.players.shot_player(id, &live) != Some(uuid)
                || sim
                    .players
                    .block_user(id, Some(center), pos, 1.)
                    .is_none_or(|mode| mode == GameMode::Spectator)
                || crate::menu::metadata(&ground.registry, &stack).is_err()
            {
                return claim.respond(Consumed);
            }
            let mut data = loaded.chunk.read().unwrap().clone();
            if data.block(x, y, z) != Some(&expected) {
                return claim.respond(Consumed);
            }
            let Ok(mut fire) = data.campfire(pos, &ground.registry) else {
                return claim.respond(Consumed);
            };
            let Some(old_id) = ground.registry.block_id(&expected) else {
                return claim.respond(Consumed);
            };
            let mut state = expected.clone();
            let cooking = if let Some(recipe) = recipe {
                let Some(index) = fire.slots.iter().position(Option::is_none) else {
                    return claim.respond(Consumed);
                };
                let ticks = if let Some(handler) = &sim.campfire_events {
                    let Some(reply) = handler(CampfireEvent {
                        pos,
                        slot: index,
                        source: stack.clone(),
                        result: recipe.output,
                        recipe: Some(recipe.id),
                        ticks: recipe.ticks,
                        start: true,
                        owner: live.clone(),
                        chunk: data.clone(),
                    }) else {
                        return claim.respond(Consumed);
                    };
                    reply.ticks
                } else {
                    recipe.ticks
                };
                let mut entry = stack;
                entry.count = 1;
                fire.slots[index] = Some(entry);
                fire.progress[index] = 0;
                fire.total[index] = ticks;
                Arc::make_mut(&mut data).set_campfire(pos, &fire)?;
                true
            } else {
                if !Campfire::lit(&state) || !Campfire::douses(&stack) {
                    return claim.respond(Consumed);
                }
                let Some(expanded) = state.expanded_state(&ground.registry) else {
                    return claim.respond(Consumed);
                };
                state = expanded.with_property("lit", "false");
                if ground.registry.block_id(&state).is_none() {
                    return claim.respond(Consumed);
                }
                Arc::make_mut(&mut data)
                    .set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
                false
            };
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                if !cooking {
                    loaded.effects.level_event(pos, 1009);
                }
                loaded.replace(data);
                sim.dirty.mark(key, loaded);
                loaded.publish(pos, &expected, &state);
                Ok(if cooking { Cooked } else { Doused })
            })?;
            if let Some(power) = circuits.get() {
                power.block_event(chunks, pos, "minecraft:block_change", uuid, &expected);
                if !cooking {
                    power.notify(chunks, ground, pos, Some(old_id))?;
                }
            }
            Ok(())
        })
    }
}

// Paper keeps the item at the middle of the campfire. Split large plugin
// outputs before publication, following Containers.dropItemStack motion.
fn scatter(
    ground: &ground::Ground,
    chunks: &Chunks,
    pos: Pos,
    item: Item,
) -> io::Result<Vec<crate::drops::GroundItem>> {
    let center = pos.map(|v| f64::from(v) + 0.5);
    farming::precipitation::with_level_random(|rng| {
        let mut drops = Vec::new();
        ground.scatter_at(chunks, center, &item, rng, &mut drops)?;
        Ok(drops)
    })
}

fn advance(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: Option<&circuit::Simulation>,
    recipes: &HashMap<String, crate::furnace::Recipe>,
    pos @ [x, y, z]: Pos,
) -> io::Result<bool> {
    let key = ChunkPos::new(x >> 4, z >> 4);
    let loaded = &chunks[&key];
    let (mut fire, state) = {
        let data = loaded.chunk.read().unwrap();
        let Ok(fire) = data.campfire(pos, &ground.registry) else {
            return Ok(false);
        };
        (fire, data.block(x, y, z).unwrap().clone())
    };
    let mut persisted = fire.progress;
    let lit = Campfire::lit(&state);
    for index in 0..4 {
        if !lit {
            if fire.progress[index] > 0 {
                // Mth.clamp(value,0,cookingTime) always checks the lower
                // bound before its upper bound, including plugin times.
                fire.progress[index] = (fire.progress[index] - 2).max(0).min(fire.total[index]);
            }
            continue;
        }
        let Some(source) = fire.slots[index].as_ref() else {
            continue;
        };
        if !fire.stopped[index] {
            fire.progress[index] = fire.progress[index].wrapping_add(1);
        }
        if fire.progress[index] < fire.total[index] {
            continue;
        }
        let recipe = recipes.get(&source.id);
        let result = recipe.map_or_else(|| source.clone(), |recipe| recipe.output.clone());
        if crate::menu::metadata(&ground.registry, &result).is_err() {
            continue;
        }
        let mut staged = chunks[&key].chunk.read().unwrap().clone();
        let result = if let Some(handler) = &sim.campfire_events {
            // A later slot's callback must see earlier completed slots
            // and this tick's progress, even when the callback vetoes.
            Arc::make_mut(&mut staged).campfire_progress(pos, fire.progress)?;
            let Some(owner) = sim.owner.upgrade() else {
                break;
            };
            let Some(reply) = handler(CampfireEvent {
                pos,
                slot: index,
                source: source.clone(),
                result,
                recipe: recipe.map(|recipe| recipe.id.clone()),
                ticks: fire.total[index],
                start: false,
                owner,
                chunk: staged.clone(),
            }) else {
                break;
            };
            reply.result
        } else {
            Some(result)
        };
        let drops = match result {
            Some(result) => {
                if result.map_post_processing().is_some()
                    || crate::drops::stack_limit(&result, &ground.registry).is_err()
                {
                    break;
                }
                scatter(ground, chunks, pos, result)?
            }
            None => Vec::new(),
        };
        let taken = fire.slots[index].take();
        Arc::make_mut(&mut staged).set_campfire(pos, &fire)?;
        let loaded = chunks.get_mut(&key).unwrap();
        if !ground.dispense_if(drops, || {
            *loaded.chunk.write().unwrap() = staged;
            true
        }) {
            fire.slots[index] = taken;
            break;
        }
        persisted = fire.progress;
        sim.dirty.mark(key, loaded);
        loaded.publish(pos, &state, &state);
        if let Some(power) = power {
            power.game_event(
                chunks,
                pos.map(|v| f64::from(v) + 0.5),
                "minecraft:block_change",
                None,
            );
        }
    }
    if fire.progress != persisted {
        let loaded = &chunks[&key];
        let mut current = loaded.chunk.write().unwrap();
        Arc::make_mut(&mut current).campfire_progress(pos, fire.progress)?;
        drop(current);
        sim.dirty.mark(key, loaded);
    }
    Ok(if lit {
        fire.slots.iter().any(Option::is_some)
    } else {
        fire.progress.iter().any(|&n| n > 0)
    })
}

pub(super) fn tick(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    ground: &ground::Ground,
    power: Option<&circuit::Simulation>,
) -> io::Result<()> {
    if ground.hoppers_paused() {
        return Ok(());
    }
    let mut active = Vec::new();
    for &key in chunks.ticking_keys().iter() {
        let Some(loaded) = chunks.visible.get_mut(&key) else {
            continue;
        };
        if !loaded.editable
            || loaded.writing.strong_count() != 0
            || loaded.campfires.as_ref().is_some_and(Vec::is_empty)
            || !live.tick_readiness(key).is_some_and(|s| {
                matches!(
                    s.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
            })
        {
            continue;
        }
        let positions = loaded
            .campfires
            .get_or_insert_with(|| loaded.chunk.read().unwrap().active_campfires());
        active.extend_from_slice(positions);
    }
    if active.is_empty() {
        return Ok(());
    }
    let Some(world) = sim.gateway_world.get().and_then(Weak::upgrade) else {
        return Ok(());
    };
    let recipes = world
        .current_datapacks()
        .read()
        .unwrap()
        .tables
        .campfire
        .clone();
    for pos in active {
        if !advance(sim, chunks, ground, power, &recipes, pos)? {
            let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
            if let Some(positions) = &mut chunks.get_mut(&key).unwrap().campfires {
                positions.retain(|&p| p != pos);
            }
        }
    }
    Ok(())
}

#[test]
fn campfire_registry_tracks_pack_admission_time_and_reload() -> io::Result<()> {
    use crate::datapack::tests::write_pack;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (events, received) = mpsc::channel();
    let mut settings = PlaySettings {
        campfire_events: Some(Arc::new(move |event| {
            events
                .send((
                    event.start,
                    event.recipe,
                    event.ticks,
                    event.result.id.clone(),
                ))
                .unwrap();
            Some(CampfireReply {
                ticks: event.ticks,
                result: Some(event.result),
            })
        })),
        ..Default::default()
    };
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.configure_datapacks(registry.clone(), &mut settings)?;
    let roster = Roster::default();
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let pos @ [x, y, z] = [40, 64, 40];
    let state = BlockState::new(Campfire::ID)
        .with_property("facing", "north")
        .with_property("lit", "true")
        .with_property("signal_fire", "false")
        .with_property("waterlogged", "false");
    let mut column = crate::storage::flat_chunk(CENTER);
    column
        .set_block(x, y, z, state.clone())
        .map_err(io::Error::other)?;
    assert!(column.add_campfire(pos)?);
    world.save.write(&column)?;
    let (view, _) = world.watch(CENTER)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Cook".into(),
                id: [4; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let pose = roster::Pose {
        pos: [40.5, 65., 42.],
        ..Default::default()
    };
    slot.move_to(CENTER)?;
    slot.stage(
        pose,
        Default::default(),
        GameMode::Creative,
        Default::default(),
    );
    slot.set_mob_active(true);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !roster
        .snapshots()
        .iter()
        .any(|player| player.id == slot.id && player.pos == pose.pos)
    {
        assert!(
            Instant::now() < deadline,
            "player did not enter campfire range"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let control = world.live.control(CENTER).unwrap();
    control.post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());
    let use_item = |name| world.use_campfire(&view, pos, &slot, state.clone(), Item::new(name, 1)?);
    assert!(matches!(use_item("stick")?, CampfireUse::Pass));
    assert!(matches!(use_item("beef")?, CampfireUse::Cooked));
    assert_eq!(
        received.try_recv().unwrap(),
        (
            true,
            Some("minecraft:cooked_beef_from_campfire_cooking".into()),
            600,
            "minecraft:cooked_beef".into()
        )
    );

    write_pack(
        dir.path(),
        "campfire-test",
        Some(
            serde_json::json!({"block":[{"namespace":"minecraft","path":"recipe/cooked_beef_from_campfire_cooking.json"}]}),
        ),
        &[(
            "test/recipe/stick.json",
            r#"{"type":"minecraft:campfire_cooking","ingredient":"minecraft:stick","result":{"id":"minecraft:charcoal"},"cookingtime":9}"#,
        )],
    )?;
    world.reload_datapacks(|_| Ok(None))?;
    assert!(matches!(use_item("beef")?, CampfireUse::Pass));
    assert!(matches!(use_item("stick")?, CampfireUse::Cooked));
    assert_eq!(
        received.try_recv().unwrap(),
        (
            true,
            Some("test:stick".into()),
            9,
            "minecraft:charcoal".into()
        )
    );

    write_pack(
        dir.path(),
        "campfire-test",
        Some(
            serde_json::json!({"block":[{"namespace":"minecraft","path":"recipe/cooked_beef_from_campfire_cooking.json"}]}),
        ),
        &[(
            "test/recipe/stick.json",
            r#"{"type":"minecraft:campfire_cooking","ingredient":"minecraft:stick","result":{"id":"minecraft:flint"},"cookingtime":30}"#,
        )],
    )?;
    world.reload_datapacks(|_| Ok(None))?;
    let recipes = world
        .current_datapacks()
        .read()
        .unwrap()
        .tables
        .campfire
        .clone();
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let loaded = &chunks[&CENTER];
        let mut column = loaded.chunk.write().unwrap();
        let ground = ground.get().unwrap();
        let fire = column.campfire(pos, &ground.registry)?;
        assert_eq!(fire.total, [600, 9, 0, 0]);
        Arc::make_mut(&mut column).campfire_progress(pos, [599, 8, 0, 0])?;
        drop(column);
        assert!(!advance(
            mobs.get().unwrap(),
            chunks,
            ground,
            None,
            &recipes,
            pos
        )?);
        Ok(())
    })??;
    assert_eq!(
        received.try_recv().unwrap(),
        (false, None, 600, "minecraft:beef".into())
    );
    assert_eq!(
        received.try_recv().unwrap(),
        (
            false,
            Some("test:stick".into()),
            9,
            "minecraft:flint".into()
        )
    );
    drop(slot);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

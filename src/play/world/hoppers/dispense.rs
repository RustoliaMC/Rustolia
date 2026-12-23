//! Scheduled DropperBlock and DispenserBlock callbacks. Inventory writes,
//! loose items and comparator notifications share the owner's publication.
use super::*;
use crate::chunk::ChestPair;
use crate::play::{DispenseAction, DispenseEvent, DispenseReply};
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::redstone::{direction, offset};

fn select(slots: &[Option<Item>]) -> io::Result<Option<usize>> {
    farming::precipitation::with_level_random(|rng| {
        let mut chosen = None;
        let mut bound = 1;
        for (index, slot) in slots.iter().enumerate() {
            if slot.is_some() {
                // DispenserBlockEntity.getRandomSlot draws even at bound 1.
                if rng.next_bounded(bound) == 0 {
                    chosen = Some(index);
                }
                bound += 1;
            }
        }
        Ok(chosen)
    })
}

fn specialized(
    dropper: bool,
    farm_available: bool,
    item: &Item,
    registry: &RegistrySnapshot,
) -> bool {
    !dropper && farm_available && farming::dispense::supported(item, registry)
}

fn ejected_item(stack: &Item) -> Item {
    let mut item = stack.clone();
    item.count = 1;
    item
}

fn shrink(slot: &mut Option<Item>) {
    let stack = slot.as_mut().unwrap();
    stack.count -= 1;
    if stack.count == 0 {
        *slot = None;
    }
}

// RandomizableContainerBlockEntity materializes its loot when a real
// inventory query is made. A later event veto must not reroll it.
fn unpack(
    loaded: &mut Loaded,
    pos: Pos,
    grid: StorageGrid,
    treasure: &treasure::Treasure,
    registry: &RegistrySnapshot,
    dirty: &Dirty,
) -> io::Result<()> {
    let mut data = loaded.chunk.read().unwrap().clone();
    if grid.chest_roll(&data, pos).ok().flatten().is_some()
        && treasure.unpack(Arc::make_mut(&mut data), pos, registry)?
    {
        *loaded.chunk.write().unwrap() = data;
        dirty.mark(chunk(pos), loaded);
        loaded.container_changed(pos);
    }
    Ok(())
}

impl Context<'_> {
    /// False means a pending write or checkpoint prevented publication.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::play::world) fn dispense(
        &self,
        chunks: &mut Chunks,
        live: &Arc<TickWorld>,
        ground: &ground::Ground,
        dirty: &Dirty,
        treasure: &treasure::Treasure,
        farm: Option<farming::Scheduled<'_>>,
        power: &circuit::Simulation,
        pos: Pos,
        state: &crate::registry::BlockState,
    ) -> io::Result<bool> {
        let sim = farm.as_ref().map(|f| f.sim);
        let farm_available = farm.is_some();
        let key = chunk(pos);
        let in_place_java = ground.in_place_java;
        let Some(loaded) = chunks
            .get_mut(&key)
            .filter(|l| available_in_world(l, in_place_java) && live.owns(key))
        else {
            return Ok(true);
        };
        let dropper = state.name == "minecraft:dropper";
        let grid = if dropper {
            StorageGrid::DROPPER
        } else {
            StorageGrid::DISPENSER
        };
        if !dropper {
            unpack(loaded, pos, grid, treasure, self.registry, dirty)?;
        }
        let mut source = loaded.chunk.read().unwrap().clone();
        let Ok(mut slots) = grid.read(&source, pos, self.registry) else {
            return Ok(true);
        };
        let fire = |action, data: &Arc<ChunkData>| {
            sim.and_then(|s| s.dispense_events.as_ref())
                .map_or(DispenseReply::Allow, |callback| {
                    callback(DispenseEvent {
                        pos,
                        chunk: data.clone(),
                        owner: live.clone(),
                        action,
                    })
                })
        };
        let Some(slot) = select(&slots)? else {
            if matches!(fire(DispenseAction::Failed, &source), DispenseReply::Allow) {
                loaded.effects.level_event(pos, 1001);
            }
            return Ok(true);
        };
        let face = direction(state);
        let at = offset(pos, face);
        let target_key = chunk(at);
        let target = chunks.get(&target_key).filter(|loaded| {
            live.owns(target_key) && loaded.editable && (!loaded.copied || in_place_java)
        });
        let available = target.is_some_and(|loaded| available_in_world(loaded, in_place_java));
        let original = slots[slot].as_ref().unwrap();
        let use_specialized = specialized(dropper, farm_available, original, self.registry);
        if use_specialized && target.is_some() && !available {
            return Ok(false);
        }
        let mut dest = None;
        let mut boats = vehicles::Search::default();
        let partner_available = target
            .and_then(|loaded| {
                let data = loaded.chunk.read().unwrap();
                let [x, y, z] = at;
                ChestPair::from_half(at, data.block(x, y, z)?)?.partner(at)
            })
            .is_none_or(|partner| {
                let key = chunk(partner);
                live.owns(key)
                    && chunks
                        .get(&key)
                        .is_some_and(|loaded| available_in_world(loaded, in_place_java))
            });
        if dropper && available && partner_available {
            dest = match endpoint::load_in_world(chunks, at, self, in_place_java) {
                Ok(value) => value,
                Err(waiting) => {
                    let state = waiting.open(chunks, at, self, ground, dirty)?;
                    // Loot generation can change the dropper's chunk even when
                    // the destination inventory ultimately remains unavailable.
                    source = chunks[&key].chunk.read().unwrap().clone();
                    state
                }
            };
            if dest.is_none()
                && let Some(sim) = sim
            {
                boats.output = vehicles::find(sim, live, chunks, self.registry, at)?;
            }
        }
        if (boats.present() || dest.is_none()) && ground.hoppers_paused() {
            return Ok(false);
        }
        let mut staged = BTreeMap::new();
        let mut signals = Vec::new();
        let mut changes = Vec::new();
        let mut drops = Vec::new();
        let (vehicle, _) = boats.listeners(self.events.is_some());
        let mut eject_sound = 1000;
        let mut animations = u8::from(dest.is_none() && !boats.present());
        let debit = if let Some(into) = dest
            .as_mut()
            .map(|s| s.endpoint(false))
            .or_else(|| boats.output.as_mut().map(vehicles::Cargo::endpoint))
        {
            let Some(debit) = hopper::dropper(
                &slots,
                slot,
                into,
                (face ^ 1) as u8,
                self.registry,
                sim.map_or(hopper::TRANSFER, |s| s.hopper_settings.transfer),
                |candidate| {
                    moves::dispatch(self.events, chunks, pos, at, vehicle.as_ref(), candidate)
                },
            )?
            else {
                return Ok(true);
            };
            if let Some(dest) = dest.as_mut() {
                if !dest.resolve_compost(chunks, at, sim)? {
                    return Ok(true);
                }
                endpoint::write(
                    chunks,
                    &mut staged,
                    &mut signals,
                    &mut changes,
                    at,
                    dest,
                    self,
                )?;
            }
            debit
        } else {
            if !matches!(
                fire(
                    DispenseAction::Pre {
                        slot,
                        item: original.clone()
                    },
                    &source
                ),
                DispenseReply::Allow
            ) {
                return Ok(true);
            }
            let one = ejected_item(original);
            if let Some(farm) = farm.filter(|_| use_specialized && available) {
                use farming::dispense::{Device, Outcome};
                match (Device {
                    pos,
                    face,
                    source: &source,
                    slots: &slots,
                    slot,
                })
                .run(farm, chunks, ground, power, live)?
                {
                    Outcome::Handled => return Ok(true),
                    Outcome::Retry => return Ok(false),
                    Outcome::Fallback(times) => {
                        animations = times;
                        // Glass bottles start OptionalDispenseItemBehavior
                        // with success=false and only set it on filling.
                        if original.id == "minecraft:glass_bottle" {
                            eject_sound = 1001;
                        }
                    }
                }
            }
            if !dropper && original.id == farming::dispense::SHEARS {
                // The optional shears behavior never ejects its selected tool.
                let effects = &chunks[&key].effects;
                effects.level_event(pos, 1001);
                effects.level_event_data(pos, 2000, face as u32);
                return Ok(true);
            }
            let start = farming::dispense::ejection_position(pos, face);
            let spawn_key = chunk(start.map(|coord| coord.floor() as i32));
            if !live.owns(spawn_key)
                || chunks
                    .get(&spawn_key)
                    .is_none_or(|loaded| !loaded.editable || !ground.writable_entities(spawn_key))
            {
                return Ok(false);
            }
            let (_, velocity) = farming::dispense::motion(pos, face)?;
            // The BlockDispenseEvent observes the split source stack,
            // while the published inventory remains unchanged on veto.
            let mut preview = source.clone();
            if sim.is_some_and(|s| s.dispense_events.is_some()) {
                let mut proposed = slots.clone();
                shrink(&mut proposed[slot]);
                grid.write(Arc::make_mut(&mut preview), pos, &proposed, self.registry)?;
            }
            let result = fire(
                DispenseAction::Dispense {
                    item: one.clone(),
                    velocity,
                },
                &preview,
            );
            let approved = match result {
                DispenseReply::Allow => Some((one, velocity)),
                DispenseReply::Cancel | DispenseReply::Launch(_) => None,
                DispenseReply::Replace { item, velocity } => Some((item, velocity)),
            };
            // DefaultDispenseItemBehavior plays both effects even if its
            // execute() was cancelled. PreDispense above bypasses both.
            if let Some((item, velocity)) = approved.filter(|(item, velocity)| {
                item.count == 1
                    && item.map_post_processing().is_none()
                    && crate::drops::stack_limit(item, self.registry).is_ok()
                    && velocity.iter().all(|v| v.is_finite() && v.abs() <= 16.)
                    && (original.id == item.id
                        || !specialized(dropper, farm_available, item, self.registry))
            }) {
                let consume = dropper || original.id == item.id;
                drops = ground.prepare(chunks, ground::Source::Mob(start), vec![item])?;
                drops[0].dispensed(velocity);
                consume
            } else {
                false
            }
        };
        if debit {
            shrink(&mut slots[slot]);
            if !grid.write(
                staged_chunk(chunks, &mut staged, pos),
                pos,
                &slots,
                self.registry,
            )? {
                return Err(crate::protocol::invalid("dispense did not debit source"));
            }
            signals.push(pos);
        }
        if !Arc::ptr_eq(&chunks[&key].chunk.read().unwrap(), &source)
            || staged.keys().any(|key| {
                !live.owns(*key)
                    || !chunks
                        .get(key)
                        .is_some_and(|l| available_in_world(l, in_place_java))
            })
        {
            return Ok(true);
        }
        if !drops.is_empty() && !ground.dispense(drops)
            || boats.changed() && !sim.is_some_and(|s| boats.commit(s, ground))
        {
            return Ok(false);
        }
        publish(chunks, dirty, staged, &signals, &changes);
        for _ in 0..animations {
            chunks[&key].effects.level_event(pos, eject_sound);
            chunks[&key]
                .effects
                .level_event_data(pos, 2000, face as u32);
        }
        Ok(true)
    }
}

#[test]
fn dispenser_and_dropper_eject_unsupported_items_and_fill_locked_storage() -> io::Result<()> {
    use crate::chunk_wire::ChunkIds;
    let directory = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = crate::play::PlaySettings::default();
    let (mut world, executor) = World::open(directory.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        directory.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(
        directory.path(),
        &registry,
        &world,
        None,
    )?);
    world.install_mobs(
        directory.path(),
        registry.clone(),
        crate::play::Roster::default().entities(),
        &settings,
        false,
    )?;
    world.install_circuit(false, 1_000_000, None);
    let (_view, _) = world.watch(CENTER)?;
    let live = world.live.clone();
    let ground = world.ground.clone();
    let dirty = world.dirty.clone();
    let power = world.circuit.clone();
    let sim = world.mobs.clone();
    let treasure = world.treasure.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let context = Context {
            registry: &registry,
            barrel_rows: 3,
            furnaces: None,
            brewing: None,
            events: None,
            pickup_events: None,
        };
        let ground = ground.get().unwrap();
        let power = power.get().unwrap();
        let mut expected = Vec::new();
        for (i, name, grid, item, locked) in [
            (
                0,
                "minecraft:dispenser",
                StorageGrid::DISPENSER,
                "minecraft:axolotl_bucket",
                false,
            ),
            (
                1,
                "minecraft:dropper",
                StorageGrid::DROPPER,
                "minecraft:stone",
                false,
            ),
            (
                2,
                "minecraft:dropper",
                StorageGrid::DROPPER,
                "minecraft:stone",
                true,
            ),
        ] {
            let pos @ [x, y, z] = [40, 65, 37 + i * 2];
            let at = [x + 1, y, z];
            let state = BlockState::new(name)
                .with_property("facing", "east")
                .with_property("triggered", "true");
            let state_id = registry.block_id(&state).unwrap();
            let mut stack = Item::new(item, if i == 0 { 1 } else { 5 })?;
            let mut slots = vec![None; grid.capacity()];
            slots[0] = Some(stack.clone());
            {
                let mut chunk = chunks[&chunk(pos)].chunk.write().unwrap();
                let data = Arc::make_mut(&mut chunk);
                data.set_block(x, y, z, state).map_err(io::Error::other)?;
                assert!(grid.write(data, pos, &slots, &registry)?);
                data.set_block(
                    at[0],
                    at[1],
                    at[2],
                    BlockState::new(if locked {
                        "minecraft:chest"
                    } else {
                        "minecraft:stone"
                    }),
                )
                .map_err(io::Error::other)?;
                if locked {
                    let chest = StorageGrid::SINGLE_CHEST;
                    assert!(chest.write(data, at, &vec![None; chest.capacity()], &registry)?);
                    let mut record = data.tile_record(at, "minecraft:chest")?.clone();
                    record.insert("Lock", Tag::String("fixture".into()));
                    data.replace_tile_record(at, "minecraft:chest", record)?;
                }
            }
            assert!(context.dispense(
                chunks,
                &live,
                ground,
                &dirty,
                &treasure,
                Some(farming::Scheduled {
                    sim: sim.get().unwrap(),
                    flow: None
                }),
                power,
                pos,
                registry.block_state(state_id).unwrap(),
            )?);
            stack.count -= 1;
            assert_eq!(
                grid.read(&chunks[&chunk(pos)].chunk.read().unwrap(), pos, &registry)?[0],
                (stack.count != 0).then(|| stack.clone()),
            );
            stack.count = 1;
            if locked {
                let data = chunks[&chunk(at)].chunk.read().unwrap();
                let chest = StorageGrid::SINGLE_CHEST;
                assert_eq!(chest.read(&data, at, &registry)?[0], Some(stack));
                assert_eq!(chest.lock(&data, at)?, Some(&Tag::String("fixture".into())));
            } else {
                expected.push(stack);
            }
        }
        let found: Vec<_> = ground
            .hook_items(CENTER)
            .iter()
            .flat_map(|group| group.iter().filter_map(|drop| drop.item().cloned()))
            .collect();
        assert_eq!(found.len(), expected.len());
        for stack in &expected {
            assert_eq!(
                found.iter().filter(|item| *item == stack).count(),
                expected.iter().filter(|item| *item == stack).count()
            );
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

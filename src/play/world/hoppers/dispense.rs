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

// Only run DefaultDispenseItemBehavior for items without a specialized
// action. SulfurCubeBlockDispenseItemBehavior falls back to this path in
// worlds without sulfur cubes. Droppers always use the default behavior.
fn ordinary(registry: &RegistrySnapshot, item: &Item) -> bool {
    let Some(name) = item.id.strip_prefix("minecraft:") else {
        return false;
    };
    !matches!(
        name,
        "arrow"
            | "tipped_arrow"
            | "spectral_arrow"
            | "egg"
            | "blue_egg"
            | "brown_egg"
            | "snowball"
            | "experience_bottle"
            | "splash_potion"
            | "lingering_potion"
            | "firework_rocket"
            | "fire_charge"
            | "wind_charge"
            | "armor_stand"
            | "chest"
            | "bucket"
            | "flint_and_steel"
            | "bone_meal"
            | "tnt"
            | "wither_skeleton_skull"
            | "carved_pumpkin"
            | "glass_bottle"
            | "glowstone"
            | "shears"
            | "brush"
            | "honeycomb"
            | "potion"
            | "minecart"
    ) && !name.ends_with("_boat")
        && !name.ends_with("_raft")
        && !name.ends_with("_minecart")
        && !name.ends_with("_spawn_egg")
        && (!name.ends_with("_bucket") || name == "milk_bucket")
        && !item.is_shulker_box()
        && registry
            .id("minecraft:item", &item.id)
            .and_then(|id| registry.item_metadata(id))
            .is_some_and(|meta| meta.equipment_slot.is_none())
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
        let at @ [x, y, z] = offset(pos, face);
        let Some(target) = chunks
            .get_mut(&chunk(at))
            .filter(|l| live.owns(chunk(at)) && l.editable && (!l.copied || in_place_java))
        else {
            return Ok(true);
        };
        if !available_in_world(target, in_place_java) {
            return Ok(false);
        }
        let mut dest = None;
        let mut boats = vehicles::Search::default();
        if dropper {
            let block = target.chunk.read().unwrap().block(x, y, z).cloned();
            if let Some(pair) = block.as_ref().and_then(|s| ChestPair::from_half(at, s)) {
                let other = chunk(pair.partner(at).unwrap());
                let Some(partner) = chunks
                    .get(&other)
                    .filter(|l| live.owns(other) && l.editable && (!l.copied || in_place_java))
                else {
                    return Ok(true);
                };
                if !available_in_world(partner, in_place_java) {
                    return Ok(false);
                }
            }
            dest = match endpoint::load_in_world(chunks, at, self, in_place_java) {
                Ok(value) => value,
                Err(waiting) => {
                    let Some(state) = waiting.open(chunks, at, self, ground, dirty)? else {
                        return Ok(true);
                    };
                    // Either half can be in the dropper's chunk.
                    source = chunks[&key].chunk.read().unwrap().clone();
                    Some(state)
                }
            };
            if dest.is_none() {
                // Never eject through a locked, malformed, or unsupported
                // inventory as if the block had been empty air.
                if block.as_ref().is_some_and(|b| {
                    *b.name() == "minecraft:composter"
                        || self
                            .registry
                            .chunk_metadata(b)
                            .is_none_or(|m| m.has_block_entity)
                }) {
                    return Ok(true);
                }
                if let Some(sim) = sim {
                    boats.output = vehicles::find(sim, live, chunks, self.registry, at)?;
                }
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
            let original = slots[slot].as_ref().unwrap();
            let specialized = !dropper && farming::dispense::supported(original, self.registry);
            if !dropper && !specialized && !ordinary(self.registry, original) {
                return Ok(true);
            }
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
            let mut one = original.clone();
            one.count = 1;
            if specialized {
                use farming::dispense::{Device, Outcome};
                let Some(farm) = farm else { return Ok(true) };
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
            let (start, velocity) = farming::dispense::motion(pos, face)?;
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
                DispenseReply::Cancel => None,
                DispenseReply::Replace { item, velocity } => Some((item, velocity)),
            };
            // DefaultDispenseItemBehavior plays both effects even if its
            // execute() was cancelled. PreDispense above bypasses both.
            if let Some((item, velocity)) = approved.filter(|(item, velocity)| {
                item.count == 1
                    && item.map_post_processing().is_none()
                    && crate::drops::stack_limit(item, self.registry).is_ok()
                    && velocity.iter().all(|v| v.is_finite() && v.abs() <= 16.)
                    && (dropper || original.id == item.id || ordinary(self.registry, item))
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
            grid.write(
                staged_chunk(chunks, &mut staged, pos),
                pos,
                &slots,
                self.registry,
            )?;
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

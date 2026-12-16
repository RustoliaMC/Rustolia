//! A scheduled craft uses the same writable endpoints and checkpoint
//! fence as a dropper. Each result or remainder has its own transfer
//! event, and any unaccepted part leaves the machine as a loose stack.
use super::*;
use crate::chunk::ChestPair;
use crate::crafting::RecipeBook;
use crate::hopper::MoveCandidate;
use crate::maps::MapStore;
use crate::player_data::Item;

fn facing(state: &crate::registry::BlockState) -> Option<usize> {
    let front = state
        .pairs()
        .find(|(key, _)| *key == "orientation")?
        .1
        .split_once('_')?
        .0;
    ["down", "up", "north", "south", "west", "east"]
        .iter()
        .position(|&d| d == front)
}

impl Context<'_> {
    /// False retains the pulse across a transient write/checkpoint fence.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::play::world) fn craft(
        &self,
        chunks: &mut Chunks,
        live: &Arc<TickWorld>,
        ground: &ground::Ground,
        dirty: &Dirty,
        sim: Option<&mobs::Simulation>,
        pos: Pos,
        state: &crate::registry::BlockState,
        recipes: Option<&RecipeBook>,
        maps: Option<&MapStore>,
    ) -> io::Result<bool> {
        let key = chunk(pos);
        let in_place_java = ground.in_place_java;
        let Some(source) = chunks
            .get(&key)
            .filter(|l| available_in_world(l, in_place_java) && live.owns(key))
        else {
            return Ok(true);
        };
        let mut original = source.chunk.read().unwrap().clone();
        let Ok(mut crafter) = original.crafter(pos, self.registry) else {
            return Ok(true);
        };
        let Some(face) = facing(state) else {
            return Ok(true);
        };
        let at @ [x, y, z] = crate::redstone::offset(pos, face);
        let Some(book) = recipes else { return Ok(true) };
        // Keep map sources alive over preview and post-processing so that
        // owner ticks cannot perform a cold read or initiate disk I/O.
        let pins = maps.and_then(|maps| {
            crafter
                .slots
                .iter()
                .flatten()
                .filter_map(Item::map_id)
                .map(|id| maps.loaded(id))
                .collect::<Option<Vec<_>>>()
        });
        let maps = maps.filter(|_| pins.is_some());
        let Some(mut craft) = book.preview(&crafter.slots, self.registry, maps)? else {
            source.effects.level_event(pos, 1050);
            return Ok(true);
        };
        let Some(target) = chunks
            .get(&chunk(at))
            .filter(|l| live.owns(chunk(at)) && l.editable && (!l.copied || in_place_java))
        else {
            return Ok(true);
        };
        if !available_in_world(target, in_place_java) || ground.hoppers_paused() {
            return Ok(false);
        }
        let block = target.chunk.read().unwrap().block(x, y, z).cloned();
        if let Some(pair) = block.as_ref().and_then(|b| ChestPair::from_half(at, b)) {
            let other = chunk(pair.partner(at).unwrap());
            let Some(half) = chunks
                .get(&other)
                .filter(|l| live.owns(other) && l.editable && (!l.copied || in_place_java))
            else {
                return Ok(true);
            };
            if !available_in_world(half, in_place_java) {
                return Ok(false);
            }
        }
        if let Some(callback) = sim.and_then(|s| s.crafter_events.as_ref()) {
            let Some(result) = callback(crate::play::CrafterEvent {
                pos,
                recipe: craft.recipe.clone(),
                crafter: crafter.clone(),
                result: craft.result.clone(),
                owner: live.clone(),
                chunk: original.clone(),
            }) else {
                return Ok(true);
            };
            if result != craft.result {
                if !valid(&result, self.registry) {
                    return Ok(true);
                }
                craft.result = result;
            }
        }
        let mut dest = match endpoint::load_in_world(chunks, at, self, in_place_java) {
            Ok(value) => value,
            Err(waiting) => {
                let Some(target) = waiting.open(chunks, at, self, ground, dirty)? else {
                    return Ok(true);
                };
                // A deferred chest half can share the crafter's chunk.
                original = chunks[&key].chunk.read().unwrap().clone();
                Some(target)
            }
        };
        let mut boats = vehicles::Search::default();
        if dest.is_none()
            && let Some(sim) = sim
        {
            boats.output = vehicles::find(sim, live, chunks, self.registry, at)?;
        }
        if !craft.process_map(maps)? || !valid(&craft.result, self.registry) {
            chunks[&key].effects.level_event(pos, 1050);
            return Ok(true);
        }
        drop(pins);
        let (vehicle, _) = boats.listeners(self.events.is_some());
        let mut drops = Vec::new();
        let inputs = crafter.slots.clone();
        for mut item in std::iter::once(craft.result).chain(craft.remainders.into_iter().flatten())
        {
            if let Some(mut into) = dest
                .as_mut()
                .map(|s| s.endpoint(false))
                .or_else(|| boats.output.as_mut().map(vehicles::Cargo::endpoint))
            {
                let reply = moves::craft(
                    self.events,
                    chunks,
                    pos,
                    at,
                    vehicle.as_ref(),
                    MoveCandidate {
                        push: true,
                        amount: item.count,
                        source: &inputs,
                        destination: into.slots(),
                        slot: 0,
                    },
                    &item,
                );
                let cancelled = match reply {
                    InventoryMoveReply::Cancel => true,
                    InventoryMoveReply::Allow | InventoryMoveReply::SkipRemaining => false,
                    InventoryMoveReply::Replace(next) if valid(&next, self.registry) => {
                        item = next;
                        false
                    }
                    InventoryMoveReply::Mirror {
                        source,
                        replacement,
                        cancelled,
                    } => {
                        let next = replacement.unwrap_or(source);
                        if !valid(&next, self.registry) {
                            return Ok(true);
                        }
                        item = next;
                        cancelled
                    }
                    _ => return Ok(true),
                };
                if !cancelled {
                    hopper::insert_stack(
                        &mut into,
                        &mut item,
                        (face ^ 1) as u8,
                        self.registry,
                        sim.map_or(hopper::TRANSFER, |s| s.hopper_settings.transfer),
                    )?;
                }
            }
            if item.count != 0 {
                let (start, velocity) = farming::dispense::motion(pos, face)?;
                let mut batch = ground.prepare(chunks, ground::Source::Mob(start), vec![item])?;
                for drop in &mut batch {
                    drop.dispensed(velocity);
                }
                drops.extend(batch);
            }
        }

        let mut staged = BTreeMap::new();
        let mut signals = Vec::new();
        let mut changes = Vec::new();
        if let Some(dest) = dest.as_mut().filter(|s| s.changed()) {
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
        for slot in &mut crafter.slots {
            if let Some(item) = slot {
                item.count -= 1;
                if item.count == 0 {
                    *slot = None;
                }
            }
        }
        crafter.ticks = 6;
        let data = staged_chunk(chunks, &mut staged, pos);
        let [sx, sy, sz] = pos;
        let next = state
            .pairs()
            .fold(BlockState::new(crate::chunk::CRAFTER), |s, (k, v)| {
                s.with_property(k, if k == "crafting" { "true" } else { v })
            });
        let prior = data
            .set_block(sx, sy, sz, next.clone())
            .map_err(io::Error::other)?;
        let revision = data.block_revision();
        data.set_crafter(pos, &crafter, self.registry)?;
        signals.push(pos);
        if !Arc::ptr_eq(&chunks[&key].chunk.read().unwrap(), &original)
            || staged.keys().any(|k| {
                !live.owns(*k)
                    || !chunks
                        .get(k)
                        .is_some_and(|l| available_in_world(l, in_place_java))
            })
        {
            return Ok(true);
        }
        let ejected = drops.len();
        if (ejected != 0 || boats.changed())
            && !ground.dispense_if(drops, || {
                !boats.changed() || sim.is_some_and(|s| boats.commit(s, ground))
            })
        {
            return Ok(false);
        }
        publish(chunks, dirty, staged, &signals, &changes);
        let loaded = chunks.get_mut(&key).unwrap();
        loaded.circuit.animate_crafter(pos);
        if prior != next {
            loaded.broadcast_at(pos, &prior, &next, false, revision);
            loaded.container_shape_changed(pos);
        }
        for _ in 0..ejected {
            if let Some(sim) = sim {
                sim.players.crafter_crafted(pos, &craft.recipe, &inputs);
            }
            loaded.effects.level_event(pos, 1049);
            loaded.effects.level_event_data(pos, 2010, face as u32);
        }
        Ok(true)
    }
}

fn valid(item: &Item, registry: &RegistrySnapshot) -> bool {
    item.map_post_processing().is_none() && crate::menu::metadata(registry, item).is_ok()
}

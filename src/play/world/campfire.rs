//! CampfireBlock.useItemOn and CampfireBlockEntity.cookTick/cooldownTick.
//! Inventory and ticking are confined to the loaded chunk owner.
use super::*;
use crate::chunk::Campfire;
use crate::chunk_wire::ChunkIds;
use crate::player_data::Item;

type Pos = [i32; 3];

impl World {
    pub(in crate::play) fn use_campfire(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
        slot: &roster::Slot,
        expected: BlockState,
        stack: Item,
    ) -> io::Result<bool> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let center = view.center;
        if !Campfire::block(&expected)
            || self.save.is_copy()
            || !visible(center, key)
            || self.ground.get().is_none()
        {
            return Ok(false);
        }
        let id = slot.id;
        let uuid = slot.profile_id;
        let live = self.live.clone();
        let actors = self.mobs.clone();
        let circuits = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let (Some(loaded), Some(sim)) = (chunks.get(&key), actors.get()) else {
                return claim.respond(false);
            };
            if !loaded.editable
                || loaded.copied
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
                return claim.respond(false);
            }
            let mut data = loaded.chunk.read().unwrap().clone();
            if data.block(x, y, z) != Some(&expected) {
                return claim.respond(false);
            }
            let Ok(mut fire) = data.campfire(pos, &ground.registry) else {
                return claim.respond(false);
            };
            let Some(old_id) = ground.registry.block_id(&expected) else {
                return claim.respond(false);
            };
            let mut state = expected.clone();
            let cooking = if let Some((recipe, result)) = Campfire::recipe(&stack) {
                let Some(index) = fire.slots.iter().position(Option::is_none) else {
                    return claim.respond(false);
                };
                let ticks = if let Some(handler) = &sim.campfire_events {
                    let Some(reply) = handler(CampfireEvent {
                        pos,
                        slot: index,
                        source: stack.clone(),
                        result: Item::new(result, 1)?,
                        recipe: Some(recipe),
                        ticks: 600,
                        start: true,
                        owner: live.clone(),
                        chunk: data.clone(),
                    }) else {
                        return claim.respond(false);
                    };
                    reply.ticks
                } else {
                    600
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
                    return claim.respond(false);
                }
                let Some(expanded) = state.expanded_state(&ground.registry) else {
                    return claim.respond(false);
                };
                state = expanded.with_property("lit", "false");
                if ground.registry.block_id(&state).is_none() {
                    return claim.respond(false);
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
                Ok(true)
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
        let recipe = Campfire::recipe(source);
        let result = match recipe {
            Some((_, result)) => Item::new(result, 1)?,
            None => source.clone(),
        };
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
                recipe: recipe.map(|(id, _)| id),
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
    for (&key, loaded) in chunks.iter_mut() {
        if loaded.copied
            || !loaded.editable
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
    for pos in active {
        if !advance(sim, chunks, ground, power, pos)? {
            let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
            if let Some(positions) = &mut chunks.get_mut(&key).unwrap().campfires {
                positions.retain(|&p| p != pos);
            }
        }
    }
    Ok(())
}

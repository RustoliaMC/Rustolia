//! FlowerPotBlock stores its contents in the block ID. No inventory or
//! block entity survives a swap and only an empty pot accepts a new plant.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::drops::Thrower;
use crate::player_data::Item;

pub(in crate::play) const EMPTY: &str = "minecraft:flower_pot";

pub(in crate::play) fn is_pot(name: &str) -> bool {
    name == EMPTY || name.starts_with("minecraft:potted_")
}

pub(in crate::play) fn potted(registry: &RegistrySnapshot, item: &Item) -> Option<BlockState> {
    // FlowerPotBlock.POTTED_BY_CONTENT is keyed by BlockItem.getBlock().
    let block = registry.placement_state(registry.id("minecraft:item", &item.id)?)?;
    let name = registry
        .block_state(block)?
        .name
        .strip_prefix("minecraft:")?;
    let suffix = match name {
        "azalea" => "azalea_bush",
        "flowering_azalea" => "flowering_azalea_bush",
        _ => name,
    };
    let state = BlockState::new(format!("minecraft:potted_{suffix}"));
    registry.block_id(&state)?;
    Some(state)
}

pub(in crate::play) fn plant(registry: &RegistrySnapshot, state: &BlockState) -> Option<Item> {
    let name = state.name().to_string_lossy();
    let item = match name.strip_prefix("minecraft:potted_")? {
        "azalea_bush" => "azalea",
        "flowering_azalea_bush" => "flowering_azalea",
        other => other,
    };
    let item = Item::new(item, 1).ok()?;
    (potted(registry, &item)?.name() == state.name()).then_some(item)
}

pub(in crate::play) enum Result {
    Changed,
    Cancelled,
    Stale,
}

impl World {
    pub(in crate::play) fn change_flower_pot(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos @ [x, y, z]: [i32; 3],
        expected: &BlockState,
        stack: Item,
        overflow: Option<(Thrower, Option<PlayerControls>)>,
    ) -> io::Result<Result> {
        let center = view.center;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let (player, uuid) = (slot.id, slot.profile_id);
        if !visible(center, key)
            || self.save.is_copy()
            || self.ground.get().is_none()
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, uuid))
        {
            return Ok(Result::Stale);
        }
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let mobs = self.mobs.clone();
        let circuit = self.circuit.clone();
        let expected = expected.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let (Some(loaded), Some(sim)) = (chunks.get(&key), mobs.get()) else {
                return claim.respond(Result::Stale);
            };
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || sim.players.shot_player(player, &live) != Some(uuid)
                || !live.owns(key)
            {
                return claim.respond(Result::Stale);
            }
            let Some(mode) = sim.players.block_user(player, Some(center), pos, 1.) else {
                return claim.respond(Result::Stale);
            };
            let registry = &ground.registry;
            let mut chunk = loaded.chunk.read().unwrap().clone();
            if chunk.block(x, y, z) != Some(&expected)
                || !chunk.bed_space(pos)
                || crate::menu::metadata(registry, &stack).is_err()
            {
                return claim.respond(Result::Stale);
            }
            let placing = *expected.name() == EMPTY;
            let state = if placing && overflow.is_none() {
                let Some(potted) = potted(registry, &stack) else {
                    return claim.respond(Result::Stale);
                };
                potted
            } else if plant(registry, &expected).as_ref() == Some(&stack) {
                BlockState::new(EMPTY)
            } else {
                return claim.respond(Result::Stale);
            };
            if let Some(handler) = &sim.flower_pot_events
                && !handler(FlowerPotEvent {
                    player,
                    pos,
                    stack: stack.clone(),
                    placing,
                    chunk: chunk.clone(),
                    owner: live.clone(),
                })
            {
                return claim.respond(Result::Cancelled);
            }
            let drops = if let Some((who, controls)) = overflow {
                if who.uuid != uuid || mode == GameMode::Creative {
                    return claim.respond(Result::Stale);
                }
                let Some(drops) = ground.overflow(
                    chunks,
                    &sim.players,
                    center,
                    player,
                    (who, controls),
                    stack,
                )?
                else {
                    return claim.respond(Result::Stale);
                };
                drops
            } else {
                Vec::new()
            };
            Arc::make_mut(&mut chunk)
                .set_block(x, y, z, state.clone())
                .map_err(io::Error::other)?;
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                *loaded.chunk.write().unwrap() = chunk;
                dirty.mark(key, loaded);
                if !drops.is_empty() {
                    ground.publish(drops);
                }
                Ok(Result::Changed)
            })?;
            chunks
                .get_mut(&key)
                .unwrap()
                .publish(pos, &expected, &state);
            if let Some(power) = circuit.get() {
                power.notify(chunks, ground, pos, registry.block_id(&expected))?;
                if placing {
                    power.game_event(
                        chunks,
                        pos.map(|n| f64::from(n) + 0.5),
                        "minecraft:block_change",
                        Some(player),
                    );
                }
            }
            Ok(())
        })
    }
}

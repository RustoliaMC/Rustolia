//! ShelfBlock.useItemOn executes each exchange on the owning region. A
//! single receipt hands the hotbar back only after all shelf writes commit.
use super::*;
use crate::chunk::WoodenShelf;
use crate::chunk_wire::ChunkIds;
use crate::player_data::Item;
use crate::redstone;
use std::collections::BTreeMap;

type Pos = [i32; 3];
type Hotbar = [Option<Item>; 9];

fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl World {
    pub(in crate::play) fn swap_wooden_shelf(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: Pos,
        expected: &BlockState,
        hit: (usize, usize),
        mut hotbar: Hotbar,
    ) -> io::Result<Option<(Hotbar, bool)>> {
        let (column, selected) = hit;
        let center = view.center;
        let in_place_java = self.in_place_java();
        if !WoodenShelf::block(expected)
            || column >= 3
            || selected >= 9
            || !visible(center, key(pos))
            || !self.supports_chests()
            || self.ground.get().is_none()
        {
            return Ok(None);
        }
        let (player, uuid) = (slot.id, slot.profile_id);
        let expected = expected.clone();
        let protection = self.spawn_protection.clone();
        let dirty = self.dirty.clone();
        let power = self.circuit.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let registry = &ground.registry;
            let Some(mode) = chunks
                .get(&key(pos))
                .and_then(|c| c.effects.recipients.get())
                .and_then(|players| players.block_user(player, Some(center), pos, 1.))
            else {
                return claim.respond(None);
            };
            let Some(state) = registry
                .block_id(&expected)
                .and_then(|id| registry.block_state(id))
            else {
                return claim.respond(None);
            };
            let powered = redstone::powered(state);
            let chain = if powered {
                redstone::chain::connected_shelves(
                    registry,
                    &|at| {
                        let [x, y, z] = at;
                        let snapshot = chunks.get(&key(at))?.chunk.read().ok()?;
                        registry.block_id(snapshot.block(x, y, z)?)
                    },
                    pos,
                    redstone::direction(state),
                )
            } else {
                vec![pos]
            };
            if chain.len() > 3 {
                return claim.respond(None);
            }
            let mut staged = BTreeMap::new();
            let mut updates = Vec::with_capacity(chain.len());
            let mut exchanged = false;
            let mut sound = "minecraft:block.shelf.multi_swap";
            for (index, &at) in chain.iter().enumerate() {
                let [x, y, z] = at;
                let k = key(at);
                let Some(loaded) = chunks.get(&k).filter(|c| {
                    c.editable && (!c.copied || in_place_java) && c.writing.strong_count() == 0
                }) else {
                    return claim.respond(None);
                };
                if !visible(center, k) || protection.as_ref().is_some_and(|p| p.applies(at, uuid)) {
                    return claim.respond(None);
                }
                let snapshot = staged
                    .entry(k)
                    .or_insert_with(|| loaded.chunk.read().unwrap().clone());
                let Some(current) = snapshot.block(x, y, z).cloned() else {
                    return claim.respond(None);
                };
                if at == pos && current != expected {
                    return claim.respond(None);
                }
                if powered {
                    // Reject partial exchanges when another region owns
                    // the far end or an unloaded neighbor is missing.
                    let part = match (index, chain.len()) {
                        (_, 1) => "unconnected",
                        (0, _) => "left",
                        (i, n) if i + 1 == n => "right",
                        _ => "center",
                    };
                    if !current.property("side_chain").is_some_and(|s| *s == part) {
                        return claim.respond(None);
                    }
                }
                let Ok(mut shelf) = snapshot.wooden_shelf(at, registry) else {
                    return claim.respond(None);
                };
                let event = if powered {
                    let offset = 9 - (chain.len() - index) * 3;
                    for (stored, held) in
                        shelf.slots.iter_mut().zip(&mut hotbar[offset..offset + 3])
                    {
                        exchanged |= stored.is_some() || held.is_some();
                        std::mem::swap(stored, held);
                    }
                    Some("minecraft:entity_interact")
                } else {
                    let held = &mut hotbar[selected];
                    let stored = &mut shelf.slots[column];
                    sound = match (stored.is_some(), held.is_some()) {
                        (true, true) => "minecraft:block.shelf.single_swap",
                        (true, false) => "minecraft:block.shelf.take_item",
                        (false, _) => "minecraft:block.shelf.place_item",
                    };
                    exchanged = stored.is_some() || held.is_some();
                    if mode == GameMode::Creative && stored.is_none() {
                        *stored = held.clone();
                    } else {
                        std::mem::swap(stored, held);
                    }
                    held.as_ref()
                        .is_none_or(crate::consumption::custom::use_vibrations)
                        .then_some("minecraft:item_interact_finish")
                };
                if Arc::make_mut(snapshot)
                    .update_wooden_shelf(at, &shelf, registry)
                    .is_err()
                {
                    return claim.respond(None);
                }
                updates.push((at, current, snapshot.block_revision(), event));
            }
            claim.commit(|| {
                for (k, data) in staged {
                    let loaded = chunks.get_mut(&k).unwrap();
                    *loaded.chunk.write().unwrap() = data;
                    dirty.mark(k, loaded);
                }
                Ok(Some((hotbar, exchanged)))
            })?;
            for (at, block, revision, event) in updates {
                let loaded = chunks.get_mut(&key(at)).unwrap();
                loaded.broadcast_at(at, &block, &block, false, revision);
                loaded.container_changed(at);
                if let (Some(power), Some(event)) = (power.get(), event) {
                    power.game_event(chunks, at.map(|v| f64::from(v) + 0.5), event, None);
                }
            }
            if exchanged && let Some(id) = registry.id("minecraft:sound_event", sound) {
                chunks[&key(pos)].effects.block_sound(pos, id, 1., 1., None);
            }
            Ok(())
        })
    }
}

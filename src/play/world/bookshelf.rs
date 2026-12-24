//! The owner checks both the visible occupied bits and the actual slot.
//! An intervening hopper transfer can change one without changing the other.
use super::*;
use crate::chunk::{SHELF, Shelf};
use crate::chunk_wire::ChunkIds;
use crate::drops::Thrower;
use crate::player_data::Item;

pub(in crate::play) enum ShelfAction {
    Insert(Item),
    Take {
        book: Item,
        overflow: Option<(Thrower, Option<PlayerControls>)>,
    },
}

impl World {
    pub(in crate::play) fn change_shelf(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos @ [x, y, z]: [i32; 3],
        expected: &BlockState,
        index: usize,
        action: ShelfAction,
    ) -> io::Result<bool> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let center = view.center;
        let in_place_java = self.in_place_java();
        let (id, uuid) = (slot.id, slot.profile_id);
        if !visible(center, key)
            || !self.supports_chests()
            || self.ground.get().is_none()
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, uuid))
            || *expected.name() != SHELF
            || index >= Shelf::OCCUPIED.len()
        {
            return Ok(false);
        }
        let taking = matches!(&action, ShelfAction::Take { .. });
        let old = expected.clone();
        let dirty = self.dirty.clone();
        let power = self.circuit.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(loaded) = chunks.get(&key).filter(|c| {
                c.editable && (!c.copied || in_place_java) && c.writing.strong_count() == 0
            }) else {
                return claim.respond(false);
            };
            let Some(players) = loaded.effects.recipients.get() else {
                return claim.respond(false);
            };
            let Some(mode) = players.block_user(id, Some(center), pos, 1.) else {
                return claim.respond(false);
            };
            let registry = &ground.registry;
            let mut snapshot = loaded.chunk.read().unwrap().clone();
            if snapshot.block(x, y, z) != Some(&old) {
                return claim.respond(false);
            }
            let Some(old_id) = registry.block_id(&old) else {
                return claim.respond(false);
            };
            let Ok(mut shelf) = snapshot.shelf(x, y, z, registry) else {
                return claim.respond(false);
            };
            let occupied = old
                .property(Shelf::OCCUPIED[index])
                .is_some_and(|s| *s == "true");
            let mut drops = Vec::new();
            let (replacement, sound) = match action {
                ShelfAction::Insert(book) => {
                    if occupied || book.count != 1 || !shelf.can_place(index, &book, registry) {
                        return claim.respond(false);
                    }
                    let sound = if book.id == "minecraft:enchanted_book" {
                        "minecraft:block.chiseled_bookshelf.insert.enchanted"
                    } else {
                        "minecraft:block.chiseled_bookshelf.insert"
                    };
                    (Some(book), sound)
                }
                ShelfAction::Take { book, overflow } => {
                    if !occupied || shelf.slots[index].as_ref() != Some(&book) {
                        return claim.respond(false);
                    }
                    let sound = if book.id == "minecraft:enchanted_book" {
                        "minecraft:block.chiseled_bookshelf.pickup.enchanted"
                    } else {
                        "minecraft:block.chiseled_bookshelf.pickup"
                    };
                    if let Some((who, controls)) = overflow {
                        if who.uuid != uuid || mode == GameMode::Creative {
                            return claim.respond(false);
                        }
                        let Some(batch) =
                            ground.overflow(chunks, players, center, id, (who, controls), book)?
                        else {
                            return claim.respond(false);
                        };
                        drops = batch;
                    }
                    (None, sound)
                }
            };
            if !matches!(shelf.set_item(index, replacement, registry), Ok(true)) {
                return claim.respond(false);
            }
            let Some(facing) = old.property("facing") else {
                return claim.respond(false);
            };
            let state = shelf.state(&facing.to_string_lossy());
            if registry.block_id(&state).is_none() {
                return claim.respond(false);
            }
            let data = Arc::make_mut(&mut snapshot);
            data.set_block(x, y, z, state.clone())
                .map_err(io::Error::other)?;
            data.set_shelf(x, y, z, &shelf, registry)?;
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                *loaded.chunk.write().unwrap() = snapshot;
                dirty.mark(key, loaded);
                if !drops.is_empty() {
                    ground.publish(drops);
                }
                Ok(true)
            })?;
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.broadcast(pos, &old, &state, false);
            if let Some(sound) = registry.id("minecraft:sound_event", sound) {
                loaded.effects.block_sound(pos, sound, 1., 1., None);
            }
            if let Some(power) = power.get() {
                power.notify(chunks, ground, pos, Some(old_id))?;
                power.block_change(chunks, pos, None, &state);
                if taking {
                    power.block_event(chunks, pos, "minecraft:block_change", uuid, &state);
                }
            }
            Ok(())
        })
    }
}

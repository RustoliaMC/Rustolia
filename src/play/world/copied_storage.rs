//! Only open existing inventories in complete, inline copied chunks.
//! The ability to view a copied block does not grant permission to replace it.
use super::*;

impl StorageGrid {
    pub(super) fn accepts_copy(
        self,
        snapshot: &ChunkData,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> bool {
        // Staged copies only admit the round-trippable inventory subset.
        let Ok(Some((_, fields))) = snapshot.find_block_entity_id(pos, self.entity_id()) else {
            return false;
        };
        if fields.get("Paper.LootableData").is_some()
            || fields
                .get("components")
                .is_some_and(|tag| !matches!(tag, Tag::Compound(values) if values.iter().all(|(key, _)| *key == "minecraft:lock")))
        {
            return false;
        }
        if self.is_shulker() {
            return self.accepts_copied_shulker(snapshot, pos, registry);
        }
        // StorageGrid::read verifies both the block and the block entity ID
        // for every supported finish. Never resolve deferred loot in a copy,
        // or accept malformed, packed or unsupported item records.
        let [x, y, z] = pos;
        *snapshot.status() == "minecraft:full"
            && snapshot
                .block(x, y, z)
                .and_then(|s| registry.chunk_metadata(s))
                .is_some()
            && self.menu_name(snapshot, pos).is_ok()
            && self.read(snapshot, pos, registry).is_ok()
    }
}

impl World {
    /// A read-only external chunk still has a block state and block entities.
    /// Check the owner flag before sending even the first menu snapshot.
    pub(in crate::play) fn storage_snapshot(
        &self,
        view: &View,
        pos: [i32; 3],
    ) -> io::Result<Option<Arc<ChunkData>>> {
        let [x, y, z] = pos;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(registry) = self.registry.clone() else {
            return Ok(None);
        };
        if !visible(view.center, key) {
            return Ok(None);
        }
        if !self.save.is_copy() {
            return Ok(view.chunk(key));
        }
        let rows = self.barrel_rows;
        let furnaces = self.furnaces().cloned();
        let brewing = self.brewing().cloned();
        self.call(view.center, move |chunks| {
            let loaded = chunks.get(&key)?;
            if !loaded.editable {
                return None;
            }
            let snapshot = loaded.chunk.read().unwrap().clone();
            let state = snapshot.block(x, y, z)?;
            // In-place Java storage uses the same locked, loot-aware menu
            // transaction as native terrain. Staged copies remain read-only for loot.
            if !loaded.copied && StorageGrid::loot_grid(state).is_some() {
                return Some(snapshot);
            }
            let accepted = if let Some(grid) = StorageGrid::for_block(state, rows) {
                grid.accepts_copy(&snapshot, pos, &registry)
            } else if *state.name() == crate::chunk::HOPPER {
                snapshot.accepts_copied_hopper(pos, &registry)
            } else if *state.name() == "minecraft:ender_chest" {
                snapshot.accepts_copied_ender(pos, &registry)
            } else if *state.name() == crate::chunk::LECTERN {
                snapshot.copied_lectern(pos, &registry).is_some()
            } else if *state.name() == crate::brewing::STAND {
                brewing.is_some_and(|tables| {
                    snapshot.accepts_copied_brewing_stand(x, y, z, &registry, &tables)
                })
            } else {
                furnaces.is_some_and(|tables| {
                    snapshot.accepts_copied_furnace(x, y, z, &registry, &tables)
                })
            };
            accepted.then_some(snapshot)
        })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

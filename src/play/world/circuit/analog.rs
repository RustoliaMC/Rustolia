//! Signal values that need the owning chunks' block entities. A failed
//! lookup (including an absent partner) must not become a falling edge.
use super::*;
use crate::chunk::ChestPair;

/// Only committed comparator checks receive this channel. The propagation
/// callbacks borrow the owner map immutably, so enqueue inventory changes
/// after they release it. A pending file write also needs a later retry.
#[derive(Default)]
pub(super) struct Changes {
    containers: RefCell<Vec<Pos>>,
    error: RefCell<Option<io::Error>>,
}

impl Changes {
    pub(super) fn finish(self, chunks: &mut Chunks) -> io::Result<bool> {
        let containers = self.containers.into_inner();
        let changed = !containers.is_empty();
        for pos in containers {
            chunks.get_mut(&chunk(pos)).unwrap().container_changed(pos);
        }
        match self.error.into_inner() {
            Some(error) => Err(error),
            None => Ok(changed),
        }
    }
}

impl Simulation {
    pub(super) fn playing(&self, chunks: &Chunks, pos: Pos) -> Option<bool> {
        let loaded = chunks
            .get(&chunk(pos))
            .filter(|l| l.editable && self.allows_chunk(l))?;
        let data = loaded.chunk.read().unwrap();
        Some(data.jukebox(pos, &self.registry).ok()?.ticks.is_some())
    }

    // JukeboxBlockEntity.onSongChanged only notifies direct neighbors.
    // Natural completion neither changes HAS_RECORD nor removes the item.
    pub(in crate::play::world) fn jukebox_stopped(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
    ) -> io::Result<()> {
        if self.playing(chunks, pos) == Some(false) {
            self.apply(chunks, ground, &[Action::SongChanged(pos)], None)?;
        }
        Ok(())
    }

    pub(super) fn analog(
        &self,
        chunks: &Chunks,
        pos @ [x, y, z]: Pos,
        changes: Option<&Changes>,
    ) -> Option<u8> {
        let loaded = chunks.get(&chunk(pos)).filter(|l| l.editable)?;
        let data = loaded.chunk.read().unwrap().clone();
        let state = data.block(x, y, z)?;
        match state.name().to_string_lossy().as_str() {
            "minecraft:comparator" => data.comparator_output(pos).ok(),
            name if command_block::named(name) && self.allows_chunk(loaded) => Some(
                command_block::signal(data.tile_record(pos, command_block::TILE).ok()?),
            ),
            crate::chunk::heart::ID if self.allows_chunk(loaded) => Some(loaded.hearts.signal(pos)),
            crate::chunk::JUKEBOX if self.allows_chunk(loaded) => Some(
                data.jukebox(pos, &self.registry)
                    .ok()?
                    .signal(&self.registry),
            ),
            name @ ("minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor")
                if self.allows_chunk(loaded) =>
            {
                data.sensor_frequency(pos, name).ok()
            }
            crate::redstone::rail::DETECTOR if self.allows_chunk(loaded) => {
                Some(self.mobs.upgrade()?.get()?.rail_signal(chunks, pos))
            }
            crate::chunk::CRAFTER if self.allows_chunk(loaded) => {
                Some(data.crafter(pos, &self.registry).ok()?.signal())
            }
            name if self.allows_chunk(loaded) && crate::chunk::WoodenShelf::named(name) => {
                Some(data.wooden_shelf(pos, &self.registry).ok()?.signal())
            }
            crate::chunk::LECTERN if self.allows_chunk(loaded) => Some(
                data.lectern(x, y, z, &self.registry)
                    .ok()?
                    .comparator_output(),
            ),
            // ChiseledBookShelfBlock reads the last interaction even after
            // the book is removed. Occupancy flags cannot supply this value.
            crate::chunk::SHELF if self.allows_chunk(loaded) => Some(
                data.shelf(x, y, z, &self.registry)
                    .ok()?
                    .comparator_output(),
            ),
            crate::chunk::pot::ID if self.allows_chunk(loaded) => {
                let pot = data.pot(pos, &self.registry).ok()?;
                if pot.roll.is_none() {
                    comparator::fullness(&self.registry, &[pot.item])
                } else {
                    self.deferred_signal(loaded, &data, pos, changes?, |edited| {
                        let pot = edited.pot(pos, &self.registry).ok()?;
                        comparator::fullness(&self.registry, &[pot.item])
                    })
                }
            }
            crate::chunk::hopper::HOPPER if self.allows_chunk(loaded) => comparator::fullness(
                &self.registry,
                &data.hopper(x, y, z, &self.registry).ok()?.slots,
            ),
            "minecraft:brewing_stand" => comparator::fullness(
                &self.registry,
                data.brewing_stand(x, y, z, &self.registry).ok()?.slots(),
            ),
            "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
                comparator::fullness(
                    &self.registry,
                    data.furnace(x, y, z, &self.registry).ok()?.slots(),
                )
            }
            _ => {
                let grid = StorageGrid::for_block(state, self.barrel_rows)?;
                let blocked = |[x, y, z]: Pos| {
                    !self.disable_chest_cat_detection
                        && self.mobs.upgrade().is_some_and(|mobs| {
                            mobs.get().is_some_and(|sim| sim.sitting_cat([x, y, z]))
                        })
                        || !self.reload.get(self.allow_blocked_chests, |s| {
                            s.chests_can_open_with_full_block_above
                        }) && self
                            .read(chunks, [x, y + 1, z])
                            .and_then(|id| self.registry.block_metadata(id))
                            .is_some_and(|m| m.redstone_conductor)
                };
                if !grid.is_barrel()
                    && !grid.is_shulker()
                    && !grid.is_dispenser_menu()
                    && blocked(pos)
                {
                    return Some(0);
                }
                if grid.is_half() {
                    let pair = ChestPair::from_half(pos, state)?;
                    let mut chest = DoubleChest::capture(chunks, pair, &self.registry)?;
                    if blocked(pair.partner(pos)?) {
                        return Some(0);
                    }
                    if let Ok(slots) = chest.slots(&self.registry) {
                        return comparator::fullness(&self.registry, &slots);
                    }
                    let changes = changes?;
                    if !chest.rolls().ok()?.iter().any(Option::is_some) {
                        return None;
                    }
                    match chest.generate_on_owner(
                        chunks,
                        &self.treasure,
                        &self.registry,
                        &self.dirty,
                    ) {
                        Ok(ready) => {
                            changes.containers.borrow_mut().extend(pair.positions());
                            if !ready {
                                return None;
                            }
                        }
                        Err(error) => {
                            if error.kind() != io::ErrorKind::InvalidData {
                                changes.error.borrow_mut().get_or_insert(error);
                            }
                            return None;
                        }
                    }
                    comparator::fullness(&self.registry, &chest.slots(&self.registry).ok()?)
                } else if let Ok(slots) = grid.read(&data, pos, &self.registry) {
                    comparator::fullness(&self.registry, &slots)
                } else if (grid.is_barrel()
                    || matches!(grid, StorageGrid::SINGLE_CHEST | StorageGrid::DISPENSER))
                    && self.allows_chunk(loaded)
                {
                    let changes = changes?;
                    grid.chest_roll(&data, pos).ok().flatten()?;
                    self.deferred_signal(loaded, &data, pos, changes, |edited| {
                        let slots = grid.read(edited, pos, &self.registry).ok()?;
                        comparator::fullness(&self.registry, &slots)
                    })
                } else {
                    None
                }
            }
        }
    }

    fn deferred_signal(
        &self,
        loaded: &Loaded,
        data: &Arc<ChunkData>,
        pos: Pos,
        changes: &Changes,
        read: impl FnOnce(&ChunkData) -> Option<u8>,
    ) -> Option<u8> {
        if loaded.writing.strong_count() != 0 {
            changes.containers.borrow_mut().push(pos);
            return None;
        }
        // The first slot read unpacks the table with no player.
        // Resolve and validate all slots on a private copy before
        // replacing the exact snapshot that supplied the seed.
        let mut edited = (**data).clone();
        match self.treasure.unpack(&mut edited, pos, &self.registry) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(error) => {
                if error.kind() != io::ErrorKind::InvalidData {
                    changes.error.borrow_mut().get_or_insert(error);
                }
                return None;
            }
        }
        let value = read(&edited)?;
        let mut published = loaded.chunk.write().unwrap();
        changes.containers.borrow_mut().push(pos);
        if !Arc::ptr_eq(data, &published) || loaded.writing.strong_count() != 0 {
            return None;
        }
        *published = Arc::new(edited);
        drop(published);
        self.dirty.mark(chunk(pos), loaded);
        Some(value)
    }
}

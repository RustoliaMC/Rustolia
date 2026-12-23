//! Commit a prepared Nether pair or End arrival platform through the
//! ordinary grouped block transaction. No source tick waits for this work.
use super::actions::Decision;
use super::*;
use crate::level::BuiltinDimension;
use crate::play::{PortalCreateEvent, PortalCreateReason};
use crate::portal::{Creation, Edit as Planned};

pub(super) mod copied;
mod defeat;
pub(super) mod end;
mod fight;
mod link;
mod spike;

impl World {
    pub(in crate::play) fn publish_portal(
        &self,
        ready: &PortalSnapshot,
        creation: &Creation,
    ) -> io::Result<bool> {
        if self.dimension() == BuiltinDimension::End || ready.search.is_none() {
            return Ok(false);
        }
        self.publish_destination(ready, creation.frame.min, &creation.edits)
    }

    pub(in crate::play::world) fn publish_destination(
        &self,
        ready: &PortalSnapshot,
        anchor: Pos,
        edits: &[Planned],
    ) -> io::Result<bool> {
        let dimension = self.dimension();
        let is_end = dimension == BuiltinDimension::End;
        let center = cell(anchor);
        if TickWorld::is_worker()
            || !Arc::ptr_eq(&self.live, &ready.live)
            || ready.activation.get().is_some()
            || ready.search.is_some() == is_end
            || edits.len() > 100
            || !ready
                .columns
                .contains(&(center, crate::ticket::FULL_CHUNK_LEVEL))
        {
            return Ok(false);
        }
        let mut positions = HashSet::new();
        let mut known_shape = HashSet::new();
        let mut blocks = Vec::with_capacity(edits.len());
        for edit in edits {
            let name = edit.state.name();
            let valid = match edit.flags {
                3 => *name == "minecraft:air" || *name == "minecraft:obsidian",
                18 => !is_end && *name == "minecraft:nether_portal",
                _ => false,
            };
            if !valid
                || !visible(center, cell(edit.pos))
                || !positions.insert(edit.pos)
                || !dimension.build_range().contains(&edit.pos[1])
                || ready.block(edit.pos).is_none()
            {
                return Ok(false);
            }
            if edit.flags == 18 {
                known_shape.insert(edit.pos);
            }
            blocks.push((edit.pos, edit.state.clone()));
        }

        // Activate without subscribing a player. Retain the same window
        // through handoff so a successful destination cannot retire early.
        let window = self.open_window(center, None, Some(ready))?;
        let area = ready.columns.clone();
        let columns = area.iter().map(|&(p, _)| p).collect();
        let search = ready.search;
        let mut prior = ready.data.clone();
        let empty = ready.empty.clone();
        let handler = self.portal_create_events.clone();
        let owner = self.live.clone();
        let Some(registry) = self.registry.clone() else {
            return Ok(false);
        };
        let dirty = self.dirty.clone();
        let copied = self.staged_copy();
        let mut touched = Vec::new();
        for &(pos, _) in &blocks {
            let key = cell(pos);
            if !touched.contains(&key) {
                touched.push(key);
            }
        }
        let approve = move |chunks: &Chunks| {
            if !owner.owns_portal_columns(&area) {
                return None;
            }
            let mut snapshots = HashMap::new();
            for &(pos, ref state) in &blocks {
                let key = cell(pos);
                let [x, y, z] = pos;
                let loaded = chunks.get(&key)?;
                if !loaded.editable || loaded.copied != copied || loaded.writing.strong_count() != 0
                {
                    return None;
                }
                let current = snapshots
                    .entry(key)
                    .or_insert_with(|| loaded.chunk.read().unwrap().clone());
                let old = current.block(x, y, z)?;
                let meta = registry.chunk_metadata(old)?;
                if !current.bed_space(pos)
                    || prior[&key].block(x, y, z) != Some(old)
                    || meta.has_block_entity
                    || registry.chunk_metadata(state)?.has_block_entity
                    || (copied && state != old && !copied::can_replace(meta, is_end))
                {
                    return None;
                }
            }
            if let Some(search) = search {
                // Another session can finish a portal while these files
                // are loading. Check live and detached dirty chunks again
                // under the same destination owner and file reservations.
                for &(key, _) in area.iter() {
                    if let Some(loaded) = chunks.get(&key) {
                        if loaded.editable {
                            prior.insert(key, loaded.chunk.read().unwrap().clone());
                        }
                    } else if let Some(data) = dirty.pending(key) {
                        prior.insert(key, data.read().unwrap().clone());
                    }
                }
                if !matches!(
                    search.find_in(
                        |key| prior.get(&key).map(Arc::as_ref),
                        |key| empty.contains(&key)
                    ),
                    Ok(None)
                ) {
                    return None;
                }
                // Entity.findOrCreatePortalAsync passes null to PortalForcer,
                // even when the entity using the original portal is a player.
                if let Some(handler) = handler {
                    for &(key, _) in area.iter() {
                        if visible(center, key)
                            && let Some(loaded) = chunks.get(&key)
                            && loaded.editable
                            && loaded.copied == copied
                            && loaded.writing.strong_count() == 0
                        {
                            snapshots
                                .entry(key)
                                .or_insert_with(|| loaded.chunk.read().unwrap().clone());
                        }
                    }
                    let approved = handler(PortalCreateEvent {
                        player: None,
                        reason: PortalCreateReason::NetherPair,
                        dimension,
                        owner,
                        blocks,
                        chunks: snapshots.clone(),
                    })?;
                    for &(pos @ [x, y, z], ref state) in &approved {
                        let current = snapshots.get(&cell(pos))?;
                        let old = current.block(x, y, z)?;
                        let meta = registry.chunk_metadata(old)?;
                        if !dimension.build_range().contains(&y)
                            || !current.bed_space(pos)
                            || meta.has_block_entity
                            || registry.chunk_metadata(state)?.has_block_entity
                            || (copied && state != old && !copied::can_replace(meta, false))
                        {
                            return None;
                        }
                    }
                    return Some(approved);
                }
            }
            Some(blocks)
        };
        let approved = if copied {
            copied::apply(self, center, columns, touched, move |chunks| {
                Ok(approve(chunks).map(|blocks| copied::Plan {
                    blocks,
                    fire: None,
                    result: (),
                }))
            })?
            .is_some()
        } else {
            self.apply_player_patch(center, columns, false, move |patch, chunks| {
                let deny = || Ok(Decision::Return(false));
                let Some(blocks) = approve(chunks) else {
                    return deny();
                };
                for (pos, state) in blocks {
                    let Some(old) = patch.block(pos) else {
                        return deny();
                    };
                    if old == state {
                        continue;
                    }
                    if is_end {
                        end::destroy(patch, pos, &old)?;
                    }
                    if !patch.set(pos, state)? {
                        return deny();
                    }
                    if known_shape.contains(&pos) {
                        patch
                            .batch
                            .portal_known_shape
                            .push(patch.batch.edits.len() - 1);
                    }
                }
                Ok(Decision::Publish(true))
            })?
        };
        if approved {
            let _ = ready.activation.set(window);
        }
        Ok(approved)
    }
}

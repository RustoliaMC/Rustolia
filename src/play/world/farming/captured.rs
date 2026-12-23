//! CapturedBlockState placement for trees and player fertilization. Each
//! dispatch sees the pre-change world and one ordered list of proposals.
use super::*;

#[cfg(test)]
mod comparison;

pub(super) struct Tree {
    feature: &'static str,
    changes: Vec<GrowthChange>,
    reset: bool,
    pub(super) destroyed: Vec<Pos>,
}

impl Patch<'_> {
    fn approve_growth(
        &self,
        pos: Pos,
        player: Option<[u8; 16]>,
        feature: Option<&str>,
        changes: Vec<GrowthChange>,
        before: impl Fn(ChunkPos) -> Option<Arc<ChunkData>>,
    ) -> Option<Vec<GrowthChange>> {
        let Some(handler) = &self.sim.growth_events else {
            return Some(changes);
        };
        let owner = self.sim.owner.upgrade()?;
        let mut chunks = HashMap::new();
        let mut captured = HashMap::with_capacity(changes.len());
        for (at, state) in &changes {
            captured.insert(*at, *state.name() == "minecraft:bee_nest");
        }
        for key in std::iter::once(pos)
            .chain(captured.keys().copied())
            .map(cell)
        {
            if let std::collections::hash_map::Entry::Vacant(slot) = chunks.entry(key) {
                if !owner.owns(key) || self.writing.contains(&key) {
                    return None;
                }
                slot.insert(before(key)?);
            }
        }
        let root = cell(pos);
        for dx in -1..=1 {
            for dz in -1..=1 {
                let key = ChunkPos::new(root.x + dx, root.z + dz);
                if owner.owns(key)
                    && !self.writing.contains(&key)
                    && self.terrain.contains_key(&key)
                    && let std::collections::hash_map::Entry::Vacant(slot) = chunks.entry(key)
                    && let Some(data) = before(key)
                {
                    slot.insert(data);
                }
            }
        }
        let editable: HashSet<_> = chunks.keys().copied().collect();
        let approved = handler(GrowthEvent {
            pos,
            player,
            dispenser: self.fertilizing && player.is_none(),
            feature: feature.map(str::to_owned),
            changes,
            chunks,
            owner,
        })?;
        // Check the entire list before applying its first edit. The only
        // supported new block entity is a nest at its original decorator site.
        let mut states = HashMap::with_capacity(approved.len());
        for (at @ [x, y, z], state) in &approved {
            let key = cell(*at);
            if !editable.contains(&key) || !self.sim.dimension.build_range().contains(y) {
                return None;
            }
            let nest = if let Some(&nest) = captured.get(at) {
                nest
            } else {
                let old = before(key)?.block(*x, *y, *z)?.clone();
                if self.registry.chunk_metadata(&old)?.has_block_entity {
                    return None;
                }
                false
            };
            let meta = self.registry.chunk_metadata(state)?;
            if meta.has_block_entity && !(nest && *state.name() == "minecraft:bee_nest") {
                return None;
            }
            // Multiple writes of simple states are applied in order. A nest
            // has one generated block entity tied to the original capture.
            if let Some(previous_entity) = states.insert(*at, meta.has_block_entity)
                && (previous_entity || meta.has_block_entity)
            {
                return None;
            }
        }
        Some(approved)
    }

    fn place_capture(
        &mut self,
        changes: Vec<GrowthChange>,
        notify_y: Option<i32>,
    ) -> io::Result<()> {
        for (pos, state) in changes {
            // ServerLevel.checkCapturedTreeStateForObserverNotify repeats
            // physics on the trigger layer. Include listener replacements
            // in the same ordered group, without notifying them twice.
            // UPDATE_KNOWN_SHAPE suppresses the replay.
            let restore = notify_y == Some(pos[1]);
            if !restore || self.block(pos).as_ref() != Some(&state) {
                let nest = *state.name() == "minecraft:bee_nest";
                if !self.set_inner(pos, state, nest)? {
                    continue;
                }
                if nest {
                    self.batch.nests.push(pos);
                }
            }
            if restore {
                self.batch.restored_shapes.push(pos);
            }
        }
        Ok(())
    }

    pub(super) fn grow_tree(
        &mut self,
        trigger: Pos,
        feature: &'static str,
        changes: Vec<GrowthChange>,
        reset: bool,
    ) -> io::Result<bool> {
        if self.fertilizing && (reset || self.sim.growth_events.is_some()) {
            // Preserve even proposed writes that restore the current state.
            // ItemStack.useOn dispatches both events before applying any of
            // them, including when an obstruction prevented the tree.
            self.pending_tree = Some(Tree {
                feature,
                changes,
                reset,
                destroyed: Vec::new(),
            });
        } else {
            let Some(changes) = self.approve_growth(trigger, None, Some(feature), changes, |key| {
                self.terrain.get(&key).cloned()
            }) else {
                return Ok(false);
            };
            self.place_capture(changes, reset.then_some(trigger[1]))?;
        }
        Ok(true)
    }

    pub(super) fn edits_allowed(&self, allowed: impl Fn(Pos) -> bool) -> bool {
        // Captures do not yet have batch edits. Check their original positions
        // too, before a listener can see or edit the proposals.
        self.batch.edits.iter().all(|edit| allowed(edit.pos))
            && self
                .pending_bamboo
                .iter()
                .chain(self.pending_tree.iter().flat_map(|tree| &tree.changes))
                .all(|(at, _)| allowed(*at))
    }

    pub(super) fn approve_fertilization(
        &mut self,
        chunks: &Chunks,
        pos: Pos,
        uuid: [u8; 16],
    ) -> io::Result<bool> {
        self.approve_meal(chunks, pos, Some(uuid))
    }

    pub(super) fn approve_meal(
        &mut self,
        chunks: &Chunks,
        pos: Pos,
        player: Option<[u8; 16]>,
    ) -> io::Result<bool> {
        if !self.pending_bamboo.is_empty() {
            let changes = std::mem::take(&mut self.pending_bamboo);
            let Some(approved) = self.approve_growth(pos, player, None, changes, |key| {
                self.terrain.get(&key).cloned()
            }) else {
                return Ok(false);
            };
            for (at, state) in approved {
                // The lower leaf edits may include the clicked stalk itself.
                // Replaying a same-state write there still wakes observers.
                if at[1] == pos[1] {
                    self.batch.restored_shapes.push(at);
                    if self.block(at).as_ref() == Some(&state) {
                        bamboo::support::propagate(self, at)?;
                        continue;
                    }
                }
                bamboo::place(self, at, state)?;
            }
            return Ok(true);
        }
        if let Some(Tree {
            feature,
            changes,
            reset,
            destroyed,
        }) = self.pending_tree.take()
        {
            let Some(approved) = self.approve_growth(pos, player, Some(feature), changes, |key| {
                self.terrain.get(&key).cloned()
            }) else {
                return Ok(false);
            };
            // HugeFungusFeature clears replaceable plants even at some
            // fringe positions where no wart is placed. Publish their loot
            // only for approved removals, once per original position.
            for at in destroyed {
                if let Some(old) = self.block(at)
                    && approved.iter().any(|(p, new)| *p == at && *new != old)
                    && destination::end::destroy(self, at, &old).is_err()
                {
                    return Ok(false);
                }
            }
            self.place_capture(approved, reset.then_some(pos[1]))?;
            return Ok(true);
        }
        if self.sim.growth_events.is_none() || self.batch.edits.is_empty() {
            return Ok(true);
        }
        // Keep the first insertion order and the last state at each position.
        let mut changes: Vec<GrowthChange> = Vec::with_capacity(self.batch.edits.len());
        let mut indices = HashMap::new();
        for edit in &self.batch.edits {
            let i = *indices.entry(edit.pos).or_insert(changes.len());
            if i == changes.len() {
                changes.push((edit.pos, edit.new.clone()));
            } else {
                changes[i].1 = edit.new.clone();
            }
        }
        let before = |key| Some(chunks.get(&key)?.chunk.read().unwrap().clone());
        let Some(approved) = self.approve_growth(pos, player, None, changes, before) else {
            return Ok(false);
        };
        if approved.len() == self.batch.edits.len()
            && approved
                .iter()
                .zip(&self.batch.edits)
                .all(|((at, state), edit)| *at == edit.pos && state == &edit.new)
        {
            return Ok(true);
        }
        // This patch is private to one player use. Rebuild it from the owner
        // snapshots so a removed write leaves no revision, alert or nest.
        let affected: HashSet<_> = self.batch.edits.drain(..).map(|e| cell(e.pos)).collect();
        for key in affected {
            self.terrain.insert(key, before(key).unwrap());
        }
        self.batch.nests.clear();
        self.batch.notify_neighbors.clear();
        self.place_capture(approved, Some(pos[1]))?;
        Ok(true)
    }
}

#[test]
fn captured_growth_places_additions_and_replacements_in_listener_order() -> io::Result<()> {
    use super::dispense::tests::world;
    const ROOT: Pos = [40, 67, 40];
    const REMOVED: Pos = [40, 68, 40];
    const ADDED: Pos = [41, 67, 40];

    let dir = tempfile::tempdir()?;
    let (world, executor, _, _) = world(
        dir.path(),
        PlaySettings {
            growth_events: Some(Arc::new(|mut event| {
                assert_eq!(event.changes.len(), 2);
                event.changes.remove(1);
                event.changes[0] = (ROOT, BlockState::new("minecraft:dirt"));
                event
                    .changes
                    .insert(0, (ADDED, BlockState::new("minecraft:obsidian")));
                event
                    .changes
                    .push((ADDED, BlockState::new("minecraft:stone")));
                Some(event.changes)
            })),
            ..Default::default()
        },
    )?;
    let (view, _) = world.watch(CENTER)?;
    let (mobs, ground) = (world.mobs.clone(), world.ground.clone());
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let mut patch = Patch::new(mobs.get().unwrap(), chunks, ground.get().unwrap());
        let old_removed = patch.block(REMOVED).unwrap();
        assert!(patch.grow_tree(
            ROOT,
            "minecraft:oak",
            vec![
                (ROOT, BlockState::new("minecraft:stone")),
                (REMOVED, BlockState::new("minecraft:stone")),
            ],
            false
        )?);
        assert_eq!(patch.block(ROOT), Some(BlockState::new("minecraft:dirt")));
        assert_eq!(patch.block(ADDED), Some(BlockState::new("minecraft:stone")));
        assert_eq!(patch.block(REMOVED), Some(old_removed));
        assert!(
            patch
                .batch
                .edits
                .iter()
                .map(|e| e.pos)
                .eq([ADDED, ROOT, ADDED])
        );
        Ok(())
    })??;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

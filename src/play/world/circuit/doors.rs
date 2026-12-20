//! Door halves always share a column. Keep the two palette edits under one
//! snapshot swap and send the corresponding revisions as one watcher batch.
use super::*;

pub(in crate::play::world) struct DoorEdit {
    pub(in crate::play::world) pos: Pos,
    pub(in crate::play::world) previous: BlockState,
    pub(in crate::play::world) state: BlockState,
    revision: u64,
}

impl DoorEdit {
    pub(in crate::play::world) fn stage(
        data: &mut ChunkData,
        pos: Pos,
        state: BlockState,
    ) -> io::Result<Self> {
        let [x, y, z] = pos;
        let previous = data
            .set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        Ok(Self {
            pos,
            previous,
            state,
            revision: data.block_revision(),
        })
    }

    pub(in crate::play::world) fn publish(
        &self,
        loaded: &mut Loaded,
        pos: Pos,
        previous: &BlockState,
        state: &BlockState,
        revision: u64,
    ) {
        let mut batch = watchers::Publication::new(2);
        batch.push(loaded, pos, previous, state, false, revision);
        batch.push(
            loaded,
            self.pos,
            &self.previous,
            &self.state,
            false,
            self.revision,
        );
        batch.finish();
    }
}

/// Test both cells with the same item context in the preview and the
/// transaction. The signal solver checks the base replaceable flag, so
/// expose a replaceable override (such as a sculk vein) as empty space.
fn place_halves(
    view: &Signals<'_>,
    pos: Pos,
    item: &str,
    yaw: f32,
    hit: [f64; 2],
) -> Option<[u32; 2]> {
    let read = |at| {
        let id = (view.read)(at)?;
        if at == pos || at == crate::redstone::offset(pos, 1) {
            if !farming::can_replace_id(view.registry, id, item) {
                return None;
            }
            if !view.registry.block_metadata(id)?.replaceable {
                return view.registry.default_block_state("minecraft:air");
            }
        }
        Some(id)
    };
    door::placement(
        &Signals {
            read: &read,
            ..*view
        },
        pos,
        item,
        yaw,
        hit,
    )
}

impl World {
    pub(in crate::play) fn door_placement(
        &self,
        view: &View,
        pos: Pos,
        item: &str,
        yaw: f32,
        hit: [f64; 2],
    ) -> Option<BlockState> {
        let power = self.circuit.get()?;
        let read = |p: Pos| {
            if !(-64..320).contains(&p[1]) {
                return power.registry.default_block_state("minecraft:air");
            }
            power.registry.block_id(&view.block(p)?)
        };
        let analog = |p| view.chunk(chunk(p))?.comparator_output(p).ok();
        let [lower, _] = place_halves(&power.signals(&read, &analog), pos, item, yaw, hit)?;
        Some(power.state(lower))
    }
}

impl Simulation {
    /// DoorBlock.setOpen can also close a powered door. An edge will
    /// subsequently update both halves through the usual signal path.
    pub(in crate::play::world) fn villager_door(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        open: bool,
    ) -> io::Result<bool> {
        let read = |p| self.read(chunks, p);
        let Some([(_, id), _]) = door::pair(&self.signals(&read, &self.preview(chunks)), pos)
        else {
            return Ok(false);
        };
        let state = self.registry.block_state(id).unwrap();
        if !door::mob_interactable(&state.name) || door::upper(state) {
            return Ok(false);
        }
        if door::open(state) != open {
            self.apply(chunks, ground, &[Action::Use(pos)], None)?;
        }
        Ok(self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
            .is_some_and(|state| door::mob_interactable(&state.name) && door::open(state) == open))
    }

    // World::modify staged the clicked block on a private clone. Check the
    // original column again before listeners or inventory changes can run.
    pub(in crate::play::world) fn prepare_door(
        &self,
        chunks: &Chunks,
        edited: &mut ChunkData,
        pos: Pos,
        old: &BlockState,
        new: &BlockState,
        placement: Option<&BlockPlacement>,
    ) -> Option<DoorEdit> {
        let loaded = chunks.get(&chunk(pos))?;
        if !self.allows_chunk(loaded) || !loaded.editable || loaded.writing.strong_count() != 0 {
            return None;
        }
        let read = |p| self.read(chunks, p);
        let analog = self.preview(chunks);
        let view = self.signals(&read, &analog);
        let (other, state) = if kind(&new.name().to_string_lossy()) == Kind::Door {
            let placement = placement?;
            let (yaw, hit) = placement.door?;
            let [lower, upper] = place_halves(&view, pos, &placement.item.id, yaw, hit)?;
            if lower != self.registry.block_id(new)? {
                return None;
            }
            (crate::redstone::offset(pos, 1), self.state(upper))
        } else {
            let [_, (other, _)] = door::pair(&view, pos)?;
            (other, BlockState::new("minecraft:air"))
        };
        let original = loaded.chunk.read().unwrap();
        // Both are plain palette cells, just like a bed. Reject unexpected
        // block entity NBT even in an otherwise replaceable upper cell.
        if !original.bed_space(pos)
            || !original.bed_space(other)
            || original.block(pos[0], pos[1], pos[2]) != Some(old)
        {
            return None;
        }
        DoorEdit::stage(edited, other, state).ok()
    }

    // Action::Use, power edges and support loss each emit adjacent Set
    // effects. A malformed orphan can also be cleared by a single Set.
    pub(super) fn write_door(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        old: &crate::registry::BlockState,
        id: u32,
        states: &mut HashMap<Pos, u32>,
    ) -> io::Result<Option<(Pos, u32)>> {
        let other = door::other(pos, old);
        let second = states.get(&other).copied().filter(|_| {
            self.read(chunks, other)
                .and_then(|id| self.registry.block_state(id))
                .is_some_and(|s| s.name == old.name && door::upper(s) != door::upper(old))
        });
        let removal = self.registry.block_metadata(id).unwrap().is_air;
        let drops = if removal
            && (!door::upper(old) || second.is_some())
            && self.time.as_ref().is_none_or(|t| t.rules().block_drops)
        {
            let lower = if door::upper(old) { other } else { pos };
            ground.prepare(
                chunks,
                ground::Source::Block(lower),
                vec![Item::new(&old.name, 1)?],
            )?
        } else {
            Vec::new()
        };
        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
        let mut removed = None;
        if let Some(next) = second {
            states.remove(&other);
            // Both reads above verified the palettes. Mutate them under
            // one lock, cloning only if another reader holds the snapshot.
            let (first, second) = {
                let mut snapshot = loaded.chunk.write().unwrap();
                let data = Arc::make_mut(&mut snapshot);
                let first = DoorEdit::stage(data, pos, self.state(id))?;
                let second = DoorEdit::stage(data, other, self.state(next))?;
                (first, second)
            };
            if removal {
                removed = self
                    .registry
                    .block_id(&second.previous)
                    .map(|id| (other, id));
            }
            second.publish(loaded, pos, &first.previous, &first.state, first.revision);
            self.dirty.mark(chunk(pos), loaded);
        } else {
            self.write(loaded, pos, id)?;
        }
        if !drops.is_empty() {
            ground.publish(drops);
        }
        Ok(removed)
    }
}

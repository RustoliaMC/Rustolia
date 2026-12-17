//! World::modify has staged the clicked half. Add the connected half to
//! the same transaction, holding a second writer only across chunk seams.
use super::*;
use crate::chunk::Bed;
use crate::chunk_wire::ChunkIds;

fn key([x, _, z]: [i32; 3]) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn snapshot(chunks: &Chunks, pos: [i32; 3]) -> Option<Arc<ChunkData>> {
    let loaded = chunks.get(&key(pos))?;
    if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
        return None;
    }
    let current = loaded.chunk.read().unwrap().clone();
    // AbstractBedBlock has no block entity. Never erase unrelated NBT.
    current.bed_space(pos).then_some(current)
}

pub(super) struct PartnerEdit {
    pub(super) pos: [i32; 3],
    pub(super) previous: BlockState,
    state: BlockState,
    other: Option<(Box<ChunkData>, Arc<()>)>,
}

pub(super) enum PistonPair {
    Unavailable,
    Separate,
    Paired(PartnerEdit),
}

impl PartnerEdit {
    pub(super) fn prepare(
        chunks: &mut Chunks,
        edited: &mut ChunkData,
        source: [i32; 3],
        old: &BlockState,
        new: &BlockState,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Self>> {
        // Replacing a bed with another bed could involve three positions
        // or rewrite just one half of a pair. Neither is a two-block edit.
        let placing = Bed::is_pair(&new.name().to_string_lossy());
        if placing == Bed::is_pair(&old.name().to_string_lossy()) {
            return Ok(None);
        }
        let Some(bed) = Bed::from_half(source, if placing { new } else { old }) else {
            return Ok(None);
        };
        if placing && (source != bed.foot || bed.occupied || !registry.is_air(old)) {
            return Ok(None);
        }
        let Some(pos) = bed.partner(source) else {
            return Ok(None);
        };
        let [sx, sy, sz] = source;
        let Some(original) = snapshot(chunks, source) else {
            return Ok(None);
        };
        if edited.pos() != key(source)
            || original.block(sx, sy, sz) != Some(old)
            || edited.block(sx, sy, sz) != Some(new)
            || registry.block_id(old).is_none()
            || registry.block_id(new).is_none()
        {
            return Ok(None);
        }

        let [x, y, z] = pos;
        let Some(current) = snapshot(chunks, pos) else {
            return Ok(None);
        };
        let Some(previous) = current.block(x, y, z) else {
            return Ok(None);
        };
        let state = if placing {
            // AbstractBedBlock.setPlacedBy writes the head one step ahead.
            if !registry.is_air(previous) {
                return Ok(None);
            }
            let [_, head] = bed.states();
            head
        } else {
            if !bed.matches(pos, previous) {
                return Ok(None);
            }
            BlockState::new("minecraft:air")
        };
        if registry.block_id(previous).is_none() || registry.block_id(&state).is_none() {
            return Ok(None);
        }
        Self::stage(chunks, edited, pos, &current, previous, state)
    }

    /// Manual removal uses the same two-chunk receipt as a bed. Check
    /// direction, extension and material before reserving the second cell.
    /// In particular an orphan head can never mine an unrelated neighbor.
    pub(super) fn piston(
        chunks: &mut Chunks,
        edited: &mut ChunkData,
        source: [i32; 3],
        old: &BlockState,
        registry: &RegistrySnapshot,
        build_range: &std::ops::Range<i32>,
    ) -> io::Result<PistonPair> {
        use crate::redstone::{direction, offset, piston};
        let Some(first) = registry
            .block_id(old)
            .and_then(|id| registry.block_state(id))
        else {
            return Ok(PistonPair::Unavailable);
        };
        let head = first.name == piston::HEAD;
        let dir = direction(first);
        let pos @ [x, y, z] = offset(source, dir ^ usize::from(head));
        if !build_range.contains(&y) {
            return Ok(PistonPair::Separate);
        }
        let Some(original) = snapshot(chunks, source) else {
            return Ok(PistonPair::Unavailable);
        };
        if original.block(source[0], source[1], source[2]) != Some(old) {
            return Ok(PistonPair::Unavailable);
        }
        let Some(loaded) = chunks
            .get(&key(pos))
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
        else {
            return Ok(PistonPair::Unavailable);
        };
        let current = loaded.chunk.read().unwrap().clone();
        let Some(previous) = current.block(x, y, z) else {
            return Ok(PistonPair::Unavailable);
        };
        let Some(second) = registry
            .block_id(previous)
            .and_then(|id| registry.block_state(id))
        else {
            return Ok(PistonPair::Unavailable);
        };
        let (base, arm) = if head {
            (second, first)
        } else {
            (first, second)
        };
        if !piston::base(&base.name)
            || !piston::extended(base)
            || direction(base) != dir
            || !piston::matches_head(arm, base.name == piston::STICKY, dir)
        {
            // A head still in flight validates the base during finalTick.
            // An orphan can be removed without touching its neighbor.
            return Ok(PistonPair::Separate);
        }
        if !current.bed_space(pos) {
            return Ok(PistonPair::Unavailable);
        }
        Ok(Self::stage(
            chunks,
            edited,
            pos,
            &current,
            previous,
            BlockState::new("minecraft:air"),
        )?
        .map_or(PistonPair::Unavailable, PistonPair::Paired))
    }

    fn stage(
        chunks: &mut Chunks,
        edited: &mut ChunkData,
        pos: [i32; 3],
        current: &ChunkData,
        previous: &BlockState,
        state: BlockState,
    ) -> io::Result<Option<Self>> {
        let [x, y, z] = pos;
        let mut second = (key(pos) != edited.pos()).then(|| Box::new(current.clone()));
        let target = second.as_deref_mut().unwrap_or(edited);
        if target.block(x, y, z) != Some(previous) {
            return Ok(None);
        }
        let previous = target
            .set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        let other = second.map(|chunk| (chunk, chunks.get_mut(&key(pos)).unwrap().begin_write()));
        Ok(Some(Self {
            pos,
            previous,
            state,
            other,
        }))
    }

    pub(super) fn extra(&self) -> Option<&ChunkData> {
        self.other.as_ref().map(|(chunk, _)| chunk.as_ref())
    }

    pub(super) fn publish(self, chunks: &mut Chunks) {
        let loaded = chunks
            .get_mut(&key(self.pos))
            .expect("view pins both blocks");
        if let Some((chunk, _token)) = self.other {
            loaded.replace(Arc::new(*chunk));
        }
        // For a shared chunk the source already published its earlier
        // revision. Its installed snapshot carries this second revision.
        loaded.publish(self.pos, &self.previous, &self.state);
    }
}

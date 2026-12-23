//! The captured BlockPlaceEvent is for fire. Only after its approval does
//! BaseFireBlock.onPlace look for a frame and offer PortalCreateEvent.
use super::*;
use crate::level::BuiltinDimension;
use crate::play::{PortalCreateEvent, PortalCreateEvents, PortalCreateReason};
use crate::portal::{Axis, Frame, Unavailable};

pub(super) fn scan(patch: &Patch<'_>, pos: Pos) -> Result<Option<Frame>, Unavailable> {
    if patch.sim.dimension == BuiltinDimension::End {
        return Ok(None);
    }
    // The ignition target is known air. PortalShape treats that and fire
    // identically, so this preflight also determines the onPlace shape.
    crate::portal::find_empty(pos, Axis::X, patch.sim.dimension.build_range(), |p| {
        if patch.writing.contains(&cell(p)) {
            return None;
        }
        patch.block(p)
    })
}

// BlockStateListPopulator removes repeated keys before reinserting them.
// This leaves the full bottom row, both sides per layer and the top row.
// X builds west from its eastern corner, Z south from the northern one.
fn rim(frame: Frame) -> impl Iterator<Item = Pos> {
    let at = move |i: i32, dy: i32| {
        let [x, y, z] = frame.min;
        match frame.axis {
            Axis::X => [x + frame.width - 1 - i, y + dy, z],
            Axis::Z => [x, y + dy, z + i],
        }
    };
    (0..frame.width)
        .map(move |i| at(i, -1))
        .chain((0..frame.height).flat_map(move |h| [at(-1, h), at(frame.width, h)]))
        .chain((0..frame.width).map(move |i| at(i, frame.height)))
}

pub(super) fn writable(
    patch: &Patch<'_>,
    frame: Frame,
    center: ChunkPos,
    owner: &TickWorld,
    allowed: impl Fn(Pos) -> bool,
) -> bool {
    let owned =
        |p| visible(center, cell(p)) && owner.owns(cell(p)) && !patch.writing.contains(&cell(p));
    rim(frame).all(owned)
        && frame.interior().all(|p| {
            owned(p)
                && allowed(p)
                && patch
                    .terrain
                    .get(&cell(p))
                    .is_some_and(|data| data.bed_space(p))
        })
}

pub(super) fn offer(
    terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
    frame: Frame,
    player: Option<[u8; 16]>,
    owner: Arc<TickWorld>,
    dimension: BuiltinDimension,
    handler: PortalCreateEvents,
) -> io::Result<bool> {
    let new = frame.state();
    let mut snapshots = HashMap::new();
    let mut blocks = Vec::new();
    for p in rim(frame).chain(frame.interior()) {
        let column = terrain
            .get(&cell(p))
            .ok_or_else(|| invalid("missing portal column"))?;
        snapshots.entry(cell(p)).or_insert_with(|| column.clone());
        let old = column
            .block(p[0], p[1], p[2])
            .cloned()
            .ok_or_else(|| invalid("missing portal cell"))?;
        blocks.push((
            p,
            if *old.name() == "minecraft:obsidian" {
                old
            } else {
                new.clone()
            },
        ));
    }
    // Cancellation preserves the approved flame, its sound and item use.
    Ok(handler(PortalCreateEvent {
        dimension,
        player,
        reason: PortalCreateReason::Fire,
        blocks,
        chunks: snapshots,
        owner,
    })
    .is_some())
}

pub(super) fn create(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    frame: Frame,
    pos: Pos,
    player: Option<[u8; 16]>,
    owner: Arc<TickWorld>,
    handler: Option<PortalCreateEvents>,
) -> io::Result<()> {
    let new = frame.state();
    if let Some(handler) = handler
        && !offer(
            &patch.terrain,
            frame,
            player,
            owner,
            patch.sim.dimension,
            handler,
        )?
    {
        // BaseFireBlock.onPlace returns even on a creation veto. For a
        // side-lit cell, skip only the initial synthetic support replay,
        // retaining the scheduled survival check and actual neighbor edits.
        if !can_survive(patch, pos) {
            vetoed(patch, pos);
        }
        return Ok(());
    }
    // Level.notifyAndUpdatePhysics does nothing when the captured fire is
    // no longer the final block. Start from the predecessor snapshot so the
    // client sees one ordered set of changes with no temporary flame.
    if !matches!(patch.batch.edits.as_slice(), [edit] if edit.pos == pos) {
        return Err(invalid("unexpected captured edits during portal ignition"));
    }
    let loaded = chunks
        .get(&cell(pos))
        .ok_or_else(|| invalid("missing ignition column"))?;
    patch
        .terrain
        .insert(cell(pos), loaded.chunk.read().unwrap().clone());
    patch.batch.edits.clear();
    patch.batch.portal_ignition = Some(pos);
    for p in frame.interior() {
        if !patch.set(p, new.clone())? {
            return Err(invalid("portal cell changed during ignition"));
        }
    }
    Ok(())
}

pub(in crate::play::world::farming) fn publish(
    chunks: &mut Chunks,
    pos: Pos,
    edits: &[Edit],
) -> io::Result<()> {
    let mut publication = watchers::Publication::known_shape(edits.len());
    for edit in edits {
        let loaded = chunks.get_mut(&cell(edit.pos)).unwrap();
        loaded.farm.leaves.known_portal();
        publication.push(loaded, edit.pos, &edit.old, &edit.new, false, edit.revision);
    }
    publication.finish();
    // FireBlock.onPlace schedules after super even when that call formed
    // the portal. LevelTicks drops the stale request at dispatch.
    schedule::reschedule(chunks, pos)
}

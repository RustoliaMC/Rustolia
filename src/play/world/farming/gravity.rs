//! FallingBlock.onPlace and updateShape are both scheduled two ticks out.
//! Recheck the live block below at dispatch, including a repaired floor.
use super::*;

pub(super) const IDS: [&str; 22] = [
    "minecraft:sand",
    "minecraft:red_sand",
    "minecraft:gravel",
    crate::chunk::brush::SAND,
    crate::chunk::brush::GRAVEL,
    "minecraft:dragon_egg",
    "minecraft:white_concrete_powder",
    "minecraft:orange_concrete_powder",
    "minecraft:magenta_concrete_powder",
    "minecraft:light_blue_concrete_powder",
    "minecraft:yellow_concrete_powder",
    "minecraft:lime_concrete_powder",
    "minecraft:pink_concrete_powder",
    "minecraft:gray_concrete_powder",
    "minecraft:light_gray_concrete_powder",
    "minecraft:cyan_concrete_powder",
    "minecraft:purple_concrete_powder",
    "minecraft:blue_concrete_powder",
    "minecraft:brown_concrete_powder",
    "minecraft:green_concrete_powder",
    "minecraft:red_concrete_powder",
    "minecraft:black_concrete_powder",
];

pub(in crate::play) fn powder(state: &BlockState) -> bool {
    // Avoid scanning every color for common neighbor and section checks.
    let name = state.name().as_utf16();
    name.len() >= "minecraft:red_concrete_powder".len()
        && name.last() == Some(&u16::from(b'r'))
        && IDS[6..].iter().any(|id| *state.name() == *id)
}

pub(in crate::play::world) fn grain(state: &BlockState) -> bool {
    IDS[..6].iter().any(|id| *state.name() == *id) || powder(state)
}

fn water(registry: &RegistrySnapshot, state: &BlockState, face: Option<usize>) -> bool {
    registry.chunk_metadata(state).is_some_and(|meta| {
        meta.has_fluid
            && face.is_none_or(|face| meta.sturdy_faces & (1 << face) == 0)
            && registry.fluid_state(meta.fluid_state).is_some_and(|fluid| {
                matches!(
                    fluid.name.as_str(),
                    "minecraft:water" | "minecraft:flowing_water"
                )
            })
    })
}

/// ConcretePowderBlock.touchesLiquid skips DOWN for dry powder. A
/// waterlogged neighbor only wets a face that is not fully supported.
fn touches(
    registry: &RegistrySnapshot,
    pos: Pos,
    lookup: impl Fn(Pos) -> Option<BlockState>,
) -> bool {
    (1..6).any(|side| {
        lookup(offset(pos, side)).is_some_and(|block| water(registry, &block, Some(side ^ 1)))
    })
}

fn concrete(powder: &BlockState) -> BlockState {
    BlockState::new(powder.name().to_string_lossy().trim_end_matches("_powder"))
}

pub(super) fn refresh(patch: &mut Patch<'_>, pos: Pos, state: BlockState) -> io::Result<()> {
    if touches(patch.registry, pos, |p| patch.block(p)) && patch.terrain[&cell(pos)].bed_space(pos)
    {
        let new = concrete(&state);
        super::frost::form(patch, pos, state, new, None)?;
    }
    Ok(())
}

/// getStateForPlacement sees the replaced block. onLand instead sees
/// newly installed powder in the event, but tests water in the old cell.
pub(in crate::play::world) fn placement(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    chunk: &Arc<ChunkData>,
    pos: Pos,
    replaced: &BlockState,
    state: BlockState,
) -> BlockState {
    if !water(&sim.registry, replaced, None)
        && !touches(&sim.registry, pos, |p @ [x, y, z]| {
            chunks
                .get(&cell(p))?
                .chunk
                .read()
                .unwrap()
                .block(x, y, z)
                .cloned()
        })
    {
        return state;
    }
    let new = concrete(&state);
    let Some(handler) = &sim.form_events else {
        return new;
    };
    let [x, y, z] = pos;
    let (Some(owner), Some(old)) = (sim.owner.upgrade(), chunk.block(x, y, z)) else {
        return state;
    };
    handler(FormEvent {
        snow_golem: None,
        wither_rose: None,
        player: None,
        pos,
        old: old.clone(),
        new,
        chunk: chunk.clone(),
        owner,
    })
    .filter(|updated| {
        sim.registry
            .chunk_metadata(updated)
            .is_some_and(|m| !m.has_block_entity)
    })
    .unwrap_or(state)
}

pub(in crate::play::world) fn free(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    registry
        .chunk_metadata(state)
        .is_some_and(|m| m.is_air || m.replaceable)
        || matches!(
            state.name().to_string_lossy().as_str(),
            "minecraft:fire" | "minecraft:soul_fire" | "minecraft:lava" | "minecraft:water"
        )
}

pub(super) fn tick(p: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    let key = cell(pos);
    let range = p.sim.dimension.build_range();
    if p.writing.contains(&key) || !range.contains(&pos[1]) || !p.terrain[&key].bed_space(pos) {
        return Ok(());
    }
    if pos[1] > range.start
        && p.block(offset(pos, 0))
            .is_none_or(|below| !free(p.registry, &below))
    {
        return Ok(());
    }
    let new = BlockState::new("minecraft:air");
    let falling = p
        .sim
        .falling(pos, BlockState::new(state.name().clone()), 0.)?;
    if falling.approved(p.sim, &p.terrain[&key], pos, state, &new) && p.set(pos, new)? {
        p.batch.falling.push(falling);
    }
    Ok(())
}

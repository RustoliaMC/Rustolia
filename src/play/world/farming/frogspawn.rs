//! FrogspawnBlock and TryLaySpawnOnFluidNearLand share the support check.
//! The one hatch tick is saved in block_ticks, independent of random ticks.
use super::*;

pub(in crate::play::world) const ID: &str = "minecraft:frogspawn";

pub(in crate::play::world) fn water(registry: &RegistrySnapshot, id: u32, laying: bool) -> bool {
    let Some(block) = registry.block_metadata(id) else {
        return false;
    };
    // The pinned SUPPORTS_FROGSPAWN tag contains only source water.
    registry
        .fluid_state(block.fluid_state)
        .is_some_and(|fluid| fluid.name == "minecraft:water")
        && (!laying
            || !block
                .collision
                .iter()
                .any(|b| b.max[1] >= 1. && b.min[1] < 1.))
}

fn supported(patch: &Patch<'_>, pos: Pos, laying: bool) -> bool {
    patch
        .block(offset(pos, 0))
        .and_then(|b| patch.registry.block_id(&b))
        .is_some_and(|id| water(patch.registry, id, laying))
}

pub(super) fn support(patch: &mut Patch<'_>, pos: Pos) -> io::Result<()> {
    if !supported(patch, pos, false) {
        patch.set(pos, BlockState::new("minecraft:air"))?;
    }
    Ok(())
}

pub(in crate::play::world) fn lay(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    source: (i32, crate::play::HitMob),
) -> io::Result<bool> {
    let at = source.1.pose.pos.map(|v| v.floor() as i32);
    let origin = source.1.pose.pos;
    let Some(owner) = sim.owner.upgrade().filter(|o| o.owns(cell(at))) else {
        return Ok(false);
    };
    let mut patch = Patch::new(sim, chunks, ground);
    for dir in [2, 5, 3, 4] {
        let pos = offset(at, dir);
        let key = cell(pos);
        if !owner.owns(key) || patch.writing.contains(&key) || !supported(&patch, pos, true) {
            continue;
        }
        let Some(old) = patch.block(pos).filter(|s| patch.registry.is_air(s)) else {
            continue;
        };
        let new = BlockState::new(ID);
        if let Some(callback) = &sim.entity_change_block_events
            && !callback(crate::play::EntityChangeBlockEvent {
                source: crate::play::EntityChangeSource::Mob(source.0, source.1),
                default_cancelled: false,
                old,
                new: new.clone(),
                pos,
                chunk: patch.terrain[&key].clone(),
                owner,
            })
        {
            // CraftBukkit also erases IS_PREGNANT on cancellation.
            return Ok(true);
        }
        if !patch.set(pos, new)? {
            return Ok(false);
        }
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
        sim.play_sound("minecraft:entity.frog.lay_spawn", 4, origin, 1., 1.);
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn tick(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: &circuit::Simulation,
    flow: Option<&liquid::Simulation>,
    pos: Pos,
) -> io::Result<()> {
    let mut patch = Patch::new(sim, chunks, ground);
    let Some(old) = patch.block(pos).filter(|state| *state.name() == ID) else {
        return Ok(());
    };
    let hatch = supported(&patch, pos, false);
    let air = BlockState::new("minecraft:air");
    if hatch && !patch.allow_decay(pos, &old, Some(air.clone())) {
        return Ok(());
    }
    if patch.set(pos, air)? {
        if let Some(id) = patch.registry.block_id(&old) {
            patch.batch.events.push((pos, 2001, id));
        }
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, Some(power))?;
        if hatch {
            sim.hatch_tadpoles(chunks, pos)?;
        }
    }
    Ok(())
}

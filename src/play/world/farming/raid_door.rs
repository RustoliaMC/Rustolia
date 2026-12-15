//! BreakDoorGoal.removeBlock. Stage both halves without generating an item.
use super::*;
use crate::redstone::door;

pub(in crate::play::world) fn breach(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    source: (i32, crate::play::HitMob),
    upper: Pos,
    expected: u32,
) -> io::Result<()> {
    let key = cell(upper);
    let Some(owner) = sim.owner.upgrade().filter(|live| live.owns(key)) else {
        return Ok(());
    };
    let mut patch = Patch::new(sim, chunks, ground);
    let Some(old) = patch.block(upper) else {
        return Ok(());
    };
    let Some(top) = patch.registry.block_state(expected) else {
        return Ok(());
    };
    let lower = offset(upper, 0);
    if !sim.clock.rules().mob_griefing
        || patch.registry.block_id(&old) != Some(expected)
        || !door::mob_interactable(&top.name)
        || !door::upper(top)
        || door::open(top)
        || !patch
            .block(lower)
            .and_then(|s| patch.registry.block_id(&s))
            .and_then(|id| patch.registry.block_state(id))
            .is_some_and(|s| door::aligned(top, s))
    {
        return Ok(());
    }
    let air = BlockState::new("minecraft:air");
    if let Some(handler) = &sim.entity_change_block_events
        && !handler(crate::play::EntityChangeBlockEvent {
            source: crate::play::EntityChangeSource::Mob(source.0, source.1),
            default_cancelled: false,
            pos: upper,
            new: air.clone(),
            old,
            chunk: patch.terrain[&key].clone(),
            owner,
        })
    {
        // CraftBukkit starts the break timer over after a veto.
        return Ok(());
    }
    if patch.set(upper, air.clone())? && patch.set(lower, air)? {
        patch.batch.events.push((upper, 1021, 0));
        patch.batch.events.push((upper, 2001, expected));
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
    }
    Ok(())
}

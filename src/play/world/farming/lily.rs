//! LilyPadBlock checks the fluid ID (source water, including waterlogged
//! blocks) or ice. Frogspawn shares the placement item but requires water.
use super::*;
use crate::play::{PlateEntity, VehicleSnapshot};

pub(in crate::play) const ID: &str = "minecraft:lily_pad";

pub(in crate::play) fn item(name: &str) -> bool {
    matches!(name, ID | frogspawn::ID)
}

fn supported(registry: &RegistrySnapshot, below: &BlockState) -> bool {
    *below.name() == "minecraft:ice"
        || *below.name() == "minecraft:frosted_ice"
        || registry
            .chunk_metadata(below)
            .and_then(|m| registry.fluid_state(m.fluid_state))
            .is_some_and(|s| s.name == "minecraft:water")
}

pub(in crate::play::world) fn can_place(
    registry: &RegistrySnapshot,
    chunk: &ChunkData,
    [x, y, z]: Pos,
    state: &BlockState,
) -> bool {
    let Some(below) = chunk.block(x, y - 1, z) else {
        return false;
    };
    chunk.block(x, y, z).is_some_and(|old| registry.is_air(old))
        && if *state.name() == ID {
            supported(registry, below)
        } else {
            registry
                .block_id(below)
                .is_some_and(|id| frogspawn::water(registry, id, false))
        }
}

fn destroy(patch: &mut Patch<'_>, pos: Pos) -> io::Result<bool> {
    let Some(old) = patch.block(pos).filter(|s| *s.name() == ID) else {
        return Ok(false);
    };
    let Some(id) = patch.registry.block_id(&old) else {
        return Ok(false);
    };
    if !patch.set(pos, BlockState::new("minecraft:air"))? {
        return Ok(false);
    }
    patch.batch.events.push((pos, 2001, id));
    patch
        .batch
        .notify_neighbors
        .push(patch.batch.edits.len() - 1);
    patch
        .drops
        .push((ground::Source::Block(pos), Item::new(ID, 1)?));
    Ok(true)
}

pub(super) fn support(patch: &mut Patch<'_>, pos: Pos) -> io::Result<()> {
    if let Some(below) = patch.block(offset(pos, 0))
        && !supported(patch.registry, &below)
    {
        destroy(patch, pos)?;
    }
    Ok(())
}

/// Vetoes run on the boat's owner before this batch. Re-read the blocks
/// after vehicle publication so another approved removal cannot drop twice.
pub(in crate::play::world) fn struck(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    mut contacts: Vec<(Pos, VehicleSnapshot)>,
) -> io::Result<()> {
    if contacts.is_empty() {
        return Ok(());
    }
    let mut patch = Patch::new(sim, chunks, ground);
    let mut accepted = 0;
    for i in 0..contacts.len() {
        if destroy(&mut patch, contacts[i].0)? {
            contacts.swap(accepted, i);
            accepted += 1;
        }
    }
    if accepted == 0 {
        return Ok(());
    }
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, flow, None)?;
    if let Some(circuit) = sim.circuit.upgrade()
        && let Some(power) = circuit.get()
    {
        for (pos, boat) in contacts.into_iter().take(accepted) {
            power.contact_event_at(
                chunks,
                sim,
                pos.map(|v| f64::from(v) + 0.5),
                "minecraft:block_destroy",
                Some(&PlateEntity::Vehicle(boat)),
            );
        }
    }
    Ok(())
}

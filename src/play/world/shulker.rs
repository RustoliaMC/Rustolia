//! Transfer the 27 slots and plain name in the owner's staged block edit.
//! A box break yields one container, never the contents as loose drops.
use super::*;
use crate::player_data::Item;

pub(super) fn place(
    chunk: &mut ChunkData,
    pos: [i32; 3],
    state: &BlockState,
    action: Option<&events::Action>,
    registry: &RegistrySnapshot,
) -> io::Result<()> {
    let grid = StorageGrid::SHULKER_BOX;
    let Some(action) = action else {
        return grid.place_shulker(chunk, pos, &vec![None; grid.capacity()], None, registry);
    };
    let events::Action::Place(placement) = action else {
        return Err(io::Error::other("expected a box placement"));
    };
    place_item(chunk, pos, state, &placement.item, registry)
}

pub(super) fn place_item(
    chunk: &mut ChunkData,
    pos: [i32; 3],
    state: &BlockState,
    item: &Item,
    registry: &RegistrySnapshot,
) -> io::Result<()> {
    let grid = StorageGrid::SHULKER_BOX;
    crate::menu::metadata(registry, item)?;
    let name = item.custom_name();
    if *state.name() != item.id.as_str()
        || item.components().iter().any(|(key, _)| {
            *key != Item::CONTAINER && !(*key == crate::anvil::CUSTOM_NAME && name.is_some())
        })
    {
        return Err(io::Error::other("unsupported box components"));
    }
    let slots = item.placed_contents(grid.capacity())?;
    grid.place_shulker(chunk, pos, &slots, name.as_deref(), registry)
}

/// The flag distinguishes the centered creative drop from normal block loot.
pub(super) fn remove(
    chunk: &mut ChunkData,
    pos: [i32; 3],
    state: &BlockState,
    action: Option<&events::Action>,
    registry: &RegistrySnapshot,
) -> io::Result<Option<(Item, bool)>> {
    let (slots, name) = StorageGrid::SHULKER_BOX.remove_shulker(chunk, pos, registry)?;
    let occupied = slots.iter().any(Option::is_some);
    let creative = match action {
        Some(events::Action::Harvest(_)) => false,
        Some(events::Action::Break) if occupied => true,
        Some(events::Action::Break) => return Ok(None),
        None if !occupied => return Ok(None),
        _ => return Err(io::Error::other("cannot discard an occupied box")),
    };
    let mut stack = Item::new(&state.name().to_string_lossy(), 1)?;
    stack.set_container_items(&slots)?;
    stack.set_custom_name(name.as_deref())?;
    crate::menu::metadata(registry, &stack)?;
    Ok(Some((stack, creative)))
}

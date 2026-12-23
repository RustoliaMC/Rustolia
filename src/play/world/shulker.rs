//! Transfer the 27 slots and plain name in the owner's staged block edit.
//! A box break yields one container, never the contents as loose drops.
use super::*;
use crate::nbt::Compound;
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
            !matches!(
                key.to_string_lossy().as_str(),
                Item::CONTAINER | Item::CONTAINER_LOOT
            ) && !(*key == crate::anvil::CUSTOM_NAME && name.is_some())
        })
    {
        return Err(io::Error::other("unsupported box components"));
    }
    let slots = item.placed_contents(grid.capacity())?;
    let loot = item.container_loot()?;
    if loot.is_some() && slots.iter().any(Option::is_some) {
        return Err(invalid("deferred shulker box already has items"));
    }
    grid.place_shulker(chunk, pos, &slots, name.as_deref(), registry)?;
    if let Some(loot) = loot {
        grid.set_pending_loot(chunk, pos, &loot)?;
    }
    Ok(())
}

/// The flag distinguishes the centered creative drop from normal block loot.
pub(super) fn remove(
    chunk: &mut ChunkData,
    pos: [i32; 3],
    state: &BlockState,
    action: Option<&events::Action>,
    registry: &RegistrySnapshot,
    treasure: &treasure::Treasure,
    by_player: bool,
) -> io::Result<Option<(Item, bool)>> {
    let grid = StorageGrid::SHULKER_BOX;
    let pending = grid.pending_loot(chunk, pos)?;
    if let Some(roll) = &pending {
        let slots = if by_player {
            treasure.container_slots(chunk, pos, grid.capacity(), roll, registry, None)?
        } else {
            vec![None; grid.capacity()]
        };
        grid.unpack_loot(chunk, pos, roll, &slots, registry)?;
    }
    let (slots, name) = grid.remove_shulker(chunk, pos, registry)?;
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
    if !by_player
        && treasure.retain_shulker_table()
        && let Some(roll) = pending
    {
        let mut data = Compound::new();
        data.insert("loot_table", Tag::String(roll.table.into()));
        if roll.seed != 0 {
            data.insert("seed", Tag::Long(roll.seed));
        }
        stack.insert_patch_component(Item::CONTAINER_LOOT, Tag::Compound(data));
    }
    crate::menu::metadata(registry, &stack)?;
    Ok(Some((stack, creative)))
}

#[test]
fn paper_non_player_shulker_break_round_trips_only_enabled_unopened_tables() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::configured(dir.path(), &PlaySettings::default())?;
    let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let state = BlockState::new("minecraft:shulker_box");
    let grid = StorageGrid::SHULKER_BOX;
    let pos @ [x, y, z] = [42, 64, 40];
    let roll = crate::loot::treasure::ChestRoll {
        table: "minecraft:empty".to_owned(),
        seed: 47,
    };
    for retain in [true, false] {
        world.treasure.configure(crate::config::LootableSettings {
            retain_shulker_table: retain,
            ..Default::default()
        });
        let mut data = crate::storage::flat_chunk(CENTER);
        data.set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        place(&mut data, pos, &state, None, &registry)?;
        grid.set_pending_loot(&mut data, pos, &roll)?;
        let (item, _) = remove(
            &mut data,
            pos,
            &state,
            Some(&events::Action::Harvest(None)),
            &registry,
            &world.treasure,
            false,
        )?
        .unwrap();
        assert_eq!(item.container_loot()?, retain.then(|| roll.clone()));
        place_item(&mut data, pos, &state, &item, &registry)?;
        assert_eq!(grid.pending_loot(&data, pos)?, retain.then(|| roll.clone()));
    }
    executor.shutdown().unwrap();
    Ok(())
}

//! Placed tile snapshots and atomic updates, encoded as bounded anonymous NBT.

use super::{containers::VisitWord, menus::ReadWord, persistent_data};
use crate::plugins::live_access;
use rustolia::{
    chunk::Sign,
    menu,
    nbt::{self, Tag},
    play::PluginBlockError,
};

const PDC: &str = "PublicBukkitValues";

pub(crate) fn read(dimension: i32, pos: [i32; 3], state_id: i32, visit: VisitWord) -> Option<i32> {
    let live = live_access()?;
    let world = live.dimension(dimension)?;
    let material = &live
        .registry
        .block_state(u32::try_from(state_id).ok()?)?
        .name;
    let tag = match world.plugin_tile(pos, material) {
        Ok(data) => Tag::Compound(data),
        Err(PluginBlockError::WrongOwner) => return Some(-2),
        Err(PluginBlockError::Unavailable) => return None,
    };
    let bytes = nbt::write_network(&tag).ok()?;
    (bytes.len() <= persistent_data::LIMIT).then_some(())?;
    super::visit_bytes(&bytes, visit)
}

pub(crate) fn write(
    dimension: i32,
    pos: [i32; 3],
    state_id: i32,
    update: i32,
    length: i32,
    read: Option<ReadWord>,
) -> Option<i32> {
    // -1 edits live PDC or wax. Update bits encode force, suppressed physics and full tile NBT.
    if !(-1..=7).contains(&update)
        || !(2..=persistent_data::LIMIT as i32).contains(&length)
        || read.is_none()
    {
        return None;
    }
    let live = live_access()?;
    let world = live.dimension(dimension)?;
    let state_id = u32::try_from(state_id).ok()?;
    let material = &live.registry.block_state(state_id)?.name;
    match world.plugin_tile_owner(pos) {
        Ok(_) => {}
        Err(PluginBlockError::WrongOwner) => return Some(-2),
        Err(PluginBlockError::Unavailable) => return None,
    }
    if crate::live::in_event_frame() {
        return None;
    }
    let mut fields = persistent_data::payload(length, read)?;
    if update & 4 != 0 && update >= 0 {
        return tile_result(world.plugin_update_tile_snapshot(pos, state_id, fields, update & 1 != 0, update & 2 == 0));
    }
    let data = match fields.remove(PDC) {
        Some(Tag::Compound(data)) => Some(data),
        None => None,
        _ => return None,
    };
    let result = if update == -1 {
        if fields.is_empty() && data.is_some() {
            world.plugin_write_tile(pos, state_id, None, data, false)
        } else {
            (data.is_none() && fields.len() == 1 && fields.get("is_waxed").is_some())
                .then_some(())?;
            world.plugin_write_tile(pos, state_id, Some(fields), None, false)
        }
    } else if Sign::entity_id(material).is_some() {
        let has_wax = fields.get("is_waxed").is_some();
        (fields.len() == 2 + usize::from(has_wax)
            && fields.get("front_text").is_some()
            && fields.get("back_text").is_some()
            && (has_wax || data.is_none()))
        .then_some(())?;
        world.plugin_write_tile(pos, state_id, Some(fields), data, update & 2 == 0)
    } else {
        let Tag::ByteArray(bytes) = fields.remove("inventory")? else {
            return None;
        };
        fields.is_empty().then_some(())?;
        let size = world.plugin_container_size(material)?;
        let items = menu::read_plugin_stacks(&bytes, size, &live.registry).ok()?;
        world.plugin_update_tile_inventory(pos, state_id, update & 1 != 0, items, data?)
    };
    tile_result(result)
}

fn tile_result(result: Result<bool, PluginBlockError>) -> Option<i32> {
    match result {
        Ok(ok) => Some(i32::from(ok)),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

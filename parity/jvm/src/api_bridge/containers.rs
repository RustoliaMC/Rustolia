//! Owner-local access to 27-slot block inventories.

use super::{entities::read_stack_payload, menus};
use crate::plugins::live_access;
use rustolia::{chunk::CHEST_SLOTS, menu, play::PluginBlockError, region::ChunkPos};

pub(crate) type VisitWord = extern "C" fn(i32, i32, i64);
const LIMIT: usize = CHEST_SLOTS * menus::LIMIT;

pub(crate) fn read(dimension: i32, pos: [i32; 3], state_id: i32, visit: VisitWord) -> Option<i32> {
    let live = live_access()?;
    let world = live.dimension(dimension)?;
    let state = live.registry.block_state(u32::try_from(state_id).ok()?)?;
    let items = match world.plugin_container(pos, &state.name, &live.registry) {
        Ok(items) => items,
        Err(PluginBlockError::WrongOwner) => return Some(-2),
        Err(PluginBlockError::Unavailable) => return None,
    };
    let mut bytes = Vec::new();
    for item in &items {
        menu::write_stack(&mut bytes, &live.registry, item.as_ref()).ok()?;
        if bytes.len() > LIMIT {
            return None;
        }
    }
    let length = bytes.len() as i32;
    for (index, chunk) in bytes.chunks(8).enumerate() {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        visit(length, (index * 8) as i32, i64::from_be_bytes(word));
    }
    Some(length)
}

pub(crate) fn write(
    dimension: i32,
    pos @ [x, _, z]: [i32; 3],
    state_id: i32,
    slot: i32,
    update: i32,
    length: i32,
    read: Option<menus::ReadWord>,
) -> Option<i32> {
    let slot = match slot {
        -1 => None,
        slot => Some(
            usize::try_from(slot)
                .ok()
                .filter(|&slot| slot < CHEST_SLOTS)?,
        ),
    };
    let update = match (update, slot) {
        (-1, _) => None,
        (0, None) => Some(false),
        (1, None) => Some(true),
        _ => return None,
    };
    let live = live_access()?;
    let world = live.dimension(dimension)?;
    if !world.scheduler().owns(ChunkPos::new(x >> 4, z >> 4)) {
        return Some(-2);
    }
    if crate::live::in_event_frame() {
        return None;
    }

    let state_id = u32::try_from(state_id).ok()?;
    let items = if slot.is_some() {
        vec![read_stack_payload(&live.registry, length, read)?]
    } else {
        let length = usize::try_from(length).ok()?;
        if !(2 * CHEST_SLOTS..=LIMIT).contains(&length) {
            return None;
        }
        let read = read?;
        let mut bytes = Vec::with_capacity(length);
        for offset in (0..length).step_by(8) {
            let word = read(offset as i32).to_be_bytes();
            bytes.extend_from_slice(&word[..(length - offset).min(8)]);
        }
        menu::read_plugin_stacks(&bytes, CHEST_SLOTS, &live.registry).ok()?
    };
    match world.plugin_write_container(pos, state_id, slot, update, items) {
        Ok(success) => Some(i32::from(success)),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}

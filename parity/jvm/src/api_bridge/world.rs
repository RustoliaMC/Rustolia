//! Live world operations resolve the destination in the active Rust session.

use rustolia::{auxiliary::EntityPose, play::PluginBlockError, properties::Difficulty};

use PluginBlockError::{Unavailable, WrongOwner};

pub(crate) fn create_explosion(
    dimension: i32,
    pos: [f64; 3],
    power: f32,
    set_fire: i32,
    break_blocks: i32,
) -> Option<i32> {
    if !matches!(set_fire, 0 | 1) || !matches!(break_blocks, 0 | 1) {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return None;
        }
    }
    match world.plugin_create_explosion(pos, power, set_fire == 1, break_blocks == 1) {
        Ok(exploded) => Some(i32::from(exploded)),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn strike_lightning(dimension: i32, pos: [f64; 3], effect_only: i32) -> Option<i32> {
    let effect_only = match effect_only {
        0 => false,
        1 => true,
        _ => return None,
    };
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return None;
        }
    }
    match world.plugin_strike_lightning(pos, effect_only) {
        Ok(id) => Some(id),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn drop_item(
    dimension: i32,
    pos: [f64; 3],
    natural: bool,
    item_id: &str,
    count: i32,
) -> Result<i32, PluginBlockError> {
    let live = crate::plugins::live_access().ok_or(Unavailable)?;
    let world = live.dimension(dimension).ok_or(Unavailable)?;
    let item = super::entities::plain_item(&live.registry, item_id, count).ok_or(Unavailable)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return Err(Unavailable);
        }
    }
    world.plugin_drop_item(pos, item, natural)
}

pub(crate) fn item_position(dimension: i32, id: i32) -> Option<[f64; 3]> {
    crate::plugins::live_access()?
        .dimension(dimension)?
        .plugin_item_position(id)
}

pub(crate) fn highest_block_y(dimension: i32, x: i32, z: i32) -> Result<i32, PluginBlockError> {
    crate::plugins::live_access()
        .ok_or(Unavailable)?
        .dimension(dimension)
        .ok_or(Unavailable)?
        .plugin_highest_block_y(x, z)
}

pub(crate) fn set_difficulty(dimension: i32, value: i32) -> Result<(), PluginBlockError> {
    let difficulty = match value {
        0 => Difficulty::Peaceful,
        1 => Difficulty::Easy,
        2 => Difficulty::Normal,
        3 => Difficulty::Hard,
        _ => return Err(Unavailable),
    };
    let live = crate::plugins::live_access().ok_or(Unavailable)?;
    let dimension = usize::try_from(dimension).map_err(|_| Unavailable)?;
    live.rules
        .get(dimension)
        .and_then(Option::as_ref)
        .ok_or(Unavailable)?;
    // Mounted Rust worlds share the saved difficulty and the host exposes
    // the Overworld global scheduler. Validate the target before updating it.
    live.rules[0]
        .as_ref()
        .ok_or(Unavailable)?
        .plugin_set_difficulty(difficulty)
}
pub(crate) fn world_chunk_loaded(dimension: i32, cx: i32, cz: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    Some(i32::from(
        live.dimension(dimension)?.is_chunk_loaded(cx, cz),
    ))
}

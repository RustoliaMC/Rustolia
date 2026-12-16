//! Live world operations resolve the destination in the active Rust session.

use rustolia::{auxiliary::EntityPose, play::PluginBlockError, properties::Difficulty};

use PluginBlockError::Unavailable;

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
    if dimension != 0 {
        return Err(Unavailable);
    }
    crate::plugins::live_access().ok_or(Unavailable)?.rules[0]
        .as_ref()
        .ok_or(Unavailable)?
        .plugin_set_difficulty(difficulty)
}

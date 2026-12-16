//! Live world operations resolve the destination in the active Rust session.

use rustolia::{auxiliary::EntityPose, play::PluginBlockError, properties::Difficulty};

use PluginBlockError::{Unavailable, WrongOwner};

pub(crate) fn biome(dimension: i32, pos: [i32; 3], id: i32) -> Option<i32> {
    let biome = match id {
        -1 => None,
        0.. => Some(id as u32),
        _ => return None,
    };
    let live = crate::plugins::live_access()?;
    match live.dimension(dimension)?.plugin_biome(pos, biome) {
        Ok(id) => i32::try_from(id).ok(),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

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
    live.dimension(dimension as i32).ok_or(Unavailable)?;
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

pub(crate) fn loaded_chunks(dimension: i32, visit: super::containers::VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let scheduler = world.scheduler();
    let mut positions = std::collections::BTreeSet::new();
    for region in scheduler.region_ids() {
        positions.extend(scheduler.region_chunks(region));
    }
    let mut bytes = Vec::new();
    for pos in positions {
        if world.is_chunk_loaded(pos.x, pos.z) {
            bytes.extend(pos.x.to_be_bytes());
            bytes.extend(pos.z.to_be_bytes());
        }
    }
    super::visit_bytes(&bytes, visit)
}

fn world_id(dimension: i32) -> Option<rustolia::level::BuiltinDimension> {
    use rustolia::level::BuiltinDimension::*;
    match dimension {
        0 => Some(Overworld),
        1 => Some(Nether),
        2 => Some(End),
        _ => None,
    }
}

pub(crate) fn world_unload_check(dimension: i32) -> Option<i32> {
    let id = world_id(dimension)?;
    Some(crate::plugins::live_access()?.unload.preflight(id)? as i32)
}

pub(crate) fn world_unload(
    dimension: i32,
    save: i32,
    token: i64,
    complete: extern "C" fn(i64, i32),
) -> Option<i32> {
    let id = world_id(dimension)?;
    if !matches!(save, 0 | 1) || token <= 0 {
        return None;
    }
    Some(
        crate::plugins::live_access()?
            .unload
            .start(id, save == 1, move |result| {
                complete(token, result as i32);
            })? as i32,
    )
}

fn ticket_position(x: i32, z: i32) -> Option<rustolia::region::ChunkPos> {
    [x, z]
        .into_iter()
        .all(|coordinate| (-1_875_000..1_875_000).contains(&coordinate))
        .then(|| rustolia::region::ChunkPos::new(x, z))
}

pub(crate) fn world_chunk_ticket(
    dimension: i32,
    x: i32,
    z: i32,
    operation: i32,
    plugin: i32,
) -> Option<i32> {
    let pos = ticket_position(x, z)?;
    let plugin = u32::try_from(plugin).ok().filter(|&id| id != 0)?;
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    match operation {
        0 | 1 => Some(i32::from(world.plugin_chunk_ticket(
            pos,
            plugin,
            operation == 0,
        )?)),
        2 if x == 0 && z == 0 => world.remove_plugin_chunk_tickets(plugin).map(|()| 0),
        _ => None,
    }
}

pub(crate) fn world_chunk_force(dimension: i32, x: i32, z: i32, operation: i32) -> Option<i32> {
    let pos = ticket_position(x, z)?;
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    if !live.world.scheduler().owns_global() {
        return None;
    }
    match operation {
        0 => Some(i32::from(world.is_chunk_force_loaded(pos)?)),
        1 | 2 => world
            .set_chunk_force_loaded(pos, operation == 2)
            .map(|()| 0),
        _ => None,
    }
}

pub(crate) fn world_chunk_ticket_rows(
    dimension: i32,
    x: i32,
    z: i32,
    kind: i32,
    visit: extern "C" fn(i32, i32, i32),
) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    match kind {
        0 | 1 => {
            let pos = if kind == 0 {
                Some(ticket_position(x, z)?)
            } else {
                None
            };
            for (pos, plugin) in world.plugin_chunk_tickets(pos)? {
                visit(pos.x, pos.z, plugin as i32);
            }
        }
        2 if live.world.scheduler().owns_global() => {
            for pos in world.force_loaded_chunks()? {
                visit(pos.x, pos.z, 0);
            }
        }
        _ => return None,
    }
    Some(0)
}

pub(crate) fn world_chunk_generated(dimension: i32, x: i32, z: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    Some(i32::from(
        ticket_position(x, z).is_some_and(|pos| world.is_chunk_generated(pos)),
    ))
}

pub(crate) fn world_chunk_async(
    dimension: i32,
    x: i32,
    z: i32,
    flags: i32,
    token: i64,
    complete: extern "C" fn(i64, i32),
) -> Option<i32> {
    if !(0..=3).contains(&flags) || token <= 0 {
        return None;
    }
    let pos = ticket_position(x, z)?;
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    world
        .load_chunk_async(pos, flags & 1 != 0, flags & 2 != 0, move |loaded| {
            complete(token, i32::from(loaded));
        })
        .ok()?;
    Some(1)
}

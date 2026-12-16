//! Scalar properties of a single placed machine. No inventory or NBT
//! reference escapes the owner read.
use super::{ChunkIds, ChunkPos, live_access, read};

#[repr(C)]
#[derive(Default)]
pub struct Machine {
    state: i32,
    time: i32,
    fuel: i32,
    total: i32,
    speed: f64,
    snapshot: i64,
}

// SAFETY: this library owns this symbol and returns a C struct by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_machine(x: i32, y: i32, z: i32) -> Machine {
    rustolia_live_world_machine(0, x, y, z)
}

// SAFETY: this library owns this symbol and returns a C struct by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_machine(dimension: i32, x: i32, y: i32, z: i32) -> Machine {
    std::panic::catch_unwind(|| {
        let mut result = Machine {
            snapshot: i64::from(live_access()?.host_config.tile_entity_snapshot_creation),
            ..Default::default()
        };
        result.state = read(
            dimension,
            ChunkPos::new(x >> 4, z >> 4),
            |registry, chunk, frame| {
                // A placement preview is not a published block entity. Never
                // attach the previous block's timers to a proposed replacement.
                if frame.is_some_and(|f| f.preview.iter().any(|(pos, _)| *pos == [x, y, z])) {
                    return None;
                }
                let block = chunk.block(x, y, z)?;
                if *block.name() == rustolia::brewing::STAND {
                    let stand = chunk.brewing_stand(x, y, z, registry).ok()?;
                    [result.time, result.fuel, result.total, _] = stand.data();
                } else {
                    let furnace = chunk.furnace(x, y, z, registry).ok()?;
                    [result.fuel, _, result.time, result.total] = furnace.data();
                    result.speed = furnace.cook_speed_multiplier();
                }
                i32::try_from(registry.block_id(block)?).ok()
            },
        )?;
        Some(result)
    })
    .ok()
    .flatten()
    .unwrap_or(Machine {
        state: -1,
        ..Default::default()
    })
}

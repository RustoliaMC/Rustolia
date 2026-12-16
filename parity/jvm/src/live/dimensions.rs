//! World identifiers are scoped to the mounted built-in dimensions. A
//! matching chunk coordinate in a different tick world confers no access.
use super::{ChunkPos, LiveAccess, LocalServer, WorldAccess, ffi, live_access};
use rustolia::level::BuiltinDimension;

pub(crate) const fn code(world: BuiltinDimension) -> u8 {
    match world {
        BuiltinDimension::Overworld => 0,
        BuiltinDimension::Nether => 1,
        BuiltinDimension::End => 2,
    }
}

pub(super) fn mounts(server: &LocalServer) -> [Option<WorldAccess>; 3] {
    let mut worlds = [None, None, None];
    for &world in server.dimensions() {
        let access = server.dimension_access(world);
        if let Some(level) = &access {
            level.scheduler().enable_region_reports();
        }
        worlds[usize::from(code(world))] = access;
    }
    worlds
}

impl LiveAccess {
    pub(super) fn world_index(
        &self,
        owner: &std::sync::Arc<rustolia::scheduler::TickWorld>,
    ) -> Option<i32> {
        self.worlds
            .iter()
            .position(|level| {
                level.as_ref().is_some_and(|level| {
                    level.is_mounted() && std::sync::Arc::ptr_eq(&level.scheduler(), owner)
                })
            })
            .map(|i| i as i32)
    }

    pub(crate) fn dimension(&self, dimension: i32) -> Option<&WorldAccess> {
        self.worlds
            .get(usize::try_from(dimension).ok()?)?
            .as_ref()
            .filter(|world| world.is_mounted())
    }
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_callback_dimension() -> i32 {
    ffi(|| super::FRAME.with_borrow(|frame| Some(frame.as_ref()?.dimension())))
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_mask() -> i32 {
    ffi(|| {
        Some(
            live_access()?
                .worlds
                .iter()
                .enumerate()
                .fold(0, |mask, (id, world)| {
                    mask | (i32::from(world.as_ref().is_some_and(WorldAccess::is_mounted)) << id)
                }),
        )
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_dimension(id: i32) -> i32 {
    ffi(|| Some(i32::from(code(live_access()?.players.dimension(id)?))))
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_owns(dimension: i32, x: i32, z: i32) -> i32 {
    ffi(|| {
        let world = live_access()?;
        let owner = world.dimension(dimension)?.scheduler();
        Some(i32::from(owner.owns(ChunkPos::new(x, z))))
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_owns_area(
    dimension: i32,
    min_x: i32,
    min_z: i32,
    max_x: i32,
    max_z: i32,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let owner = live.dimension(dimension)?.scheduler();
        Some(i32::from(owner.owns_area(
            ChunkPos::new(min_x, min_z),
            ChunkPos::new(max_x, max_z),
        )))
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_distance(dimension: i32, kind: i32) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let world = live.dimension(dimension)?;
        match kind {
            0 => Some(i32::from(world.view_distance())),
            1 => Some(i32::from(world.send_view_distance())),
            2 => Some(i32::from(world.simulation_distance())),
            3 => Some(world.server_distances()?[0]),
            4 => Some(world.server_distances()?[1]),
            _ => None,
        }
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_distance(player: i32, kind: i32) -> i32 {
    ffi(|| {
        let (distances, client) = live_access()?.players.view_distances(player)?;
        match kind {
            0..=2 => Some(i32::from(distances[kind as usize])),
            // Encode all signed byte values without colliding with the FFI error.
            3 => Some(i32::from(client) + 128),
            _ => None,
        }
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_simulation_set(dimension: i32, player: i32, distance: i32) -> i32 {
    rustolia_live_distance_set(dimension, player, 2, distance)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_distance_set(
    dimension: i32,
    player: i32,
    kind: i32,
    distance: i32,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let accepted = if dimension == -1 {
            match kind {
                0 => live.players.set_view_distance(player, distance),
                1 => live.players.set_send_view_distance(player, distance),
                2 => live.players.set_simulation_distance(player, distance),
                _ => return None,
            }
        } else {
            let world = live.dimension(dimension)?;
            match kind {
                0 => world.set_view_distance(distance),
                1 => world.set_send_view_distance(distance),
                2 => world.set_simulation_distance(distance),
                _ => return None,
            }
        };
        Some(i32::from(accepted))
    })
}

/// A single read keeps the spawn position and both rotation components
/// consistent even if a global command replaces the spawn concurrently.
#[derive(Default)]
#[repr(C)]
pub struct WorldMetadata {
    seed: i64,
    uid_most: i64,
    uid_least: i64,
    pos: [i32; 3],
    rotation: [f32; 2],
    flags: i32,
}

// SAFETY: this library owns this symbol and returns a C struct by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_metadata(dimension: i32) -> WorldMetadata {
    std::panic::catch_unwind(|| {
        let live = live_access()?;
        let world = live.dimension(dimension)?;
        let spawn = world.world_spawn()?;
        let uid = world.uid().unwrap_or_default();
        Some(WorldMetadata {
            seed: world.seed().unwrap_or_default(),
            uid_most: i64::from_be_bytes(uid[..8].try_into().ok()?),
            uid_least: i64::from_be_bytes(uid[8..].try_into().ok()?),
            pos: spawn.pos.map(|v| v.floor() as i32),
            rotation: spawn.rotation,
            flags: 1
                | i32::from(world.seed().is_some()) << 1
                | i32::from(world.uid().is_some()) << 2
                | i32::from(world.shares_clock_manager()) << 3,
        })
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

#[derive(Debug, Default, PartialEq)]
#[repr(C)]
pub struct PreviousWorldSpawn {
    pub(crate) pos: [i32; 3],
    pub(crate) rotation: [f32; 2],
    pub(crate) accepted: i32,
}

// SAFETY: this library owns this symbol and returns a C struct by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_set_spawn(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    yaw: f32,
    pitch: f32,
) -> PreviousWorldSpawn {
    std::panic::catch_unwind(|| {
        let live = live_access()?;
        let previous =
            live.dimension(dimension)?
                .plugin_set_spawn(&live.world, [x, y, z], [yaw, pitch])?;
        Some(PreviousWorldSpawn {
            pos: previous.pos.map(|value| value.floor() as i32),
            rotation: previous.rotation,
            accepted: 1,
        })
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

// Each level has its own game time, including when configured to use the
// primary clock manager for day time and time-driven timelines.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_clock(
    dimension: i32,
    clock: i32,
    operation: i32,
    before: i64,
    value: i64,
) -> i64 {
    std::panic::catch_unwind(|| {
        let live = live_access()?;
        let world = live.dimension(dimension)?;
        let local = live.rules.get(dimension as usize)?.as_ref()?;
        if operation == 0 {
            return local.game_time();
        }
        let manager = if world.shares_clock_manager() {
            live.rules[0].as_ref()?
        } else {
            local
        };
        let name = match clock {
            0 => rustolia::clocks::OVERWORLD,
            2 => rustolia::clocks::THE_END,
            _ => return None,
        };
        match operation {
            1 => return Some(manager.clock(name)?.total_ticks),
            2 => return Some(i64::from(manager.clock(name)?.paused)),
            3 => return Some(i64::from(manager.clock(name)?.rate.to_bits())),
            4 => manager.skip_clock(name, before, value).ok()?,
            5 => manager.set_clock_paused(name, value != 0).ok()?,
            6 => manager
                .set_clock_rate(name, f32::from_bits(value as u32))
                .ok()?,
            _ => return None,
        }
        Some(0)
    })
    .ok()
    .flatten()
    .unwrap_or(i64::MIN)
}

// WeatherData is local to a level even when its clock is shared. All
// durations are signed Java ints. Only the global owner can change them.
// SAFETY: this library owns the symbol and uses scalar parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_weather(dimension: i32, field: i32, value: i32) -> i64 {
    use rustolia::weather::Weather;
    std::panic::catch_unwind(|| {
        let live = live_access()?;
        live.dimension(dimension)?;
        let local = live.rules.get(usize::try_from(dimension).ok()?)?.as_ref()?;
        if field == 4 {
            return Some(i64::from(dimension == 0 && local.bright_outside()?));
        }
        if (0..=3).contains(&field) {
            let data = local.weather()?;
            return Some(match field {
                0 => i64::from(data.raining) | (i64::from(data.thundering) << 1),
                1 => i64::from(data.rain_time),
                2 => i64::from(data.thunder_time),
                _ => i64::from(data.clear_weather_time),
            });
        }
        let applied = match field {
            5 | 6 if (-1..=1).contains(&value) => {
                local.set_weather_flag(field == 6, (value != -1).then_some(value != 0))
            }
            7 => local.set_weather_duration(Weather::Rain, value),
            8 => local.set_weather_duration(Weather::Thunder, value),
            9 => local.set_weather_duration(Weather::Clear, value),
            _ => false,
        };
        applied.then_some(0)
    })
    .ok()
    .flatten()
    .unwrap_or(i64::MIN)
}

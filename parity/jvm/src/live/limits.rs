//! Do not infer category names from either Bukkit ordinals or vanilla's
//! MobCategory order. Negative values are legal for the spawn controls.
use super::live_access;

fn access(dimension: i32, op: i32, category: i32, value: i32) -> Option<i32> {
    let live = live_access()?;
    if op == 0 && dimension == -1 {
        return live.players.max_players().try_into().ok();
    }
    if op == 1 && dimension == -1 {
        return live.players.set_max_players(value).then_some(0);
    }
    let name = match category {
        0 => "MONSTER",
        1 => "ANIMAL",
        2 => "AXOLOTL",
        3 => "WATER_UNDERGROUND_CREATURE",
        4 => "WATER_ANIMAL",
        5 => "WATER_AMBIENT",
        6 => "AMBIENT",
        _ => return None,
    };
    if dimension == -1 {
        return match op {
            2 => live.players.spawn_limit(name),
            4 => live.players.spawn_interval(name),
            _ => None,
        };
    }
    let world = live.dimension(dimension)?;
    match op {
        2 => world.spawn_limit(name),
        4 => world.spawn_interval(name),
        3 if crate::plugins::rustolia_plugin_is_global() == 1 => {
            world.set_spawn_limit(name, value).then_some(0)
        }
        5 if crate::plugins::rustolia_plugin_is_global() == 1 => {
            world.set_spawn_interval(name, value).then_some(0)
        }
        _ => None,
    }
}

// SAFETY: this library owns the symbol. All parameters are scalar values.
// The error sentinel is outside the complete range of a Bukkit int.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_server_limit(
    dimension: i32,
    op: i32,
    category: i32,
    value: i32,
) -> i64 {
    std::panic::catch_unwind(|| access(dimension, op, category, value))
        .ok()
        .flatten()
        .map_or(i64::MIN, i64::from)
}

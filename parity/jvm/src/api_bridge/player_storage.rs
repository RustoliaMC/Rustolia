use super::{containers::VisitWord, visit_bytes};
use rustolia::{
    play::{
        PluginBlockError::{self, Unavailable, WrongOwner},
        RuntimeRecipeEdit,
    },
    player_data::RespawnConfig,
};

fn result<T>(
    value: Result<T, PluginBlockError>,
    encode: impl FnOnce(T) -> Option<i32>,
) -> Option<i32> {
    match value {
        Ok(value) => encode(value),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn recipe_keys(id: i32, visit: VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    if id == -1 {
        return visit_bytes(&live.world.runtime_recipe_snapshot().ok()?, visit);
    }
    result(live.players.plugin_discovered_recipes(id), |keys| {
        let mut bytes = Vec::new();
        for key in keys {
            bytes.extend_from_slice(key.as_bytes());
            bytes.push(b'\n');
        }
        visit_bytes(&bytes, visit)
    })
}

pub(crate) fn recipe(id: i32, op: i32, key: &str, decide: impl FnOnce(bool) -> i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let value = match op {
        0 => live.players.plugin_has_discovered_recipe(id, key),
        1 | 2 => live
            .players
            .plugin_change_recipe(id, key, op == 1, |notify| match decide(notify) {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            }),
        _ => return None,
    };
    result(value, |changed| Some(i32::from(changed)))
}

// Negative actors reuse the existing synchronous storage ABI for server data.
pub(crate) fn server_storage(id: i32, op: i32, input: &str) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    if id == -2 {
        return crate::live::map_operation(&live, op, input);
    }
    if id != -1 {
        return None;
    }
    let edit = match op {
        3 => {
            let (key, json) = input.split_once('\n')?;
            RuntimeRecipeEdit::Add(key, serde_json::from_str(json).ok()?)
        }
        4 => RuntimeRecipeEdit::Remove(input),
        5 => RuntimeRecipeEdit::Clear,
        6 => RuntimeRecipeEdit::Reset,
        7 => RuntimeRecipeEdit::Synchronize,
        8 => return live.world.runtime_recipe_revision(),
        12 => RuntimeRecipeEdit::SynchronizeResources,
        _ => return None,
    };
    Some(live.world.edit_runtime_recipes(edit).unwrap_or(0))
}

pub(crate) fn respawn(id: i32, visit: VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    if id < 0 {
        return crate::live::map_snapshot(&live, !id, visit);
    }
    result(live.players.plugin_respawn_config(id), |point| {
        let Some((dimension, point)) = point.and_then(|point| {
            let dimension = (0..3).find(|&index| {
                live.dimension(index)
                    .is_some_and(|world| world.dimension().id() == point.dimension)
            })?;
            Some((dimension, point))
        }) else {
            return Some(0);
        };
        let mut bytes = vec![dimension as u8];
        for coordinate in point.pos {
            bytes.extend(coordinate.to_be_bytes());
        }
        for angle in point.rotation {
            bytes.extend(angle.to_be_bytes());
        }
        bytes.push(u8::from(point.forced));
        visit_bytes(&bytes, visit)
    })
}

pub(crate) fn set_respawn(
    id: i32,
    dimension: i32,
    pos: [i32; 3],
    rotation: [f32; 2],
    forced: i32,
) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    result(live.players.check_plugin_owner(id), |()| {
        // -3 checks rest prevention on the player's current world before the enter event.
        if dimension == -3 {
            let world = live.dimension(forced)?;
            if live.players.dimension(id)? != world.dimension() {
                return None;
            }
            let player = live.players.plugin_player_uuid(id)?;
            return Some(1 + i32::from(world.plugin_bed_threat(pos, player)?));
        }
        // -2 sends a bed head to the live session. Only the actual bed
        // transition may change the saved spawn point.
        if dimension == -2 && matches!(forced, 0 | 1) {
            return result(live.players.plugin_sleep(id, pos, forced == 1), |accepted| {
                Some(i32::from(accepted))
            });
        }
        let point = if dimension == -1 {
            None
        } else {
            let world = live.dimension(dimension)?;
            if !matches!(forced, 0 | 1)
                || !(-180.0..=180.0).contains(&rotation[0])
                || !(-90.0..=90.0).contains(&rotation[1])
            {
                return None;
            }
            Some(RespawnConfig {
                dimension: world.dimension().id().into(),
                pos,
                rotation,
                forced: forced == 1,
            })
        };
        result(live.players.plugin_set_respawn_config(id, point), |()| {
            Some(1)
        })
    })
}

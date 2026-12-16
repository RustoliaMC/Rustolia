//! Ability, exposure and visual edits are validated on the login's owner and queued
//! against that login. Getters include the callback's accepted writes.

use rustolia::play::PluginBlockError::{Unavailable, WrongOwner};
use rustolia::play::{PlayerEntities, PluginBlockError};

pub type VisitVelocity = extern "C" fn(f64, f64, f64);

pub fn velocity(id: i32, visit: VisitVelocity) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let [x, y, z] = live.players.plugin_player_velocity(id)?;
    visit(x, y, z);
    Some(1)
}

pub fn ping(id: i32) -> Option<i32> {
    crate::plugins::live_access()?.players.ping(id)
}

fn owner_action(run: impl FnOnce(&PlayerEntities) -> Result<(), PluginBlockError>) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    match run(&live.players) {
        Ok(()) => Some(1),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub fn check_owner(id: i32) -> Option<i32> {
    owner_action(|players| players.check_plugin_owner(id))
}

pub fn set_velocity(id: i32, velocity: [f64; 3]) -> Option<i32> {
    owner_action(|players| players.plugin_set_player_velocity(id, velocity))
}

pub fn health(id: i32) -> Option<f64> {
    Some(f64::from(
        crate::plugins::live_access()?
            .players
            .plugin_player_health(id)?,
    ))
}

pub fn damage(id: i32, amount: f64, source: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    match live.players.plugin_damage_player(id, amount, source) {
        Ok(applied) => Some(i32::from(applied)),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub fn swing(id: i32, hand: i32) -> Option<i32> {
    let offhand = match hand {
        0 => false,
        1 => true,
        _ => return None,
    };
    owner_action(|players| players.plugin_swing_player(id, offhand))
}

pub fn state(id: i32, field: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    if field == 12 {
        // The legacy packed control snapshot cannot encode full-range air
        // and freeze ticks. Expose its control fields independently.
        let state = live.players.state(id)?;
        return Some(i32::from_le_bytes([
            state.mode.id(),
            state.flags,
            state.input | (u8::from(state.flying) << 7),
            state.stance,
        ]));
    }
    live.players.plugin_player_state(id, field)
}

pub fn edit_state(id: i32, field: i32, value: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    match live.players.plugin_edit_player_state(id, field, value) {
        Ok(true) => Some(1),
        Ok(false) => Some(-3),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub fn update_inventory(id: i32) -> Option<i32> {
    owner_action(|players| players.plugin_update_inventory(id))
}

pub(crate) fn cooldown(
    id: i32,
    group: &str,
    ticks: i32,
    decide: Option<extern "C" fn(i32) -> i32>,
) -> Option<i32> {
    let key: rustolia::paper_api_registry::Key = group.parse().ok()?;
    let group = key.to_string();
    let live = crate::plugins::live_access()?;
    let players = &live.players;
    match (ticks, decide) {
        (-1, None) => match players.plugin_item_cooldown(id, &group) {
            Ok(ticks) => Some(ticks),
            Err(WrongOwner) => Some(-2),
            Err(Unavailable) => None,
        },
        (0.., Some(decide)) => match players.check_plugin_owner(id) {
            Ok(()) => {
                // The event may reenter the API on this owner. Hold no roster
                // lock across the synchronous listener call.
                let result = match decide(ticks) {
                    -1 => None,
                    value @ 0.. => Some(value),
                    _ => return None,
                };
                owner_action(|players| players.plugin_set_item_cooldown(id, group, result))
            }
            Err(WrongOwner) => Some(-2),
            Err(Unavailable) => None,
        },
        _ => None,
    }
}

//! Ability, exposure and visual edits are validated on the login's owner and queued
//! against that login. Getters include the callback's accepted writes.

use rustolia::play::PluginBlockError::{Unavailable, WrongOwner};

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

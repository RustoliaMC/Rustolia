//! Flight and exposure edits are validated on the login's owner and queued
//! against that login. Getters include the callback's accepted writes.

use rustolia::play::PluginBlockError::{Unavailable, WrongOwner};

pub fn state(id: i32, field: i32) -> Option<i32> {
    crate::plugins::live_access()?
        .players
        .plugin_player_state(id, field)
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

//! World game rule overrides.
use super::*;

payload! { WorldGameRuleChangeEvent {
    world: Handle, command_sender: Option<Handle>, game_rule: Key, value: String => set_value,
} }

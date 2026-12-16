use super::{PlayerEntities, Slot, mailbox};
use crate::play::PluginBlockError::{self, Unavailable, WrongOwner};

pub(in crate::play) const INVISIBLE: u8 = 0x20;
pub(in crate::play) const GLOWING: u8 = 0x40;
const MAX_FREEZE_TICKS: i32 = 140;

#[derive(Clone, Copy)]
pub(in crate::play) struct State {
    pub allow_flight: bool,
    pub flying: bool,
    pub fire: i32,
    pub air: i32,
    pub max_air: i32,
    pub fly_speed: f32,
    pub walk_speed: f32,
    pub frozen: i32,
    pub flags: u8,
    pub glowing_effect: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::play) enum Edit {
    AllowFlight(bool),
    Flying(bool),
    Fire(i32),
    Air(i32),
    FlySpeed(u32),
    WalkSpeed(u32),
    Freeze(i32),
    Glowing(bool),
    Invisible(bool),
}

impl Edit {
    fn decode(field: i32, value: i32) -> Option<Self> {
        let bits = value as u32;
        let speed_is_valid = || (-1.0..=1.0).contains(&f32::from_bits(bits));
        Some(match (field, value) {
            (0, 0 | 1) => Self::AllowFlight(value == 1),
            (1, 0 | 1) => Self::Flying(value == 1),
            (2, _) => Self::Fire(value),
            (3, _) => Self::Air(value),
            (5, _) if speed_is_valid() => Self::FlySpeed(bits),
            (6, _) if speed_is_valid() => Self::WalkSpeed(bits),
            (7, 0..) => Self::Freeze(value),
            (9, 0 | 1) => Self::Glowing(value == 1),
            (10, 0 | 1) => Self::Invisible(value == 1),
            _ => return None,
        })
    }

    pub(in crate::play) fn apply(self, state: &mut State) -> bool {
        match self {
            Self::AllowFlight(value) => {
                state.allow_flight = value;
                state.flying &= value;
            }
            Self::Flying(true) if !state.allow_flight => return false,
            Self::Flying(value) => state.flying = value,
            Self::Fire(value) => state.fire = value,
            Self::Air(value) => state.air = value,
            Self::FlySpeed(bits) => state.fly_speed = f32::from_bits(bits) / 2.0,
            Self::WalkSpeed(bits) => state.walk_speed = f32::from_bits(bits) / 2.0,
            Self::Freeze(value) => state.frozen = value,
            Self::Glowing(value) => {
                let glowing = value || state.glowing_effect;
                state.flags = (state.flags & !GLOWING) | (u8::from(glowing) * GLOWING);
            }
            Self::Invisible(value) => {
                state.flags = (state.flags & !INVISIBLE) | (u8::from(value) * INVISIBLE);
            }
        }
        true
    }
}

impl super::Staged {
    fn projected_plugin_state(&self) -> Option<State> {
        let mut state = self.plugin_state?;
        for &edit in &self.plugin_state_edits {
            edit.apply(&mut state);
        }
        Some(state)
    }
}

impl PlayerEntities {
    pub fn plugin_player_state(&self, id: i32, field: i32) -> Option<i32> {
        self.plugin_player_uuid(id)?;
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let state = staged.as_ref()?.in_view(self)?.projected_plugin_state()?;
        Some(match field {
            0 => i32::from(state.allow_flight),
            1 => i32::from(state.flying),
            2 => state.fire,
            3 => state.air,
            4 => state.max_air,
            5 => (state.fly_speed * 2.0).to_bits() as i32,
            6 => (state.walk_speed * 2.0).to_bits() as i32,
            7 => state.frozen,
            8 => MAX_FREEZE_TICKS,
            11 => i32::from(state.flags),
            _ => return None,
        })
    }

    /// False means that flight was requested without permission.
    pub fn plugin_edit_player_state(
        &self,
        id: i32,
        field: i32,
        value: i32,
    ) -> Result<bool, PluginBlockError> {
        let edit = Edit::decode(field, value).ok_or(Unavailable)?;
        self.plugin_player_uuid(id).ok_or(Unavailable)?;
        if !self.owns_entity(id) {
            return Err(WrongOwner);
        }
        let staged = self.staged(id).ok_or(Unavailable)?;
        let mut staged = staged.lock().map_err(|_| Unavailable)?;
        let current = staged.as_mut().ok_or(Unavailable)?;
        current.in_view(self).ok_or(Unavailable)?;
        let mut state = current.projected_plugin_state().ok_or(Unavailable)?;
        if !edit.apply(&mut state) {
            return Ok(false);
        }
        // Update the projected view only when the same login's mailbox
        // accepts the write. The consumer retires it in submission order.
        if self.plugin_command(id, mailbox::Request::PluginState(edit)) != Some(true) {
            return Err(Unavailable);
        }
        current.plugin_state_edits.push_back(edit);
        Ok(true)
    }
}

impl Slot {
    pub(in crate::play) fn refresh_plugin_state(&self, state: State) {
        if let Some(current) = self.staged.lock().unwrap().as_mut() {
            current.plugin_state = Some(state);
        }
    }

    pub(in crate::play) fn complete_plugin_state(&self, edit: Edit, state: State) {
        if let Some(current) = self.staged.lock().unwrap().as_mut() {
            let completed = current.plugin_state_edits.pop_front();
            debug_assert!(completed == Some(edit));
            current.plugin_state = Some(state);
        }
    }
}

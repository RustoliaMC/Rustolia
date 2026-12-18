use std::{collections::VecDeque, sync::Mutex};

use super::{PlayerEntities, Slot, mailbox};
use crate::effects::{ActiveEffects, Details, Event, Instance, Kind};
use crate::play::PluginBlockError::{self, Unavailable, WrongOwner};

pub(in crate::play) const INVISIBLE: u8 = 0x20;
pub(in crate::play) const GLOWING: u8 = 0x40;
const MAX_FREEZE_TICKS: i32 = 140;

#[derive(Clone, Copy)]
pub(in crate::play) struct State {
    pub velocity: [f64; 3],
    pub allow_flight: bool,
    pub flying: bool,
    pub fire: i32,
    pub air: i32,
    pub max_air: i32,
    pub fly_speed: f32,
    pub walk_speed: f32,
    pub frozen: i32,
    pub flags: u8,
    pub glowing_tag: bool,
    pub invisibility_override: Option<(bool, bool)>,
}

pub(in crate::play) struct Snapshot {
    pub state: State,
    pub effects: ActiveEffects,
}

impl Snapshot {
    fn sync_effect_flags(&mut self) {
        let has_invisibility = self.effects.get(Kind::Invisibility).is_some();
        if let Some((false, had_effect)) = self.state.invisibility_override
            && had_effect != has_invisibility
        {
            self.state.invisibility_override = None;
        }
        let invisible = self
            .state
            .invisibility_override
            .map_or(has_invisibility, |(value, _)| value);
        let glowing = self.state.glowing_tag || self.effects.get(Kind::Glowing).is_some();
        self.state.flags = (self.state.flags & !(GLOWING | INVISIBLE))
            | (u8::from(glowing) * GLOWING)
            | (u8::from(invisible) * INVISIBLE);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::play) struct EffectEdit {
    pub kind: Kind,
    pub next: Option<Details>,
    pub override_effect: bool,
}

impl EffectEdit {
    pub fn apply(self, effects: &mut ActiveEffects) -> std::io::Result<Option<Event>> {
        match self.next {
            Some(next) => effects.give_with_override(self.kind, next, Some(self.override_effect)),
            None => Ok(effects.remove(self.kind)),
        }
    }
}

/// Adjacent effects share one mailbox slot, so a bulk clear can fit even
/// when every supported kind is active. Taking the batch seals it.
pub(in crate::play) struct EffectBatch(Mutex<Option<Vec<EffectEdit>>>);

impl EffectBatch {
    pub(super) fn new(edit: EffectEdit) -> Self {
        Self(Mutex::new(Some(vec![edit])))
    }

    pub(super) fn push(&self, edit: EffectEdit) -> bool {
        let mut batch = self.0.lock().unwrap();
        let Some(edits) = batch.as_mut().filter(|edits| edits.len() < Kind::ALL.len()) else {
            return false;
        };
        edits.push(edit);
        true
    }

    pub(in crate::play) fn take(&self) -> Vec<EffectEdit> {
        self.0.lock().unwrap().take().unwrap_or_default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::play) enum Pending {
    State(Edit),
    Effect(EffectEdit),
    Damage(Damage),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::play) struct Damage {
    amount: u64,
    pub source: i32,
    pub kind: &'static str,
    pub lethal: bool,
    pub kill: bool,
}

impl Damage {
    pub fn health_after(self, health: f32) -> f32 {
        let floor = if self.lethal {
            0.
        } else {
            health.min(f32::MIN_POSITIVE)
        };
        ((f64::from(health) - f64::from_bits(self.amount)) as f32).max(floor)
    }

    pub fn amount(self) -> f32 {
        f64::from_bits(self.amount) as f32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::play) enum Edit {
    Velocity([u64; 3]),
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

    pub(in crate::play) fn apply(self, state: &mut State, effects: &ActiveEffects) -> bool {
        match self {
            Self::Velocity(bits) => state.velocity = bits.map(f64::from_bits),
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
                state.glowing_tag = value;
                let glowing = value || effects.get(Kind::Glowing).is_some();
                state.flags = (state.flags & !GLOWING) | (u8::from(glowing) * GLOWING);
            }
            Self::Invisible(value) => {
                state.invisibility_override =
                    Some((value, effects.get(Kind::Invisibility).is_some()));
                state.flags = (state.flags & !INVISIBLE) | (u8::from(value) * INVISIBLE);
            }
        }
        true
    }
}

impl super::Staged {
    fn projected_plugin_health(&self) -> Option<f32> {
        let health = self.details.as_ref()?.vitals.health;
        Some(
            self.plugin_state_edits
                .iter()
                .fold(health, |health, edit| match edit {
                    Pending::Damage(damage) => damage.health_after(health),
                    _ => health,
                }),
        )
    }

    fn projected_plugin_state(&self) -> Option<Snapshot> {
        let base = self.plugin_state.as_ref()?;
        let mut snapshot = Snapshot {
            state: base.state,
            effects: base.effects.clone(),
        };
        for &edit in &self.plugin_state_edits {
            match edit {
                Pending::State(edit) => {
                    edit.apply(&mut snapshot.state, &snapshot.effects);
                }
                Pending::Effect(edit) => {
                    edit.apply(&mut snapshot.effects).ok()?;
                    snapshot.sync_effect_flags();
                }
                Pending::Damage(_) => {}
            }
        }
        Some(snapshot)
    }
}

impl PlayerEntities {
    pub fn plugin_player_health(&self, id: i32) -> Option<f32> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        staged.as_ref()?.in_view(self)?.projected_plugin_health()
    }

    pub fn plugin_damage_player(
        &self,
        id: i32,
        amount: f64,
        source: i32,
    ) -> Result<bool, PluginBlockError> {
        if id <= 0 || !amount.is_finite() || amount <= 0. || source < 0 {
            return Err(Unavailable);
        }
        self.check_plugin_owner(id)?;
        let kind = if source == 0 {
            "minecraft:generic"
        } else if self.plugin_player_uuid(source).is_some() {
            "minecraft:player_attack"
        } else {
            "minecraft:mob_attack"
        };
        self.queue_plugin_damage(
            id,
            Damage {
                amount: amount.to_bits(),
                source,
                kind,
                lethal: false,
                kill: false,
            },
        )
    }

    pub(super) fn queue_explicit_plugin_damage(
        &self,
        id: i32,
        amount: f32,
        source: i32,
        kind: &'static str,
        kill: bool,
    ) -> Result<bool, PluginBlockError> {
        if id <= 0 || !amount.is_finite() || amount <= 0. || source < 0 || kind.is_empty() {
            return Err(Unavailable);
        }
        self.check_plugin_owner(id)?;
        self.queue_plugin_damage(
            id,
            Damage {
                amount: f64::from(amount).to_bits(),
                source,
                kind,
                lethal: true,
                kill,
            },
        )
    }

    fn queue_plugin_damage(&self, id: i32, damage: Damage) -> Result<bool, PluginBlockError> {
        let staged = self.staged(id).ok_or(Unavailable)?;
        let mut staged = staged.lock().map_err(|_| Unavailable)?;
        let current = staged.as_mut().ok_or(Unavailable)?;
        current.in_view(self).ok_or(Unavailable)?;
        if current.projected_plugin_health().ok_or(Unavailable)? <= 0. {
            return Ok(false);
        }
        if damage.lethal {
            if current.plugin_combat.len() >= mailbox::CAPACITY {
                return Err(Unavailable);
            }
            current.plugin_combat.push_back(damage);
        } else {
            if self.plugin_command(id, mailbox::Request::PluginDamage(damage)) != Some(true) {
                return Err(Unavailable);
            }
            current
                .plugin_state_edits
                .push_back(Pending::Damage(damage));
        }
        Ok(true)
    }

    pub fn plugin_player_velocity(&self, id: i32) -> Option<[f64; 3]> {
        self.plugin_player_uuid(id)?;
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let current = staged.as_ref()?.in_view(self)?;
        let velocity = current.plugin_state.as_ref()?.state.velocity;
        Some(
            current
                .plugin_state_edits
                .iter()
                .rev()
                .find_map(|edit| match edit {
                    Pending::State(Edit::Velocity(bits)) => Some(bits.map(f64::from_bits)),
                    _ => None,
                })
                .unwrap_or(velocity),
        )
    }

    pub fn plugin_set_player_velocity(
        &self,
        id: i32,
        velocity: [f64; 3],
    ) -> Result<(), PluginBlockError> {
        if !velocity.into_iter().all(f64::is_finite) {
            return Err(Unavailable);
        }
        self.edit_plugin_state(id, Edit::Velocity(velocity.map(f64::to_bits)))?;
        Ok(())
    }

    pub fn plugin_swing_player(&self, id: i32, offhand: bool) -> Result<(), PluginBlockError> {
        self.check_plugin_owner(id)?;
        if self.plugin_command(id, mailbox::Request::PluginSwing(offhand)) != Some(true) {
            return Err(Unavailable);
        }
        Ok(())
    }

    pub fn plugin_player_state(&self, id: i32, field: i32) -> Option<i32> {
        self.plugin_player_uuid(id)?;
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let state = staged
            .as_ref()?
            .in_view(self)?
            .projected_plugin_state()?
            .state;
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
        self.edit_plugin_state(id, edit)
    }

    fn edit_plugin_state(&self, id: i32, edit: Edit) -> Result<bool, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let staged = self.staged(id).ok_or(Unavailable)?;
        let mut staged = staged.lock().map_err(|_| Unavailable)?;
        let current = staged.as_mut().ok_or(Unavailable)?;
        current.in_view(self).ok_or(Unavailable)?;
        let mut snapshot = current.projected_plugin_state().ok_or(Unavailable)?;
        if !edit.apply(&mut snapshot.state, &snapshot.effects) {
            return Ok(false);
        }
        // Update the projected view only when the same login's mailbox
        // accepts the write. The consumer retires it in submission order.
        if self.plugin_command(id, mailbox::Request::PluginState(edit)) != Some(true) {
            return Err(Unavailable);
        }
        current.plugin_state_edits.push_back(Pending::State(edit));
        Ok(true)
    }

    pub fn check_plugin_owner(&self, id: i32) -> Result<(), PluginBlockError> {
        self.plugin_player_uuid(id).ok_or(Unavailable)?;
        if !self.owns_entity(id) {
            return Err(WrongOwner);
        }
        Ok(())
    }

    pub fn plugin_effects(&self, id: i32) -> Option<ActiveEffects> {
        self.plugin_player_uuid(id)?;
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        Some(
            staged
                .as_ref()?
                .in_view(self)?
                .projected_plugin_state()?
                .effects,
        )
    }

    /// The listener runs on the current owner, outside the roster lock.
    /// Its accepted edit is then queued against the same login.
    pub fn plugin_change_effect(
        &self,
        id: i32,
        kind: Kind,
        next: Option<Details>,
        decide: impl FnOnce(Option<&Instance>, bool) -> Option<bool>,
    ) -> Result<bool, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let effects = self.plugin_effects(id).ok_or(Unavailable)?;
        let old = effects.get(kind);
        if old.is_none() && next.is_none() {
            return Ok(false);
        }
        let will_override = match (old, next) {
            (Some(old), Some(next)) => old.would_update(next),
            (_, None) => true,
            (None, Some(_)) => false,
        };
        let Some(override_effect) = decide(old, will_override) else {
            return Ok(false);
        };
        self.check_plugin_owner(id)?;
        let edit = EffectEdit {
            kind,
            next,
            override_effect,
        };
        let staged = self.staged(id).ok_or(Unavailable)?;
        let mut staged = staged.lock().map_err(|_| Unavailable)?;
        let current = staged.as_mut().ok_or(Unavailable)?;
        current.in_view(self).ok_or(Unavailable)?;
        let mut snapshot = current.projected_plugin_state().ok_or(Unavailable)?;
        let changed = edit
            .apply(&mut snapshot.effects)
            .map_err(|_| Unavailable)?
            .is_some();
        if self.plugin_effect_command(id, edit) != Some(true) {
            return Err(Unavailable);
        }
        current.plugin_state_edits.push_back(Pending::Effect(edit));
        Ok(changed)
    }
}

impl Slot {
    pub(in crate::play) fn take_plugin_combat(&self) -> VecDeque<Damage> {
        self.staged
            .lock()
            .unwrap()
            .as_mut()
            .map(|current| std::mem::take(&mut current.plugin_combat))
            .unwrap_or_default()
    }

    pub(in crate::play) fn complete_plugin_damage(
        &self,
        damage: Damage,
        source: super::DetailSource<'_>,
    ) {
        if let Some(current) = self.staged.lock().unwrap().as_mut() {
            let completed = current.plugin_state_edits.pop_front();
            debug_assert!(completed == Some(Pending::Damage(damage)));
            let mut details = source.snapshot(current.details.take());
            super::xp::project(&current.xp_edits, &current.mends, &mut details);
            current.details = Some(details);
        }
    }

    pub(in crate::play) fn refresh_plugin_state(&self, state: Snapshot) {
        if let Some(current) = self.staged.lock().unwrap().as_mut() {
            current.plugin_state = Some(state);
        }
    }

    pub(in crate::play) fn complete_plugin_state(&self, edit: Pending, state: Snapshot) {
        if let Some(current) = self.staged.lock().unwrap().as_mut() {
            let completed = current.plugin_state_edits.pop_front();
            debug_assert!(completed == Some(edit));
            current.plugin_state = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lethal_plugin_damage_can_reach_zero() {
        let hit = Damage {
            amount: 30_f64.to_bits(),
            source: 0,
            kind: "minecraft:generic",
            lethal: false,
            kill: false,
        };
        assert_eq!(hit.health_after(20.), f32::MIN_POSITIVE);
        assert_eq!(
            Damage {
                lethal: true,
                ..hit
            }
            .health_after(20.),
            0.
        );
    }
}

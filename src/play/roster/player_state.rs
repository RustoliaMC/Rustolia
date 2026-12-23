use std::{collections::VecDeque, sync::Mutex};

use super::{PlayerEntities, Slot, mailbox};
use crate::effects::{ActiveEffects, Details, Event, Instance, Kind};
use crate::play::PluginBlockError::{self, Unavailable, WrongOwner};
use crate::player_data::Vitals;

pub(in crate::play) const INVISIBLE: u8 = 0x20;
pub(in crate::play) const GLOWING: u8 = 0x40;
const MAX_FREEZE_TICKS: i32 = 140;
pub(in crate::play) const SHIELD_DELAY: u32 = 5; // BlocksAttacks.blockDelayTicks(0.25s)

#[derive(Clone, Copy)]
pub(in crate::play) struct Controls {
    pub no_physics: bool,
    pub no_gravity: bool,
    pub silent: bool,
    pub visual_fire: Option<bool>,
    pub flying_fall_damage: Option<bool>,
    pub food_rates: [i32; 3],
    pub sleeping_ignored: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            no_physics: false,
            no_gravity: false,
            silent: false,
            visual_fire: None,
            flying_fall_damage: None,
            food_rates: Vitals::DEFAULT_RATES,
            sleeping_ignored: false,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::play) struct ItemUse {
    pub offhand: bool,
    pub duration: i32,
    pub remaining: i32,
    pub block_delay: Option<i32>,
}

impl ItemUse {
    fn blocking(self) -> bool {
        self.block_delay.is_some_and(|delay| self.duration - self.remaining >= delay)
    }
}

#[derive(Clone, Copy, Default)]
pub(in crate::play) struct State {
    pub active: Option<ItemUse>,
    pub bed: Option<[i32; 3]>,
    pub sleep_ticks: i32,
    pub vehicle: Option<i32>,
    pub controls: Controls,
    pub vitals: Vitals,
    pub portal_cooldown: i32,
    pub freeze_locked: bool,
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
    pub environment_flags: u8,
}

pub(in crate::play) struct Snapshot {
    pub state: State,
    pub effects: ActiveEffects,
}

impl Snapshot {
    fn sync_glowing(&mut self) {
        // Effect reads are immediate. Invisibility remains the last living
        // tick's flag unless explicitly set by a direct entity edit.
        let glowing = self.state.glowing_tag || self.effects.get(Kind::Glowing).is_some();
        self.state.flags = (self.state.flags & !GLOWING) | (u8::from(glowing) * GLOWING);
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
    FallDistance(u32),
    Gravity(bool),
    Silent(bool),
    NoPhysics(bool),
    PortalCooldown(i32),
    FreezeLocked(bool),
    VisualFire(Option<bool>),
    FlyingFallDamage(Option<bool>),
    FoodRate(usize, i32),
    Food(i32),
    Saturation(u32),
    Exhaustion(u32),
    StartUse(ItemUse),
    Remaining(i32),
    EndUse { complete: bool },
    Sleep([i32; 3], bool),
    Wake(bool),
    SleepingIgnored(bool),
    Vehicle(Option<i32>),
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
            // Extended player fields mirror RustApiBridge.PlayerState.
            (32, _) if f32::from_bits(bits).is_finite() => Self::FallDistance(bits),
            (33, 0 | 1) => Self::Gravity(value == 1),
            (34, 0 | 1) => Self::Silent(value == 1),
            (35, 0 | 1) => Self::NoPhysics(value == 1),
            (36, _) => Self::PortalCooldown(value),
            (37, 0 | 1) => Self::FreezeLocked(value == 1),
            (38, -1..=1) => Self::VisualFire((value != -1).then_some(value == 1)),
            (39, -1..=1) => Self::FlyingFallDamage((value != -1).then_some(value == 1)),
            (40..=42, _) => Self::FoodRate((field - 40) as usize, value),
            (43, _) => Self::Food(value),
            (44, _) if f32::from_bits(bits).is_finite() => Self::Saturation(bits),
            (45, _) if f32::from_bits(bits).is_finite() => Self::Exhaustion(bits),
            (52..=55, 0..) => Self::StartUse(ItemUse {
                offhand: field % 2 != 0,
                duration: value,
                remaining: value,
                block_delay: (field >= 54).then_some(SHIELD_DELAY as i32),
            }),
            (56, 0..) => Self::Remaining(value),
            (57, 0 | 1) => Self::EndUse { complete: value == 1 },
            (61, 0 | 1) => Self::SleepingIgnored(value == 1),
            (62, 0 | 1) => Self::Wake(value == 1),
            (67, 0..) => Self::Vehicle((value != 0).then_some(value)),
            _ => return None,
        })
    }

    pub(in crate::play) fn apply(self, state: &mut State, effects: &ActiveEffects) -> bool {
        match self {
            Self::StartUse(active) => {
                if state.active.is_none() {
                    state.active = Some(active);
                }
            }
            Self::Remaining(ticks) => match &mut state.active {
                Some(active) if ticks <= active.duration => active.remaining = ticks,
                None if ticks == 0 => (),
                _ => return false,
            },
            Self::EndUse { .. } => state.active = None,
            Self::Sleep(head, _) => {
                if state.bed.is_some() {
                    return false;
                }
                state.bed = Some(head);
                state.sleep_ticks = 0;
            }
            Self::Wake(_) => {
                state.bed = None;
                state.sleep_ticks = 0;
            }
            Self::SleepingIgnored(value) => state.controls.sleeping_ignored = value,
            Self::Vehicle(vehicle) => state.vehicle = vehicle,
            Self::FallDistance(bits) => state.vitals.fall_distance = f64::from(f32::from_bits(bits)),
            Self::Gravity(enabled) => state.controls.no_gravity = !enabled,
            Self::Silent(value) => state.controls.silent = value,
            Self::NoPhysics(value) => state.controls.no_physics = value,
            Self::PortalCooldown(value) => state.portal_cooldown = value,
            Self::FreezeLocked(value) => state.freeze_locked = value,
            Self::VisualFire(value) => state.controls.visual_fire = value,
            Self::FlyingFallDamage(value) => state.controls.flying_fall_damage = value,
            Self::FoodRate(index, value) => state.controls.food_rates[index] = value,
            Self::Food(value) => state.vitals.food = value,
            Self::Saturation(bits) => state.vitals.saturation = f32::from_bits(bits),
            Self::Exhaustion(bits) => state.vitals.exhaustion = f32::from_bits(bits),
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
                    snapshot.sync_glowing();
                }
                Pending::Damage(_) => {}
            }
        }
        Some(snapshot)
    }
}

impl PlayerEntities {
    pub(in crate::play) fn paired_physics(&self, id: i32) -> Option<(bool, bool)> {
        let staged = self.staged(id)?;
        let staged = staged.lock().ok()?;
        let controls = staged.as_ref()?.plugin_state.as_ref()?.state.controls;
        Some((controls.silent, controls.no_gravity))
    }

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
            32 => (state.vitals.fall_distance as f32).to_bits() as i32,
            33 => i32::from(!state.controls.no_gravity),
            34 => i32::from(state.controls.silent),
            35 => i32::from(state.controls.no_physics),
            36 => state.portal_cooldown,
            37 => i32::from(state.freeze_locked),
            38 => state.controls.visual_fire.map_or(-1, i32::from),
            39 => state.controls.flying_fall_damage.map_or(-1, i32::from),
            40..=42 => state.controls.food_rates[(field - 40) as usize],
            43 => state.vitals.food,
            44 => state.vitals.saturation.to_bits() as i32,
            45 => state.vitals.exhaustion.to_bits() as i32,
            56 => state.active.map_or(0, |a| a.remaining),
            58 => state.active.map_or(0, |a| 1 + i32::from(a.offhand)),
            59 => state.active.map_or(0, |a| a.duration - a.remaining),
            60 => i32::from(state.active.is_some_and(ItemUse::blocking)),
            61 => i32::from(state.controls.sleeping_ignored),
            63 => i32::from(state.bed.is_some()),
            64..=66 => state.bed?[(field - 64) as usize],
            67 => state.vehicle.unwrap_or(0),
            68 => state.sleep_ticks,
            70 => i32::from(state.environment_flags),
            _ => return None,
        })
    }

    /// Queue a complete head position in one edit, never three independently visible axes.
    pub fn plugin_sleep(&self, id: i32, head: [i32; 3], force: bool) -> Result<bool, PluginBlockError> {
        self.edit_plugin_state(id, Edit::Sleep(head, force))
    }

    /// False means the requested transition is invalid for the projected state.
    pub fn plugin_edit_player_state(
        &self,
        id: i32,
        field: i32,
        value: i32,
    ) -> Result<bool, PluginBlockError> {
        // Explicit animation overloads carry the duration separately so the
        // full non-negative int range survives the two-word state ABI.
        if (46..=51).contains(&field) && value >= 0 {
            self.check_plugin_owner(id)?;
            let swing = crate::commands::view::Swing {
                offhand: field >= 49,
                animation: ((field - 46) % 3) as u8,
                duration: value,
            };
            return match self.plugin_command(id, mailbox::Request::PluginAnimation(swing)) {
                Some(true) => Ok(true),
                _ => Err(Unavailable),
            };
        }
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
    pub(in crate::play) fn current_vehicle(&self) -> Option<i32> {
        self.staged.lock().ok()?.as_ref()?.metadata.vehicle
    }

    // Recheck the published chain on attachment and each follow tick. A
    // disconnect, dimension change or concurrent cycle invalidates the seat.
    pub(in crate::play) fn player_mount_pose(&self, id: i32) -> Option<super::Pose> {
        let peers = self.roster.peers.lock().ok()?;
        let mut current = id;
        let pose = peers.get(&id)?.pose?.0;
        for _ in 0..=peers.len() {
            if current == self.id {
                return None;
            }
            let Some(peer) = peers.get(&current) else { return Some(pose) };
            if peer.dimension != self.dimension() || peer.metadata.dead {
                return None;
            }
            let Some(parent) = peer.metadata.vehicle else { return Some(pose) };
            current = parent;
        }
        None
    }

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
    fn projected_use_rejects_invalid_timers_and_clears_blocking() {
        let mut state = State::default();
        let effects = ActiveEffects::default();
        assert!(!Edit::Remaining(1).apply(&mut state, &effects));
        assert!(Edit::decode(55, 72_000).unwrap().apply(&mut state, &effects));
        assert!(!state.active.unwrap().blocking());
        assert!(Edit::Remaining(71_995).apply(&mut state, &effects));
        assert!(!Edit::Remaining(72_001).apply(&mut state, &effects));
        assert!(state.active.unwrap().blocking());
        assert!(Edit::EndUse { complete: false }.apply(&mut state, &effects));
        assert!(state.active.is_none());
    }

    #[test]
    fn projected_sleep_and_mount_edits_preserve_identity() {
        let mut state = State::default();
        let effects = ActiveEffects::default();
        assert!(Edit::SleepingIgnored(true).apply(&mut state, &effects));
        assert!(Edit::Sleep([-32, 78, 11], true).apply(&mut state, &effects));
        assert!(!Edit::Sleep([0; 3], true).apply(&mut state, &effects));
        assert_eq!(state.bed, Some([-32, 78, 11]));
        assert!(Edit::Wake(false).apply(&mut state, &effects));
        assert!(state.bed.is_none() && state.controls.sleeping_ignored);
        for (id, expected) in [(45, Some(45)), (0, None)] {
            assert!(Edit::decode(67, id).unwrap().apply(&mut state, &effects));
            assert_eq!(state.vehicle, expected);
        }
    }

    #[test]
    fn physics_projection_resets_the_landing_accumulator_and_preserves_overrides() {
        let mut state = State::default();
        state.vitals.fall_distance = 17.;
        for (key, value) in [(32, 0), (33, 0), (34, 1), (35, 1), (36, 77), (37, 1), (38, 0), (39, 1)] {
            assert!(Edit::decode(key, value).unwrap().apply(&mut state, &ActiveEffects::default()));
        }
        assert_eq!(state.vitals.landing_damage(-1., true, 1.), 0);
        assert!(state.controls.no_gravity && state.controls.silent && state.controls.no_physics);
        assert!(state.freeze_locked);
        assert_eq!(state.portal_cooldown, 77);
        assert_eq!(state.controls.visual_fire, Some(false));
        assert_eq!(state.controls.flying_fall_damage, Some(true));
        assert!(Edit::decode(38, -1).unwrap().apply(&mut state, &ActiveEffects::default()));
        assert_eq!(state.controls.visual_fire, None);
        assert!(Edit::decode(32, f32::NAN.to_bits() as i32).is_none());
        assert!(Edit::decode(39, 2).is_none());
    }

    #[test]
    fn food_edits_keep_independent_values_and_use_each_player_clock() -> std::io::Result<()> {
        use crate::properties::Difficulty;
        let mut state = State::default();
        let bits = |value: f32| value.to_bits() as i32;
        for (key, value) in [
            (43, 5), (44, bits(10.)), (43, 4), (45, bits(52.)),
            (40, 2), (41, 3), (42, -1),
        ] {
            assert!(Edit::decode(key, value).unwrap().apply(&mut state, &ActiveEffects::default()));
        }
        let rates = state.controls.food_rates;
        assert_eq!(State::default().controls.food_rates, [10, 80, 80]);
        let food = &mut state.vitals;
        assert_eq!((food.food, food.saturation, food.exhaustion), (4, 10., 52.));
        let tick = |food: &mut Vitals| {
            food.tick_food_at(Difficulty::Hard, true, 20., rates, |_, change| Ok(Some(change)))
        };
        food.health = 12.;
        food.exhaustion = -2.;
        food.food = 21;
        assert!(!tick(food)?);
        assert_eq!(food.health, 12.);
        assert!(!tick(food)?);
        assert_eq!(food.health, 13.);
        food.food = 18;
        food.saturation = 0.;
        food.exhaustion = 0.;
        for expected in [13., 13., 14.] {
            assert!(!tick(food)?);
            assert_eq!(food.health, expected);
        }
        food.exhaustion = 0.;
        food.food = -1;
        assert!(tick(food)?);
        assert_eq!(&food.packet()[4..9], &[255, 255, 255, 255, 15]);
        Ok(())
    }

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

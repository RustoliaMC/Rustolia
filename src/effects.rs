//! Active and hidden player effects advance on the player's tick. Potions
//! apply instant effects directly. Commands and stews add timed instances.
mod health;
pub(crate) use health::write_max_health;
mod area;
pub mod cloud;
#[cfg(test)]
mod levitation;
pub(crate) mod luck;
mod mining;
mod save;
mod wire;
pub(crate) use area::Delivery;
pub use area::{potion_color, splash_intensity, water_bottle_contact};
pub(crate) use mining::AttackSpeed;
pub(crate) use wire::LivingModifiers;
pub use wire::{REMOVE_MOB_EFFECT, UPDATE_MOB_EFFECT, absorption_field};

use crate::brewing::Effect;
use crate::protocol::invalid;
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    BadOmen,
    HeroOfTheVillage,
    TrialOmen,
    RaidOmen,
    Glowing,
    Darkness,
    Absorption,
    Blindness,
    Hunger,
    Nausea,
    Speed,
    Slowness,
    Haste,
    MiningFatigue,
    ConduitPower,
    JumpBoost,
    Regeneration,
    Resistance,
    FireResistance,
    WaterBreathing,
    BreathOfTheNautilus,
    DolphinsGrace,
    Invisibility,
    NightVision,
    Poison,
    Luck,
    Unluck,
    Saturation,
    SlowFalling,
    Levitation,
    Strength,
    Weakness,
    Wither,
    Infested,
    // These three effects trigger on KILLED only. The Canvas pin's
    // LivingEntity.tickDeath skips ServerPlayer removal. Instead
    // ServerGamePacketListenerImpl.handleClientCommand calls ServerPlayer.respawn,
    // which removes the player with CHANGED_DIMENSION. LivingEntity.remove
    // therefore skips triggerOnDeathMobEffects and ServerPlayer.reset clears
    // the effects. Mob deaths need separate removal callbacks.
    Oozing,
    Weaving,
    WindCharged,
    InstantHealth,
    InstantDamage,
    HealthBoost,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::BadOmen => "minecraft:bad_omen",
            Self::HeroOfTheVillage => "minecraft:hero_of_the_village",
            Self::TrialOmen => "minecraft:trial_omen",
            Self::RaidOmen => "minecraft:raid_omen",
            Self::Glowing => "minecraft:glowing",
            Self::Darkness => "minecraft:darkness",
            Self::Absorption => "minecraft:absorption",
            Self::Blindness => "minecraft:blindness",
            Self::Hunger => "minecraft:hunger",
            Self::Nausea => "minecraft:nausea",
            Self::Speed => "minecraft:speed",
            Self::Slowness => "minecraft:slowness",
            Self::Haste => "minecraft:haste",
            Self::MiningFatigue => "minecraft:mining_fatigue",
            Self::ConduitPower => "minecraft:conduit_power",
            Self::JumpBoost => "minecraft:jump_boost",
            Self::Regeneration => "minecraft:regeneration",
            Self::Resistance => "minecraft:resistance",
            Self::FireResistance => "minecraft:fire_resistance",
            Self::WaterBreathing => "minecraft:water_breathing",
            Self::BreathOfTheNautilus => "minecraft:breath_of_the_nautilus",
            Self::DolphinsGrace => "minecraft:dolphins_grace",
            Self::Invisibility => "minecraft:invisibility",
            Self::NightVision => "minecraft:night_vision",
            Self::Poison => "minecraft:poison",
            Self::Luck => "minecraft:luck",
            Self::Unluck => "minecraft:unluck",
            Self::Saturation => "minecraft:saturation",
            Self::SlowFalling => "minecraft:slow_falling",
            Self::Levitation => "minecraft:levitation",
            Self::Strength => "minecraft:strength",
            Self::Weakness => "minecraft:weakness",
            Self::Wither => "minecraft:wither",
            Self::Infested => "minecraft:infested",
            Self::Oozing => "minecraft:oozing",
            Self::Weaving => "minecraft:weaving",
            Self::WindCharged => "minecraft:wind_charged",
            Self::InstantHealth => "minecraft:instant_health",
            Self::InstantDamage => "minecraft:instant_damage",
            Self::HealthBoost => "minecraft:health_boost",
        }
    }

    pub(crate) const ALL: &[Self] = &[
        Self::BadOmen,
        Self::HeroOfTheVillage,
        Self::TrialOmen,
        Self::RaidOmen,
        Self::Glowing,
        Self::Darkness,
        Self::Absorption,
        Self::Blindness,
        Self::Hunger,
        Self::Nausea,
        Self::Speed,
        Self::Slowness,
        Self::Haste,
        Self::MiningFatigue,
        Self::ConduitPower,
        Self::JumpBoost,
        Self::Regeneration,
        Self::Resistance,
        Self::FireResistance,
        Self::WaterBreathing,
        Self::BreathOfTheNautilus,
        Self::DolphinsGrace,
        Self::Invisibility,
        Self::NightVision,
        Self::Poison,
        Self::Luck,
        Self::Unluck,
        Self::Saturation,
        Self::SlowFalling,
        Self::Levitation,
        Self::Strength,
        Self::Weakness,
        Self::Wither,
        Self::Infested,
        Self::Oozing,
        Self::Weaving,
        Self::WindCharged,
        Self::InstantHealth,
        Self::InstantDamage,
        Self::HealthBoost,
    ];

    /// EffectCommands treats an explicit duration as ticks for these effects.
    pub fn instantaneous(self) -> bool {
        matches!(
            self,
            Self::InstantHealth | Self::InstantDamage | Self::Saturation
        )
    }

    pub fn lookup(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Details {
    /// -1 means infinite.
    pub duration: i32,
    pub amplifier: u8,
    pub ambient: bool,
    pub visible: bool,
    pub icon: bool,
}

impl Details {
    fn shorter(self, other: Self) -> bool {
        self.duration != -1 && (other.duration == -1 || self.duration < other.duration)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub kind: Kind,
    // Ordered from visible to deepest hidden effect. Amplifiers strictly
    // decrease, which also bounds the number of suspended effects.
    layers: Vec<Details>,
}

impl Instance {
    pub(crate) fn visible(kind: Kind, duration: i32, amplifier: u8) -> Self {
        Self {
            kind,
            layers: vec![Details {
                duration,
                amplifier,
                ambient: false,
                visible: true,
                icon: true,
            }],
        }
    }

    pub fn current(&self) -> Details {
        self.layers[0]
    }

    pub fn layers(&self) -> &[Details] {
        &self.layers
    }

    /// A weaker, longer effect can change a hidden layer without causing
    /// an onEffectUpdated notification for the visible layer.
    pub(crate) fn would_update(&self, next: Details) -> bool {
        self.clone().update(next)
    }

    fn update(&mut self, next: Details) -> bool {
        let mut visible_change = false;
        let mut index = 0;
        while index < self.layers.len() {
            let old = self.layers[index];
            let stronger = next.amplifier > old.amplifier;
            if stronger && next.shorter(old) {
                self.layers.insert(index, old);
            }
            let replace = stronger || next.amplifier == old.amplifier && old.shorter(next);
            let new = &mut self.layers[index];
            if replace {
                new.duration = next.duration;
                new.amplifier = next.amplifier;
            }
            if replace || !next.ambient {
                new.ambient = next.ambient;
            }
            new.visible = next.visible;
            new.icon = next.icon;
            if index == 0 {
                visible_change = *new != old;
            }
            if next.amplifier >= old.amplifier || !old.shorter(next) {
                return visible_change;
            }
            index += 1;
        }
        self.layers.push(next);
        visible_change
    }

    /// MobEffectInstance.tickServer checks this before duration loss,
    /// including actions such as absorption that may end the effect.
    pub(crate) fn due(&self, age: u32) -> bool {
        let active = self.current();
        if active.duration == 0 {
            return false;
        }
        let time = if active.duration == -1 {
            age as i32
        } else {
            active.duration
        };
        let due = |base: i32| {
            let interval = base >> (active.amplifier & 31);
            interval == 0 || time % interval == 0
        };
        match self.kind {
            Kind::Hunger | Kind::Absorption | Kind::BadOmen => true,
            Kind::RaidOmen => time == 1,
            Kind::Regeneration => due(50),
            Kind::Poison => due(25),
            Kind::Wither => due(40),
            other => other.instantaneous() && time >= 1,
        }
    }

    fn apply_tick(&self, inverted: bool, events: &mut Vec<Event>) {
        let active = self.current();
        match self.kind {
            Kind::Hunger => events.push(Event::Hunger(active.amplifier)),
            Kind::Regeneration => events.push(Event::Regenerate),
            Kind::Poison => events.push(Event::Poison),
            Kind::Wither => events.push(Event::Wither),
            Kind::InstantHealth | Kind::InstantDamage => {
                // HealOrHarmMobEffect.applyEffectTick uses signed int shifts.
                // Select the base after inversion. Only healing clamps here.
                let shift = u32::from(active.amplifier);
                events.push(if (self.kind == Kind::InstantDamage) == inverted {
                    Event::Heal(4i32.wrapping_shl(shift).max(0))
                } else {
                    Event::MagicDamage(6i32.wrapping_shl(shift))
                });
            }
            Kind::Saturation => events.push(Event::Saturation(active.amplifier)),
            _ => (),
        }
    }

    fn advance(&mut self, events: &mut Vec<Event>) {
        if self.current().duration == 0 {
            // A vetoed expiration retries without reapplying the last tick.
            events.push(Event::Removed(self.kind));
            return;
        }
        for layer in &mut self.layers {
            if layer.duration > 0 {
                layer.duration -= 1;
            }
        }
        if self.current().duration == 0 && self.layers.len() > 1 {
            // downgradeToHiddenEffect skips exhausted layers but always
            // installs the last one before reporting its own expiration.
            let next = self
                .layers
                .iter()
                .position(|layer| layer.duration != 0)
                .unwrap_or(self.layers.len() - 1);
            self.layers.drain(..next);
            events.push(Event::Updated(self.kind));
        }
        if self.current().duration == 0 {
            events.push(Event::Removed(self.kind));
        } else if self.current().duration % 600 == 0 {
            events.push(Event::Updated(self.kind));
        }
    }
}

pub(crate) enum Application {
    Timed(Details),
    Instant { amplifier: u8, event: Event },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Added(Kind),
    Updated(Kind),
    Removed(Kind),
    Heal(i32),
    Harm(i32),
    /// Direct magic from a timed effect, before LivingEntity's negative clamp.
    MagicDamage(i32),
    Hunger(u8),
    /// The stew listener adds a timed instance, even for Saturation.
    Saturation(u8),
    /// Applies to a living player below maximum health.
    Regenerate,
    /// Applies only above one point of health.
    Poison,
    /// Unlike Poison, this damage can kill a player.
    Wither,
}

impl Event {
    pub fn hunger_exhaustion(self) -> Option<f32> {
        if let Self::Hunger(amplifier) = self {
            Some(0.005 * (f32::from(amplifier) + 1.))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActiveEffects {
    instances: Vec<Instance>,
    // Potion grants and explicit amounts overlap. Damage spends the visible
    // total once, and only the potion grant expires with the effect.
    absorption: f32,
    independent_absorption: f32,
}

impl ActiveEffects {
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    pub fn absorption(&self) -> f32 {
        self.absorption.max(self.independent_absorption)
    }

    pub(crate) fn limit_absorption(&mut self, maximum: f32) {
        self.absorption = self.absorption.min(maximum);
        self.independent_absorption = self.independent_absorption.min(maximum);
    }

    pub(crate) fn restore_absorption(&mut self, amount: f32) -> io::Result<()> {
        let level = self.level(Kind::Absorption);
        if level == 0 {
            return self.plugin_absorption(amount);
        }
        if !(0.0..=4.0 * level as f32).contains(&amount) {
            return Err(invalid("absorption exceeds active effect"));
        }
        self.absorption = amount;
        Ok(())
    }

    /// Consume the available absorption points, returning the amount
    /// prevented. Canvas removes a depleted effect at its next tick.
    pub fn absorb(&mut self, incoming: f32) -> f32 {
        if !incoming.is_finite() || incoming <= 0. {
            return 0.;
        }
        let total = self.absorption();
        let stopped = incoming.min(total);
        self.limit_absorption(total - stopped);
        stopped
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Instance> {
        self.instances.iter()
    }

    pub fn get(&self, kind: Kind) -> Option<&Instance> {
        self.instances.iter().find(|effect| effect.kind == kind)
    }

    pub fn level(&self, kind: Kind) -> i32 {
        self.get(kind)
            .map_or(0, |effect| i32::from(effect.current().amplifier) + 1)
    }

    /// InfestedMobEffect.onMobHurt draws launch angles from the victim.
    /// The silverfish's facing uses the level's separate random stream.
    pub fn infested_angles(
        &self,
        random: &mut impl crate::random::RandomSource,
        difficulty: crate::properties::Difficulty,
    ) -> Vec<f32> {
        use std::f32::consts::{FRAC_PI_2, PI};
        if self.get(Kind::Infested).is_none() || random.next_float() > 0.1 {
            return Vec::new();
        }
        let count = random.next_int_inclusive(1, 2);
        // EntityType.create rejects the spawn before drawing its angle.
        if difficulty == crate::properties::Difficulty::Peaceful {
            return Vec::new();
        }
        (0..count)
            .map(|_| random.next_float() * PI - FRAC_PI_2)
            .collect()
    }

    /// Player.isMobilityRestricted is one condition for critical attacks.
    pub fn mobility_restricted(&self) -> bool {
        self.get(Kind::Blindness).is_some()
    }

    /// Weakness contributes ADD_VALUE before multiplying attack damage.
    /// The pinned attack_damage attribute is server-only.
    pub fn weakness_modifier(&self) -> f64 {
        f64::from(-4 * self.level(Kind::Weakness))
    }

    /// Both modifiers belong to the same ADD_VALUE operation. The attack
    /// attribute is clamped only after including the held item's damage.
    pub fn attack_damage_modifier(&self) -> f64 {
        f64::from(3 * self.level(Kind::Strength)) + self.weakness_modifier()
    }

    pub fn supports(effects: &[Effect]) -> bool {
        effects.iter().all(|effect| {
            if effect.instant {
                effect.effect == "minecraft:saturation"
                    || matches!(
                        effect.effect.as_str(),
                        "minecraft:instant_health" | "minecraft:instant_damage"
                    ) && effect.amplifier <= 10
            } else {
                // SuspiciousStewEffects always calls addEffect, even for a
                // type whose PotionContents delivery is instantaneous.
                Kind::lookup(&effect.effect).is_some()
                    && (effect.duration == -1 || effect.duration > 0)
            }
        })
    }

    /// Validate the whole drink before admitting any of its effects.
    pub fn drink(&mut self, effects: &[Effect]) -> io::Result<Vec<Event>> {
        self.apply(effects, Delivery::Drink)
    }

    pub(crate) fn apply(
        &mut self,
        effects: &[Effect],
        delivery: Delivery,
    ) -> io::Result<Vec<Event>> {
        Self::apply_with(effects, delivery, |kind, dose| match dose {
            Application::Timed(next) => self.give(kind, next),
            Application::Instant { event, .. } => Ok(Some(event)),
        })
    }

    /// Validate the entire dose first. Only timed effects use addEffect.
    /// Instant effects retain the original amplifier for EntityEffectTickEvent.
    pub(crate) fn apply_with(
        effects: &[Effect],
        delivery: Delivery,
        mut apply: impl FnMut(Kind, Application) -> io::Result<Option<Event>>,
    ) -> io::Result<Vec<Event>> {
        if let Delivery::Splash(intensity, _) = delivery
            && !(0.0..=1.0).contains(&intensity)
        {
            return Err(invalid("invalid splash intensity"));
        }
        if !Self::supports(effects) {
            return Err(invalid("unsupported potion"));
        }
        let mut events = Vec::new();
        for effect in effects {
            let kind = Kind::lookup(&effect.effect).unwrap();
            let dose = if effect.instant {
                let amplifier = effect.amplifier;
                let event = if kind == Kind::Saturation {
                    Event::Saturation(amplifier)
                } else if kind == Kind::InstantHealth {
                    Event::Heal(delivery.instant(4 << amplifier))
                } else {
                    Event::Harm(delivery.instant(6 << amplifier))
                };
                Application::Instant { amplifier, event }
            } else if let Some(next) = delivery.timed(effect) {
                Application::Timed(next)
            } else {
                continue;
            };
            events.extend(apply(kind, dose)?);
        }
        Ok(events)
    }

    /// Add a MobEffectInstance. A hidden layer can change without the
    /// visible update that makes LivingEntity.addEffect return true.
    pub fn give(&mut self, kind: Kind, details: Details) -> io::Result<Option<Event>> {
        if details.duration == 0 {
            return Err(invalid("invalid active effect duration"));
        }
        self.give_with_override(kind, details, None)
    }

    pub(crate) fn give_with_override(
        &mut self,
        kind: Kind,
        details: Details,
        decision: Option<bool>,
    ) -> io::Result<Option<Event>> {
        // An unarmed husk can propose zero ticks of Hunger on Easy.
        // LivingEntity adds that layer and expires it without a dose.
        if details.duration < -1 || (details.duration == 0 && kind != Kind::Hunger) {
            return Err(invalid("invalid active effect duration"));
        }
        // onEffectStarted runs even on a weaker or unchanged effect.
        if kind == Kind::Absorption {
            self.absorption = self
                .absorption
                .max(4. * (f32::from(details.amplifier) + 1.));
        }
        if let Some(previous) = self.instances.iter_mut().find(|e| e.kind == kind) {
            // Paper allows an event to keep the active layer unchanged
            // while still inserting a weaker effect that will outlast it.
            if decision == Some(false) {
                let current = previous.current();
                if current.amplifier > details.amplifier && current.shorter(details) {
                    previous.update(details);
                    previous.layers[0] = current;
                }
                return Ok(None);
            }
            let updated = previous.update(details);
            if updated || decision == Some(true) {
                self.refresh_luck(kind);
            }
            return Ok((updated || decision == Some(true)).then_some(Event::Updated(kind)));
        }
        self.instances.push(Instance {
            kind,
            layers: vec![details],
        });
        Ok(Some(Event::Added(kind)))
    }

    pub fn tick(&mut self, age: u32) -> Vec<Event> {
        self.tick_living(age, false)
    }

    pub(crate) fn tick_living(&mut self, age: u32, inverted: bool) -> Vec<Event> {
        let events = self.tick_pending(age, inverted, false);
        for event in &events {
            if let Event::Removed(kind) = event {
                self.remove(*kind);
            }
        }
        events
    }

    /// Keep expired instances visible until the caller accepts each
    /// Removed event. LivingEntity.tickEffects fires EXPIRATION first.
    pub(crate) fn tick_pending(
        &mut self,
        age: u32,
        inverted: bool,
        raid_consumed: bool,
    ) -> Vec<Event> {
        self.tick_selected(age, inverted, raid_consumed, None)
    }

    /// With listeners, finish one instance (including any expiration)
    /// before dispatching the next. Without listeners, batch all instances.
    pub(crate) fn tick_selected(
        &mut self,
        age: u32,
        inverted: bool,
        raid_consumed: bool,
        selected: Option<(Kind, bool)>,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let mut restored_luck = None;
        for effect in &mut self.instances {
            let apply = match selected {
                Some((kind, _)) if kind != effect.kind => continue,
                Some((_, apply)) => apply,
                None => effect.due(age),
            };
            if apply {
                // A false applyEffectTick result bypasses decrement and downgrade.
                if (effect.kind == Kind::Absorption
                    && self.absorption == 0.
                    && self.independent_absorption == 0.)
                    || (effect.kind == Kind::RaidOmen && raid_consumed)
                {
                    events.push(Event::Removed(effect.kind));
                    continue;
                }
                effect.apply_tick(inverted, &mut events);
            }
            let layers = effect.layers.len();
            effect.advance(&mut events);
            if effect.kind == Kind::Absorption {
                self.absorption = self
                    .absorption
                    .min(4. * (f32::from(effect.current().amplifier) + 1.));
            } else if matches!(effect.kind, Kind::Luck | Kind::Unluck)
                && effect.layers.len() != layers
            {
                restored_luck = Some(effect.kind);
            }
        }
        if let Some(kind) = restored_luck {
            self.refresh_luck(kind);
        }
        events
    }

    pub fn remove(&mut self, kind: Kind) -> Option<Event> {
        let index = self
            .instances
            .iter()
            .position(|effect| effect.kind == kind)?;
        self.instances.remove(index);
        if kind == Kind::Absorption {
            self.absorption = 0.;
        }
        Some(Event::Removed(kind))
    }

    pub fn clear(&mut self) -> Vec<Event> {
        self.absorption = 0.;
        self.instances
            .drain(..)
            .map(|e| Event::Removed(e.kind))
            .collect()
    }
}

/// Java's `MobEffect.getInterval` masks the right shift to five bits
/// (`base >> amplifier`), so a large amplifier collapses the interval to `0`.
#[must_use]
pub const fn periodic_interval(base: i32, amplifier: u8) -> i32 {
    base.wrapping_shr((amplifier as u32) & 31)
}

/// Whether a periodic effect (Regeneration, Poison, Wither) fires this tick.
/// A zero interval applies on every tick, mirroring `applyEffectTick`'s
/// `interval > 0` guard falling through to unconditional application.
#[must_use]
pub const fn periodic_due(base: i32, time: i32, amplifier: u8) -> bool {
    let interval = periodic_interval(base, amplifier);
    interval == 0 || time % interval == 0
}

/// `MobEffects.REGENERATION`: `50 >> amplifier`, healing one point.
pub const REGENERATION_INTERVAL: i32 = 50;
/// `MobEffects.POISON`: `25 >> amplifier`, damaging one point only above one
/// point of health, so Poison never delivers the killing blow.
pub const POISON_INTERVAL: i32 = 25;
/// `MobEffects.WITHER`: `40 >> amplifier`, damaging one point and able to kill.
pub const WITHER_INTERVAL: i32 = 40;

/// `HealOrHarmMobEffect` heals `4 << amplifier` with a signed Java shift.
#[must_use]
pub const fn instant_heal_amount(amplifier: u8) -> i32 {
    4i32.wrapping_shl((amplifier as u32) & 31)
}

/// `HealOrHarmMobEffect` harms `6 << amplifier`; undead invert the sign.
#[must_use]
pub const fn instant_damage_amount(amplifier: u8) -> i32 {
    6i32.wrapping_shl((amplifier as u32) & 31)
}

/// Trial-chamber `wind_charged`: on death the mob emits a breeze wind burst.
pub mod wind_charged {
    /// Breeze wind-charge explosion radius.
    pub const BLAST_RADIUS: f32 = 3.5;
    /// Knockback the gust imparts to entities inside the burst.
    pub const KNOCKBACK: f32 = 1.22;
    /// `gustStrength = 3.0 + random * 2.0`.
    #[must_use]
    pub const fn gust_strength(roll: f32) -> f32 {
        3.0 + roll * 2.0
    }
}

/// Trial-chamber `weaving`: on death the mob spins up to two or three cobwebs
/// into nearby replaceable air, and moves faster through existing cobwebs.
pub mod weaving {
    /// Base number of cobwebs placed.
    pub const MIN_COBWEBS: u32 = 2;
    /// Candidate positions sampled in a radius-one cube.
    pub const SAMPLES: u32 = 15;
    /// Movement speed inside a cobweb while `weaving` is active.
    pub const COBWEB_SPEED: f32 = 0.5;
    /// Movement speed inside a cobweb without the effect.
    pub const BASE_COBWEB_SPEED: f32 = 0.25;

    /// `random % 2 + 2`, i.e. two or three cobwebs.
    #[must_use]
    pub const fn cobweb_count(roll: u32) -> u32 {
        roll % 2 + MIN_COBWEBS
    }

    /// Cobweb movement speed for a mob, boosted while the effect is active.
    #[must_use]
    pub const fn cobweb_speed(active: bool) -> f32 {
        if active { COBWEB_SPEED } else { BASE_COBWEB_SPEED }
    }

    /// Cobwebs are blocks placed into the world, so a non-player mob only
    /// weaves them while `mobGriefing` is enabled.
    #[must_use]
    pub const fn can_place_cobwebs(mob_griefing: bool, is_player: bool) -> bool {
        is_player || mob_griefing
    }
}

/// Trial-chamber `oozing`: on death a non-slime mob splits into two medium
/// slimes, subject to `maxEntityCramming` (with slimes exempt).
pub mod oozing {
    /// Maximum number of slimes spawned on death.
    pub const MAX_SLIMES: u32 = 2;
    /// Size of each spawned slime (medium).
    pub const SLIME_SIZE: u8 = 2;

    /// Slimes already spawn by splitting, so the effect never targets them.
    #[must_use]
    pub const fn immune(is_slime: bool) -> bool {
        is_slime
    }

    /// `maxEntityCramming` counts colliding entities but exempts slimes, so a
    /// splitting slime is never blocked by the cramming limit.
    #[must_use]
    pub const fn respects_cramming(is_slime: bool) -> bool {
        !is_slime
    }
}

/// Trial-chamber `infested`: on hurt (not from a silverfish) a mob has a
/// `10%` chance to summon one or two silverfish.
pub mod infested {
    /// Chance that a qualifying hit summons silverfish.
    pub const CHANCE: f32 = 0.1;
    /// Minimum number of silverfish summoned.
    pub const MIN_SILVERFISH: i32 = 1;
    /// Maximum number of silverfish summoned.
    pub const MAX_SILVERFISH: i32 = 2;

    /// A silverfish already summons reinforcements natively, so it is exempt.
    #[must_use]
    pub const fn immune(is_silverfish: bool) -> bool {
        is_silverfish
    }

    /// Whether a hurt event from the given source can summon silverfish.
    #[must_use]
    pub const fn can_summon(damage_from_silverfish: bool) -> bool {
        !damage_from_silverfish
    }
}

/// Vanilla sun-burn eligibility (`Mob.isSunBurnTick` combined with the wet and
/// open-sky guards), factored out so it can be reasoned about without a world.
/// `brightness` is the light-level-dependent magic value and `roll` the mob's
/// uniform `0..1` draw. Returns `true` when the mob should catch fire.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn should_burn_in_sunlight(
    daytime: bool,
    sky_exposed: bool,
    sky_light: u8,
    brightness: f32,
    roll: f32,
    in_water: bool,
    in_powder_snow: bool,
    raining: bool,
) -> bool {
    daytime
        && sky_exposed
        && brightness > 0.5
        && roll * 30.0 < (brightness - 0.4) * 2.0
        && sky_light >= 15
        && !(in_water || in_powder_snow || raining)
}

/// Helmet wear applied on a sun-burn tick: `1 + roll % 2`, i.e. `1..=2`.
#[must_use]
pub const fn helmet_durability_damage(roll: u8) -> u8 {
    1 + (roll % 2)
}

#[cfg(test)]
mod timed {
    use super::*;

    fn details(duration: i32, amplifier: u8) -> Details {
        Details {
            duration,
            amplifier,
            ambient: false,
            visible: false,
            icon: false,
        }
    }

    #[test]
    fn periodic_veto_keeps_countdown_and_downgrade() -> io::Result<()> {
        let mut active = ActiveEffects::default();
        let kind = Kind::Poison;
        active.give(kind, details(26, 0))?;
        active.give(kind, details(1, 5))?;
        assert!(active.get(kind).unwrap().due(1));
        assert_eq!(
            active.tick_selected(1, false, false, Some((kind, false))),
            [Event::Updated(kind)]
        );
        assert_eq!(active.get(kind).unwrap().current(), details(25, 0));
        assert_eq!(active.tick(2), [Event::Poison]);
        assert!(!active.get(kind).unwrap().due(3));
        let kind = Kind::Absorption;
        active.give(kind, details(3, 0))?;
        active.absorb(4.);
        assert!(
            active
                .tick_selected(3, false, false, Some((kind, false)))
                .is_empty()
        );
        assert_eq!(active.get(kind).unwrap().current().duration, 2);
        assert_eq!(active.tick(4), [Event::Removed(kind)]);
        Ok(())
    }

    #[test]
    fn expiration_retries_after_veto_and_promotes_hidden_layers_first() -> io::Result<()> {
        let mut active = ActiveEffects::default();
        let kind = Kind::Hunger;
        active.give(kind, details(3, 0))?;
        active.give(kind, details(1, 1))?;
        assert_eq!(
            active.tick_pending(1, false, false),
            [Event::Hunger(1), Event::Updated(kind)]
        );
        assert_eq!(active.get(kind).unwrap().current(), details(2, 0));
        assert_eq!(active.tick_pending(2, false, false), [Event::Hunger(0)]);
        assert_eq!(
            active.tick_pending(3, false, false),
            [Event::Hunger(0), Event::Removed(kind)]
        );
        // No remove() on veto, including across a checkpoint.
        let expired = active.get(kind).unwrap();
        assert_eq!(expired.current().duration, 0);
        assert_eq!(&Instance::from_nbt(&expired.to_nbt())?, expired);
        assert_eq!(active.tick_pending(4, false, false), [Event::Removed(kind)]);
        assert_eq!(active.remove(kind), Some(Event::Removed(kind)));

        // MC-259832 skips intermediate zero layers, retaining the last for
        // the update and the immediately following expiration callback.
        active.instances.push(Instance {
            kind: Kind::Speed,
            layers: vec![details(1, 2), details(0, 1), details(1, 0)],
        });
        assert_eq!(
            active.tick_pending(5, false, false),
            [Event::Updated(Kind::Speed), Event::Removed(Kind::Speed)]
        );
        assert_eq!(active.get(Kind::Speed).unwrap().layers(), [details(0, 0)]);
        active.remove(Kind::Speed);

        let kind = Kind::RaidOmen;
        active.give(kind, details(20, 0))?;
        active.give(kind, details(1, 1))?;
        assert_eq!(active.tick_pending(5, false, true), [Event::Removed(kind)]);
        assert_eq!(
            active.get(kind).unwrap().layers(),
            [details(1, 1), details(20, 0)]
        );
        assert_eq!(active.tick_pending(6, false, false), [Event::Updated(kind)]);
        assert_eq!(active.get(kind).unwrap().current(), details(19, 0));
        Ok(())
    }

    #[test]
    fn timed_instant_effects_restore_hidden_and_infinite_layers() -> io::Result<()> {
        for (kind, first, second, inverted) in [
            (
                Kind::InstantHealth,
                Event::Heal(8),
                Event::Heal(4),
                Event::MagicDamage(6),
            ),
            (
                Kind::InstantDamage,
                Event::MagicDamage(12),
                Event::MagicDamage(6),
                Event::Heal(4),
            ),
        ] {
            let mut active = ActiveEffects::default();
            assert_eq!(active.give(kind, details(1, 1))?, Some(Event::Added(kind)));
            assert_eq!(active.give(kind, details(-1, 0))?, None);
            let instance = active.get(kind).unwrap();
            assert_eq!(Instance::from_nbt(&instance.to_nbt())?, *instance);
            assert_eq!(active.tick(0), [first, Event::Updated(kind)]);
            assert!(active.tick(0).is_empty());
            assert_eq!(active.tick(1), [second]);
            assert_eq!(active.tick_living(2, true), [inverted]);
            assert_eq!(active.remove(kind), Some(Event::Removed(kind)));
            assert!(active.give(kind, details(0, 0)).is_err());
            assert!(active.is_empty());
        }
        Ok(())
    }

    #[test]
    fn timed_instant_effects_wrap_java_shifts_and_expire() -> io::Result<()> {
        for (amplifier, heal, harm) in [
            (28, 1 << 30, 1_610_612_736),
            (29, 0, -1_073_741_824),
            (30, 0, i32::MIN),
            (31, 0, 0),
            (32, 4, 6),
            (255, 0, 0),
        ] {
            for (kind, event) in [
                (Kind::InstantHealth, Event::Heal(heal)),
                (Kind::InstantDamage, Event::MagicDamage(harm)),
            ] {
                let mut active = ActiveEffects::default();
                active.give(kind, details(2, amplifier))?;
                let instance = active.get(kind).unwrap();
                assert_eq!(Instance::from_nbt(&instance.to_nbt())?, *instance);
                assert_eq!(active.tick(1), [event]);
                assert_eq!(active.tick(2), [event, Event::Removed(kind)]);
                assert!(active.is_empty());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod parity {
    use super::*;

    #[test]
    fn periodic_cadence_matches_java_shifts() {
        // Base intervals before amplification.
        assert_eq!(periodic_interval(REGENERATION_INTERVAL, 0), 50);
        assert_eq!(periodic_interval(POISON_INTERVAL, 0), 25);
        assert_eq!(periodic_interval(WITHER_INTERVAL, 0), 40);
        // Amplifier shifts right, never below a one-tick interval.
        assert_eq!(periodic_interval(REGENERATION_INTERVAL, 1), 25);
        assert_eq!(periodic_interval(POISON_INTERVAL, 1), 12);
        assert_eq!(periodic_interval(WITHER_INTERVAL, 1), 20);
        assert_eq!(periodic_interval(REGENERATION_INTERVAL, 6), 0);
        assert_eq!(periodic_interval(POISON_INTERVAL, 5), 0);
        assert_eq!(periodic_interval(WITHER_INTERVAL, 6), 0);
        // Every amplifier collapses to zero at a shift of six or more.
        assert_eq!(periodic_interval(WITHER_INTERVAL, 6), 0);
        assert_eq!(periodic_interval(WITHER_INTERVAL, 255), 0);
    }

    #[test]
    fn periodic_due_fires_on_interval_boundaries() {
        assert!(periodic_due(REGENERATION_INTERVAL, 50, 0));
        assert!(periodic_due(REGENERATION_INTERVAL, 100, 0));
        assert!(!periodic_due(REGENERATION_INTERVAL, 49, 0));
        assert!(periodic_due(POISON_INTERVAL, 25, 0));
        assert!(!periodic_due(POISON_INTERVAL, 26, 0));
        assert!(periodic_due(WITHER_INTERVAL, 40, 0));
        assert!(!periodic_due(WITHER_INTERVAL, 41, 0));
        // A zero interval applies on every tick.
        for time in [1, 2, 3, 7, 500] {
            assert!(periodic_due(WITHER_INTERVAL, time, 6));
            assert!(periodic_due(POISON_INTERVAL, time, 5));
        }
    }

    #[test]
    fn instant_effect_amounts_shift_like_java() {
        assert_eq!(instant_heal_amount(0), 4);
        assert_eq!(instant_heal_amount(1), 8);
        assert_eq!(instant_damage_amount(0), 6);
        assert_eq!(instant_damage_amount(1), 12);
        // Big amplifiers wrap through the masked shift; healing clamps at the
        // application site, so the raw shift may go negative or zero.
        assert_eq!(instant_heal_amount(29), i32::MIN);
        assert_eq!(instant_heal_amount(30), 0);
        assert_eq!(instant_damage_amount(30), i32::MIN);
    }

    #[test]
    fn trial_chamber_effect_rules() {
        // wind_charged: burst geometry and gust strength.
        assert_eq!(wind_charged::BLAST_RADIUS, 3.5);
        assert_eq!(wind_charged::KNOCKBACK, 1.22);
        assert_eq!(wind_charged::gust_strength(0.0), 3.0);
        assert_eq!(wind_charged::gust_strength(1.0), 5.0);

        // weaving: two or three cobwebs, mobGriefing gate, faster web speed.
        assert_eq!(weaving::cobweb_count(0), 2);
        assert_eq!(weaving::cobweb_count(1), 3);
        assert_eq!(weaving::cobweb_count(2), 2);
        assert_eq!(weaving::SAMPLES, 15);
        assert!(weaving::can_place_cobwebs(true, false));
        assert!(!weaving::can_place_cobwebs(false, false));
        assert!(weaving::can_place_cobwebs(false, true));
        assert_eq!(weaving::cobweb_speed(true), 0.5);
        assert_eq!(weaving::cobweb_speed(false), 0.25);

        // oozing: two medium slimes, immune when already a slime.
        assert_eq!(oozing::MAX_SLIMES, 2);
        assert_eq!(oozing::SLIME_SIZE, 2);
        assert!(oozing::immune(true));
        assert!(!oozing::immune(false));
        assert!(!oozing::respects_cramming(true));
        assert!(oozing::respects_cramming(false));

        // infested: 10% chance, one or two silverfish, exempt silverfish.
        assert_eq!(infested::CHANCE, 0.1);
        assert!(infested::immune(true));
        assert!(!infested::immune(false));
        assert!(!infested::can_summon(true));
        assert!(infested::can_summon(false));
    }

    #[test]
    fn sun_burn_eligibility() {
        let clear_day = |roll: f32| {
            should_burn_in_sunlight(true, true, 15, 1.0, roll, false, false, false)
        };
        // Full sun burns on a low roll only: threshold 1.2 / 30 = 0.04.
        assert!(clear_day(0.0));
        assert!(clear_day(0.039));
        assert!(!clear_day(0.041));
        assert!(!clear_day(0.9));
        // Dimmer sun burns less often.
        assert!(should_burn_in_sunlight(
            true, true, 15, 1.0, 0.03, false, false, false
        ));
        assert!(!should_burn_in_sunlight(
            true, true, 15, 0.6, 0.03, false, false, false
        ));
        // Guarding conditions suppress burning even with a perfect roll.
        let burning = |water, snow, rain| {
            should_burn_in_sunlight(true, true, 15, 1.0, 0.0, water, snow, rain)
        };
        assert!(burning(false, false, false));
        assert!(!burning(true, false, false));
        assert!(!burning(false, true, false));
        assert!(!burning(false, false, true));
        assert!(!should_burn_in_sunlight(
            false, true, 15, 1.0, 0.0, false, false, false
        ));
        assert!(!should_burn_in_sunlight(
            true, false, 15, 1.0, 0.0, false, false, false
        ));
        // Shaded sky light never reaches the burn threshold.
        assert!(!should_burn_in_sunlight(
            true, true, 14, 1.0, 0.0, false, false, false
        ));
    }

    #[test]
    fn helmet_durability_wear_is_one_or_two() {
        for roll in 0..=255u8 {
            assert!((1..=2).contains(&helmet_durability_damage(roll)));
        }
        assert_eq!(helmet_durability_damage(0), 1);
        assert_eq!(helmet_durability_damage(1), 2);
    }
}

use super::super::{
    context::Vec3,
    equipment::{EquipmentSlot, Sound},
    is_false, is_true, yes,
};
use super::{
    HolderSet, Identifier, nonnegative_float, nonnegative_int, positive_float, validate_number,
};
use serde::{Deserialize, Deserializer, Serialize};

validate_number!(reach, f32, |n| (0.0..=64.0).contains(&n));
validate_number!(mob_factor, f32, |n| (0.0..=2.0).contains(&n));

macro_rules! defaults {
    ($($get:ident, $is:ident, $ty:ty, $value:expr);* $(;)?) => {
        $(fn $get() -> $ty { $value }
        fn $is(value: &$ty) -> bool { *value == $get() })*
    }
}
defaults! {
    zero, is_zero, f32, 0.0;
    three, is_three, f32, 3.0;
    five, is_five, f32, 5.0;
    margin, is_margin, f32, 0.3;
    unit, is_unit, f32, 1.0;
    angle, is_angle, f32, 90.0;
    cooldown, is_cooldown, i32, 10;
    no_delay, is_no_delay, i32, 0;
    swing_duration, is_swing_duration, i32, 6;
    swing_type, is_swing_type, SwingAnimationType, SwingAnimationType::Whack;
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttackRange {
    #[serde(default, deserialize_with = "reach", skip_serializing_if = "is_zero")]
    pub min_reach: f32,
    #[serde(
        default = "three",
        deserialize_with = "reach",
        skip_serializing_if = "is_three"
    )]
    pub max_reach: f32,
    #[serde(default, deserialize_with = "reach", skip_serializing_if = "is_zero")]
    pub min_creative_reach: f32,
    #[serde(
        default = "five",
        deserialize_with = "reach",
        skip_serializing_if = "is_five"
    )]
    pub max_creative_reach: f32,
    #[serde(
        default = "margin",
        deserialize_with = "super::probability",
        skip_serializing_if = "is_margin"
    )]
    pub hitbox_margin: f32,
    #[serde(
        default = "unit",
        deserialize_with = "mob_factor",
        skip_serializing_if = "is_unit"
    )]
    pub mob_factor: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attacker {
    Player,
    CreativePlayer,
    Mob,
}
impl Default for AttackRange {
    fn default() -> Self {
        Self {
            min_reach: 0.0,
            max_reach: 3.0,
            min_creative_reach: 0.0,
            max_creative_reach: 5.0,
            hitbox_margin: 0.3,
            mob_factor: 1.0,
        }
    }
}
impl AttackRange {
    pub fn default_for(interaction_range: f32) -> Self {
        Self {
            max_reach: interaction_range,
            max_creative_reach: interaction_range,
            hitbox_margin: 0.0,
            ..Self::default()
        }
    }
    pub fn effective(self, attacker: Attacker) -> (f32, f32) {
        match attacker {
            Attacker::Player => (self.min_reach, self.max_reach),
            Attacker::CreativePlayer => (self.min_creative_reach, self.max_creative_reach),
            Attacker::Mob => (
                self.min_reach * self.mob_factor,
                self.max_reach * self.mob_factor,
            ),
        }
    }
    pub fn is_in_range(self, attacker: Attacker, distance_squared: f64, extra_buffer: f64) -> bool {
        let (min, max) = self.effective(attacker);
        let distance = distance_squared.sqrt();
        distance >= f64::from(min - self.hitbox_margin) - extra_buffer
            && distance <= f64::from(max + self.hitbox_margin) + extra_buffer
    }

    pub fn closest_hit<T, B>(ray: AttackRay<T, B>, eye: Vec3, gaze: Vec3) -> AttackHit<T, B> {
        match ray {
            AttackRay::Blocked(block) => AttackHit::Block(block),
            AttackRay::Entities(targets) => targets
                .into_iter()
                .filter_map(|(target, point)| {
                    let distance: f64 = point
                        .into_iter()
                        .zip(eye)
                        .map(|(x, y)| (x - y).powi(2))
                        .sum();
                    (distance < f64::MAX).then_some((target, distance))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or_else(
                    || AttackHit::Miss(std::array::from_fn(|axis| eye[axis] + gaze[axis])),
                    |(target, _)| AttackHit::Entity(target),
                ),
        }
    }
}
pub enum AttackRay<T, B> {
    Blocked(B),
    Entities(Vec<(T, Vec3)>),
}
pub enum AttackHit<T, B> {
    Block(B),
    Entity(T),
    Miss(Vec3),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DamageReduction {
    #[serde(
        default = "angle",
        deserialize_with = "positive_float",
        skip_serializing_if = "is_angle"
    )]
    pub horizontal_blocking_angle: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<HolderSet>,
    pub base: f32,
    pub factor: f32,
}
impl Default for DamageReduction {
    fn default() -> Self {
        Self {
            horizontal_blocking_angle: 90.0,
            r#type: None,
            base: 0.0,
            factor: 1.0,
        }
    }
}
fn clamped_damage(amount: f32, dealt: f32) -> f32 {
    if amount < 0.0 {
        0.0
    } else if amount > dealt {
        dealt
    } else {
        amount
    }
}
impl DamageReduction {
    pub(crate) fn applies(
        &self,
        source: &Identifier,
        angle: f64,
        tags: &impl Fn(&Identifier) -> Vec<Identifier>,
    ) -> bool {
        let limit = f64::from(std::f32::consts::PI / 180.0 * self.horizontal_blocking_angle);
        (angle <= limit || angle.is_nan())
            && self
                .r#type
                .as_ref()
                .is_none_or(|types| types.contains(source, tags))
    }

    pub fn resolve(
        &self,
        source: &Identifier,
        dealt: f32,
        angle: f64,
        tags: &impl Fn(&Identifier) -> Vec<Identifier>,
    ) -> f32 {
        if self.applies(source, angle, tags) {
            clamped_damage(self.base + self.factor * dealt, dealt)
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemDamageFunction {
    #[serde(deserialize_with = "nonnegative_float")]
    pub threshold: f32,
    pub base: f32,
    pub factor: f32,
}
impl Default for ItemDamageFunction {
    fn default() -> Self {
        Self {
            threshold: 1.0,
            base: 0.0,
            factor: 1.0,
        }
    }
}
impl ItemDamageFunction {
    pub fn apply(self, dealt: f32) -> i32 {
        if dealt < self.threshold {
            0
        } else {
            (self.base + self.factor * dealt).floor() as i32
        }
    }
}
fn default_reductions() -> Vec<DamageReduction> {
    vec![DamageReduction::default()]
}
fn is_default_reductions(value: &[DamageReduction]) -> bool {
    value == [DamageReduction::default()]
}
fn is_default_damage(value: &ItemDamageFunction) -> bool {
    *value == ItemDamageFunction::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlocksAttacks {
    #[serde(
        default,
        deserialize_with = "nonnegative_float",
        skip_serializing_if = "is_zero"
    )]
    pub block_delay_seconds: f32,
    #[serde(
        default = "unit",
        deserialize_with = "nonnegative_float",
        skip_serializing_if = "is_unit"
    )]
    pub disable_cooldown_scale: f32,
    #[serde(
        default = "default_reductions",
        skip_serializing_if = "is_default_reductions"
    )]
    pub damage_reductions: Vec<DamageReduction>,
    #[serde(default, skip_serializing_if = "is_default_damage")]
    pub item_damage: ItemDamageFunction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypassed_by: Option<HolderSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_sound: Option<Sound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_sound: Option<Sound>,
}
fn seconds_to_ticks(seconds: f32) -> i32 {
    (f64::from(seconds * 20.0) + 0.5).floor() as i32
}
impl Default for BlocksAttacks {
    fn default() -> Self {
        Self {
            block_delay_seconds: 0.0,
            disable_cooldown_scale: 1.0,
            damage_reductions: default_reductions(),
            item_damage: ItemDamageFunction::default(),
            bypassed_by: None,
            block_sound: None,
            disabled_sound: None,
        }
    }
}
pub trait BlockingUser {
    fn is_player(&self) -> bool;
    fn is_client(&self) -> bool;
    fn random_float(&mut self) -> f32;
    fn play_sound(&mut self, sound: &Sound, volume: f32, pitch: f32);
    fn shield_disable_event(&mut self, ticks: i32) -> Option<i32> {
        Some(ticks)
    }
    fn add_cooldown(&mut self, ticks: i32);
    fn stop_using_item(&mut self);
    fn award_item_used(&mut self);
    fn damage_item(&mut self, amount: i32, slot: EquipmentSlot);
}

impl BlocksAttacks {
    pub(crate) const ID: &str = "minecraft:blocks_attacks";
    pub(crate) const REMOVED: &str = "!minecraft:blocks_attacks";

    pub(crate) fn from_tag(tag: &crate::nbt::Tag) -> Option<Self> {
        let crate::nbt::Tag::Compound(_) = tag else {
            return None;
        };
        serde_json::from_value(crate::paper_components_moonrise::adventure::tag_as_json(
            tag,
        ))
        .ok()
    }

    pub(crate) fn sword() -> Self {
        Self {
            disable_cooldown_scale: 0.,
            damage_reductions: vec![DamageReduction {
                factor: 0.5,
                ..Default::default()
            }],
            item_damage: ItemDamageFunction {
                threshold: i32::MAX as f32,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub fn block_delay_ticks(&self) -> i32 {
        seconds_to_ticks(self.block_delay_seconds)
    }
    pub fn disable_blocking_for_ticks(&self, base_seconds: f32) -> i32 {
        let seconds = base_seconds * self.disable_cooldown_scale;
        if seconds > 0.0 {
            seconds_to_ticks(seconds)
        } else {
            0
        }
    }
    pub fn resolves_bypass(
        &self,
        source: &Identifier,
        tags: &impl Fn(&Identifier) -> Vec<Identifier>,
    ) -> bool {
        self.bypassed_by
            .as_ref()
            .is_some_and(|types| types.contains(source, tags))
    }
    pub fn resolve_blocked_damage(
        &self,
        source: &Identifier,
        dealt: f32,
        angle: f64,
        tags: &impl Fn(&Identifier) -> Vec<Identifier>,
    ) -> f32 {
        clamped_damage(
            self.damage_reductions
                .iter()
                .map(|reduction| reduction.resolve(source, dealt, angle, tags))
                .sum(),
            dealt,
        )
    }
    pub fn on_blocked(&self, user: &mut impl BlockingUser) {
        if let Some(sound) = &self.block_sound {
            let pitch = 0.8 + user.random_float() * 0.4;
            user.play_sound(sound, 1.0, pitch);
        }
    }
    pub fn disable(&self, user: &mut impl BlockingUser, seconds: f32) {
        let ticks = self.disable_blocking_for_ticks(seconds);
        if ticks <= 0 {
            return;
        }
        if user.is_player() {
            let Some(ticks) = user.shield_disable_event(ticks) else {
                return;
            };
            user.add_cooldown(ticks);
        }
        user.stop_using_item();
        if let Some(sound) = &self.disabled_sound {
            let pitch = 0.8 + user.random_float() * 0.4;
            user.play_sound(sound, 0.8, pitch);
        }
    }
    pub fn hurt_blocking_item(
        &self,
        user: &mut impl BlockingUser,
        slot: EquipmentSlot,
        damage: f32,
    ) {
        if user.is_player() {
            if !user.is_client() {
                user.award_item_used();
            }
            let amount = self.item_damage.apply(damage);
            if amount > 0 {
                user.damage_item(amount, slot);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KineticCondition {
    #[serde(deserialize_with = "nonnegative_int")]
    pub max_duration_ticks: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min_speed: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min_relative_speed: f32,
}
impl KineticCondition {
    pub fn test(self, elapsed: i32, speed: f64, relative: f64, entity_factor: f64) -> bool {
        elapsed <= self.max_duration_ticks
            && speed >= f64::from(self.min_speed) * entity_factor
            && relative >= f64::from(self.min_relative_speed) * entity_factor
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KineticWeapon {
    #[serde(
        default = "cooldown",
        deserialize_with = "nonnegative_int",
        skip_serializing_if = "is_cooldown"
    )]
    pub contact_cooldown_ticks: i32,
    #[serde(
        default,
        deserialize_with = "nonnegative_int",
        skip_serializing_if = "is_no_delay"
    )]
    pub delay_ticks: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismount_conditions: Option<KineticCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knockback_conditions: Option<KineticCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_conditions: Option<KineticCondition>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub forward_movement: f32,
    #[serde(default = "unit", skip_serializing_if = "is_unit")]
    pub damage_multiplier: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Sound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_sound: Option<Sound>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stab {
    pub damage: f32,
    pub deals_damage: bool,
    pub knockback: bool,
    pub dismount: bool,
}
impl KineticWeapon {
    pub const HIT_FEEDBACK_TICKS: i32 = 10;
    pub fn compute_damage_use_duration(&self) -> i32 {
        self.delay_ticks.wrapping_add(
            self.damage_conditions
                .map_or(0, |condition| condition.max_duration_ticks),
        )
    }
    pub fn stab(
        &self,
        ticks_used: i32,
        speed: f64,
        target_speed: f64,
        is_player: bool,
        base_damage: f64,
    ) -> Option<Stab> {
        let elapsed = ticks_used
            .checked_sub(self.delay_ticks)
            .filter(|elapsed| *elapsed >= 0)?;
        let relative = (speed - target_speed).max(0.0);
        let entity_factor = if is_player { 1.0 } else { f64::from(0.2_f32) };
        let test = |condition: Option<KineticCondition>| {
            condition
                .is_some_and(|condition| condition.test(elapsed, speed, relative, entity_factor))
        };
        let (deals_damage, knockback, dismount) = (
            test(self.damage_conditions),
            test(self.knockback_conditions),
            test(self.dismount_conditions),
        );
        (deals_damage || knockback || dismount).then_some(Stab {
            damage: base_damage as f32
                + (relative * f64::from(self.damage_multiplier)).floor() as i32 as f32,
            deals_damage,
            knockback,
            dismount,
        })
    }
    pub fn motion(is_player: bool, known_speed: Vec3, root_vehicle_speed: Option<Vec3>) -> Vec3 {
        let motion = if is_player {
            known_speed
        } else {
            root_vehicle_speed.unwrap_or(known_speed)
        };
        motion.map(|speed| speed * 20.0)
    }
    pub fn make_sound<W: WeaponUser>(&self, user: &mut W) {
        if let Some(sound) = &self.sound {
            user.play_sound(sound, true);
        }
    }
    pub fn make_local_hit_sound<W: WeaponUser>(&self, user: &mut W) {
        if let Some(sound) = &self.hit_sound {
            user.play_local_sound(sound);
        }
    }
    pub fn damage_entities<W: WeaponUser>(
        &self,
        user: &mut W,
        ticks_used: i32,
        hand: EquipmentSlot,
    ) -> bool {
        if ticks_used < self.delay_ticks {
            return false;
        }
        let mut affected = false;
        let speed = user.speed_projection();
        let base_damage = user.base_damage();
        let player = user.is_player();
        for target in user.piercing_targets() {
            let target = user.kinetic_target(target);
            if user.was_recently_stabbed(&target, self.contact_cooldown_ticks) {
                continue;
            }
            user.remember_stabbed_entity(&target);
            if let Some(stab) = self.stab(
                ticks_used,
                speed,
                user.target_speed_projection(&target),
                player,
                base_damage,
            ) {
                affected |= user.stab_attack(hand, target, stab);
            }
        }
        if affected {
            user.kinetic_hit_feedback();
        }
        affected
    }
}
pub trait WeaponUser {
    type Target;
    fn is_player(&self) -> bool;
    fn piercing_targets(&self) -> Vec<Self::Target>;
    fn kinetic_target(&self, target: Self::Target) -> Self::Target {
        target
    }
    fn speed_projection(&self) -> f64;
    fn target_speed_projection(&self, target: &Self::Target) -> f64;
    fn base_damage(&self) -> f64;
    fn attack_damage(&self) -> f32;
    fn stab_attack(&mut self, hand: EquipmentSlot, target: Self::Target, stab: Stab) -> bool;
    fn was_recently_stabbed(&self, target: &Self::Target, ticks: i32) -> bool;
    fn remember_stabbed_entity(&mut self, target: &Self::Target);
    fn kinetic_hit_feedback(&mut self);
    fn on_attack(&mut self);
    fn post_piercing_attack(&mut self);
    fn play_sound(&mut self, sound: &Sound, exclude_causer: bool);
    fn play_local_sound(&mut self, sound: &Sound);
    fn swing_mainhand(&mut self, animation: SwingAnimation);
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PiercingWeapon {
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub deals_knockback: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dismounts: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Sound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_sound: Option<Sound>,
}
impl PiercingWeapon {
    pub fn can_hit_entity(
        invulnerable: bool,
        alive: bool,
        interaction: bool,
        projectile_hittable: bool,
        pvp_allowed: bool,
        same_vehicle: bool,
    ) -> bool {
        !invulnerable
            && alive
            && (interaction || projectile_hittable && pvp_allowed && !same_vehicle)
    }
    pub fn attack<W: WeaponUser>(
        &self,
        user: &mut W,
        hand: EquipmentSlot,
        animation: SwingAnimation,
    ) -> bool {
        let attack = Stab {
            damage: user.attack_damage(),
            deals_damage: true,
            knockback: self.deals_knockback,
            dismount: self.dismounts,
        };
        let mut hit = false;
        for target in user.piercing_targets() {
            hit |= user.stab_attack(hand, target, attack);
        }
        user.on_attack();
        user.post_piercing_attack();
        if hit && let Some(sound) = &self.hit_sound {
            user.play_sound(sound, false);
        }
        if let Some(sound) = &self.sound {
            user.play_sound(sound, true);
        }
        user.swing_mainhand(animation);
        hit
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(i32)]
pub enum SwingAnimationType {
    None,
    Whack,
    Stab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwingAnimation {
    #[serde(default = "swing_type", skip_serializing_if = "is_swing_type")]
    pub r#type: SwingAnimationType,
    #[serde(
        default = "swing_duration",
        deserialize_with = "nonnegative_int",
        skip_serializing_if = "is_swing_duration"
    )]
    pub duration: i32,
}
impl Default for SwingAnimation {
    fn default() -> Self {
        Self {
            r#type: swing_type(),
            duration: swing_duration(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weapon {
    #[serde(
        default = "super::super::one",
        deserialize_with = "nonnegative_int",
        skip_serializing_if = "super::super::is_one"
    )]
    pub item_damage_per_attack: i32,
    #[serde(
        default,
        deserialize_with = "nonnegative_float",
        skip_serializing_if = "is_zero"
    )]
    pub disable_blocking_for_seconds: f32,
}
impl Weapon {
    pub const AXE_DISABLES_BLOCKING_FOR_SECONDS: f32 = 5.0;
}

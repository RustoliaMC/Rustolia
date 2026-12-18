//! Shared skeleton behavior and the Skeleton, Parched, and Wither Skeleton variants.

use super::{Difficulty, Enemy, Hand};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SkeletonKind {
    #[default]
    Skeleton,
    Parched,
    WitherSkeleton,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Weapon {
    Bow,
    StoneSword,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CombatGoal {
    Melee,
    Bow {
        min_attack_interval: u16,
        hand: Hand,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    Wither,
    Weakness,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArrowModifier {
    None,
    Effect { effect: Effect, ticks: u16 },
    Ignite { seconds: f32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HalloweenHead {
    CarvedPumpkin,
    JackOLantern,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkeletonGoal {
    RestrictSun,
    FleeSun,
    AvoidWolf,
    Weapon,
    WaterAvoidingRandomStroll,
    LookAtPlayer,
    RandomLook,
    Retaliate,
    TargetPlayer,
    TargetIronGolem,
    TargetBabyTurtleOnLand,
    TargetPiglin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AbstractSkeleton {
    pub kind: SkeletonKind,
    pub should_burn_in_day: bool,
    pub combat_goal: CombatGoal,
    pub aggressive: bool,
}

impl Enemy for AbstractSkeleton {}

impl AbstractSkeleton {
    pub const MOVEMENT_SPEED: f64 = 0.25;
    pub const BOW_SPEED_MODIFIER: f64 = 1.;
    pub const MELEE_SPEED_MODIFIER: f64 = 1.2;
    pub const BOW_RANGE: f32 = 15.;
    pub const FLEE_SUN_SPEED: f64 = 1.;
    pub const AVOID_WOLF_RANGE: f32 = 6.;
    pub const AVOID_WOLF_SPEEDS: (f64, f64) = (1., 1.2);
    pub const LOOK_AT_PLAYER_RANGE: f32 = 8.;
    pub const TARGET_TURTLE_INTERVAL: u16 = 10;
    pub const STEP_SOUND_VOLUME: f32 = 0.15;
    pub const BURN_IN_DAY_TAG: &str = "Paper.ShouldBurnInDay";
    pub const GOALS: &[(u8, SkeletonGoal)] = &[
        (2, SkeletonGoal::RestrictSun),
        (3, SkeletonGoal::FleeSun),
        (3, SkeletonGoal::AvoidWolf),
        (4, SkeletonGoal::Weapon),
        (5, SkeletonGoal::WaterAvoidingRandomStroll),
        (6, SkeletonGoal::LookAtPlayer),
        (6, SkeletonGoal::RandomLook),
    ];

    pub fn new(kind: SkeletonKind) -> Self {
        Self {
            kind,
            should_burn_in_day: true,
            combat_goal: CombatGoal::Melee,
            aggressive: false,
        }
    }

    pub fn target_goals(self) -> impl Iterator<Item = (u8, SkeletonGoal)> {
        let piglin =
            (self.kind == SkeletonKind::WitherSkeleton).then_some((3, SkeletonGoal::TargetPiglin));
        piglin.into_iter().chain([
            (1, SkeletonGoal::Retaliate),
            (2, SkeletonGoal::TargetPlayer),
            (3, SkeletonGoal::TargetIronGolem),
            (3, SkeletonGoal::TargetBabyTurtleOnLand),
        ])
    }

    pub fn reassess_weapon_goal(&mut self, main: Weapon, off: Weapon, difficulty: Difficulty) {
        self.combat_goal = if main == Weapon::Bow || off == Weapon::Bow {
            CombatGoal::Bow {
                min_attack_interval: self.kind.attack_interval(difficulty),
                hand: Hand::holding(main == Weapon::Bow),
            }
        } else {
            CombatGoal::Melee
        };
    }

    pub fn melee_goal_running(&mut self, running: bool) {
        self.aggressive = running;
    }

    pub fn is_sun_burn_tick(&self, parent_burn_tick: impl FnOnce() -> bool) -> bool {
        self.should_burn_in_day && parent_burn_tick()
    }

    pub fn is_shaking(&self, fully_frozen: bool, converting: bool) -> bool {
        match self.kind {
            SkeletonKind::Skeleton => converting,
            _ => fully_frozen,
        }
    }

    pub fn can_use_non_melee_weapon(weapon: Weapon) -> bool {
        weapon == Weapon::Bow
    }

    pub fn wants_to_pick_up(is_spear: bool, parent_allows: impl FnOnce() -> bool) -> bool {
        !is_spear && parent_allows()
    }

    pub fn can_hold_item(
        &self,
        wither_disliked_weapon: bool,
        parent_allows: impl FnOnce() -> bool,
    ) -> bool {
        !(self.kind == SkeletonKind::WitherSkeleton && wither_disliked_weapon) && parent_allows()
    }

    pub fn can_pick_up_loot(
        always: bool,
        special_multiplier: f32,
        random: impl FnOnce() -> f32,
    ) -> bool {
        always || random() < 0.55 * special_multiplier
    }

    /// The returned helmet has a drop chance of zero.
    pub fn halloween_head(
        head_empty: bool,
        halloween: bool,
        mut random: impl FnMut() -> f32,
    ) -> Option<HalloweenHead> {
        (head_empty && halloween && random() < 0.25).then(|| {
            if random() < 0.1 {
                HalloweenHead::JackOLantern
            } else {
                HalloweenHead::CarvedPumpkin
            }
        })
    }

    pub fn ride_tick(&self, body_yaw: &mut f32, controlled_pathfinder_yaw: Option<f32>) {
        if let Some(yaw) = controlled_pathfinder_yaw {
            *body_yaw = yaw;
        }
    }

    pub fn load(
        &mut self,
        burn_in_day: Option<bool>,
        main: Weapon,
        off: Weapon,
        difficulty: Difficulty,
    ) {
        self.reassess_weapon_goal(main, off, difficulty);
        self.should_burn_in_day = burn_in_day.unwrap_or(true);
    }
}

impl SkeletonKind {
    pub const fn max_health(self) -> f64 {
        match self {
            Self::Parched => 16.,
            _ => 20.,
        }
    }

    pub const fn attack_interval(self, difficulty: Difficulty) -> u16 {
        match (self, difficulty) {
            (Self::Parched, Difficulty::Hard) => 50,
            (Self::Parched, _) => 70,
            (_, Difficulty::Hard) => 20,
            _ => 40,
        }
    }

    pub const fn default_weapon(self) -> Weapon {
        match self {
            Self::WitherSkeleton => Weapon::StoneSword,
            _ => Weapon::Bow,
        }
    }

    pub const fn preferred_weapon_tag(self) -> Option<&'static str> {
        match self {
            Self::WitherSkeleton => None,
            _ => Some("minecraft:skeleton_preferred_weapons"),
        }
    }

    pub const fn sound_prefix(self) -> &'static str {
        match self {
            Self::Skeleton => "entity.skeleton",
            Self::Parched => "entity.parched",
            Self::WitherSkeleton => "entity.wither_skeleton",
        }
    }

    pub const fn arrow_modifier(self, is_standard_arrow: bool) -> ArrowModifier {
        match self {
            Self::Parched if is_standard_arrow => ArrowModifier::Effect {
                effect: Effect::Weakness,
                ticks: 600,
            },
            Self::WitherSkeleton => ArrowModifier::Ignite { seconds: 100. },
            _ => ArrowModifier::None,
        }
    }

    pub fn can_be_affected(
        self,
        effect: Effect,
        wither_immunity: bool,
        parent_allows: impl FnOnce() -> bool,
    ) -> bool {
        match (self, effect) {
            (Self::Parched, Effect::Weakness) => false,
            (Self::WitherSkeleton, Effect::Wither) if wither_immunity => false,
            _ => parent_allows(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Skeleton {
    pub freezing_time: i32,
    pub stray_conversion_time: Option<i32>,
}

impl Skeleton {
    pub const CAN_FREEZE: bool = false;
    pub const FREEZING_TIME_TAG: &str = "FreezingTime";
    pub const CONVERSION_TIME_TAG: &str = "StrayConversionTime";
    pub const CONVERSION_SOUND_EVENT: u16 = 1048;

    pub fn behavior() -> AbstractSkeleton {
        AbstractSkeleton::new(SkeletonKind::Skeleton)
    }

    pub fn start_freeze_conversion(&mut self, time: i32) {
        self.stray_conversion_time = Some(time);
    }

    pub fn load(freezing_time: Option<i32>, conversion_time: Option<i32>) -> Self {
        Self {
            freezing_time: freezing_time.unwrap_or(0),
            stray_conversion_time: conversion_time.filter(|&time| time != -1),
        }
    }

    pub fn save(self, in_powder_snow: bool) -> (i32, i32) {
        (
            if in_powder_snow {
                self.freezing_time
            } else {
                -1
            },
            self.stray_conversion_time.unwrap_or(-1),
        )
    }

    /// Returns whether a Stray replaced this Skeleton.
    pub fn tick(
        &mut self,
        server: bool,
        alive: bool,
        no_ai: bool,
        in_powder_snow: bool,
        convert_to_stray: impl FnOnce() -> bool,
    ) -> bool {
        if !server || !alive || no_ai {
            return false;
        }
        if !in_powder_snow {
            self.freezing_time = -1;
            self.stray_conversion_time = None;
        } else if let Some(time) = &mut self.stray_conversion_time {
            *time = time.wrapping_sub(1);
            if *time < 0 {
                if convert_to_stray() {
                    return true;
                }
                *time = 300;
            }
        } else {
            self.freezing_time = self.freezing_time.wrapping_add(1);
            if self.freezing_time >= 140 {
                self.start_freeze_conversion(300);
            }
        }
        false
    }
}

pub struct Parched;

impl Parched {
    pub fn behavior() -> AbstractSkeleton {
        AbstractSkeleton::new(SkeletonKind::Parched)
    }
}

pub struct WitherSkeleton;

impl WitherSkeleton {
    pub const LAVA_MALUS: f32 = 8.;
    pub const SPAWN_ATTACK_DAMAGE: f64 = 4.;
    pub const ENCHANT_DEFAULT_EQUIPMENT: bool = false;

    pub fn behavior() -> AbstractSkeleton {
        AbstractSkeleton::new(SkeletonKind::WitherSkeleton)
    }

    pub fn hurt_target(
        parent_hit: bool,
        living_target: bool,
        apply_wither: impl FnOnce(u16),
    ) -> bool {
        if parent_hit && living_target {
            apply_wither(200);
        }
        parent_hit
    }
}

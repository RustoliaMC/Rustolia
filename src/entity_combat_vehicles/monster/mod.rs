//! Hostile mob interfaces and variant-specific behavior.

use super::{BlockPos, Difficulty, Vec3};

pub mod breeze;
pub mod illager;
pub mod piglin;
pub mod skeleton;
pub mod spider;

pub mod creaking {
    //! Creaking package.
}
pub mod cubemob {
    //! Cube mob package.
}
pub mod hoglin {
    //! Hoglin package.
}
pub mod warden {
    //! Warden package.
}
pub mod zombie {
    //! Zombie package.
}

pub trait Enemy {
    const XP_REWARD_NONE: u8 = 0;
    const XP_REWARD_SMALL: u8 = 3;
    const XP_REWARD_MEDIUM: u8 = 5;
    const XP_REWARD_LARGE: u8 = 10;
    const XP_REWARD_HUGE: u8 = 20;
    const XP_REWARD_BOSS: u8 = 50;
}

pub trait RangedAttackMob {
    type Target;

    fn perform_ranged_attack(&mut self, target: Self::Target, power: f32);

    fn ranged_attack_uncertainty(&self, base: i32, difficulty: Difficulty) -> f32 {
        ranged_attack_uncertainty(base, difficulty)
    }
}

pub fn ranged_attack_uncertainty(base: i32, difficulty: Difficulty) -> f32 {
    base.wrapping_sub(i32::from(difficulty as u8) * 4).max(0) as f32
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hand {
    Main,
    Off,
}

impl Hand {
    pub fn holding(main_hand_matches: bool) -> Self {
        if main_hand_matches {
            Self::Main
        } else {
            Self::Off
        }
    }
}

pub trait CrossbowAttackMob: RangedAttackMob {
    fn set_charging_crossbow(&mut self, charging: bool);
    fn target(&self) -> Option<Self::Target>;
    fn on_crossbow_attack_performed(&mut self);

    fn perform_crossbow_attack(
        &mut self,
        main_hand_crossbow: bool,
        off_hand_crossbow: bool,
        power: f32,
        base_uncertainty: i32,
        difficulty: Difficulty,
        shoot: impl FnOnce(Hand, f32, f32, Option<Self::Target>),
    ) {
        if main_hand_crossbow || off_hand_crossbow {
            shoot(
                Hand::holding(main_hand_crossbow),
                power,
                self.ranged_attack_uncertainty(base_uncertainty, difficulty),
                self.target(),
            );
        }
        self.on_crossbow_attack_performed();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BowShot {
    pub direction: Vec3,
    pub speed: f32,
    pub uncertainty: f32,
    pub power: f32,
    pub hand: Hand,
}

impl BowShot {
    pub fn new(
        shooter: Vec3,
        arrow_y: f64,
        target: Vec3,
        target_height: f64,
        power: f32,
        uncertainty: f32,
        main_hand_bow: bool,
    ) -> Self {
        let delta = target - shooter;
        let y = target.y + target_height * (1. / 3.) - arrow_y;
        Self {
            direction: Vec3::new(
                delta.x,
                y + delta.horizontal().length() * f64::from(0.2_f32),
                delta.z,
            ),
            speed: 1.6,
            uncertainty,
            power,
            hand: Hand::holding(main_hand_bow),
        }
    }

    /// Dispatches the delayed spawn and then the bow sound.
    pub fn dispatch(
        self,
        decision: BowEvent,
        spawn: impl FnOnce(Self),
        discard_cancelled: impl FnOnce(),
        random_float: impl FnOnce() -> f32,
        sound: impl FnOnce(f32),
    ) {
        match decision {
            BowEvent::Cancelled => {
                discard_cancelled();
                return;
            }
            BowEvent::OriginalProjectile => spawn(self),
            BowEvent::ReplacementProjectile => {}
        }
        sound(1. / (random_float() * 0.4 + 0.8));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BowEvent {
    Cancelled,
    OriginalProjectile,
    ReplacementProjectile,
}

pub struct Giant;

impl Enemy for Giant {}

impl Giant {
    pub const MAX_HEALTH: f64 = 100.;
    pub const MOVEMENT_SPEED: f64 = 0.5;
    pub const ATTACK_DAMAGE: f64 = 50.;
    pub const CAMERA_DISTANCE: f64 = 16.;

    pub fn walk_target_value(
        pos: BlockPos,
        light_pathfinding_cost: impl FnOnce(BlockPos) -> f32,
    ) -> f32 {
        light_pathfinding_cost(pos)
    }
}

//! Only home_pos is stored. A newly loaded protector reacquires its targets
//! from the current level and starts with no pending hit or animation.
use super::{Kind, Mob};

#[derive(Clone, Debug, Default)]
pub(crate) struct CreakingMind {
    pub active: bool,
    pub frozen: bool,
    pub tearing: bool,
    pub poof: bool,
    pub attacks: u32,
    pub shakes: u32,
    pub hit_source: Option<i32>,
    pub shake_ticks: u8,
    pub hit_pending: bool,
    pub announced: bool,
}

impl Mob {
    pub(crate) fn activate_creaking(&mut self, player: Option<i32>) {
        if self.kind != Kind::Creaking {
            return;
        }
        self.brain.prey = player;
        self.brain.creaking.active = player.is_some();
        self.brain.path.clear();
        self.brain.target = None;
        self.brain.pursuing = false;
        self.brain.melee_check_delay = 0;
    }

    pub(crate) fn retire_creaking(&mut self, destroyed: bool) {
        if self.kind != Kind::Creaking || self.health <= 0. {
            return;
        }
        self.health = 0.;
        self.brain.creaking.tearing = destroyed;
        self.death_ticks = if destroyed { 0 } else { 20 };
        self.pose.motion = [0.; 3];
        self.brain.path.clear();
    }

    pub(crate) fn creaking_hit(&mut self, source: Option<i32>, cause: &str) -> bool {
        if self.health <= 0. || self.brain.creaking.shake_ticks != 0 {
            return false;
        }
        if source.is_none()
            && !matches!(
                cause.strip_prefix("minecraft:").unwrap_or(cause),
                "arrow"
                    | "trident"
                    | "thrown"
                    | "wind_charge"
                    | "mob_projectile"
                    | "fireworks"
                    | "fireball"
                    | "unattributed_fireball"
                    | "indirect_magic"
                    | "shulker_bullet"
            )
        {
            return false;
        }
        // Do not enter LivingEntity's damage, hurt animation, or knockback paths.
        let state = &mut self.brain.creaking;
        state.shake_ticks = 8;
        state.shakes = state.shakes.wrapping_add(1);
        state.hit_source = source;
        state.hit_pending = true;
        true
    }
}

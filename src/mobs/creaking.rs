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

impl Mob {
    pub(crate) fn within_heart(pos: [f64; 3], [x, y, z]: [i32; 3]) -> bool {
        let bottom = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        (0..3).map(|i| (pos[i] - bottom[i]).powi(2)).sum::<f64>() <= 32.0 * 32.0
    }

    /// Target.vulnerable is true only for survival and adventure players.
    pub(crate) fn is_looked_at(
        vulnerable: bool,
        invisible: bool,
        pumpkin: bool,
        from: [f64; 3],
        look: [f64; 3],
        to: [f64; 3],
        clear: impl FnOnce() -> bool,
    ) -> bool {
        if !vulnerable || invisible || pumpkin {
            return false;
        }
        let delta: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
        let norm2 = |v: [f64; 3]| v.into_iter().map(|a| a * a).sum::<f64>();
        let d = norm2(delta);
        let dot = (0..3).map(|i| look[i] * delta[i]).sum::<f64>();
        d <= 64. * 64. && dot > 0.5 * (norm2(look) * d).sqrt() && clear()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_limit_includes_boundary_and_counts_height() {
        let home = [-4, 12, 3];
        assert!(Mob::within_heart([-3.5, 44., 3.5], home));
        assert!(!Mob::within_heart([-3.5, 44.01, 3.5], home));
        assert!(Mob::within_heart([28.5, 12., 3.5], home));
        assert!(!Mob::within_heart([28.5, 12., 3.6], home));
    }
    #[test]
    fn visible_unmasked_vulnerable_viewer_freezes_only_in_cone() {
        let sees =
            |v, i, p, to, clear| Mob::is_looked_at(v, i, p, [0.; 3], [0., 0., 1.], to, || clear);
        let target = [0., 0., 64.];
        assert!(sees(true, false, false, target, true));
        assert!(!sees(true, false, false, target, false));
        assert!(!sees(true, true, false, target, true));
        assert!(!sees(true, false, true, target, true));
        assert!(!sees(false, false, false, target, true)); // Creative and spectator.
        assert!(!sees(true, false, false, [0., 0., 64.1], true));
        assert!(!sees(true, false, false, [10., 0., 1.], true));
        assert!(!sees(true, false, false, [0., 0., -1.], true));
    }
}

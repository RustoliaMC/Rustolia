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
    // The outer option records whether damage attribution has been resolved.
    pub responsible_player: Option<Option<[u8; 16]>>,
    hit_requires_player: bool,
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
        let hit_requires_player = source.is_none()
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
            );
        if hit_requires_player && self.kill_credit.is_none_or(|(_, ticks)| ticks == 0) {
            return false;
        }
        // Do not enter LivingEntity's damage, hurt animation, or knockback paths.
        let state = &mut self.brain.creaking;
        state.shake_ticks = 8;
        if !hit_requires_player {
            state.shakes = state.shakes.wrapping_add(1);
        }
        state.hit_source = source;
        state.hit_requires_player = hit_requires_player;
        state.responsible_player = None;
        state.hit_pending = true;
        true
    }

    pub(crate) fn attribute_creaking_hit(
        &mut self,
        player_memory: Option<Option<[u8; 16]>>,
        present: impl FnOnce([u8; 16]) -> bool,
    ) {
        let state = &mut self.brain.creaking;
        if !state.hit_pending || state.responsible_player.is_some() {
            return;
        }
        if let Some(player) = player_memory {
            self.kill_credit = player.map(|uuid| (uuid, 100));
        }
        let responsible = self.kill_credit
            .filter(|&(uuid, ticks)| ticks > 0 && present(uuid))
            .map(|(uuid, _)| uuid);
        state.responsible_player = Some(responsible);
        if state.hit_requires_player {
            if responsible.is_some() {
                state.shakes = state.shakes.wrapping_add(1);
            } else {
                state.hit_pending = false;
                state.shake_ticks = 0;
            }
        }
    }
}

impl Mob {
    pub(crate) fn within_heart_tether(pos: [f64; 3], [x, y, z]: [i32; 3]) -> bool {
        let bottom = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        (0..3).map(|i| (pos[i] - bottom[i]).powi(2)).sum::<f64>() <= 34.0 * 34.0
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
    fn lane_b_home_limit_includes_boundary_and_counts_height() {
        let home = [-4, 12, 3];
        assert!(Mob::within_heart_tether([-3.5, 46., 3.5], home));
        assert!(!Mob::within_heart_tether([-3.5, 46.01, 3.5], home));
        assert!(Mob::within_heart_tether([29.5, 12., 3.5], home));
        assert!(Mob::within_heart_tether([30.5, 12., 3.5], home));
        assert!(!Mob::within_heart_tether([30.5, 12., 3.6], home));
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

#[test]
fn lane_b_creaking_remembers_wolf_owner_for_later_damage() -> std::io::Result<()> {
    let mut creaking = Mob::new(1, Kind::Creaking, Default::default(), false)?;
    let owner = [42; 16];
    assert!(creaking.creaking_hit(Some(2), "minecraft:mob_attack"));
    creaking.attribute_creaking_hit(Some(Some(owner)), |uuid| uuid == owner);
    assert_eq!(creaking.brain.creaking.responsible_player, Some(Some(owner)));
    assert_eq!(creaking.kill_credit, Some((owner, 100)));

    creaking.brain.creaking.shake_ticks = 0;
    assert!(creaking.creaking_hit(None, "minecraft:in_fire"));
    creaking.attribute_creaking_hit(None, |uuid| uuid == owner);
    assert_eq!(creaking.brain.creaking.responsible_player, Some(Some(owner)));

    creaking.brain.creaking.shake_ticks = 0;
    creaking.kill_credit = Some((owner, 0));
    assert!(creaking.creaking_hit(Some(3), "minecraft:mob_attack"));
    creaking.attribute_creaking_hit(None, |_| true);
    assert_eq!(creaking.brain.creaking.responsible_player, Some(None));
    Ok(())
}

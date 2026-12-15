//! LivingEntity.blockedByItem moves only the defender on a partial block.
//! A full block has no impulse, and neither case calls markHurt.
use super::*;

fn blocked_velocity(
    random: &mut impl RandomSource,
    toward_attacker: [f64; 2],
    grounded: bool,
    resistance: f32,
    fresh: bool,
) -> [f64; 3] {
    blocked_motion(
        random,
        [0.; 3],
        toward_attacker,
        grounded,
        resistance,
        fresh,
    )
}

fn blocked_motion(
    random: &mut impl RandomSource,
    initial: [f64; 3],
    toward_attacker: [f64; 2],
    grounded: bool,
    resistance: f32,
    fresh: bool,
) -> [f64; 3] {
    let scale = 1. - f64::from(resistance);
    // blockedByItem passes defender minus attacker to knockback. A fresh
    // hit then calls dealDefaultKnockback with the opposite direction.
    let blocked = radial(
        random,
        initial,
        toward_attacker.map(|v| -v),
        grounded,
        0.5 * scale,
    );
    if fresh {
        radial(
            random,
            blocked,
            toward_attacker,
            grounded,
            f64::from(0.4f32) * scale,
        )
    } else {
        blocked
    }
}

impl Player {
    pub(in crate::play::game) fn blocked_impact(
        &mut self,
        session: &mut Session<'_>,
        origin: [f64; 3],
        fresh: bool,
    ) -> io::Result<()> {
        let direction = [origin[0] - self.pose.pos[0], origin[2] - self.pose.pos[2]];
        let prior = self.flight_motion();
        let resistance = self.life.armor.knockback_resistance;
        let motion = if prior == [0.; 3] {
            blocked_velocity(
                &mut self.random,
                direction,
                self.pose.grounded,
                resistance,
                fresh,
            )
        } else {
            blocked_motion(
                &mut self.random,
                prior,
                direction,
                self.pose.grounded,
                resistance,
                fresh,
            )
        };
        self.set_flight_motion(motion);
        session.tracked_motion(motion, false)
    }
}

#[test]
fn partial_block_applies_the_opposing_default_impulse_only_on_fresh_hits() {
    let mut random = crate::random::LegacyRandomSource::new(19);
    let mut motion = |grounded, resistance, fresh| {
        blocked_velocity(&mut random, [2., 0.], grounded, resistance, fresh)
    };
    let base = f64::from(0.4f32);
    assert_eq!(motion(true, 0., false), [0.5, 0.4, 0.]);
    assert_eq!(motion(true, 0., true), [0.25 - base, 0.4, 0.]);
    assert_eq!(motion(false, 0.5, true), [0.125 - base * 0.5, 0., 0.]);
    assert_eq!(motion(true, 1., true), [0.; 3]);
}

//! LivingEntity's current impulse survives rising, changing held items and
//! reconnecting. The countdown gates resets, not damage immunity.
use super::*;
use crate::player_data::PlayerData;

#[derive(Default, Debug, PartialEq)]
pub(in crate::play::game) struct Impulse {
    point: Option<[f64; 3]>,
    remaining: i32,
}

impl Impulse {
    pub(in crate::play::game) fn load(&mut self, data: &PlayerData) -> io::Result<()> {
        (self.point, self.remaining) = data.impulse()?;
        Ok(())
    }

    pub(in crate::play::game) fn save(&self, data: &mut PlayerData) {
        data.set_impulse(self.point, self.remaining);
    }

    // MaceItem.calculateImpactPosition retains the whole lower point, even
    // when a later smash happens at the same height in another column.
    pub(super) fn smash(&mut self, pos: [f64; 3]) {
        if self.point.is_none_or(|old| pos[1] < old[1]) {
            self.point = Some(pos);
        }
        self.grant(40);
    }

    pub(in crate::play::game) fn explosion(&mut self, wind_point: Option<[f64; 3]>) {
        if let Some(pos) = wind_point {
            self.point = Some(pos);
            self.grant(40);
        } else {
            // LivingEntity.setIgnoreFallDamageFromCurrentImpulse(false)
            // ends grace. Normal movement will clear the old position.
            self.remaining = 0;
        }
    }

    pub(in crate::play::game) fn grant(&mut self, ticks: i32) {
        self.remaining = self.remaining.max(ticks);
    }

    pub(in crate::play::game) fn in_grace(&self) -> bool {
        self.remaining > 0
    }

    pub(in crate::play::game) fn advance(&mut self, elapsed: i64) {
        self.remaining -= elapsed.clamp(0, i64::from(self.remaining)) as i32;
    }

    pub(in crate::play::game) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(in crate::play::game) fn try_reset(&mut self) {
        if self.remaining == 0 {
            self.clear();
        }
    }

    // Called after checking fall damage, in ServerGamePacketListenerImpl's
    // order. The session tracks client movement, so use the accepted Y delta
    // for the liquid descent check.
    pub(in crate::play::game) fn after_move(
        &mut self,
        view: &View,
        pose: Pose,
        dy: f64,
        contact: &hazards::Contact,
    ) {
        if self.point.is_some()
            && self.remaining == 0
            && (pose.grounded
                || contact.berry
                || ((contact.water || contact.lava) && dy < f64::from(1e-5f32))
                || climbable(view, pose.pos.map(|c| c.floor() as i32)))
        {
            self.clear();
        }
    }

    // Only the damage calculation uses this cap. Farmland and landing
    // particles still see the full descent. A successful hurt resets even
    // during grace, whereas a rejected hit leaves any remaining grace intact.
    pub(in crate::play::game) fn land(&mut self, distance: f64, y: f64) -> f64 {
        let Some(point) = self.point else {
            return distance;
        };
        let effective = distance.min(point[1] - y);
        if effective <= 0. {
            self.clear();
        } else {
            self.try_reset();
        }
        effective
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_data::PlayerPose;

    #[test]
    fn lower_smash_survives_a_reconnect_and_one_late_landing() -> io::Result<()> {
        let mut impulse = Impulse::default();
        let origin = [0., 72., -4.];
        impulse.smash(origin);
        impulse.advance(39);
        impulse.try_reset();
        assert_eq!(impulse.remaining, 1);
        for y in [72., 80.] {
            impulse.smash([1., y, 1.]);
            assert_eq!(impulse.point, Some(origin));
            assert_eq!(impulse.remaining, 40);
        }
        impulse.smash([1., 70., 1.]);
        impulse.advance(40);
        let mut data = PlayerData::new_creative("Alex", [1; 16], PlayerPose::default())?;
        impulse.save(&mut data);
        let data = PlayerData::from_nbt(data.into_nbt(), [1; 16])?;
        let mut loaded = Impulse::default();
        loaded.load(&data)?;
        assert_eq!(loaded, impulse);
        assert_eq!(loaded.land(20., 68.), 2.);
        assert_eq!(loaded.land(20., 68.), 20.);
        Ok(())
    }

    #[test]
    fn short_descent_preserves_grace_but_landing_at_or_above_origin_consumes_it() {
        for y in [70., 71.] {
            let mut impulse = Impulse::default();
            impulse.smash([0., 70., 0.]);
            assert_eq!(impulse.land(1., 68.), 1.);
            assert_eq!(impulse.land(9., 68.), 2.);
            assert_eq!(impulse.land(7., y), 70. - y);
            assert_eq!(impulse, Impulse::default());
            assert_eq!(impulse.land(10., 60.), 10.);
        }
    }
}

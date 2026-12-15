//! WindChargeItem.asProjectile and Breeze's Shoot behavior use the same
//! AbstractWindCharge flight with different owners, origins and speeds.
use super::*;

impl Thrown {
    pub(crate) fn wind_charge(
        id: i32,
        owner: i32,
        pos: Point,
        direction: Point,
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        // asProjectile initializes a noisy delta. OminousItemSpawner then
        // calls Projectile.shoot directly, replacing all three components.
        for axis in direction {
            let _ = random.triangle(axis, 0.11485000000000001);
        }
        Self::shoot_wind(
            id,
            owner,
            Kind::WindCharge,
            pos,
            direction,
            (1., 6.6666665),
            random,
        )
    }

    pub(crate) fn breeze_charge(
        id: i32,
        owner: i32,
        pos: Point,
        direction: Point,
        difficulty: i32,
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        Self::shoot_wind(
            id,
            owner,
            Kind::BreezeWindCharge,
            pos,
            direction,
            (0.7, (5 - 4 * difficulty) as f32),
            random,
        )
    }

    fn shoot_wind(
        id: i32,
        owner: i32,
        kind: Kind,
        pos: Point,
        direction: Point,
        (speed, spread): (f32, f32),
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        if id <= 0 || owner < 0 || owner == id {
            return Err(invalid("invalid wind charge owner"));
        }
        let length = direction.into_iter().map(|n| n * n).sum::<f64>().sqrt();
        let motion = direction.map(|n| {
            let axis = if length < f64::from(1.0e-5f32) {
                0.
            } else {
                n / length
            };
            (axis + random.triangle(0., 0.0172275 * f64::from(spread))) * f64::from(speed)
        });
        Self::fresh(
            id,
            owner,
            kind,
            Item::new(Kind::WindCharge.id(), 1)?,
            EntityPose {
                pos,
                motion,
                rotation: rotation(motion),
                grounded: false,
            },
        )
    }
}

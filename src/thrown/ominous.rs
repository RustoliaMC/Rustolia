//! OminousItemSpawner calls Projectile.shoot directly, even for a fire
//! charge whose ProjectileItem.shoot would have kept its initial delta.
use super::*;

impl Thrown {
    pub(crate) fn ominous(
        id: i32,
        owner: i32,
        pos: Point,
        item: Item,
        level: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let down = [0., -1., 0.];
        let (kind, power, uncertainty) = match item.id.as_str() {
            "minecraft:wind_charge" => return Self::wind_charge(id, owner, pos, down, level),
            "minecraft:fire_charge" => {
                for axis in down {
                    let _ = level.triangle(axis, 0.11485000000000001);
                }
                (Kind::SmallFireball { incendiary: true }, 1f32, 6.6666665f32)
            }
            "minecraft:arrow" => (Kind::Arrow(Arrow::dispensed()), 1.1, 6.),
            "minecraft:lingering_potion" => (Kind::Lingering, 1.1 * 1.25, 3.),
            _ => return Err(invalid("unknown trial dispenser projectile")),
        };
        let mut random = crate::random::LegacyRandomSource::new(
            getrandom::u64().map_err(io::Error::other)? as i64,
        );
        let motion = down.map(|axis| {
            (axis + random.triangle(0., 0.0172275 * f64::from(uncertainty))) * f64::from(power)
        });
        let pose = EntityPose {
            pos,
            motion,
            rotation: rotation(motion),
            grounded: false,
        };
        Self::fresh(id, owner, kind, item, pose)
    }
}

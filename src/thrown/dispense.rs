//! ProjectileDispenseBehavior uses a single item and a block origin.
//! It calls Projectile.shoot directly, even for the two charge items.
use super::*;
use crate::crafting::fireworks::{FIREWORKS, Fireworks, ROCKET};

impl Thrown {
    pub(crate) fn dispense_sound(item: &str) -> Option<i32> {
        Some(match item {
            "minecraft:fire_charge" => 1018,
            "minecraft:wind_charge" => 1051,
            ROCKET => 1004,
            "minecraft:arrow" | "minecraft:tipped_arrow" | "minecraft:spectral_arrow" => 1002,
            _ if Kind::for_item(item).is_some_and(|kind| kind != Kind::Pearl) => 1002,
            _ => return None,
        })
    }

    pub(crate) fn dispense(
        id: i32,
        source: Pos,
        face: usize,
        direction: Point,
        item: Item,
        level: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let normal = crate::redstone::DIRECTIONS[face].map(f64::from);
        let position = |scale: f64, lift: f64| {
            std::array::from_fn(|i| {
                f64::from(source[i]) + 0.5 + (normal[i] * scale + if i == 1 { lift } else { 0. })
            })
        };
        let (kind, pos, power, uncertainty) = match item.id.as_str() {
            ROCKET => {
                let duration = match item.components().get(FIREWORKS) {
                    None => 1,
                    Some(tag) => {
                        Fireworks::parse(tag)
                            .ok_or_else(|| invalid("invalid dispensed firework"))?
                            .flight_duration
                    }
                };
                let pos = position(0.5000099999997474, 0.);
                let (_, _, lifetime) = Self::rocket_trajectory(pos, duration)?;
                let kind = Kind::rocket(&item, lifetime, false)
                    .ok_or_else(|| invalid("invalid dispensed firework"))?;
                (kind, pos, 0.5f32, 1f32)
            }
            "minecraft:fire_charge" | "minecraft:wind_charge" => {
                // asProjectile draws the initial delta on the level stream.
                // The delayed shoot then sets a new one on the entity stream.
                for n in normal {
                    let _ = level.triangle(n, 0.11485000000000001);
                }
                let kind = if item.id == FIREBALL_PLACEHOLDER {
                    Kind::SmallFireball { incendiary: true }
                } else {
                    Kind::WindCharge
                };
                (kind, position(1., 0.), 1., 6.6666665)
            }
            _ if coating::item_id(&item).is_some() => {
                let mut arrow = Arrow::dispensed();
                arrow.spectral = item.id == "minecraft:spectral_arrow";
                (Kind::Arrow(arrow), position(0.7, 0.1), 1.1, 6.)
            }
            name => {
                let kind = Kind::for_item(name)
                    .filter(|kind| *kind != Kind::Pearl)
                    .ok_or_else(|| invalid("invalid dispenser projectile"))?;
                let (power, uncertainty) = if kind.has_level_event() {
                    (1.1 * 1.25, 3.)
                } else {
                    (1.1, 6.)
                };
                (kind, position(0.7, 0.1), power, uncertainty)
            }
        };
        let mut random = crate::random::LegacyRandomSource::new(
            getrandom::u64().map_err(io::Error::other)? as i64,
        );
        let motion = acceleration(direction, 1.).map(|n| {
            (n + random.triangle(0., 0.0172275 * f64::from(uncertainty))) * f64::from(power)
        });
        let pose = EntityPose {
            pos,
            motion,
            rotation: rotation(motion),
            grounded: false,
        };
        let mut shot = Self::fresh(id, 0, kind, item, pose)?;
        shot.left_owner = false;
        shot.shot_at_angle = matches!(kind, Kind::Firework { .. });
        Ok(shot)
    }
}

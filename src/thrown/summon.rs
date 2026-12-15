//! EntityType.create for a projectile does not run Projectile.shoot,
//! consume a player's item or create a fictitious owner.
use super::*;
use crate::nbt::{Compound, Tag};

impl Kind {
    pub(crate) fn command(id: &str) -> Option<Self> {
        Some(match id {
            "minecraft:arrow" | "minecraft:spectral_arrow" | "minecraft:trident" => {
                let mut arrow = if id == "minecraft:trident" {
                    Arrow::player_trident()
                } else {
                    Arrow::dispensed()
                };
                arrow.pickup = 0;
                arrow.spectral = id == "minecraft:spectral_arrow";
                Self::Arrow(arrow)
            }
            "minecraft:small_fireball" => Self::SmallFireball { incendiary: true },
            "minecraft:fireball" => Self::LargeFireball {
                incendiary: true,
                power: 1,
                reflected: false,
            },
            "minecraft:dragon_fireball" => Self::DragonFireball,
            "minecraft:wither_skull" => Self::WitherSkull { dangerous: false },
            "minecraft:breeze_wind_charge" => Self::BreezeWindCharge,
            // A pearl's owner determines which level ticks the shot and
            // which player can be teleported. It requires a live launch.
            _ => Self::for_item(id).filter(|k| *k != Self::Pearl && k.id() == id)?,
        })
    }
}

impl Thrown {
    pub(crate) fn summon(
        id: i32,
        uuid: [u8; 16],
        mut kind: Kind,
        pose: EntityPose,
        mut fields: Compound,
        brewing: Option<&crate::brewing::Brewing>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let name = kind.id();
        if let Kind::WitherSkull { ref mut dangerous } = kind {
            if fields.get("Item").is_some() {
                return Err(invalid("a wither skull does not carry an item"));
            }
            *dangerous = match fields.remove("dangerous") {
                None => false,
                Some(Tag::Byte(v @ (0 | 1))) => v != 0,
                _ => return Err(invalid("invalid wither skull dangerous flag")),
            };
        }
        let key = if matches!(kind, Kind::Arrow(_)) {
            "item"
        } else {
            "Item"
        };
        let item = match fields.remove(key) {
            Some(Tag::Compound(raw))
                if raw.iter().all(|(key, _)| {
                    matches!(
                        key.to_string_lossy().as_str(),
                        "id" | "count" | "components"
                    )
                }) =>
            {
                Item::parse(&raw)?
            }
            None => Item::new(
                match kind {
                    Kind::BreezeWindCharge => Kind::WindCharge.id(),
                    _ if kind.fireball() => FIREBALL_PLACEHOLDER,
                    _ => name,
                },
                1,
            )?,
            _ => return Err(invalid("invalid summon projectile item")),
        };
        if let Kind::LargeFireball { ref mut power, .. } = kind
            && let Some(tag) = fields.remove("ExplosionPower")
        {
            *power = match tag {
                Tag::Byte(value) => value,
                Tag::Int(value) => {
                    i8::try_from(value).map_err(|_| invalid("invalid fireball power"))?
                }
                _ => return Err(invalid("invalid fireball power")),
            };
        }
        if let Kind::Arrow(ref mut arrow) = kind {
            if let Some(tag) = fields.remove("pickup") {
                arrow.pickup = match tag {
                    Tag::Byte(v @ 0..=2) => v as u8,
                    Tag::Int(v @ 0..=2) => v as u8,
                    _ => return Err(invalid("invalid arrow pickup mode")),
                };
            }
            if let Some(tag) = fields.remove("crit") {
                arrow.critical = match tag {
                    Tag::Byte(v @ (0 | 1)) => v != 0,
                    _ => return Err(invalid("invalid arrow critical flag")),
                };
            }
            if let Some(tag) = fields.remove("Fire") {
                arrow.fire = match tag {
                    Tag::Short(n @ 0..) => n,
                    Tag::Int(n @ 0..=32767) => n as i16,
                    _ => return Err(invalid("invalid arrow fire ticks")),
                };
            }
        }
        if !kind.supports(&item, brewing) || !crate::menu::supported_with_registry(&item, registry)
        {
            return Err(invalid("incompatible projectile item"));
        }
        let mut shot = Self::with_uuid(id, uuid, 0, kind, item, pose);
        shot.left_owner = false;
        if kind.hurting()
            && let Some(tag) = fields.remove("acceleration_power")
        {
            shot.acceleration_power = match tag {
                Tag::Double(n) => f64::from_bits(n),
                _ => return Err(invalid("invalid projectile acceleration")),
            };
        }
        if !fields.is_empty() {
            return Err(invalid("unsupported summoned projectile fields"));
        }
        // Reject a shot before publishing it if a later checkpoint would
        // reinterpret its pickup policy, weapon, coating, or shooter.
        let (loaded, _) = Self::load(id, &shot.save([0; 16])?)?;
        Ok(loaded)
    }
}

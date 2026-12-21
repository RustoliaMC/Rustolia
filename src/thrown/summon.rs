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
            "minecraft:llama_spit" => Self::Spit,
            "minecraft:firework_rocket" => Self::Firework {
                lifetime: 0,
                stars: 0,
                horizontal: false,
            },
            _ => Self::for_item(id).filter(|k| k.id() == id)?,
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
        let key = match kind {
            Kind::Arrow(_) => "item",
            Kind::Firework { .. } => "FireworksItem",
            _ => "Item",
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
                    Kind::Spit => FIREBALL_PLACEHOLDER,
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
            if arrow.spectral
                && let Some(tag) = fields.remove("Duration")
            {
                let Tag::Int(duration @ -1..) = tag else {
                    return Err(invalid("invalid spectral duration"));
                };
                arrow.duration = duration;
            }
            if !arrow.trident
                && let Some(tag) = fields.remove("PierceLevel")
            {
                arrow.pierce = match tag {
                    Tag::Byte(n @ 0..) => n as u8,
                    Tag::Int(n @ 0..=127) => n as u8,
                    _ => return Err(invalid("invalid arrow piercing")),
                };
            }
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
        if matches!(kind, Kind::Firework { .. }) {
            let lifetime = match fields.remove("LifeTime") {
                None => 0,
                Some(Tag::Int(n)) => n,
                _ => return Err(invalid("invalid rocket lifetime")),
            };
            kind = Kind::rocket(&item, lifetime, false)
                .ok_or_else(|| invalid("invalid summoned rocket"))?;
        }
        if !kind.supports(&item, brewing) || !crate::menu::supported_with_registry(&item, registry)
        {
            return Err(invalid("incompatible projectile item"));
        }
        let mut shot = Self::with_uuid(id, uuid, 0, kind, item, pose);
        shot.left_owner = false;
        let owner = if matches!(kind, Kind::Pearl | Kind::Spit | Kind::Firework { .. }) {
            fields
                .remove("Owner")
                .as_ref()
                .map(saved::uuid)
                .transpose()?
        } else {
            None
        };
        if matches!(kind, Kind::Firework { .. }) {
            shot.ticks = match fields.remove("Life") {
                None => 0,
                Some(Tag::Int(n @ 0..)) => n,
                _ => return Err(invalid("invalid rocket life")),
            };
            shot.shot_at_angle = match fields.remove("ShotAtAngle") {
                None | Some(Tag::Byte(0)) => false,
                Some(Tag::Byte(1)) => true,
                _ => return Err(invalid("invalid rocket angle flag")),
            };
            shot.attached_to = fields
                .remove("AttachedToEntity")
                .as_ref()
                .map(saved::uuid)
                .transpose()?;
        }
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
        let (mut loaded, _) = Self::load(id, &shot.save(owner.unwrap_or_default())?)?;
        loaded.explicit_owner = owner;
        Ok(loaded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::BuiltinDimension;

    fn summon(name: &str, fields: Compound) -> io::Result<Thrown> {
        let mut uuid = [1; 16];
        uuid[6] = 0x40;
        uuid[8] = 0x80;
        Thrown::summon(
            42,
            uuid,
            Kind::command(name).unwrap(),
            EntityPose {
                pos: [0.5, 64.5, 0.5],
                motion: [4., 0., 0.],
                ..Default::default()
            },
            fields,
            None,
            &crate::registry::terrain_registry(&[]),
        )
    }

    #[test]
    fn arrows_only_drop_recoverable_ammo_on_stalled_reversal() -> io::Result<()> {
        for pickup in [0, 1, 2] {
            let mut shot = summon(
                "minecraft:arrow",
                [("pickup", Tag::Byte(pickup))].into_iter().collect(),
            )?;
            shot.pose.motion = [0.001, 0., 0.];
            shot.hit = Some(Hit::Entity(7));
            shot.reverse_arrow(&mut crate::random::LegacyRandomSource::new(8));
            let Kind::Arrow(arrow) = shot.kind else {
                unreachable!()
            };
            assert_eq!(arrow.drop_on_rejection, pickup == 1);
            assert_eq!(arrow.pickup, 0);
            assert_eq!(shot.hit, Some(Hit::Entity(7)));
        }
        Ok(())
    }

    #[test]
    fn ownerless_llama_spit_round_trip() -> io::Result<()> {
        let shot = summon("minecraft:llama_spit", Compound::new())?;
        let saved = shot.save([0; 16])?;
        assert!(saved.get("Owner").is_none() && saved.get("Item").is_none());
        let (loaded, shooter) = Thrown::load(43, &saved)?;
        assert_eq!(
            (loaded.kind, loaded.owner, shooter),
            (Kind::Spit, 0, [0; 16])
        );
        assert_eq!(loaded.save(shooter)?, saved);
        Ok(())
    }

    #[test]
    fn spectral_arrow_duration_survives_checkpoint_and_reaches_effect() -> io::Result<()> {
        for duration in [None, Some(73)] {
            let mut fields = Compound::new();
            if let Some(n) = duration {
                fields.insert("Duration", Tag::Int(n));
            }
            fields.insert("PierceLevel", Tag::Byte(2));
            let shot = summon("minecraft:spectral_arrow", fields)?;
            let (loaded, _) = Thrown::load(43, &shot.save([0; 16])?)?;
            let Kind::Arrow(arrow) = loaded.kind else {
                unreachable!()
            };
            assert_eq!(arrow.pierce, 2);
            let ammo = coating::Ammunition::new(loaded.item, arrow.duration);
            let effects = coating::effects(&ammo, false, false, false, None).unwrap();
            assert_eq!(effects[0].0, crate::effects::Kind::Glowing);
            assert_eq!(effects[0].1.duration, duration.unwrap_or(200));
        }
        Ok(())
    }

    #[test]
    fn pearl_shooter_and_all_builtin_levels_round_trip() -> io::Result<()> {
        let mut shot = summon("minecraft:ender_pearl", Compound::new())?;
        for level in [
            BuiltinDimension::Overworld,
            BuiltinDimension::Nether,
            BuiltinDimension::End,
        ] {
            shot.dimension = level;
            for shooter in [[0; 16], [5; 16]] {
                let data = shot.save(shooter)?;
                let (loaded, owner) = Thrown::load(43, &data)?;
                assert_eq!((loaded.dimension, owner), (level, shooter));
                assert_eq!(loaded.save(owner)?, data);
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn ownerless_pearl_flies_until_block_impact() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut shot = summon("minecraft:ender_pearl", Compound::new())?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let read = |[x, _, _]: Pos| Some(if x == 5 { stone } else { air });
        assert!(shot.step(&registry, None, read, []));
        assert!(shot.pose.pos[0] > 4. && shot.hit.is_none());
        assert!(shot.step(&registry, None, read, []));
        assert!(matches!(shot.hit, Some(Hit::Block([5, _, _], _))));
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn arrows_pierce_in_order_once_per_victim_and_stop_at_blocks() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let victim = |x| CollisionBox::standing([x, 64., 0.5]);
        let targets = [
            (6, victim(7.)),
            (3, victim(4.5)),
            (4, victim(1.5)),
            (5, victim(6.)),
        ];
        for wall in [false, true] {
            let mut shot = summon(
                "minecraft:arrow",
                [("PierceLevel", Tag::Byte(2))].into_iter().collect(),
            )?;
            let mut hits = Vec::new();
            for _ in 0..6 {
                assert!(shot.step(
                    &registry,
                    None,
                    |[x, _, _]| Some(if wall && x == 5 { stone } else { air }),
                    targets
                ));
                if let Some(Hit::Entity(id)) = shot.hit {
                    hits.push(id);
                    shot.pierce_victim();
                }
                if shot.hit.is_some() {
                    break;
                }
            }
            assert_eq!(shot.ticks, 2);
            if wall {
                assert_eq!(hits, [4, 3]);
                assert!(matches!(shot.hit, Some(Hit::Block([5, _, _], _))));
            } else {
                assert_eq!(hits, [4, 3, 5]);
                assert_eq!(shot.hit, Some(Hit::Entity(5)));
            }
        }
        Ok(())
    }
}

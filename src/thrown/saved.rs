//! The private world checkpoint carries the projectile's ordinary entity,
//! Projectile and type-specific fields plus one bit of fluid
//! contact for the next step. Session-local entity IDs never go to disk.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

// Only values producible by vanilla projectile launch and deflection are
// restorable. Breeze deflections repeatedly halve a fireball's power.
fn valid_power(kind: Kind, power: f64) -> bool {
    if kind.wind() {
        return power.to_bits() == 0 || power == FIREBALL_POWER;
    }
    let mut expected = kind.power();
    while expected > 0. && expected > power {
        expected *= 0.5;
    }
    expected.to_bits() == power.to_bits()
}

pub(super) fn uuid(tag: &Tag) -> io::Result<[u8; 16]> {
    if let Tag::IntArray(parts) = tag
        && parts.len() == 4
    {
        let id = std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]);
        if id != [0; 16] {
            return Ok(id);
        }
    }
    Err(invalid("invalid projectile UUID reference"))
}

impl Thrown {
    pub(crate) fn save(&self, shooter: [u8; 16]) -> io::Result<Compound> {
        let shooter = self.explicit_owner.unwrap_or(shooter);
        let rocket = matches!(self.kind, Kind::Firework { .. });
        if self.hit.is_some()
            || self.witch && self.kind != Kind::Splash
            || self.snow_golem && self.kind != Kind::Snowball
            || self.villager && !rocket
            || !self.show_effect
            || !valid_power(self.kind, self.acceleration_power)
            || self.unsupported_portal
            || self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || shooter == [0; 16]
                && (self.owner != 0
                    || self.witch
                    || self.snow_golem
                    || self.villager
                    || self.player_arrow())
            || self
                .attached_to
                .is_some_and(|target| !rocket || target == self.uuid || target == [0; 16])
            || shooter == self.uuid
            || (!rocket && self.pose.grounded)
            || self.pose.rotation[1].abs() > 90.
            || self
                .pose
                .motion
                .into_iter()
                .any(|n| n.abs() > MAX_COMPONENT)
            || self.ticks < 0
            || self.ticks == 0 && (self.left_owner || self.in_water)
            || (!rocket && self.item.count != 1)
            || !self.kind.matches_stack(&self.item)
            || !crate::menu::supported(&self.item)
        {
            return Err(invalid("invalid in-flight projectile"));
        }
        let mut data = EntityRecord::create(self.kind.id(), self.uuid, self.pose)?;
        self.event_data.write(&mut data);
        if let Some((radius, fire)) = self.explosion {
            data.insert("Rustolia.Yield", Tag::Float(radius.to_bits()));
            data.insert("Rustolia.Fire", Tag::Byte(fire.into()));
        }
        if shooter == [0; 16] {
            data.insert("Rustolia.Ownerless", Tag::Byte(1));
        } else {
            data.insert(
                "Owner",
                Tag::IntArray(
                    shooter
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                ),
            );
        }
        if self.villager {
            data.insert("rustolia:villager", Tag::Byte(1));
        }
        if self.snow_golem {
            data.insert("rustolia:snow_golem", Tag::Byte(1));
        }
        if self.witch {
            // The same projectile entity and stack can be thrown by a
            // player. Keep the type of UUID resolver across checkpoints.
            data.insert("rustolia:witch", Tag::Byte(1));
        }
        if self.kind == Kind::Pearl {
            data.insert("level", Tag::String(self.dimension.id().into()));
            if self.explicit_owner.is_some() {
                data.insert("rustolia:entity_owner", Tag::Byte(1));
            }
        }
        if self.portal_cooldown > 0 {
            data.insert("PortalCooldown", Tag::Int(i32::from(self.portal_cooldown)));
        }
        if self.left_owner {
            data.insert("LeftOwner", Tag::Byte(1));
        }
        data.insert("HasBeenShot", Tag::Byte((self.ticks > 0).into()));
        if let Kind::Firework {
            lifetime,
            horizontal,
            ..
        } = self.kind
        {
            data.insert("Life", Tag::Int(self.ticks));
            data.insert("LifeTime", Tag::Int(lifetime));
            data.insert("FireworksItem", self.item.compound(None));
            data.insert("ShotAtAngle", Tag::Byte(self.shot_at_angle.into()));
            if let Some(uuid) = self.attached_to {
                data.insert(
                    "AttachedToEntity",
                    Tag::IntArray(
                        uuid.as_chunks::<4>()
                            .0
                            .iter()
                            .copied()
                            .map(i32::from_be_bytes)
                            .collect(),
                    ),
                );
            }
            if let Some(owner) = data.get("Owner") {
                data.insert("SpawningEntity", owner.clone());
            }
            if horizontal {
                data.insert("Rustolia.HorizontalCollision", Tag::Byte(1));
            }
        } else if let Kind::Arrow(arrow) = self.kind {
            arrow.save(&mut data, self)?;
            if let Some(state) = self.last_state.as_deref() {
                data.insert("inBlockState", state.clone().into_tag());
            }
        } else if self.kind.hurting() {
            data.insert(
                "acceleration_power",
                Tag::Double(self.acceleration_power.to_bits()),
            );
            if let Kind::WitherSkull { dangerous } = self.kind {
                data.insert("dangerous", Tag::Byte(dangerous.into()));
            }
            if let Kind::LargeFireball {
                power, reflected, ..
            } = self.kind
            {
                data.insert("ExplosionPower", Tag::Byte(power));
                if reflected {
                    data.insert("Rustolia.Reflected", Tag::Byte(1));
                }
            }
            if let Kind::SmallFireball { incendiary } | Kind::LargeFireball { incendiary, .. } =
                self.kind
            {
                data.insert("Item", self.item.compound(None));
                if !incendiary {
                    data.insert("Rustolia.Incendiary", Tag::Byte(0));
                }
            }
        } else if self.kind != Kind::Spit {
            data.insert("Item", self.item.compound(None));
        }
        data.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.in_water {
            data.insert("Rustolia.InWater", Tag::Byte(1));
        }
        Ok(data)
    }

    /// Canvas serializes the entity under the suspended pearl's outer
    /// UUID and dimension. Accept Bukkit entity metadata in that record,
    /// then enforce the same invariants as a native suspended flight.
    pub(crate) fn canvas_pearl(
        id: i32,
        shooter: [u8; 16],
        uuid: [u8; 16],
        fields: &Compound,
    ) -> io::Result<Self> {
        let mut data = fields.clone();
        if data.get("id").is_none() {
            data.insert("id", Tag::String(Kind::Pearl.id().into()));
        }
        let record = EntityRecord::read(&data)?;
        if record.id != Kind::Pearl.id() || record.uuid != uuid || data.get("Passengers").is_some()
        {
            return Err(invalid("invalid saved Canvas pearl entity"));
        }
        if let Some(value) = data.get("Owner") {
            let Tag::IntArray(parts) = value else {
                return Err(invalid("invalid pearl owner"));
            };
            if parts.len() != 4 || !parts.iter().flat_map(|n| n.to_be_bytes()).eq(shooter) {
                return Err(invalid("inconsistent pearl owner"));
            }
        }
        let item = match data.get("Item") {
            Some(Tag::Compound(stack)) => Item::parse(stack)?,
            None => Item::new(Kind::Pearl.id(), 1)?,
            _ => return Err(invalid("invalid pearl item")),
        };
        let mut pose = record.pose;
        pose.motion = pose.loaded_motion();
        let mut shot = Self::with_uuid(id, uuid, 0, Kind::Pearl, item, pose);
        shot.left_owner = data.get("LeftOwner") == Some(&Tag::Byte(1));
        let launched = shot.left_owner || data.get("HasBeenShot") == Some(&Tag::Byte(1));
        shot.ticks = record.ticks_lived.max(i32::from(launched));
        shot.event_data = crate::auxiliary::EventData::load(id, uuid, &data);
        shot.portal_cooldown = u16::try_from(record.state.portal_cooldown)
            .ok()
            .filter(|n| *n <= 300)
            .ok_or_else(|| invalid("invalid pearl portal cooldown"))?;
        let _ = shot.save(shooter)?;
        Ok(shot)
    }

    pub(crate) fn load(id: i32, fields: &Compound) -> io::Result<(Self, [u8; 16])> {
        let record = EntityRecord::read(fields)?;
        let shooter = match fields.get("Owner") {
            None if fields.get("Rustolia.Ownerless") == Some(&Tag::Byte(1)) => [0; 16],
            Some(Tag::IntArray(parts)) if parts.len() == 4 => {
                std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4])
            }
            _ => return Err(invalid("invalid projectile owner")),
        };
        let mut bow = None;
        let (kind, item) = if record.id == crate::crafting::fireworks::ROCKET {
            let (Some(Tag::Compound(stack)), Some(Tag::Int(lifetime))) =
                (fields.get("FireworksItem"), fields.get("LifeTime"))
            else {
                return Err(invalid("missing firework data"));
            };
            let item = Item::parse(stack)?;
            let horizontal = fields.get("Rustolia.HorizontalCollision") == Some(&Tag::Byte(1));
            let kind = Kind::rocket(&item, *lifetime, horizontal)
                .ok_or_else(|| invalid("invalid free firework"))?;
            (kind, item)
        } else if record.id == "minecraft:arrow"
            || record.id == "minecraft:spectral_arrow"
            || record.id == "minecraft:trident"
        {
            let arrow = Arrow::load(fields, record.id == "minecraft:trident")?;
            let item = if arrow.trident
                || (arrow.spectral && arrow.source_pickup() == 0)
                || shooter == [0; 16]
            {
                let Some(Tag::Compound(stack)) = fields.get("item") else {
                    return Err(invalid("missing arrow or trident stack"));
                };
                Item::parse(stack)?
            } else if arrow.source_pickup() == 0 {
                Item::new("minecraft:arrow", 1)?
            } else {
                let Some(Tag::Compound(ammo)) = fields.get("item") else {
                    return Err(invalid("missing arrow item"));
                };
                if fields.get("Rustolia.OminousItemSpawner") != Some(&Tag::Byte(1)) {
                    let Some(Tag::Compound(weapon)) = fields.get("weapon") else {
                        return Err(invalid("missing player arrow weapon"));
                    };
                    bow = Some(Box::new(Item::parse(weapon)?));
                }
                Item::parse(ammo)?
            };
            (Kind::Arrow(arrow), item)
        } else if record.id == "minecraft:wither_skull" {
            let dangerous = match fields.get("dangerous") {
                Some(Tag::Byte(n @ (0 | 1))) => *n != 0,
                _ => return Err(invalid("invalid wither skull dangerous flag")),
            };
            (
                Kind::WitherSkull { dangerous },
                Item::new(FIREBALL_PLACEHOLDER, 1)?,
            )
        } else if record.id == "minecraft:fireball" || record.id == "minecraft:small_fireball" {
            let item = match fields.get("Item") {
                None => Item::new(FIREBALL_PLACEHOLDER, 1)?,
                Some(Tag::Compound(stack)) => {
                    let mut item = Item::parse(stack)?;
                    item.count = 1;
                    item
                }
                _ => return Err(invalid("invalid fireball item")),
            };
            let incendiary = fields.get("Rustolia.Incendiary") != Some(&Tag::Byte(0));
            if record.id == "minecraft:small_fireball" {
                (Kind::SmallFireball { incendiary }, item)
            } else {
                let power = match fields.get("ExplosionPower") {
                    None => 1,
                    Some(Tag::Byte(value)) => *value,
                    _ => return Err(invalid("invalid fireball power")),
                };
                let kind = Kind::LargeFireball {
                    incendiary,
                    reflected: fields.get("Rustolia.Reflected") == Some(&Tag::Byte(1)),
                    power,
                };
                (kind, item)
            }
        } else if record.id == Kind::WindCharge.id() || record.id == Kind::BreezeWindCharge.id() {
            let kind = if record.id == Kind::WindCharge.id() {
                Kind::WindCharge
            } else {
                Kind::BreezeWindCharge
            };
            (kind, Item::new(Kind::WindCharge.id(), 1)?)
        } else if record.id == Kind::DragonFireball.id() {
            (Kind::DragonFireball, Item::new(FIREBALL_PLACEHOLDER, 1)?)
        } else if record.id == Kind::Spit.id() {
            (Kind::Spit, Item::new(FIREBALL_PLACEHOLDER, 1)?)
        } else {
            let Some(Tag::Compound(stack)) = fields.get("Item") else {
                return Err(invalid("missing projectile item"));
            };
            let item = Item::parse(stack)?;
            let kind =
                Kind::for_item(&item.id).ok_or_else(|| invalid("unsupported projectile stack"))?;
            (kind, item)
        };
        let shot = Self {
            id,
            uuid: record.uuid,
            owner: 0,
            witch: fields.get("rustolia:witch") == Some(&Tag::Byte(1)),
            snow_golem: fields.get("rustolia:snow_golem") == Some(&Tag::Byte(1)),
            villager: fields.get("rustolia:villager") == Some(&Tag::Byte(1)),
            shot_at_angle: fields.get("ShotAtAngle") == Some(&Tag::Byte(1)),
            attached_to: fields.get("AttachedToEntity").map(uuid).transpose()?,
            attached_id: 0,
            dimension: match fields.get("level") {
                Some(Tag::String(level)) if *level == "minecraft:the_nether" => {
                    crate::level::BuiltinDimension::Nether
                }
                Some(Tag::String(level)) if *level == "minecraft:the_end" => {
                    crate::level::BuiltinDimension::End
                }
                _ => crate::level::BuiltinDimension::Overworld,
            },
            explicit_owner: (kind == Kind::Pearl
                && shooter != [0; 16]
                && fields.get("rustolia:entity_owner") == Some(&Tag::Byte(1)))
            .then_some(shooter),
            bow,
            piercing: None,
            kind,
            item,
            pose: record.pose,
            ticks: record.ticks_lived,
            hit: None,
            show_effect: true,
            impulse_revision: 0,
            explosion: match (fields.get("Rustolia.Yield"), fields.get("Rustolia.Fire")) {
                (Some(&Tag::Float(bits)), Some(&Tag::Byte(fire @ 0..=1)))
                    if kind.hurting()
                        && f32::from_bits(bits).is_finite()
                        && f32::from_bits(bits) >= 0. =>
                {
                    Some((f32::from_bits(bits), fire != 0))
                }
                (None, None) => None,
                _ => return Err(invalid("invalid projectile explosion properties")),
            },
            acceleration_power: match fields.get("acceleration_power") {
                Some(Tag::Double(bits)) => f64::from_bits(*bits),
                _ => kind.power(),
            },
            last_deflector: None,
            left_owner: fields.get("LeftOwner") == Some(&Tag::Byte(1)),
            last_state: match fields.get("inBlockState") {
                None => None,
                Some(Tag::String(name)) => {
                    Some(Box::new(crate::chunk::BlockState::new(name.clone())))
                }
                Some(Tag::Compound(c)) => Some(Box::new(
                    crate::chunk::BlockState::from_nbt(c.clone())
                        .map_err(|_| invalid("invalid embedded arrow state"))?,
                )),
                _ => return Err(invalid("invalid embedded arrow state")),
            },
            in_water: fields.get("Rustolia.InWater") == Some(&Tag::Byte(1)),
            event_data: crate::auxiliary::EventData::load(id, record.uuid, fields),
            portal_cooldown: u16::try_from(record.state.portal_cooldown)
                .ok()
                .filter(|v| *v <= 300)
                .ok_or_else(|| invalid("invalid portal cooldown"))?,
            unsupported_portal: false,
        };
        // Check all required tags, optional flag encodings, agreement of
        // entity and item kind, and refusal of unsupported fields.
        let mut canonical = shot.save(shooter)?;
        if shot.kind.has_fireball_item() {
            match fields.get("Item") {
                None => {
                    canonical.remove("Item");
                }
                Some(Tag::Compound(original)) => {
                    if let Some(Tag::Compound(saved)) = canonical.get_mut("Item")
                        && let Some(count) = original.get("count")
                    {
                        saved.insert("count", count.clone());
                    }
                }
                _ => {}
            }
        }
        if &canonical != fields {
            return Err(invalid("noncanonical projectile checkpoint"));
        }
        // The native store's separate shooter slot validates player UUIDs
        // against resident identities. Entity references travel on the shot.
        let player = if shot.explicit_owner.is_some() {
            [0; 16]
        } else {
            shooter
        };
        Ok((shot, player))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary::EventData;

    fn bow() -> io::Result<Thrown> {
        Thrown::bow(
            32,
            1,
            EntityPose::default(),
            Item::new("bow", 1)?,
            false,
            false,
            Item::new("arrow", 1)?,
        )
    }

    #[test]
    fn launch_data_survives_wrapper_pressure_reload_and_removal() -> io::Result<()> {
        let shot = bow()?;
        let hash = shot
            .uuid
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0, |v, word| v ^ i32::from_be_bytes(*word));
        let data: Compound = [("plugin:counter", Tag::Int(99))].into_iter().collect();
        EventData::find(shot.id, hash)
            .unwrap()
            .replace(data.clone());
        let others = (0..4100)
            .map(|i| EventData::new(100 + i, [7; 16]))
            .collect::<Vec<_>>();
        assert_eq!(EventData::find(shot.id, hash).unwrap().snapshot(), data);
        let saved = shot.save([1; 16])?;
        drop(shot);
        assert!(EventData::find(32, hash).is_none());
        drop(others);
        let (loaded, owner) = Thrown::load(45, &saved)?;
        assert_eq!(loaded.event_data.snapshot(), data);
        EventData::find(45, hash).unwrap().replace(Compound::new());
        assert!(loaded.save(owner)?.get("BukkitValues").is_none());
        Ok(())
    }

    #[test]
    fn typed_launch_updates_arrow_impact_pickup_and_checkpoint() -> io::Result<()> {
        let mut shot = bow()?;
        let edit = LaunchEdit {
            motion: [0., 2., 0.],
            properties: LaunchProperties::Arrow {
                damage: 7.5,
                critical: true,
                pickup: 0,
                pierce: Some(3),
            },
        };
        assert!(shot.apply_launch(edit));
        let (loaded, _) = Thrown::load(56, &shot.save([1; 16])?)?;
        assert!(loaded.player_arrow());
        let Kind::Arrow(arrow) = loaded.kind else {
            panic!()
        };
        assert_eq!(
            (
                arrow.base_damage(),
                arrow.critical,
                arrow.pickup,
                arrow.pierce
            ),
            (7.5, true, 0, 3)
        );
        assert_eq!(arrow.damage(loaded.pose.motion, 0), 15.);
        assert!(!shot.apply_launch(LaunchEdit {
            motion: [f64::NAN; 3],
            ..edit
        }));
        assert_eq!(shot.pose.motion, edit.motion);
        Ok(())
    }

    #[test]
    fn typed_launch_updates_fireball_motion_fire_and_fractional_yield() -> io::Result<()> {
        let mut shot = Thrown::small_fireball(
            42,
            4,
            crate::mobs::Volley {
                pos: [0., 64., 0.],
                direction: [0., 0., 1.],
                rotation: [0.; 2],
            },
            true,
        )?;
        let edit = LaunchEdit {
            motion: [1., 0., 0.],
            properties: LaunchProperties::Fireball {
                radius: 2.5,
                incendiary: false,
            },
        };
        assert!(shot.apply_launch(edit));
        let (loaded, _) = Thrown::load(49, &shot.save([1; 16])?)?;
        assert_eq!(loaded.pose.motion, edit.motion);
        assert_eq!(loaded.explosion, Some((2.5, false)));
        assert_eq!(loaded.kind, Kind::SmallFireball { incendiary: false });
        Ok(())
    }
}

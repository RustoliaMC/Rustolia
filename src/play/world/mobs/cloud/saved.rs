//! Vanilla AreaEffectCloud fields in the private, atomic mob checkpoint.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Resident {
    pub(in crate::play::world::mobs) fn save(&self) -> io::Result<Compound> {
        if self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || self.shooter == Some([0; 16])
            || self.shooter == Some(self.uuid)
        {
            return Err(invalid("invalid cloud identity"));
        }
        let pose = EntityPose {
            pos: self.pos,
            ..Default::default()
        };
        let mut fields = EntityRecord::create("minecraft:area_effect_cloud", self.uuid, pose)?;
        fields.insert("Spigot.ticksLived", Tag::Int(self.state.age));
        if let Some(owner) = self.shooter {
            fields.insert(
                "Owner",
                Tag::IntArray(
                    owner
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                ),
            );
        }
        if let Some(settings) = &self.settings {
            settings.save(self, &mut fields)?;
            return Ok(fields);
        }
        if self.state.custom.is_some() {
            if self.shooter.is_none() || self.potion.is_some() || self.state.breath.is_some() {
                return Err(invalid("invalid creeper cloud source"));
            }
        } else if let Some(breath) = self.state.breath {
            if self.shooter.is_none() || self.potion.as_deref() != Some(breath.potion()) {
                return Err(invalid("invalid dragon breath owner or effect"));
            }
            let mut effect = Compound::new();
            effect.insert("id", Tag::String("minecraft:instant_damage".into()));
            if breath == Breath::Fireball {
                effect.insert("amplifier", Tag::Byte(1));
                effect.insert("duration", Tag::Int(1));
            }
            effect.insert("show_icon", Tag::Byte(1));
            let mut contents = Compound::new();
            contents.insert("custom_effects", Tag::List(vec![Tag::Compound(effect)]));
            fields.insert("potion_contents", Tag::Compound(contents));
        } else if let Some(name) = &self.potion {
            let contents: Compound = [("potion", Tag::String(name.as_str().into()))]
                .into_iter()
                .collect();
            fields.insert("potion_contents", Tag::Compound(contents));
        }
        self.state.save(&mut fields)?;
        Ok(fields)
    }

    pub(in crate::play::world::mobs) fn load(id: i32, fields: &Compound) -> io::Result<Self> {
        let entity = EntityRecord::read(fields)?;
        let shooter = match fields.get("Owner") {
            Some(Tag::IntArray(parts)) if parts.len() == 4 => {
                Some(std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]))
            }
            None => None,
            _ => return Err(invalid("invalid cloud owner")),
        };
        let cloud = Self::from_java(id, fields, &entity, shooter)?;
        if &cloud.save()? != fields {
            return Err(invalid("noncanonical area effect cloud"));
        }
        Ok(cloud)
    }

    pub(in crate::play::world::mobs) fn from_java(
        id: i32,
        fields: &Compound,
        entity: &EntityRecord,
        shooter: Option<[u8; 16]>,
    ) -> io::Result<Self> {
        if fields.get("Rustolia.Breath").is_some() {
            return Self::configured(id, fields, entity, shooter);
        }
        let Ok(state) = Cloud::load(fields) else {
            return Self::configured(id, fields, entity, shooter);
        };
        if shooter.is_none() && (state.breath.is_some() || state.custom.is_some()) {
            return Self::configured(id, fields, entity, shooter);
        }
        let potion = match (state.breath, fields.get("potion_contents")) {
            (Some(breath), _) => Some(breath.potion().to_owned()),
            (None, Some(_)) if state.custom.is_some() => None,
            (None, Some(_)) if state.lingering.is_some() => state
                .lingering
                .as_ref()
                .and_then(|extra| extra.bottle.base.clone()),
            (None, Some(Tag::Compound(contents))) => match contents.get("potion") {
                Some(Tag::String(name)) => Some(name.to_string_lossy()),
                _ => return Err(invalid("invalid cloud potion")),
            },
            (None, None) => None,
            _ => return Err(invalid("invalid cloud contents")),
        };
        Ok(Self {
            id,
            uuid: entity.uuid,
            pos: entity.pose.pos,
            shooter,
            potion,
            settings: None,
            state,
        })
    }

    pub(in crate::play::world::mobs) fn validate_particle(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if let Some(settings) = &self.settings {
            settings.particle(registry)?;
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn validate_java(&self, sim: &Simulation) -> io::Result<()> {
        self.validate_particle(&sim.registry)?;
        self.effects(sim).map(|_| ())
    }
}

#[test]
fn cloud_checkpoint_restores_owner_contents_and_shape_without_runtime_targets() -> io::Result<()> {
    use crate::registry::CollisionBox;
    let mut uuid = [2; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    let mut original = Resident {
        id: 3,
        uuid,
        pos: [-0.125, 64., 12.125],
        shooter: Some([7; 16]),
        potion: Some("minecraft:swiftness".into()),
        settings: None,
        state: Cloud::default(),
    };
    for _ in 0..10 {
        original.state.tick();
    }
    original.state.applied(8);
    let fields = original.save()?;
    let restored = Resident::load(14, &fields)?;
    assert_eq!(restored.id, 14);
    assert_eq!(restored.save()?, fields);
    assert_eq!(restored.chunk(), ChunkPos::new(-1, 0));
    let body = CollisionBox::standing(original.pos);
    assert!(!original.state.eligible(8, original.pos, body, original.pos));
    assert!(restored.state.eligible(8, restored.pos, body, restored.pos));
    for (field, value) in [
        ("Spigot.ticksLived", Tag::Int(6)),
        ("id", Tag::String("minecraft:egg".into())),
        ("Owner", Tag::IntArray(vec![0; 4])),
        ("Motion", Tag::List(vec![Tag::Double(1f64.to_bits()); 3])),
        ("Recipients", Tag::List(vec![])),
    ] {
        let mut invalid = fields.clone();
        invalid.insert(field, value);
        assert!(Resident::load(15, &invalid).is_err());
    }
    Ok(())
}

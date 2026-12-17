//! LivingEntity.addAdditionalSaveData and readAdditionalSaveData use the same
//! MobEffectInstance codec as players. Loading restores layers directly:
//! applying the effects again would refresh timers and spent absorption.
use super::*;
use crate::effects::ActiveEffects;

pub(super) const ACTIVE: &str = "active_effects";
pub(super) const ABSORPTION: &str = "AbsorptionAmount";

fn project_layer(fields: &Compound, root: bool) -> Compound {
    let mut layer = overlay::project(
        fields,
        &[
            "amplifier",
            "duration",
            "ambient",
            "show_particles",
            "show_icon",
        ],
    );
    if root && let Some(id) = fields.get("id") {
        layer.insert("id", id.clone());
    }
    if let Some(child) = fields.get("hidden_effect") {
        let child = match child {
            Tag::Compound(child) => Tag::Compound(project_layer(child, false)),
            _ => child.clone(),
        };
        layer.insert("hidden_effect", child);
    }
    layer
}

pub(super) fn read(tag: &Compound) -> io::Result<ActiveEffects> {
    let mut effects = match tag.get(ACTIVE) {
        None => ActiveEffects::default(),
        Some(Tag::List(rows)) => {
            let managed = rows
                .iter()
                .map(|row| match row {
                    Tag::Compound(fields) => Tag::Compound(project_layer(fields, true)),
                    _ => row.clone(),
                })
                .collect::<Vec<_>>();
            ActiveEffects::parse(&managed)?
        }
        Some(_) => return Err(invalid("invalid mob effect list")),
    };
    if let Some(tag) = tag.get(ABSORPTION) {
        let Tag::Float(bits) = tag else {
            return Err(invalid("invalid mob absorption"));
        };
        effects.restore_absorption(f32::from_bits(*bits))?;
    }
    Ok(effects)
}

pub(super) fn write(effects: &ActiveEffects, tag: &mut Compound) {
    // Keep the original v1 record unchanged for unaffected mobs.
    if effects.is_empty() {
        return;
    }
    let rows = effects.iter().map(|e| Tag::Compound(e.to_nbt())).collect();
    tag.insert(ACTIVE, Tag::List(rows));
    tag.insert(ABSORPTION, Tag::Float(effects.absorption().to_bits()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary::EntityPose;
    use crate::brewing::Effect;
    use crate::effects::Kind as EffectKind;

    #[test]
    fn mob_checkpoint_resumes_hidden_timers_and_spent_absorption() -> io::Result<()> {
        let mut mob = Mob::new(1, Kind::Cow, EntityPose::default(), false)?;
        let clean = mob.save();
        assert!(clean.get(ACTIVE).is_none() && clean.get(ABSORPTION).is_none());
        assert_eq!(Mob::load(2, &clean)?.save(), clean);
        let effect = |kind: EffectKind, duration, amplifier| Effect {
            effect: kind.name().into(),
            duration,
            amplifier,
            ambient: true,
            visible: false,
            icon: true,
            instant: false,
        };
        mob.effects.drink(&[
            effect(EffectKind::Speed, 17, 0),
            effect(EffectKind::Speed, 3, 1),
            effect(EffectKind::Absorption, 20, 1),
        ])?;
        mob.effects.absorb(3.25);
        mob.effects.tick(1);
        let tag = mob.save();
        let mut resumed = Mob::load(3, &tag)?;
        assert_eq!(resumed.effects, mob.effects);
        assert_eq!(resumed.save(), tag);
        for tick in 2..=3 {
            resumed.effects.tick(tick);
        }
        let next = resumed.effects.get(EffectKind::Speed).unwrap().current();
        assert_eq!((next.duration, next.amplifier), (14, 0));
        assert_eq!(resumed.effects.absorption(), 4.75);
        resumed.effects.clear();
        assert_eq!(resumed.save(), clean);
        Ok(())
    }

    #[test]
    fn mob_checkpoint_retains_extra_effect_fields_and_rejects_invalid_state() -> io::Result<()> {
        let mut tag = Mob::new(1, Kind::Pig, EntityPose::default(), false)?.save();
        for amount in [
            Tag::Int(0),
            Tag::Float(f32::NAN.to_bits()),
            Tag::Float(1f32.to_bits()),
        ] {
            tag.insert(ABSORPTION, amount);
            assert!(Mob::load(2, &tag).is_err());
        }
        tag.remove(ABSORPTION);
        let mut row = Compound::new();
        row.insert("id", Tag::String("minecraft:wither".into()));
        row.insert("duration", Tag::Int(50));
        let effect = Tag::Compound(row.clone());
        tag.insert(ACTIVE, Tag::List(vec![effect.clone()]));
        Mob::load(2, &tag)?;
        tag.insert(ACTIVE, Tag::List(vec![effect.clone(), effect]));
        assert!(Mob::load(2, &tag).is_err());
        row.insert("custom", Tag::Byte(1));
        tag.insert(ACTIVE, Tag::List(vec![Tag::Compound(row.clone())]));
        let saved = Mob::load(2, &tag)?.save();
        let Some(Tag::List(rows)) = saved.get(ACTIVE) else {
            panic!("missing saved effects");
        };
        let [Tag::Compound(effect)] = rows.as_slice() else {
            panic!("expected one saved effect");
        };
        assert_eq!(effect.get("custom"), Some(&Tag::Byte(1)));
        row.insert("duration", Tag::Short(1));
        tag.insert(ACTIVE, Tag::List(vec![Tag::Compound(row)]));
        assert!(Mob::load(2, &tag).is_err());
        Ok(())
    }
}

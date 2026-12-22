//! Health boost and absorption grants on living entities.
use super::{ActiveEffects, Kind};
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use std::io;

impl ActiveEffects {
    pub(crate) const INDEPENDENT_ABSORPTION: &'static str = "rustolia:independent_absorption";

    pub(crate) fn plugin_absorption(&mut self, amount: f32) -> io::Result<()> {
        if !(0.0..=2048.).contains(&amount) {
            return Err(invalid("invalid absorption"));
        }
        self.independent_absorption = amount;
        self.absorption = 0.;
        Ok(())
    }

    // AbsorptionAmount alone cannot distinguish a partially spent potion
    // from a plugin grant of the same size while the potion is active.
    pub(crate) fn save_absorption(&self, tag: &mut crate::nbt::Compound, mob: bool) {
        use crate::nbt::Tag;
        tag.remove(Self::INDEPENDENT_ABSORPTION);
        if self.independent_absorption > 0. && (mob || self.level(Kind::Absorption) > 0) {
            tag.insert(
                Self::INDEPENDENT_ABSORPTION,
                Tag::Float(self.independent_absorption.to_bits()),
            );
            let granted = 4. * self.level(Kind::Absorption) as f32;
            // The vanilla effect codec bounds its portion by the active
            // amplifier. Store excess independent hearts in the extra tag.
            let amount = if granted > 0. {
                self.absorption().min(granted)
            } else {
                self.absorption()
            };
            tag.insert("AbsorptionAmount", Tag::Float(amount.to_bits()));
        }
    }

    pub(crate) fn load_absorption(
        &mut self,
        tag: &crate::nbt::Compound,
        mob: bool,
    ) -> io::Result<()> {
        use crate::nbt::Tag;
        match tag.get(Self::INDEPENDENT_ABSORPTION) {
            Some(Tag::Float(bits)) if (0.0..=2048.).contains(&f32::from_bits(*bits)) => {
                self.independent_absorption = f32::from_bits(*bits);
            }
            None if !mob || self.independent_absorption == 0. => {}
            _ => return Err(invalid("invalid independent absorption")),
        }
        Ok(())
    }

    pub fn max_health(&self, base: f32) -> f32 {
        // SpigotConfig.maxHealth defaults to 1024. The cap applies to the
        // result, leaving the actual modifier intact on the wire.
        (base + 4. * self.level(Kind::HealthBoost) as f32).min(1024.)
    }
}

pub(crate) fn write_max_health(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    base: f32,
    level: i32,
) -> io::Result<()> {
    let key = registry
        .id("minecraft:attribute", "minecraft:max_health")
        .ok_or_else(|| invalid("missing max health attribute"))?;
    put_varint(bytes, key as usize);
    bytes.extend(f64::from(base).to_be_bytes());
    bytes.push(u8::from(level > 0));
    if level > 0 {
        put_string(bytes, "minecraft:effect.health_boost");
        bytes.extend((4. * f64::from(level)).to_be_bytes());
        bytes.push(0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Details;
    use crate::player_data::{PlayerData, Vitals};

    fn boost(duration: i32, amplifier: u8) -> Details {
        Details {
            duration,
            amplifier,
            ambient: false,
            visible: true,
            icon: true,
        }
    }

    #[test]
    fn independent_absorption_outlives_potion_removal_and_spent_hearts_stay_spent() -> io::Result<()>
    {
        let mut active = ActiveEffects::default();
        active.give(Kind::Absorption, boost(2, 0))?;
        active.plugin_absorption(9.)?;
        assert_eq!(active.level(Kind::Absorption), 1);
        assert_eq!(active.absorb(2.), 2.);
        let mut data = PlayerData::new_creative("Alex", [1; 16], Default::default())?;
        data.set_profile_effects(&active)?;
        let mut restored = PlayerData::from_nbt(data.into_nbt(), [1; 16])?.profile_effects()?;
        assert_eq!(restored.absorption(), 7.);
        restored.tick(1);
        assert_eq!(restored.absorption(), 7.);
        restored.clear();
        assert!(restored.is_empty());
        assert_eq!(restored.absorb(8.), 7.);
        assert_eq!(restored.absorption(), 0.);
        Ok(())
    }

    #[test]
    fn health_boost_player_food_and_saved_limits() -> io::Result<()> {
        let mut data = PlayerData::new_creative("Alex", [1; 16], Default::default())?;
        let mut active = ActiveEffects::default();
        active.give(Kind::HealthBoost, boost(-1, 1))?;
        data.set_active_effects(&active)?;
        let mut state = data.vitals()?;
        assert_eq!(state.health, 20.);
        let limit = active.max_health(20.);
        assert_eq!(limit, 28.);
        state.health = 27.75;
        state.timer = 9;
        assert!(!state.tick_food(crate::properties::Difficulty::Normal, true, limit));
        assert_eq!(state.health, limit);
        assert!(
            data.set_vitals(Vitals {
                health: 28.5,
                ..state
            })
            .is_err()
        );
        data.set_vitals(state)?;
        let mut restored = PlayerData::from_nbt(data.into_nbt(), [1; 16])?;
        assert_eq!(restored.vitals()?.health, 28.);
        restored.set_active_effects(&ActiveEffects::default())?;
        assert_eq!(restored.vitals()?.health, 20.);
        assert!(restored.set_vitals(state).is_err());
        active.give(Kind::HealthBoost, boost(-1, 255))?;
        assert_eq!(active.max_health(20.), 1024.);
        Ok(())
    }

    #[test]
    fn health_boost_mob_restores_hidden_layer_and_clamps_on_expiry() -> io::Result<()> {
        use crate::mobs::{Kind as MobKind, Mob};
        let mut cow = Mob::new(1, MobKind::Cow, Default::default(), false)?;
        cow.effects.give(Kind::HealthBoost, boost(3, 0))?;
        cow.effects.give(Kind::HealthBoost, boost(1, 2))?;
        assert_eq!(cow.health, 10.);
        cow.health = cow.max_health();
        let mut cow = Mob::load(2, &cow.save())?;
        assert_eq!(cow.health, 22.);
        cow.tick_effects(&crate::registry::terrain_registry(&[]));
        assert_eq!(cow.health, 14.);
        cow.tick_effects(&crate::registry::terrain_registry(&[]));
        cow.tick_effects(&crate::registry::terrain_registry(&[]));
        assert_eq!(cow.health, 10.);
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn health_boost_attribute_preserves_base_and_additive_modifier() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut active = ActiveEffects::default();
        active.give(Kind::HealthBoost, boost(600, 1))?;
        let mut expected = vec![5, 1];
        put_varint(
            &mut expected,
            registry
                .id("minecraft:attribute", "minecraft:max_health")
                .unwrap() as usize,
        );
        expected.extend(20f64.to_be_bytes());
        let mut added = expected.clone();
        added.push(1);
        put_string(&mut added, "minecraft:effect.health_boost");
        added.extend(8f64.to_be_bytes());
        added.push(0);
        assert_eq!(
            active.attribute_packet(Kind::HealthBoost, 5, &registry, 0.1, false)?,
            Some(added)
        );
        active.clear();
        expected.push(0);
        assert_eq!(
            active.attribute_packet(Kind::HealthBoost, 5, &registry, 0.1, false)?,
            Some(expected)
        );
        Ok(())
    }
}

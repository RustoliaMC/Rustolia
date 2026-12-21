//! MobEffects.HEALTH_BOOST uses ADD_VALUE on Attributes.MAX_HEALTH.
use super::{ActiveEffects, Kind};
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use std::io;

impl ActiveEffects {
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

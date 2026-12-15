//! Mining effects act on destroy speed and swing duration separately from
//! the player-only ATTACK_SPEED attribute.
use super::{ActiveEffects, Kind};
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use std::io;

impl ActiveEffects {
    // MobEffectUtil.getDigSpeedAmplification chooses the stronger layer.
    fn dig_level(&self) -> i32 {
        self.level(Kind::Haste).max(self.level(Kind::ConduitPower))
    }

    /// After Efficiency, before submerged speed and the airborne divisor.
    pub(crate) fn dig_speed(&self, mut speed: f32) -> f32 {
        speed *= 1. + self.dig_level() as f32 * 0.2;
        let fatigue = self.level(Kind::MiningFatigue);
        if fatigue != 0 {
            // Player.getDestroySpeed casts Math.pow's result to float first.
            speed *= 0.3f64.powi(fatigue) as f32;
        }
        speed
    }

    pub(crate) fn swing_duration(&self, duration: i32) -> i32 {
        let level = self.dig_level();
        if level > 0 {
            duration - level
        } else {
            duration.wrapping_add(self.level(Kind::MiningFatigue) * 2)
        }
    }

    pub(crate) fn attack_speed(&self) -> AttackSpeed {
        AttackSpeed {
            haste: self.level(Kind::Haste) as u16,
            fatigue: self.level(Kind::MiningFatigue) as u16,
        }
    }
}

/// Also stored in tracking snapshots. Level 256 is a valid amplifier 255.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AttackSpeed {
    haste: u16,
    fatigue: u16,
}

impl AttackSpeed {
    fn modifiers(self) -> [(&'static str, f64); 2] {
        let scale = f64::from(0.1f32);
        [
            ("minecraft:effect.haste", scale * f64::from(self.haste)),
            (
                "minecraft:effect.mining_fatigue",
                -scale * f64::from(self.fatigue),
            ),
        ]
    }

    /// The held item's ADD_VALUE precedes both ADD_MULTIPLIED_TOTAL entries.
    pub(crate) fn value(self, held: f32) -> f64 {
        let mut speed = 4. + f64::from(held);
        for (_, amount) in self.modifiers() {
            speed *= 1. + amount;
        }
        speed.clamp(0., 1024.)
    }

    pub(crate) fn write(
        self,
        bytes: &mut Vec<u8>,
        registry: &RegistrySnapshot,
        held: Option<f32>,
        legacy: bool,
    ) -> io::Result<()> {
        let id = registry
            .id("minecraft:attribute", "minecraft:attack_speed")
            .ok_or_else(|| invalid("missing attack speed attribute"))?;
        put_varint(bytes, id as usize);
        if legacy {
            // Canvas replaces the entire attribute even with active effects.
            bytes.extend(20f64.to_be_bytes());
            bytes.push(0);
            return Ok(());
        }
        bytes.extend(4f64.to_be_bytes());
        bytes
            .push(u8::from(held.is_some()) + u8::from(self.haste > 0) + u8::from(self.fatigue > 0));
        if let Some(speed) = held {
            put_string(bytes, "minecraft:base_attack_speed");
            bytes.extend(f64::from(speed).to_be_bytes());
            bytes.push(0);
        }
        for (name, amount) in self.modifiers() {
            if amount != 0. {
                put_string(bytes, name);
                bytes.extend(amount.to_be_bytes());
                bytes.push(2);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Details;
    use crate::nbt::Tag;

    fn layer(amplifier: u8, duration: i32) -> Details {
        Details {
            duration,
            amplifier,
            ambient: false,
            visible: true,
            icon: true,
        }
    }

    #[test]
    fn mining_effects_preserve_hidden_layers_and_distinct_speed_rules() -> io::Result<()> {
        let mut effects = ActiveEffects::default();
        effects.give(Kind::Haste, layer(0, -1))?;
        effects.give(Kind::Haste, layer(1, 1))?;
        effects.give(Kind::ConduitPower, layer(2, -1))?;
        effects.give(Kind::MiningFatigue, layer(1, -1))?;
        let saved: Vec<_> = effects.iter().map(|e| Tag::Compound(e.to_nbt())).collect();
        let mut restored = ActiveEffects::parse(&saved)?;
        assert_eq!(restored, effects);
        let held = -2.4f32;
        let base = 4. + f64::from(held);
        let step = f64::from(0.1f32);
        assert_eq!(
            restored.attack_speed().value(held),
            base * (1. + 2. * step) * (1. - 2. * step)
        );
        restored.tick(1);
        assert_eq!(
            restored.attack_speed().value(held),
            base * (1. + step) * (1. - 2. * step)
        );
        // Conduit Power wins for digging and swinging only. Fatigue still
        // multiplies dig speed, but does not lengthen the swing in this case.
        assert_eq!(restored.dig_speed(6.), 6f32 * 1.6 * 0.09);
        assert_eq!(restored.swing_duration(6), 3);
        restored.remove(Kind::ConduitPower);
        assert_eq!(restored.dig_speed(6.), 6f32 * 1.2 * 0.09);
        restored.remove(Kind::Haste);
        assert_eq!(restored.swing_duration(6), 10);
        restored.give(Kind::MiningFatigue, layer(255, -1))?;
        assert_eq!(restored.attack_speed().value(held), 0.);
        assert_eq!(restored.dig_speed(6.), 0.);
        assert_eq!(restored.swing_duration(6), 518);
        Ok(())
    }
}

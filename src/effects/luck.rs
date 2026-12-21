use super::{ActiveEffects, Kind};
use crate::protocol::{invalid, put_string, put_varint};
use crate::registry::RegistrySnapshot;
use std::io;

// Each effect has a different ADD_VALUE modifier. Store both in insertion
// order, including when the sum happens to be zero. Amplifier 255 gives 256.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LuckModifiers([i16; 2]);

impl ActiveEffects {
    pub(crate) fn luck_modifiers(&self) -> LuckModifiers {
        let mut levels = self.iter().filter_map(|effect| {
            let sign = match effect.kind {
                Kind::Luck => 1,
                Kind::Unluck => -1,
                _ => return None,
            };
            Some(sign * (i16::from(effect.current().amplifier) + 1))
        });
        LuckModifiers(std::array::from_fn(|_| levels.next().unwrap_or_default()))
    }

    // LivingEntity.onEffectUpdated removes and reinserts modifiers when
    // replacing a layer, unlike the 600-tick client refresh.
    pub(super) fn refresh_luck(&mut self, changed: Kind) {
        let other = match changed {
            Kind::Luck => Kind::Unluck,
            Kind::Unluck => Kind::Luck,
            _ => return,
        };
        let index = |kind| self.instances.iter().position(|e| e.kind == kind);
        if let (Some(a), Some(b)) = (index(changed), index(other))
            && a < b
        {
            self.instances.swap(a, b);
        }
    }
}

impl LuckModifiers {
    pub(crate) fn native(self) -> crate::attributes::Native {
        let mut native = crate::attributes::Native::new(0.);
        for amount in self.0.into_iter().filter(|&n| n != 0) {
            let id = if amount > 0 {
                "minecraft:effect.luck"
            } else {
                "minecraft:effect.unluck"
            };
            native.add(id, f64::from(amount), 0);
        }
        native
    }

    pub(crate) fn write(self, bytes: &mut Vec<u8>, registry: &RegistrySnapshot) -> io::Result<()> {
        let id = registry
            .id("minecraft:attribute", "minecraft:luck")
            .ok_or_else(|| invalid("missing luck attribute"))?;
        put_varint(bytes, id as usize);
        bytes.extend(0f64.to_be_bytes());
        bytes.push(self.0.iter().filter(|&&amount| amount != 0).count() as u8);
        for amount in self.0.into_iter().filter(|&n| n != 0) {
            put_string(
                bytes,
                if amount > 0 {
                    "minecraft:effect.luck"
                } else {
                    "minecraft:effect.unluck"
                },
            );
            bytes.extend(f64::from(amount).to_be_bytes());
            bytes.push(0);
        }
        Ok(())
    }
}

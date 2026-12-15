use super::{PlayerData, Tag, invalid};
use crate::effects::ActiveEffects;
use std::io;

impl PlayerData {
    /// Unknown effect types and custom data can be retained by callers that
    /// inspect a save. Live players require a fully understood effect list.
    pub fn active_effects(&self) -> io::Result<ActiveEffects> {
        let mut effects = match self.root.get("active_effects") {
            None => Ok(ActiveEffects::default()),
            Some(Tag::List(list)) => ActiveEffects::parse(list),
            _ => Err(invalid("invalid active effect list")),
        }?;
        if let Some(tag) = self.root.get("AbsorptionAmount") {
            let Tag::Float(bits) = tag else {
                return Err(invalid("invalid player absorption"));
            };
            effects.restore_absorption(f32::from_bits(*bits))?;
        }
        Ok(effects)
    }

    pub fn set_active_effects(&mut self, effects: &ActiveEffects) -> io::Result<()> {
        let previous = self.active_effects()?;
        let attributes = self.attributes()?;
        let max = attributes.max_health(20., effects);
        if max < attributes.max_health(20., &previous) && self.vitals()?.health > max {
            self.root.insert("Health", Tag::Float(max.to_bits()));
        }
        self.root.insert(
            "AbsorptionAmount",
            Tag::Float(effects.absorption().to_bits()),
        );
        if effects.is_empty() {
            self.root.remove("active_effects");
        } else {
            let rows = effects
                .iter()
                .map(|effect| Tag::Compound(effect.to_nbt()))
                .collect();
            self.root.insert("active_effects", Tag::List(rows));
        }
        Ok(())
    }

    /// Entity.hasGlowingTag is independent of active_effects and survives
    /// effect removal, including the player's respawn reset.
    pub(crate) fn glowing_tag(&self) -> io::Result<bool> {
        match self.root.get("Glowing") {
            None | Some(Tag::Byte(0)) => Ok(false),
            Some(Tag::Byte(1)) => Ok(true),
            _ => Err(invalid("invalid player Glowing flag")),
        }
    }

    pub(crate) fn set_glowing_tag(&mut self, on: bool) {
        if on {
            self.root.insert("Glowing", Tag::Byte(1));
        } else {
            self.root.remove("Glowing");
        }
    }
}

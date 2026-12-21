//! Apply Breach to physical armor before Resistance, Protection and absorption.
use super::*;
use crate::armor::{Armor, ArmorHit, resist};
use crate::mobs::Mob;

impl Player {
    pub(super) fn hurt_armor_with_breach(
        &mut self,
        session: &mut Session<'_>,
        armor: &Armor,
        cause: &str,
        amount: f32,
        breach: u8,
    ) -> io::Result<ArmorHit> {
        let source = armor.damage_type(session.registry, cause)?;
        if source.bypass || amount == 0. {
            return self.hurt_armor(session, armor, cause, amount);
        }

        let mut stats = armor.stats(&self.inventory, session.registry)?;
        self.attributes.apply_armor(&mut stats, 0.);
        let physical = Mob::damage_after_breach(amount, stats.absorb(amount), breach);
        let resisted = resist(
            crate::armor::tags::DamageTags::new(session.registry, cause),
            physical,
            self.life.effects.level(Kind::Resistance),
        );
        let mitigated = source.after_magic(&self.inventory, resisted);

        // Use the ordinary raw-damage wear and break callbacks. Restore the
        // pre-hit absorption so it is spent once, against the adjusted damage.
        let effects = self.life.effects.clone();
        let hit = self.hurt_armor(session, armor, cause, amount);
        self.life.effects = effects;
        let mut hit = hit?;
        hit.damage = mitigated - self.life.effects.absorb(mitigated);
        Ok(hit)
    }
}

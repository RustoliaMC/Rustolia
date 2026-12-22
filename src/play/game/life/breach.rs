//! Capture physical armor and Breach before any durability or absorption changes.
use super::*;
use crate::armor::Mitigation;

impl Player {
    pub(super) fn mitigation(
        &self,
        session: &Session<'_>,
        cause: &str,
        breach: u8,
        block_fraction: f32,
        kill: bool,
    ) -> io::Result<Mitigation> {
        if kill {
            return Ok(Mitigation::default());
        }
        let mut stats = self.equipment_attribute_stats(session)?;
        self.attributes.apply_armor(&mut stats, 0.);
        Ok(Mitigation {
            breach,
            block_fraction,
            ..Mitigation::new(
                crate::armor::tags::DamageTags::new(session.registry, cause),
                stats,
                &self.inventory,
                &self.life.effects,
            )
        })
    }
}

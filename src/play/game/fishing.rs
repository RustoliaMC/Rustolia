//! FishingRodItem.use is instantaneous. A cast outlives the hand action.
use super::*;
use crate::effects::Kind;

impl Player {
    pub(super) fn use_fishing_rod(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<bool> {
        let Some(rod) = self.inventory[slot]
            .as_ref()
            .filter(|item| item.id == "minecraft:fishing_rod")
        else {
            return Ok(false);
        };
        if (!session.world.copied() || session.world.in_place_java())
            && self.life.active.is_none()
            && !self.has_transient_items()
            && crate::drops::stack_limit(rod, session.registry).is_ok()
        {
            let stats = [
                i32::from(rod.enchantment("lure")) * 100,
                i32::from(rod.enchantment("luck_of_the_sea")),
            ];
            let luck = self.command_value(
                crate::attributes::Key::Luck,
                f64::from(
                    self.life.effects.level(Kind::Luck) - self.life.effects.level(Kind::Unluck),
                )
                .clamp(-1024., 1024.),
            ) as f32;
            if let Some((cast, wear)) = session.world.fish(
                &session.view,
                session.slot,
                self.pose,
                self.geometry().eye(),
                (rod, u32::from(slot == 40)),
                stats,
                luck,
            )? {
                let original = rod.clone();
                if cast {
                    self.stats
                        .increment(session, statistics::USED, "minecraft:fishing_rod", 1);
                }
                let changed = wear > 0 && self.wear_and_break(session, slot, wear, 64)?;
                self.complete_item_action(session, slot, &original, None)?;
                if changed {
                    self.send_slot(session.conn, session.registry, slot)?;
                }
                self.swing_interaction(session, slot == 40, true)?;
                session.refresh(self)?;
                return Ok(true);
            }
        }
        self.force_held_slot(session, slot)?;
        Ok(true)
    }
}

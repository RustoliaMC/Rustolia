use super::*;

impl Player {
    /// The owner has accepted the interaction. Only now consume the item
    /// or make an Unbreaking draw for the player's tool.
    pub(super) fn finish_husbandry(
        &mut self,
        session: &mut Session<'_>,
        offhand: bool,
        action: Action,
        result: Option<Item>,
        predicted: bool,
    ) -> io::Result<()> {
        let slot = if offhand { 40 } else { self.selected };
        if matches!(action, Action::Feed) && result.is_some() {
            // Axolotls and nautiluses return a water bucket, including a
            // single creative copy. Never release the food as a world fish.
            self.exchange_container(session, slot, result)?;
            session.flush_effects(false)?;
            return self.swing_interaction(session, offhand, predicted);
        }
        let consume = self.vulnerable();
        // Keep the inventory consistent with the owner's published change
        // even if the socket fails while sending the sound or swing.
        if consume
            && matches!(
                action,
                Action::Saddle
                    | Action::Ignite(true)
                    | Action::Dye(_)
                    | Action::Feed
                    | Action::RepairGolem
                    | Action::Barter
                    | Action::ToggleAgeLock
                    | Action::SpawnEgg(_)
            )
        {
            let stack = self.inventory[slot]
                .as_mut()
                .ok_or_else(|| invalid("missing husbandry item"))?;
            stack.count -= 1;
            if stack.count == 0 {
                // Mob.usePlayerItem applies USE_REMAINDER to rabbit stew.
                self.inventory[slot] = if stack.id == "minecraft:rabbit_stew" {
                    Some(Item::new("minecraft:bowl", 1)?)
                } else {
                    None
                };
            }
            session.publish(self);
        }
        session.flush_effects(false)?;
        self.swing_interaction(session, offhand, predicted)?;
        match action {
            // AbstractCow uses ItemUtils.createFilledResult, including the
            // single creative copy and survival overflow drop.
            Action::Milk => return self.exchange_container(session, slot, result).map(|_| ()),
            // Player.interactOn passes a copy to DyeItem in creative mode.
            // ItemStack.hurtAndBreak likewise skips creative tool damage.
            _ if !consume => return Ok(()),
            Action::Saddle
            | Action::Ignite(true)
            | Action::Dye(_)
            | Action::Feed
            | Action::RepairGolem
            | Action::Barter
            | Action::ToggleAgeLock
            | Action::SpawnEgg(_) => {
                return self.send_slot(session.conn, session.registry, slot);
            }
            Action::Shear(_) | Action::Brush => {
                let stack = self.inventory[slot]
                    .as_ref()
                    .ok_or_else(|| invalid("missing animal tool"))?;
                let max_damage = crate::menu::metadata(session.registry, stack)?.max_damage;
                let wear = if matches!(action, Action::Brush) {
                    16
                } else {
                    1
                };
                self.wear_equipment(session, slot, wear, max_damage)?;
                return session.refresh(self);
            }
            Action::Ignite(false) => {
                let stack = self.inventory[slot]
                    .as_mut()
                    .ok_or_else(|| invalid("missing interaction tool"))?;
                let max_damage = crate::menu::metadata(session.registry, stack)?.max_damage;
                if !self.wear_and_break(session, slot, 1, max_damage)? {
                    return Ok(());
                }
            }
        }
        self.send_slot(session.conn, session.registry, slot)?;
        session.refresh(self)
    }
}

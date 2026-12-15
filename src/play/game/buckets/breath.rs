//! BottleItem searches the inflated player box before its SOURCE_ONLY
//! water ray. The interaction listener uses a separate OUTLINE ray.
use super::*;
use crate::play::BlockClick;

impl Player {
    pub(super) fn bottle_breath(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        slot: usize,
    ) -> io::Result<bool> {
        let creative = self.abilities.mode == GameMode::Creative;
        let registry = session.registry;
        let mut proposal = self.inventory.clone();
        let overflow = exchange(
            &mut proposal,
            slot,
            self.selected,
            Some(Item::new("minecraft:dragon_breath", 1)?),
            creative,
            registry,
        )?;
        let sound = registry
            .id(
                "minecraft:sound_event",
                "minecraft:item.bottle.fill_dragonbreath",
            )
            .ok_or_else(|| invalid("missing dragon breath fill sound"))?;
        let click = session.world.block_interact_events.as_ref().and_then(|_| {
            let [x, y, z] = self.pose.pos;
            let hit = session.targeting.and_then(|table| {
                table.cast(
                    [x, y + self.geometry().eye(), z],
                    self.pose.rotation,
                    self.block_range(),
                    false,
                    |p| registry.block_id(&session.view.block(p)?),
                )
            });
            // The ordinary use-item handler already dispatched or reused
            // the targeted click, and handled air if controls are installed.
            if session.targeting.is_some() && (hit.is_some() || session.controls.is_some()) {
                return None;
            }
            let pos = hit.map_or_else(|| self.pose.pos.map(|v| v.floor() as i32), |h| h.pos);
            let click = BlockClick {
                pos,
                face: hit.map_or(BlockClick::AIR_FACE, |h| h.face as usize),
                hand: u32::from(hand == Hand::Off),
                hit: hit.map_or([0.; 3], |h| {
                    std::array::from_fn(|i| h.location[i] - f64::from(pos[i]))
                }),
                item: self.inventory[slot].clone(),
                spectator: false,
                on_cooldown: false,
                usable: false,
                item_only: false,
            };
            Some((click, hit.map(|h| h.state)))
        });
        let area = self.geometry().body(self.pose.pos);
        let Some(allow) = session
            .world
            .bottle_breath(&session.view, session.slot, area, click)?
        else {
            return Ok(false);
        };
        if !allow {
            if creative
                || self.inventory[slot]
                    .as_ref()
                    .is_some_and(|stack| stack.count > 1)
                || self.menus.active.id() != 0
            {
                self.sync_contents(session)?;
            } else {
                self.force_held_slot(session, slot)?;
                for index in (5..=8).rev() {
                    self.sync_inventory_slot(session, index, None)?;
                }
            }
            return Ok(true);
        }
        const NEUTRAL: u8 = 6;
        session
            .world
            .effects
            .sound_at(self.pose.pos, sound, NEUTRAL, 1., 1., None);
        let before = std::mem::replace(&mut self.inventory, proposal);
        if let Some(extra) = overflow {
            self.drop_container_result(session, extra)?;
        }
        if let Some(original) = &before[slot] {
            self.stats
                .increment(session, statistics::USED, &original.id, 1);
            self.complete_item_action(session, slot, original, None)?;
        }
        session.flush()?;
        // One bottle replaces the hand. Stacked bottles force it before
        // broadcasting the remaining InventoryMenu changes in menu order.
        if before[slot] != self.inventory[slot] {
            self.sync_inventory_hand(session, slot, false)?;
        }
        for index in (9..36).chain(0..9).chain([40]) {
            if index != slot && self.inventory[index] != before[index] {
                let menu = match index {
                    0..=8 => index + 36,
                    40 => 45,
                    _ => index,
                };
                self.sync_inventory_slot(session, menu, None)?;
            }
        }
        session.refresh(self)?;
        self.swing_interaction(session, hand == Hand::Off, true)?;
        Ok(true)
    }
}

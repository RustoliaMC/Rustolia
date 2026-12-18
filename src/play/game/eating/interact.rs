//! ServerGamePacketListenerImpl.handleUseItem consumes a matching
//! ServerPlayerGameMode.useItemOn decision at most once.
use super::*;
use crate::play::BlockClick;

pub(in crate::play::game) struct ClickedItem {
    pub pos: [i32; 3],
    pub hand: u32,
    pub item: Item,
    pub denied: bool,
}

impl Player {
    pub(in crate::play::game) fn has_item_action(session: &Session<'_>, item: &Item) -> bool {
        session.world.block_interact_events.is_some()
            && (session
                .consumables
                .is_some_and(|table| table.get(item).is_some())
                || item
                    .components()
                    .iter()
                    .any(|(key, _)| crate::consumption::custom::use_only(&key.to_string_lossy()))
                || world::farming::lily::item(&item.id)
                || item.is_bundle()
                || matches!(
                    item.id.as_str(),
                    instruments::SPYGLASS
                        | Item::HORN
                        | Item::KNOWLEDGE_BOOK
                        | "minecraft:potion"
                        | "minecraft:splash_potion"
                        | "minecraft:lingering_potion"
                        | "minecraft:glass_bottle"
                        | "minecraft:bucket"
                        | "minecraft:fishing_rod"
                        | "minecraft:bow"
                        | "minecraft:trident"
                        | "minecraft:shield"
                        | "minecraft:ender_pearl"
                        | "minecraft:ender_eye"
                        | "minecraft:snowball"
                        | "minecraft:egg"
                        | "minecraft:experience_bottle"
                        | "minecraft:wind_charge"
                        | "minecraft:firework_rocket"
                        | "minecraft:map"
                        | "minecraft:written_book"
                        | "minecraft:writable_book"
                )
                || item.id.ends_with("_bucket"))
    }

    pub(super) fn allow_item_request(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        slot: usize,
    ) -> io::Result<bool> {
        let offhand = hand == Hand::Off;
        let Some(item) = self.inventory[slot].as_ref() else {
            if session.controls.is_some() {
                return Ok(!self
                    .life_event(session, PlayerControl::EmptyRightClickAir { offhand })?
                    .cancelled);
            }
            return Ok(true);
        };
        let Some(table) = session.targeting else {
            return Ok(true);
        };
        if session.controls.is_none() && session.world.block_interact_events.is_none() {
            return Ok(true);
        }
        let [x, y, z] = self.pose.pos;
        let creative = self.abilities.mode == GameMode::Creative;
        // Ignore fluids even if the item itself will search for a water source.
        let hit = table.cast(
            [x, y + self.geometry().eye(), z],
            self.pose.rotation,
            self.block_range(),
            false,
            |p| session.registry.block_id(&session.view.block(p)?),
        );
        let denied = if let Some(hit) = hit {
            let previous = self.life.clicked_item.take();
            if let Some(click) = previous.filter(|click| {
                click.pos == hit.pos
                    && click.hand == u32::from(offhand)
                    && click.item.id == item.id
                    && click.item.components() == item.components()
            }) {
                click.denied
            } else if Self::has_item_action(session, item) {
                let click = BlockClick {
                    pos: hit.pos,
                    face: hit.face as usize,
                    hand: u32::from(offhand),
                    hit: std::array::from_fn(|i| hit.location[i] - f64::from(hit.pos[i])),
                    item: Some(item.clone()),
                    spectator: self.abilities.mode == GameMode::Spectator,
                    on_cooldown: false,
                    usable: true,
                    item_only: true,
                };
                session
                    .world
                    .interact_block(&session.view, session.slot, click)?
                    .deny_item
            } else {
                false
            }
        } else if session.controls.is_some() {
            let event = PlayerControl::RightClickAir {
                offhand,
                item: item.clone(),
            };
            self.life_event(session, event)?.cancelled
        } else {
            false
        };
        if !denied {
            return Ok(true);
        }
        let predicted = (item.count > 1 || creative)
            && (matches!(
                item.id.as_str(),
                "minecraft:glass_bottle" | "minecraft:bucket"
            ) || item.id.ends_with("_bucket"));
        session
            .conn
            .send(101, &flags_packet(session.slot.id, self.life.flags))?;
        if predicted || self.menus.active.id() != 0 {
            self.sync_contents(session)?;
        } else {
            self.force_held_slot(session, slot)?;
            for index in (5..=8).rev() {
                self.sync_inventory_slot(session, index, None)?;
            }
        }
        Ok(false)
    }
}

//! ServerItemCooldowns resolves the group from the stack before consumption.
//! Replacements, an empty hand and creative mode do not suppress the event.
use super::*;
use crate::consumption::{chorus::COOLDOWN, custom};

fn send(session: &mut Session<'_>, group: &str, ticks: i32) -> io::Result<()> {
    let mut packet = Vec::new();
    put_string(&mut packet, group);
    put_varint(&mut packet, ticks as usize);
    session.conn.send(COOLDOWN, &packet)
}

impl Player {
    /// Commit only after placement and all cancellable hooks have completed.
    /// The event sees the original stack, but exactly one entity is placed.
    pub(in crate::play::game) fn finish_placement(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        on_block: bool,
    ) -> io::Result<()> {
        let held = self.inventory[slot]
            .as_mut()
            .ok_or_else(|| invalid("missing placement item"))?;
        let original = held.clone();
        let consume = self.abilities.mode != GameMode::Creative;
        if consume {
            held.count -= 1;
            if held.count == 0 {
                self.inventory[slot] = None;
            }
        }
        if on_block {
            self.complete_block_action(session, slot, &original)?;
        } else {
            self.stats
                .increment(session, statistics::USED, &original.id, 1);
            self.complete_item_action(session, slot, &original, None)?;
        }
        if consume {
            self.sync_inventory_hand(session, slot, false)?;
        }
        Ok(())
    }

    fn remaining_cooldown(&self, group: &str) -> i32 {
        match group {
            "minecraft:ender_pearl" => self.life.pearl_ticks.unwrap_or(0),
            "minecraft:wind_charge" => self.life.wind_charge_ticks.unwrap_or(0),
            "minecraft:shield" => self.life.shield_ticks,
            _ => self.life.item_cooldowns.get(group).copied().unwrap_or(0),
        }
    }

    pub(in crate::play::game) fn on_item_cooldown(&self, item: &Item) -> bool {
        let custom = custom::cooldown(item);
        let group = custom
            .as_ref()
            .and_then(|c| c.group.as_deref())
            .unwrap_or(&item.id);
        self.remaining_cooldown(group) > 0
    }

    pub(in crate::play::game) fn correct_item_cooldown(
        &self,
        session: &mut Session<'_>,
        item: &Item,
    ) -> io::Result<()> {
        let cooldown = custom::cooldown(item);
        let group = cooldown
            .as_ref()
            .and_then(|c| c.group.as_deref())
            .unwrap_or(&item.id);
        send(session, group, self.remaining_cooldown(group))
    }

    /// Successful instant uses and releases run the side effects from the
    /// original stack. The caller synchronizes the hand after this method.
    pub(in crate::play::game) fn complete_item_action(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        original: &Item,
        default: Option<i32>,
    ) -> io::Result<()> {
        // releaseUsing always applies the components after a successful
        // release. ItemStack.use does so only for an instant action.
        if !matches!(original.id.as_str(), "minecraft:bow" | "minecraft:trident")
            && let Some(tag) = original.components().get(custom::USE)
            && let Some(custom::Component::Use { seconds, .. }) =
                custom::Component::parse(custom::USE, tag, None)
            && (seconds * 20.) as i32 > 0
        {
            return Ok(());
        }
        self.apply_item_side_effects(session, slot, original, default)
    }

    // ItemStack.useOn applies the original components on successful item
    // placement, even if using the same item in air would take multiple ticks.
    pub(in crate::play::game) fn complete_block_action(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        original: &Item,
    ) -> io::Result<()> {
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        self.apply_item_side_effects(session, slot, original, None)
    }

    fn apply_item_side_effects(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        original: &Item,
        default: Option<i32>,
    ) -> io::Result<()> {
        if self.abilities.mode != GameMode::Creative
            && self.inventory[slot]
                .as_ref()
                .is_none_or(|item| item.count < original.count)
            && let Some(mut extra) = custom::remainder(original, session.registry)
        {
            if self.inventory[slot].is_none() {
                self.inventory[slot] = Some(extra);
            } else {
                let before = self.inventory.clone();
                let left = crate::drops::give(
                    &extra,
                    &mut self.inventory,
                    self.selected,
                    session.registry,
                )?;
                if left > 0 {
                    extra.count = left;
                    self.drop_container_result(session, extra)?;
                }
                for (index, old) in before.iter().enumerate() {
                    if index != slot && self.inventory[index] != *old {
                        self.send_slot(session.conn, session.registry, index)?;
                    }
                }
            }
        }
        self.after_item_use(session, original, default)
    }

    pub(in crate::play::game) fn after_item_use(
        &mut self,
        session: &mut Session<'_>,
        item: &Item,
        default: Option<i32>,
    ) -> io::Result<()> {
        if item
            .components()
            .get(custom::removal::NO_COOLDOWN)
            .is_some()
        {
            return Ok(());
        }
        let (ticks, group) = match custom::cooldown(item) {
            Some(c) => ((c.seconds * 20.) as i32, c.group),
            None => match default {
                None => return Ok(()),
                Some(ticks) => (ticks, None),
            },
        };
        self.begin_cooldown(session, item, group, ticks)
    }

    pub(super) fn begin_cooldown(
        &mut self,
        session: &mut Session<'_>,
        item: &Item,
        group: Option<String>,
        mut ticks: i32,
    ) -> io::Result<()> {
        let key = group.as_deref().unwrap_or(&item.id);
        if session.controls.is_some() {
            let reply = self.life_event(
                session,
                PlayerControl::ItemCooldown {
                    item: item.id.clone(),
                    group: group.clone(),
                    ticks,
                },
            )?;
            match (reply.cancelled, reply.life) {
                (false, Some(LifeChange::ItemCooldown(value @ 0..))) => ticks = value,
                (false, None) => (),
                _ => return send(session, key, self.remaining_cooldown(key)),
            }
        }
        self.commit_cooldown(session, key, ticks)
    }

    // Some callbacks (shield disable) dispatch the item cooldown event
    // together with the initiating action. Do not call that listener twice.
    pub(in crate::play::game) fn commit_cooldown(
        &mut self,
        session: &mut Session<'_>,
        key: &str,
        ticks: i32,
    ) -> io::Result<()> {
        match key {
            "minecraft:ender_pearl" => self.life.pearl_ticks = Some(ticks),
            "minecraft:wind_charge" => self.life.wind_charge_ticks = Some(ticks),
            "minecraft:shield" => self.life.shield_ticks = ticks,
            _ => {
                self.life.item_cooldowns.insert(key.to_owned(), ticks);
            }
        }
        send(session, key, ticks)
    }

    pub(in crate::play::game) fn tick_item_cooldowns(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let mut result = Ok(());
        self.life.item_cooldowns.retain(|key, ticks| {
            if *ticks > 1 {
                *ticks -= 1;
                true
            } else {
                if result.is_ok() {
                    result = send(session, key, 0);
                }
                false
            }
        });
        result
    }
}

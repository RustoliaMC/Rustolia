//! BundleItem.onUseTick runs before LivingEntity decrements remaining
//! ticks. It releases one entire entry on ticks 1, 13, 15, ... 199.
use super::*;
use crate::protocol::sound;
use crate::random::RandomSource;

pub(super) fn tick(id: &str, elapsed: &mut u16, current: Option<&Item>) -> UseTick {
    if current.is_none_or(|item| item.id != id) {
        return UseTick::Cancelled;
    }
    let emit = *elapsed == 0 || (*elapsed > 10 && elapsed.is_multiple_of(2));
    *elapsed += 1;
    if *elapsed >= 200 {
        UseTick::Complete
    } else {
        UseTick::Using { emit }
    }
}

impl Player {
    fn bundle_drop_sound(
        &mut self,
        session: &Session<'_>,
        key: &str,
        except: Option<i32>,
        pos: [f64; 3],
    ) {
        if let Some(id) = session.registry.id("minecraft:sound_event", key) {
            let pitch = 0.8 + self.random.next_float() * 0.4;
            session
                .world
                .effects
                .sound_at(pos, id, sound::PLAYERS, 0.8, pitch, except);
        }
    }

    pub(super) fn drop_bundle_stack(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<()> {
        let mut bundle = self.inventory[slot]
            .as_ref()
            .expect("active bundle")
            .clone();
        let Some(stack) = bundle.remove_from_bundle()? else {
            return Ok(());
        };
        let used = bundle.id.clone();
        let mut next = self.inventory.clone();
        next[slot] = Some(bundle);
        self.bundle_drop_sound(
            session,
            "minecraft:item.bundle.remove_one",
            Some(session.slot.id),
            self.pose.pos,
        );
        // LivingEntity.drop always swings the main hand, even when the
        // bundle is in the offhand. The user already predicted this.
        self.swing_interaction(session, false, true)?;
        if session.player_details {
            session.slot.refresh_details(roster::DetailSource {
                inventory: &next,
                ..self.details()
            });
        }
        let result = session.world.drop_player_item(
            &session.view,
            session.slot,
            self.thrower(session),
            stack.clone(),
            session.controls,
            true,
        );
        let reply = match result {
            Ok(reply) => reply,
            Err(err) => {
                session.publish(self);
                return Err(err);
            }
        };
        if reply.cancelled {
            // LivingEntity.drop tries the main hand first and then
            // CraftInventory.addItem. Roll back if it cannot fit.
            let refund = reply.ground_item.unwrap_or(stack);
            if next[self.selected].is_none() {
                next[self.selected] = Some(refund);
            } else if let Some(held) = &mut next[self.selected]
                && refund.count == 1
                && held.id == refund.id
                && held.components() == refund.components()
                && held.count < crate::drops::stack_limit(&refund, session.registry)?
            {
                held.count += 1;
            } else if crate::drops::give_to_storage(&refund, &mut next, session.registry)? != 0 {
                next.clone_from(&self.inventory);
            }
        }
        let before = std::mem::replace(&mut self.inventory, next);
        session.publish(self);
        self.bundle_drop_sound(
            session,
            "minecraft:item.bundle.drop_contents",
            None,
            self.pose.pos.map(|n| n.floor() + 0.5),
        );
        // BundleItem.dropContent awards one use per removed entry, even
        // when PlayerDropItemEvent returned that entry to the inventory.
        self.stats.increment(session, statistics::USED, &used, 1);
        session.flush_effects(true)?;
        for message in reply.messages {
            session.message(&message)?;
        }
        for (index, old) in before.iter().enumerate() {
            if index == slot {
                self.sync_inventory_hand(session, slot, false)?;
            } else if *old != self.inventory[index] {
                self.send_slot(session.conn, session.registry, index)?;
            }
        }
        Ok(())
    }
}

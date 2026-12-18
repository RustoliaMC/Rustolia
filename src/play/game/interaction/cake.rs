//! Right clicks on a cake first try to add or extinguish the candle.
//! Only the main-hand fallback reaches CakeBlock.useWithoutItem.
use super::*;
use crate::play::world::farming::cake::{self as cakes, Action, CAKE};

impl Player {
    pub(super) fn use_cake(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
        hit_y: f64,
    ) -> io::Result<bool> {
        let slot = if hand == 0 { self.selected } else { 40 };
        let name = state.name().to_string_lossy();
        let held = self.inventory[slot].as_ref();
        let base = name == CAKE;
        let bare = cakes::candle(&name);
        let lit = state.property("lit").is_some_and(|v| *v == "true");
        if !base
            && !bare
            && held.is_some_and(|s| {
                matches!(
                    s.id.as_str(),
                    "minecraft:flint_and_steel" | "minecraft:fire_charge"
                )
            })
        {
            return Ok(false);
        }
        let action = if base
            && state.property("bites").is_some_and(|n| *n == "0")
            && let Some(stack) = held.filter(|s| cakes::candle(&s.id))
        {
            if crate::menu::metadata(session.registry, stack).is_err() {
                self.force_held_slot(session, slot)?;
                return Ok(true);
            }
            Some(Action::Add(stack.id.clone()))
        } else if lit
            && held.is_none()
            && (if bare {
                self.abilities.mode.may_build()
            } else {
                hit_y > 0.5
            })
        {
            Some(Action::Extinguish)
        } else {
            None
        };
        let hungry = hand == 0
            && !bare
            && (self.life.state.food < 20 || self.abilities.mode == GameMode::Creative);
        if !hungry && action.is_none() {
            return Ok(false);
        }
        if self.dead()
            || self.has_transient_items()
            || self.menus.active.id() != 0
            || (session.world.copied() && !session.world.in_place_java())
        {
            self.force_held_slot(session, slot)?;
            self.life.sent = None;
            self.sync_health(session)?;
            return Ok(true);
        }
        if session.player_details {
            session.slot.refresh_details(self.details());
        }
        let origin = pos.map(|x| f64::from(x) + 0.5);
        if let Some(action) = action {
            let adding = matches!(action, Action::Add(_));
            let Some(result) =
                session
                    .world
                    .use_cake(&session.view, session.slot, pos, state.clone(), action)?
            else {
                self.force_held_slot(session, slot)?;
                return Ok(true);
            };
            if !result.veto {
                let sound = if adding {
                    let stack = self.inventory[slot].as_mut().unwrap();
                    self.stats
                        .increment(session, statistics::USED, &stack.id, 1);
                    if self.abilities.mode != GameMode::Creative {
                        stack.count -= 1;
                        if stack.count == 0 {
                            self.inventory[slot] = None;
                        }
                    }
                    "minecraft:block.cake.add_candle"
                } else {
                    "minecraft:block.candle.extinguish"
                };
                if let Some(id) = session.registry.id("minecraft:sound_event", sound) {
                    session.world.effects.block_sound(pos, id, 1., 1., None);
                }
                session.world.player_game_event(
                    session.slot.id,
                    origin,
                    "minecraft:block_change",
                )?;
                session.flush()?;
                if adding {
                    self.sync_inventory_hand(session, slot, false)?;
                }
                return Ok(true);
            }
            // Paper returns TRY_WITH_EMPTY_HAND when adding the candle was vetoed.
            self.force_held_slot(session, slot)?;
        }
        if !hungry {
            return Ok(false);
        }
        let before = self.life.state.food;
        let result = session.world.use_cake(
            &session.view,
            session.slot,
            pos,
            state.clone(),
            Action::Eat(before, session.controls.cloned()),
        )?;
        let approved = result.as_ref().is_some_and(|r| !r.veto);
        if let Some(reply) = result
            && !reply.veto
        {
            self.stats.custom(session, "minecraft:eat_cake_slice", 1);
            if let Some(food) = reply.level {
                let change = food.saturating_sub(before);
                self.life.state.eat(change, change as f32 * 2. * 0.1);
            }
            for message in reply.messages {
                session.message(&message)?;
            }
            if state.property("bites").is_some_and(|n| *n == "6") {
                session.world.player_game_event(
                    session.slot.id,
                    origin,
                    "minecraft:block_destroy",
                )?;
            }
        }
        self.life.sent = None;
        self.sync_health(session)?;
        session.flush()?;
        Ok(approved)
    }
}

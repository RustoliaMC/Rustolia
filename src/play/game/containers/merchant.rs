//! Merchant inputs and cursor belong to the player. The villager holds
//! only a weak customer lease and its shared immutable stock snapshot.
use super::*;
use crate::play::events::{TradeAction, TradeOutcome};

impl Player {
    /// Resolve only the owner's accepted prefix. MerchantResultSlot.remove
    /// records the requested count even when MerchantContainer hands out the
    /// full result. A hotbar swap uses Slot.onSwapCraft, which is a no-op.
    pub(super) fn award_trades(
        &mut self,
        session: &mut Session<'_>,
        click: &Click,
        offers: &[crate::trading::Offer],
        empty_cursor: bool,
        trades: &[usize],
    ) -> io::Result<()> {
        use menu::ContainerInput::{Pickup, QuickMove, Throw};
        let height = if self.pose.pos[1] >= 319. {
            "height"
        } else {
            ""
        };
        let first = offers[trades[0]].sell.count;
        for &index in trades {
            let stack = &offers[index].sell;
            let count = match click.input {
                Pickup if click.button == 1 && empty_cursor => stack.count.div_ceil(2),
                Pickup | QuickMove => stack.count,
                Throw if click.button == 0 => 1,
                Throw => stack.count.min(first),
                _ => 0,
            };
            // Paper defers onQuickCraft until the actual shift transfer.
            if count > 0 && click.input != QuickMove {
                self.stats
                    .increment(session, statistics::CRAFTED, &stack.id, i32::from(count));
            }
            // AbstractVillager.notifyTrade runs even if uses or XP were
            // suppressed. Its height predicate applies to the player.
            self.advance_event(session, crate::advancements::Event::Trade, height)?;
            self.stats
                .custom(session, "minecraft:traded_with_villager", 1);
            if click.input == QuickMove {
                self.stats
                    .increment(session, statistics::CRAFTED, &stack.id, i32::from(count));
            }
        }
        Ok(())
    }

    pub(in crate::play::game) fn open_merchant(
        &mut self,
        session: &mut Session<'_>,
        entity: i32,
        level: i32,
        baby: bool,
        offhand: bool,
    ) -> io::Result<()> {
        if self.abilities.mode == GameMode::Spectator
            || self.menus.active.id() != 0
            || self.waiting
            || self.dead()
            || self.sleeping_pos().is_some()
        {
            return Ok(());
        }
        let action = TradeAction::Open {
            entity,
            level,
            hero: self
                .life
                .effects
                .level(crate::effects::Kind::HeroOfTheVillage),
            main: !offhand,
        };
        match session
            .world
            .trade_villager(&session.view, session.slot, action)?
        {
            TradeOutcome::Stock(merchant, _) => {
                // The wandering trader returns SUCCESS_SERVER. A villager
                // predicts the swing on its owning client with SUCCESS.
                let predicted = !merchant.wandering;
                let id = self.menus.next_id;
                let screen = Menu::merchant(id, *merchant)?;
                let open = screen.open_merchant_packet(session.registry)?;
                let offers = screen.trade_packet(session.registry)?;
                let pos = self.pose.pos.map(|v| v.floor() as i32);
                if !self.prepare_inventory_open(session, &screen, pos, "Merchant", "MERCHANT")? {
                    return Ok(());
                }
                self.send_open_screen(session, open)?;
                self.menus.active = screen;
                self.sync_contents(session)?;
                session.conn.send(menu::MERCHANT_OFFERS, &offers)?;
                self.swing_interaction(session, offhand, predicted)?;
            }
            TradeOutcome::Unhappy if baby => return self.swing_interaction(session, offhand, true),
            TradeOutcome::Unhappy => {}
            _ => return Ok(()),
        }
        if !offhand {
            self.stats
                .custom(session, "minecraft:talked_to_villager", 1);
        }
        Ok(())
    }

    pub(super) fn poll_merchant(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(shop) = self.menus.active.trader() else {
            return Ok(());
        };
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let range = if self.abilities.mode == GameMode::Creative {
            9.
        } else {
            7.
        };
        let mut reputation = shop.reputation;
        let current = !self.waiting
            && !self.dead()
            && session
                .world
                .mob_snapshot(session.view.center)
                .iter()
                .flat_map(|group| group.iter())
                .any(|mob| {
                    if mob.id != shop.entity
                        || mob.uuid != shop.uuid
                        || mob.health <= 0.
                        || mob.villager.ai.sleeping.is_some()
                        || mob.baby()
                    {
                        return false;
                    }
                    let resident = &mob.villager;
                    if !shop.wandering {
                        reputation = resident.reputation(session.slot.profile_id);
                    }
                    let body = mob.body(mob.pose.pos);
                    let distance = (0..3)
                        .map(|i| (eye[i] - eye[i].clamp(body.min[i], body.max[i])).powi(2))
                        .sum::<f64>();
                    distance < range * range
                        && shop.customer.player == session.slot.id
                        && resident.profession == shop.profession
                        && resident.level == shop.level
                        && resident.xp == shop.xp
                        && resident
                            .trades
                            .customer
                            .ptr_eq(&Arc::downgrade(&shop.customer))
                        && resident
                            .trades
                            .offers
                            .as_ref()
                            .is_some_and(|stock| Arc::ptr_eq(stock, &shop.stock))
                });
        if !current {
            return self.close_screen(session, true);
        }
        if reputation != shop.reputation {
            // Villager.gossip and onReputationEventFrom update the customer's
            // displayed cost and immediately reconsider their current inputs.
            let mut next = shop.clone();
            next.reputation = reputation;
            let hero = self
                .life
                .effects
                .level(crate::effects::Kind::HeroOfTheVillage);
            next.offers = menu::Merchant::prices(&next.stock, reputation, hero);
            let previous = self.menus.active.container()[2].clone();
            self.menus.active.update_merchant(next, session.registry)?;
            if previous != self.menus.active.container()[2] {
                let blocking = self.blocking_sword();
                let packet = self.menus.active.slot_sync_blocking(
                    2,
                    &self.inventory,
                    session.registry,
                    blocking,
                )?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
            self.send_trades(session)?;
        }
        Ok(())
    }

    pub(super) fn send_trades(&self, session: &mut Session<'_>) -> io::Result<()> {
        if self.menus.active.trader().is_some() {
            let offers = self.menus.active.trade_packet(session.registry)?;
            session.conn.send(menu::MERCHANT_OFFERS, &offers)?;
        }
        Ok(())
    }

    pub(super) fn trade_feedback(&self, session: &Session<'_>) -> io::Result<()> {
        let screen = &self.menus.active;
        if let Some(merchant) = screen.trader()
            && screen.container()[..2].iter().any(Option::is_some)
        {
            let action = TradeAction::Feedback {
                merchant: Box::new(merchant.clone()),
                ready: screen.container()[2].is_some(),
            };
            session
                .world
                .trade_villager(&session.view, session.slot, action)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn select_trade(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let index = varint(&mut data, 5)? as i32;
        end(data)?;
        if self.menus.active.trader().is_none() {
            return Ok(());
        }
        self.poll_menu(session)?;
        let screen = &self.menus.active;
        let Some(merchant) = screen.trader() else {
            return Ok(());
        };
        if self.abilities.mode == GameMode::Spectator || index as usize >= merchant.offers.len() {
            return self.sync_contents(session);
        }
        let hero = self.life.effects.level(crate::effects::Kind::HeroOfTheVillage);
        let action = TradeAction::Select {
            merchant: Box::new(merchant.clone()),
            selection: Box::new(menu::TradeSelection {
                requested: index,
                previous: screen.trade_hint(),
                active: screen.active_trade(session.registry)?,
                top: std::array::from_fn(|i| screen.container()[i].clone()),
                inventory: Box::new(self.inventory.clone()),
                cursor: screen.cursor().cloned(),
                selected: self.selected,
                offers: merchant.offers.clone(),
            }),
            hero,
        };
        let TradeOutcome::Selection(merchant, approved, edits) = session
            .world
            .trade_villager(&session.view, session.slot, action)?
        else {
            self.sync_contents(session)?;
            return self.send_trades(session);
        };
        let mut active = screen.clone();
        let mut inventory = self.inventory.clone();
        let stock_changed = !Arc::ptr_eq(&screen.trader().unwrap().stock, &merchant.stock);
        if stock_changed {
            active.update_merchant(*merchant, session.registry)?;
        }
        let mut full_sync = stock_changed || !approved;
        if !edits.is_empty() {
            let mut edited = active.clone();
            let mut items = inventory.clone();
            if edited.apply_event_edits(&mut items, edits, false, None, session.registry).is_ok()
                && settle(edited.clone(), items.clone(), self.selected, session.registry, |_, _| {})?.is_some()
            {
                active = edited;
                inventory = items;
                full_sync = true;
            }
        }
        let changed = if approved {
            active.select_trade(&mut inventory, index, session.registry)?
        } else {
            Vec::new()
        };
        if settle(
            active.clone(),
            inventory.clone(),
            self.selected,
            session.registry,
            |_, _| {},
        )?
        .is_none()
        {
            return self.sync_contents(session);
        }
        let personal = self.hidden_event_slots(&inventory);
        self.menus.queue_equipment(&self.inventory, &inventory);
        self.inventory = inventory;
        self.menus.active = active;
        if full_sync {
            self.sync_contents(session)?;
            self.sync_hidden_event_slots(session, personal)?;
            self.send_trades(session)?;
            if approved {
                self.trade_feedback(session)?;
            }
            return Ok(());
        }
        let blocking = self.blocking_sword();
        for slot in changed {
            let packet = self.menus.active.slot_sync_blocking(
                slot,
                &self.inventory,
                session.registry,
                blocking,
            )?;
            session.conn.send(menu::SET_SLOT, &packet)?;
        }
        self.trade_feedback(session)
    }

    pub(super) fn buy_trade(
        &mut self,
        session: &Session<'_>,
        click: &Click,
        active: &mut Menu,
        inventory: &mut Inventory,
        changes: &mut menu::Changes,
    ) -> io::Result<bool> {
        let Some(shop) = self.menus.active.trader() else {
            return Ok(false);
        };
        let replay = |count| {
            let mut prefix = self.menus.active.clone();
            let mut items = self.inventory.clone();
            prefix.set_selected(self.selected)?;
            prefix.limit_trades(count);
            let update = prefix.click(
                &mut items,
                click,
                self.abilities.mode == GameMode::Creative,
                session.registry,
            )?;
            Ok::<_, io::Error>((prefix, items, update))
        };
        // The region can stop at any purchase on a listener veto. With at
        // least three empty slots the remaining two costs and cursor always
        // fit. Near capacity, check intermediate settlements before commit.
        if inventory[..36].iter().filter(|i| i.is_none()).count() < 3 {
            for n in 1..changes.traded.len() {
                let (prefix, items, _) = replay(n)?;
                if settle(prefix, items, self.selected, session.registry, |_, _| {})?.is_none() {
                    return Ok(false);
                }
            }
        }
        let action = TradeAction::Buy {
            merchant: Box::new(shop.clone()),
            indices: changes.traded.clone(),
            hero: self
                .life
                .effects
                .level(crate::effects::Kind::HeroOfTheVillage),
        };
        let TradeOutcome::Stock(updated, count) =
            session
                .world
                .trade_villager(&session.view, session.slot, action)?
        else {
            return Ok(false);
        };
        if count < changes.traded.len() {
            (*active, *inventory, *changes) = replay(count)?;
            changes.resync = true;
        }
        let before = active.container()[2].clone();
        active.update_merchant(*updated, session.registry)?;
        changes.resync |= before != active.container()[2];
        Ok(true)
    }
}

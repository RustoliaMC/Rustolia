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
            TradeOutcome::Stock(merchant) => {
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

    pub(in crate::play::game) fn open_custom_merchant(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
        title: crate::nbt::Tag,
        offers: Vec<crate::trading::Offer>,
    ) -> io::Result<()> {
        if self.dead() || self.waiting || self.abilities.mode == GameMode::Spectator
            || offers.iter().any(|offer| offer.validate(session.registry).is_err())
        {
            return Ok(());
        }
        let offers: Arc<[_]> = offers.into();
        let shop = menu::Merchant {
            entity: 0,
            uuid: [0; 16],
            customer: Arc::new(crate::trading::Customer { player: session.slot.id }),
            wandering: true,
            profession: "minecraft:none",
            reputation: 0,
            level: 0,
            xp: 0,
            stock: offers.clone(),
            offers,
        };
        let screen = Menu::merchant(self.menus.next_id, shop)?;
        let open = screen.open_with_title(title, session.registry)?;
        let offers = screen.trade_packet(session.registry)?;
        let pos = self.pose.pos.map(|v| v.floor() as i32);
        self.menus.requested_token = Some((token, false));
        let ready = self.prepare_inventory_open(session, &screen, pos, "Merchant", "MERCHANT");
        self.menus.requested_token = None;
        if ready? {
            self.send_open_screen(session, open)?;
            self.menus.active = screen;
            self.sync_contents(session)?;
            session.conn.send(menu::MERCHANT_OFFERS, &offers)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn update_custom_merchant(
        &mut self,
        session: &mut Session<'_>,
        token: i32,
        offers: Vec<crate::trading::Offer>,
    ) -> io::Result<()> {
        if token != self.menus.token || offers.iter().any(|offer| offer.validate(session.registry).is_err()) {
            return Ok(());
        }
        let Some(mut shop) = self.menus.active.trader().filter(|shop| shop.entity == 0).cloned() else {
            return Ok(());
        };
        shop.offers = offers.into();
        shop.stock = shop.offers.clone();
        self.menus.active.update_merchant(shop, session.registry)?;
        self.sync_contents(session)?;
        self.send_trades(session)
    }

    pub(super) fn poll_merchant(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(shop) = self.menus.active.trader() else {
            return Ok(());
        };
        if shop.entity == 0 {
            return if self.waiting || self.dead() { self.close_screen(session, true) } else { Ok(()) };
        }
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
            && merchant.entity != 0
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
        let decision = if merchant.entity == 0 {
            TradeOutcome::Selection(Box::new(merchant.clone()), true, Default::default())
        } else {
            session.world.trade_villager(&session.view, session.slot, action)?
        };
        let TradeOutcome::Selection(merchant, approved, edits) = decision else {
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
        if shop.entity == 0 {
            let mut updated = active.trader().expect("custom trader").clone();
            updated.stock = updated.offers.clone();
            active.update_merchant(updated, session.registry)?;
            return Ok(true);
        }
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
            payment: std::array::from_fn(|i| self.menus.active.container()[i].clone()),
            hero: self
                .life
                .effects
                .level(crate::effects::Kind::HeroOfTheVillage),
        };
        let TradeOutcome::Purchased(updated, count, payment) =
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
        for (slot, item) in payment.into_iter().enumerate() {
            if active.container()[slot] != item {
                active.set_container_slot(slot, item)?;
                changes.resync = true;
            }
        }
        let before = active.container()[2].clone();
        active.update_merchant(*updated, session.registry)?;
        changes.resync |= before != active.container()[2];
        Ok(true)
    }
}


#[test]
fn plugin_workstation_and_custom_merchant_publish_native_windows_and_packets() -> io::Result<()> {
    let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let settings = PlaySettings {
        player_details: true,
        smithing: Some(Arc::new(crate::smithing::Smithing::load(
            crate::smithing::VANILLA_SMITHING, &registry,
        )?)),
        ..Default::default()
    };
    super::with_menu_fixture(&settings, |world, registry, _| {
        world.configure_datapacks(Arc::new(registry.clone()), &mut settings.clone())?;
        Ok(())
    }, |player, session| {
        player.abilities.mode = GameMode::Survival;
        let players = session.slot.roster.entities();
        let login = session.slot.id;
        let station = Some(([40, 67, 40], "minecraft:smithing_table"));
        let token = PlayerEntities::reserve_menu_token();
        player.open_requested_menu(session, token, station, None, false)?;
        assert_eq!(player.menus.active.id(), 0);
        player.open_requested_menu(session, token, station, None, true)?;
        assert_eq!(players.plugin_menu_snapshot(login, false).unwrap().token, token);
        assert!(player.menus.active.is_smithing());

        let token = PlayerEntities::reserve_menu_token();
        let offer = crate::trading::Offer {
            buy: Item::new("emerald", 1)?,
            buy_b: None,
            sell: Item::new("apple", 1)?,
            uses: 0,
            max_uses: 2,
            xp: 0,
            multiplier: 0.,
            demand: 0,
            special: 0,
            reward_exp: false,
            ignore_discounts: false,
        };
        player.open_custom_merchant(session, token, crate::nbt::Tag::String("Shop".into()), vec![offer])?;
        let active = players.plugin_menu_snapshot(login, false).unwrap();
        assert_eq!((active.token, active.kind), (token, "MERCHANT"));
        assert_ne!(active.window, 0);
        assert_eq!(active.trade.unwrap().2.len(), 1);
        player.edit_native_menu_slots(session, token, vec![(0, Some(Item::new("emerald", 1)?))])?;
        assert_eq!(player.menus.active.container()[2], Some(Item::new("apple", 1)?));
        player.handle_click(session, &[active.window, 0, 0, 2, 0, 0, 0, 0])?;
        assert_eq!(player.menus.cursor(), Some(&Item::new("apple", 1)?));
        assert_eq!(player.menus.active.trader().unwrap().offers[0].uses, 1);
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else { unreachable!() };
        let mut client = Connection::new(std::io::Cursor::new(stream.get_ref().clone()));
        let mut packets = Vec::new();
        while client.stream().position() < stream.get_ref().len() as u64 {
            packets.push(client.receive()?.id);
        }
        assert_eq!(packets.iter().filter(|&&id| id == menu::OPEN_SCREEN).count(), 2);
        let opened = packets.iter().rposition(|&id| id == menu::OPEN_SCREEN).unwrap();
        assert_eq!(&packets[opened + 1..opened + 3], &[menu::SET_CONTENT, menu::MERCHANT_OFFERS]);
        Ok(())
    })
}

//! An open merchant menu has a weak lease on a particular resident. The
//! region owner approves a prefix of shift-click trades and publishes the
//! new stock and unsplit XP orbs only while the customer's claim is live.
use super::*;
use crate::menu::Merchant;
use crate::play::events::{TradeAction, TradeOutcome};
use crate::play::{TradeEvent, TradeReply};
use crate::random::RandomSource;
use crate::trading::{Customer, Offer};
use TradeOutcome::{Purchased, Rejected, Selected, Stock, Unhappy};

fn reaches_next(level: i32, xp: i32) -> bool {
    [0, 10, 70, 150, 250]
        .get(level as usize)
        .is_some_and(|&cap| xp >= cap)
}

impl TradeAction {
    fn request(&self) -> (i32, Option<i32>) {
        match self {
            Self::Open { entity, level, .. } => (*entity, Some(*level)),
            Self::Select { merchant, .. } | Self::Feedback { merchant, .. } => {
                (merchant.entity, None)
            }
            Self::Buy {
                merchant, indices, ..
            } => {
                let total = indices
                    .iter()
                    .filter_map(|&i| merchant.offers.get(i))
                    .fold(merchant.xp, |xp, offer| xp.wrapping_add(offer.xp));
                let next = (!merchant.wandering && reaches_next(merchant.level, total))
                    .then_some(merchant.level + 1);
                (merchant.entity, next)
            }
        }
    }
}

fn current(merchant: &Merchant, mob: &Mob, player: i32, profile: [u8; 16]) -> bool {
    let resident = &mob.villager;
    merchant.uuid == mob.uuid
        && merchant.wandering == (mob.kind == Kind::WanderingTrader)
        && (merchant.wandering || merchant.reputation == resident.reputation(profile))
        && merchant.profession == resident.profession
        && merchant.level == resident.level
        && merchant.xp == resident.xp
        && merchant.customer.player == player
        && resident
            .trades
            .customer
            .ptr_eq(&Arc::downgrade(&merchant.customer))
        && resident
            .trades
            .offers
            .as_ref()
            .is_some_and(|stock| Arc::ptr_eq(stock, &merchant.stock))
}

impl Simulation {
    /// Zombie.convertVillagerToZombieVillager asks getOffers() for the
    /// living villager's stock even if no customer has met it yet. Leave
    /// exploration-map searches for a connection with off-owner previews.
    pub(super) fn initialize_trades(&self, mob: &mut Mob, chunks: &Chunks) -> io::Result<()> {
        if mob.kind != Kind::Villager || mob.villager.trades.offers.is_some() {
            return Ok(());
        }
        let Some(world) = self.gateway_world.get().and_then(|world| world.upgrade()) else {
            return Ok(());
        };
        let Some(tables) = world.active_trading() else {
            return Ok(());
        };
        if world.copied() && !world.in_place_java()
            || !tables
                .destinations(mob.villager.profession, mob.villager.level)
                .is_empty()
        {
            return Ok(());
        }
        let chunk = chunks
            .get(&mob.pose.chunk())
            .map(|loaded| loaded.chunk.read().unwrap().clone());
        let offers = tables.roll(
            mob,
            mob.villager.level,
            world.treasure.as_ref(),
            &self.registry,
            crate::loot::LiveLootLocation {
                dimension: world.dimension().id(),
                chunk: chunk.as_deref(),
                biome: mob.villager.biome,
            },
            None,
        )?;
        self.add_trades(mob, chunks, -1, offers);
        Ok(())
    }

    pub(super) fn trade_event(
        &self,
        mob: &Mob,
        chunks: &Chunks,
        player: i32,
        action: u8,
        offer: &Offer,
        selection: Option<Box<crate::menu::TradeSelection>>,
    ) -> Option<TradeReply> {
        let Some(callback) = &self.trade_events else {
            return Some(TradeReply {
                increase_uses: true,
                reward_exp: true,
                ..Default::default()
            });
        };
        let key = mob.pose.chunk();
        let owner = self.owner.upgrade()?;
        let loaded = chunks.get(&key)?;
        if !owner.owns(key) || !self.gameplay_editable(loaded) {
            return None;
        }
        let chunk = loaded.chunk.read().unwrap().clone();
        callback(TradeEvent {
            entity: mob.id,
            mob: crate::play::HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            profession: mob.villager.profession,
            biome: mob.villager.biome,
            level: mob.villager.level,
            player,
            action,
            offer: offer.clone(),
            wandering: (mob.kind == Kind::WanderingTrader)
                .then_some((mob.trader.delay, mob.trader.target)),
            selection,
            owner,
            chunk,
        })
    }

    fn add_trades(&self, mob: &mut Mob, chunks: &Chunks, player: i32, offers: Vec<Offer>) {
        // A veto doesn't cause another draw from the remaining holders.
        let offers = offers.into_iter().filter_map(|offer| {
            let reply = self.trade_event(mob, chunks, player, 0, &offer, None)?;
            let offer = reply.recipe.map_or(offer, |(recipe, _)| recipe);
            offer.validate(&self.registry).ok()?;
            Some(offer)
        });
        let mut all = mob
            .villager
            .trades
            .offers
            .as_deref()
            .unwrap_or_default()
            .to_vec();
        all.extend(offers);
        mob.villager.trades.offers = Some(all.into());
    }
}

impl World {
    pub(in crate::play) fn trade_villager(
        &self,
        view: &View,
        actor: &roster::Slot,
        action: TradeAction,
    ) -> io::Result<TradeOutcome> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(Rejected);
        }
        let Some(tables) = self.active_trading() else {
            return Ok(Rejected);
        };
        let (id, next_level) = action.request();
        let explorer = self.explorer(&tables, view.center, id, next_level)?;
        let treasure = self.treasure.clone();
        let dimension = self.dimension().id();
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let center = view.center;
        let player = actor.id;
        let profile = actor.profile_id;
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(Rejected);
            };
            let reach = if creative { 5. } else { 3. }
                + if matches!(&action, TradeAction::Open { .. }) {
                    3.
                } else {
                    4.
                };
            let Some((key, index, mut mob)) = sim.target(chunks, center, id, eye, reach) else {
                return claim.respond(Rejected);
            };
            if !live.owns(key)
                || !sim.gameplay_editable(&chunks[&key])
                || !matches!(mob.kind, Kind::Villager | Kind::WanderingTrader)
                || mob.villager.ai.sleeping.is_some()
            {
                return claim.respond(Rejected);
            }
            let wandering = mob.kind == Kind::WanderingTrader;
            let mut awards = Vec::new();
            let mut cue = None;
            let mut rng = mob.brain.rng();
            // Only the TradeSet selection and item functions consume its
            // named RNG. Callback dispatch runs after the stream lock drops.
            let column = chunks[&key].chunk.read().unwrap().clone();
            let roll = |mob: &Mob, group: i32| {
                tables.roll(
                    mob,
                    group,
                    treasure.as_ref(),
                    &sim.registry,
                    crate::loot::LiveLootLocation {
                        dimension,
                        chunk: Some(&column),
                        biome: mob.villager.biome,
                    },
                    explorer.as_deref(),
                )
            };
            let outcome = match action {
                TradeAction::Open {
                    level, hero, main, ..
                } => {
                    if mob.villager.trades.customer().is_some() || mob.villager.level != level {
                        return claim.respond(Rejected);
                    }
                    if !mob.baby() && mob.villager.trades.offers.is_none() {
                        // WanderingTrader.updateTrades runs each table in
                        // buying, uncommon, common order, within one lease.
                        let groups = if wandering { 1..=3 } else { level..=level };
                        for group in groups {
                            let offers = roll(&mob, group)?;
                            sim.add_trades(&mut mob, chunks, player, offers);
                        }
                    }
                    if mob.baby()
                        || mob
                            .villager
                            .trades
                            .offers
                            .as_ref()
                            .is_none_or(|stock| stock.is_empty())
                    {
                        if !wandering && (mob.baby() || main) {
                            mob.villager.unhappy_ticks = 40;
                            cue = Some("minecraft:entity.villager.no");
                        }
                        Unhappy
                    } else {
                        // updateSpecialPrices first discards every previous
                        // specialPrice, even if the offer ignores discounts.
                        let stock = mob.villager.trades.offers.as_mut().unwrap();
                        if !wandering && stock.iter().any(|offer| offer.special != 0) {
                            for offer in Arc::make_mut(stock) {
                                offer.special = 0;
                            }
                        }
                        let customer = Arc::new(Customer { player });
                        mob.villager.trades.customer = Arc::downgrade(&customer);
                        let reputation = if wandering {
                            0
                        } else {
                            mob.villager.reputation(profile)
                        };
                        let stock = mob.villager.trades.offers.clone().unwrap();
                        Stock(Box::new(Merchant {
                            entity: id,
                            uuid: mob.uuid,
                            wandering,
                            reputation,
                            profession: mob.villager.profession,
                            level: mob.villager.level,
                            xp: mob.villager.xp,
                            offers: Merchant::prices(
                                &stock,
                                reputation,
                                if wandering { 0 } else { hero },
                            ),
                            stock,
                            customer,
                        }))
                    }
                }
                TradeAction::Feedback { merchant, ready } => {
                    if !current(&merchant, &mob, player, profile) || mob.brain.ambient_ticks <= -60
                    {
                        return claim.respond(Rejected);
                    }
                    mob.brain.ambient_ticks = -80;
                    cue = Some(match (wandering, ready) {
                        (true, true) => "minecraft:entity.wandering_trader.yes",
                        (true, false) => "minecraft:entity.wandering_trader.no",
                        (false, true) => "minecraft:entity.villager.yes",
                        (false, false) => "minecraft:entity.villager.no",
                    });
                    Selected
                }
                TradeAction::Select { mut merchant, selection, hero } => {
                    if !current(&merchant, &mob, player, profile) {
                        return claim.respond(Rejected);
                    }
                    let Some(offer) = merchant.offers.get(selection.requested as usize) else {
                        return claim.respond(Rejected);
                    };
                    let Some(reply) = sim.trade_event(&mob, chunks, player, 2, offer, Some(selection)) else {
                        return claim.respond(Rejected);
                    };
                    if let Some(mut offers) = reply.offers {
                        if offers.len() > 255 || offers.iter().any(|offer| offer.validate(&sim.registry).is_err()) {
                            return claim.respond(Rejected);
                        }
                        // The event sees the customer's prices. Undo this
                        // customer's adjustment before storing shared stock.
                        let priced = Merchant::prices(&offers.clone().into(), merchant.reputation, hero);
                        for (offer, adjusted) in offers.iter_mut().zip(priced.iter()) {
                            let discount = adjusted.special.wrapping_sub(offer.special);
                            offer.special = offer.special.wrapping_sub(discount);
                        }
                        let stock: Arc<[Offer]> = offers.into();
                        mob.villager.trades.offers = Some(stock.clone());
                        merchant.offers = Merchant::prices(&stock, merchant.reputation, hero);
                        merchant.stock = stock;
                    }
                    TradeOutcome::Selection(merchant, !reply.selection_cancelled, reply.menu)
                }
                TradeAction::Buy {
                    mut merchant,
                    indices,
                    mut payment,
                    hero,
                } => {
                    if !current(&merchant, &mob, player, profile)
                        || indices.is_empty()
                        || indices.len() > 198
                    {
                        return claim.respond(Rejected);
                    }
                    let mut count = 0;
                    let mut customer_prices = merchant.offers.clone();
                    for index in indices {
                        let Some(shown) = merchant.offers.get(index) else {
                            break;
                        };
                        let Some(offer) = mob
                            .villager
                            .trades
                            .offers
                            .as_deref()
                            .and_then(|list| list.get(index))
                        else {
                            break;
                        };
                        let mut priced = offer.clone();
                        let current_price = &customer_prices[index];
                        priced.special = current_price.special;
                        if offer.exhausted() || priced.sell != shown.sell
                            || priced.buy_b != current_price.buy_b
                            || priced.cost(&sim.registry)? != current_price.cost(&sim.registry)?
                        {
                            break;
                        }
                        // A preceding purchase or career change can invalidate the staged input.
                        let mut available = payment.clone();
                        if !priced.take_payment(&mut available, &sim.registry)? {
                            break;
                        }
                        let Some(event) = sim.trade_event(&mob, chunks, player, 1, &priced, None)
                        else {
                            break;
                        };
                        let Some((recipe, stock)) = settle_purchase(&priced, offer, &event, &mut payment, &sim.registry)? else {
                            break;
                        };
                        if let Some(stock) = stock {
                            Arc::make_mut(mob.villager.trades.offers.as_mut().unwrap())[index] = stock;
                            Arc::make_mut(&mut customer_prices)[index] = recipe.clone();
                        }
                        if event.reward_exp && wandering {
                            // WanderingTrader.rewardTradeXp has no gossip,
                            // merchant XP, regeneration or profession levels.
                            if recipe.reward_exp {
                                awards.push(3 + rng.next_bounded(4));
                            }
                        } else if event.reward_exp {
                            let mut points = 3 + rng.next_bounded(4);
                            mob.villager.xp = mob.villager.xp.wrapping_add(recipe.xp);
                            mob.villager.trade_gossip(profile);
                            if reaches_next(mob.villager.level, mob.villager.xp) {
                                mob.villager.level += 1;
                                let offers = roll(&mob, mob.villager.level)?;
                                sim.add_trades(&mut mob, chunks, player, offers);
                                customer_prices = Merchant::prices(
                                    mob.villager.trades.offers.as_ref().unwrap(),
                                    merchant.reputation,
                                    hero,
                                );
                                let _ = mob.effects.give(
                                    crate::effects::Kind::Regeneration,
                                    crate::effects::Details {
                                        duration: 200,
                                        amplifier: 0,
                                        ambient: false,
                                        visible: true,
                                        icon: true,
                                    },
                                )?;
                                points += 5;
                            }
                            if recipe.reward_exp {
                                awards.push(points);
                            }
                        }
                        mob.brain.ambient_ticks = -80;
                        count += 1;
                    }
                    if count == 0 {
                        return claim.respond(Rejected);
                    }
                    merchant.level = mob.villager.level;
                    merchant.xp = mob.villager.xp;
                    merchant.stock = mob.villager.trades.offers.clone().unwrap();
                    let mut visible = merchant.stock.to_vec();
                    for (new, old) in visible.iter_mut().zip(customer_prices.iter()) {
                        new.special = old.special;
                    }
                    merchant.offers = visible.into();
                    Purchased(merchant, count, payment)
                }
            };
            let sound = cue.map(|cue| {
                (
                    cue,
                    mob.pose.pos,
                    (rng.next_float() - rng.next_float()) * 0.2 + if mob.baby() { 1.5 } else { 1. },
                )
            });
            mob.brain.random = rng.state().seed;
            let orbs = ground.trade_orbs(chunks, mob.pose.pos, &awards, mob.uuid, profile)?;
            let _checkpoint = sim.rewards.read().unwrap();
            let mut committed = false;
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(current) = state
                    .by_chunk
                    .get_mut(&key)
                    .and_then(|group| Arc::make_mut(group).get_mut(index))
                    .filter(|m| m.id == id && m.uuid == mob.uuid && m.health > 0.)
                else {
                    return Ok(Rejected);
                };
                *current = mob;
                drop(state);
                committed = true;
                ground.publish_trade_orbs(orbs);
                Ok(outcome)
            })?;
            drop(_checkpoint);
            if committed && let Some((cue, origin, pitch)) = sound {
                sim.play_sound(cue, 6, origin, 1., pitch);
            }
            Ok(())
        })
    }
}

fn settle_purchase(
    shown: &Offer,
    stock: &Offer,
    event: &TradeReply,
    payment: &mut [Option<crate::player_data::Item>; 2],
    registry: &RegistrySnapshot,
) -> io::Result<Option<(Offer, Option<Offer>)>> {
    let (mut recipe, replacement) = event.recipe.clone().unwrap_or_else(|| (shown.clone(), false));
    if recipe.validate(registry).is_err() || !recipe.take_payment(payment, registry)? {
        return Ok(None);
    }
    if event.increase_uses {
        recipe.uses = recipe.uses.saturating_add(1);
    }
    // In-place edits update the live offer. A replacement from setTrade is
    // used for this purchase only. The already-carried result stays as shown.
    let stock = (!replacement).then(|| {
        let mut updated = recipe.clone();
        updated.special = recipe.special.wrapping_sub(shown.special.wrapping_sub(stock.special));
        updated
    });
    Ok(Some((recipe, stock)))
}

#[test]
fn purchase_uses_the_edited_recipe_and_keeps_flags_independent() -> io::Result<()> {
    use crate::player_data::Item;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let stock = Offer {
        buy: Item::new("emerald", 5)?,
        buy_b: None,
        sell: Item::new("apple", 1)?,
        uses: 1,
        max_uses: 9,
        xp: 2,
        multiplier: 0.,
        demand: 0,
        special: 0,
        reward_exp: true,
        ignore_discounts: false,
    };
    let mut shown = stock.clone();
    shown.special = -1;
    let mut edited = shown.clone();
    edited.uses = 6;
    edited.special = -3;
    edited.xp = 15;
    edited.sell = Item::new("gold_ingot", 2)?;
    let mut inputs = [Some(Item::new("emerald", 6)?), None];
    let reply = TradeReply {
        recipe: Some((edited.clone(), false)),
        reward_exp: true,
        ..Default::default()
    };
    let (used, new_stock) = settle_purchase(&shown, &stock, &reply, &mut inputs, &registry)?.unwrap();
    assert_eq!(inputs[0].as_ref().unwrap().count, 4);
    assert_eq!(used, edited);
    let new_stock = new_stock.unwrap();
    assert_eq!((new_stock.uses, new_stock.special, new_stock.xp), (6, -2, 15));

    let reply = TradeReply {
        recipe: Some((edited, true)),
        increase_uses: true,
        ..Default::default()
    };
    let (used, replacement_stock) = settle_purchase(&shown, &stock, &reply, &mut inputs, &registry)?.unwrap();
    assert_eq!(used.uses, 7);
    assert!(replacement_stock.is_none());
    assert_eq!(inputs[0].as_ref().unwrap().count, 2);
    Ok(())
}

#[test]
fn merchant_roll_uses_reloaded_trade_sets_holders_providers_and_sequences() -> io::Result<()> {
    use crate::datapack::tests::write_pack;
    use crate::loot::LiveLootLocation;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut settings = PlaySettings::default();
    let (world, executor) = World::configured(dir.path(), &settings)?;
    world.configure_datapacks(registry.clone(), &mut settings)?;
    let mut mob = Mob::new(
        1,
        Kind::Villager,
        crate::auxiliary::EntityPose::default(),
        true,
    )?;
    mob.villager.profession = "minecraft:farmer";
    mob.villager.biome = "minecraft:plains";
    let roll = |mob: &Mob| -> io::Result<Vec<Offer>> {
        world.active_trading().unwrap().roll(
            mob,
            1,
            world.treasure.as_ref(),
            &registry,
            LiveLootLocation {
                dimension: world.dimension().id(),
                chunk: None,
                biome: "minecraft:plains",
            },
            None,
        )
    };
    assert_eq!(roll(&mob)?.len(), 2);
    write_pack(
        dir.path(),
        "trades-test",
        None,
        &[
            (
                "minecraft/trade_set/farmer/level_1.json",
                r##"{"trades":"#test:stock","amount":"test:offer_count","allow_duplicates":true,"random_sequence":"test:merchant"}"##,
            ),
            (
                "minecraft/trade_set/wandering_trader/buying.json",
                r#"{"trades":["test:excluded","test:supply"],"amount":4,"random_sequence":"test:merchant"}"#,
            ),
            (
                "test/context_int_provider/offer_count.json",
                r#"{"type":"minecraft:uniform","min":4,"max":4}"#,
            ),
            (
                "test/tags/villager_trade/stock.json",
                r#"{"values":["test:excluded","test:supply"]}"#,
            ),
            (
                "test/villager_trade/excluded.json",
                r#"{"wants":{"id":"minecraft:emerald"},"gives":{"id":"minecraft:diamond"},"merchant_predicate":{"type":"minecraft:random_chance","chance":0.0}}"#,
            ),
            (
                "test/villager_trade/supply.json",
                r#"{"wants":{"id":"minecraft:emerald","count":2},"gives":{"id":"minecraft:apple"},"given_item_modifier":{"type":"minecraft:set_count","count":3}}"#,
            ),
        ],
    )?;
    world.reload_datapacks(|_| Ok(None))?;
    let offers = roll(&mob)?;
    assert_eq!(offers.len(), 4);
    assert!(offers.iter().all(|offer| offer.buy.count == 2
        && offer.sell.id == "minecraft:apple"
        && offer.sell.count == 3));
    assert!(
        world
            .sequence_names()
            .iter()
            .any(|name| name == "test:merchant")
    );

    mob.kind = Kind::WanderingTrader;
    let offers = roll(&mob)?;
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].sell.id, "minecraft:apple");
    world.save_chunks()?;
    executor.shutdown().unwrap();
    Ok(())
}

//! Villager trade definitions, retained MerchantOffers and stock.
//! A menu holds an immutable list. The resident owner checks that exact
//! list and the current customer lease before accepting any transaction.
mod explorer;
mod modifier;
mod read;
mod saved;

use crate::components::predicates::HolderSet;
use crate::loot_providers::Evaluation;
use crate::loot_tables::functions::LootItemFunction;
use crate::loot_tables::predicates::Condition;
use crate::loot_tables::{FloatProvider, IntProvider, LootParams};
use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::RegistrySnapshot;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Weak};

pub(crate) use explorer::Explorer;

pub(crate) trait TradeRandom {
    fn draw<T>(
        &self,
        sequence: Option<&str>,
        roll: impl FnOnce(&mut XoroshiroRandomSource) -> io::Result<T>,
    ) -> io::Result<T>;
}

pub(crate) const WANDERER: &str = "minecraft:wandering_trader";

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub buy: Item,
    pub buy_b: Option<Item>,
    pub sell: Item,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub multiplier: f32,
    pub demand: i32,
    pub special: i32,
    pub reward_exp: bool,
    pub ignore_discounts: bool,
}

impl Offer {
    pub(crate) fn validate(&self, registry: &RegistrySnapshot) -> io::Result<()> {
        for item in std::iter::once(&self.buy).chain(&self.buy_b) {
            menu::metadata(registry, item)?;
        }
        menu::metadata(registry, &self.sell)?;
        if self.max_uses <= 0
            || self.uses < 0
            || self.xp < 0
            || !self.multiplier.is_finite()
            || self.multiplier < 0.
        {
            return Err(invalid("invalid merchant price, stock or XP"));
        }
        Ok(())
    }

    pub(crate) fn cost(&self, registry: &RegistrySnapshot) -> io::Result<Item> {
        let mut cost = self.buy.clone();
        let max = menu::metadata(registry, &cost)?.max_stack_size;
        let base = i32::from(cost.count);
        let extra = (base.wrapping_mul(self.demand) as f32 * self.multiplier).floor() as i32;
        cost.count = base
            .wrapping_add(extra.max(0))
            .wrapping_add(self.special)
            .clamp(1, i32::from(max)) as u8;
        Ok(cost)
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.uses >= self.max_uses
    }

    fn update_demand(&mut self) {
        // MerchantOffer.updateDemand. Paper defaults to allowing negative demand.
        self.demand = self
            .demand
            .wrapping_add(self.uses)
            .wrapping_sub(self.max_uses.wrapping_sub(self.uses));
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Trades {
    pub(crate) offers: Option<Arc<[Offer]>>,
    pub(crate) customer: Weak<Customer>,
    last_restock: i64,
    restocks: i32,
    checked_day: i64,
}

#[derive(Debug)]
pub(crate) struct Customer {
    pub(crate) player: i32,
}

impl Trades {
    pub(crate) fn customer(&self) -> Option<i32> {
        self.customer.upgrade().map(|lease| lease.player)
    }

    pub(crate) fn clear(&mut self) {
        self.offers = None;
        self.customer = Weak::new();
    }

    pub(crate) fn validate(&self, registry: &RegistrySnapshot) -> io::Result<()> {
        for offer in self.offers.as_deref().unwrap_or_default() {
            offer.validate(registry)?;
        }
        Ok(())
    }

    /// Villager.shouldRestock, catchUpDemand and restock. The work goal
    /// calls this only at the job site. Missed updates have zero uses.
    pub(crate) fn restock_if(
        &mut self,
        game_time: i64,
        day_time: i64,
        mut approve: impl FnMut(&Offer) -> bool,
    ) -> bool {
        let day = day_time.div_euclid(24_000);
        let new_day = game_time > self.last_restock.wrapping_add(12_000)
            || self.checked_day > 0 && day > self.checked_day;
        self.checked_day = day;
        if new_day {
            self.last_restock = game_time;
            let missed = 2 - self.restocks;
            self.restocks = 0;
            if missed > 0
                && let Some(offers) = &mut self.offers
            {
                for offer in Arc::make_mut(offers) {
                    if approve(offer) {
                        offer.uses = 0;
                    }
                    for _ in 0..missed {
                        offer.update_demand();
                    }
                }
            }
        }
        let allowed = self.restocks == 0
            || self.restocks < 2 && game_time > self.last_restock.wrapping_add(2400);
        if allowed
            && let Some(offers) = &mut self.offers
            && offers.iter().any(|o| o.uses > 0)
        {
            for offer in Arc::make_mut(offers) {
                offer.update_demand();
                if approve(offer) {
                    offer.uses = 0;
                }
            }
            self.last_restock = game_time;
            self.restocks += 1;
            return true;
        }
        new_day
    }
}

#[derive(Debug)]
pub struct Trading {
    sets: HashMap<String, TradeSet>,
    loot: Arc<crate::loot::LootTables>,
}

#[derive(Debug)]
struct TradeSet {
    trades: Vec<Arc<Definition>>,
    amount: IntProvider,
    allow_duplicates: bool,
    sequence: Option<String>,
}

#[derive(Debug)]
struct Payment {
    item: Item,
    count: IntProvider,
    limit: u8,
}

impl Payment {
    fn roll(
        &self,
        extra: i32,
        evaluation: &mut Evaluation<'_, XoroshiroRandomSource, LootParams<'_>>,
    ) -> io::Result<Option<Item>> {
        let count = self
            .count
            .get(evaluation)
            .map_err(io::Error::other)?
            .wrapping_add(extra)
            .clamp(0, i32::from(self.limit));
        let mut item = self.item.clone();
        item.count = count as u8;
        Ok((count > 0).then_some(item))
    }
}

#[derive(Debug)]
struct Definition {
    buy: Payment,
    buy_b: Option<Payment>,
    sell: Item,
    max_uses: IntProvider,
    xp: IntProvider,
    multiplier: FloatProvider,
    predicate: Option<Condition>,
    modifier: Option<LootItemFunction>,
    double: Option<HolderSet>,
}

impl Definition {
    fn offer(
        &self,
        registry: &RegistrySnapshot,
        sell: Item,
        extra: i32,
        evaluation: &mut Evaluation<'_, XoroshiroRandomSource, LootParams<'_>>,
    ) -> io::Result<Option<Offer>> {
        let Some(buy) = self.buy.roll(extra, evaluation)? else {
            return Ok(None);
        };
        let buy_b = if let Some(cost) = &self.buy_b {
            let Some(stack) = cost.roll(0, evaluation)? else {
                return Ok(None);
            };
            Some(stack)
        } else {
            None
        };
        let offer = Offer {
            buy,
            buy_b,
            sell,
            uses: 0,
            max_uses: self
                .max_uses
                .get(evaluation)
                .map_err(io::Error::other)?
                .max(1),
            xp: self.xp.get(evaluation).map_err(io::Error::other)?.max(0),
            multiplier: self
                .multiplier
                .get(evaluation)
                .map_err(io::Error::other)?
                .max(0.),
            demand: 0,
            special: 0,
            reward_exp: true,
            ignore_discounts: false,
        };
        offer.validate(registry)?;
        Ok(Some(offer))
    }
}

enum RolledTrade {
    ExplorationMap(&'static str),
    Offer(Offer),
}

impl Trading {
    fn trade_set(&self, job: &str, level: i32) -> Option<&TradeSet> {
        let id = if job == WANDERER {
            match level {
                1 => "minecraft:wandering_trader/buying",
                2 => "minecraft:wandering_trader/uncommon",
                3 => "minecraft:wandering_trader/common",
                _ => return None,
            }
            .to_owned()
        } else {
            format!("{job}/level_{level}")
        };
        self.sets.get(&id)
    }

    pub(crate) fn roll(
        &self,
        mob: &crate::mobs::Mob,
        level: i32,
        random: &impl TradeRandom,
        registry: &RegistrySnapshot,
        location: crate::loot::LiveLootLocation<'_>,
        explorer: Option<&Explorer>,
    ) -> io::Result<Vec<Offer>> {
        let job = if mob.kind == crate::mobs::Kind::WanderingTrader {
            WANDERER
        } else {
            mob.villager.profession
        };
        let Some(set) = self.trade_set(job, level) else {
            return Ok(Vec::new());
        };
        self.loot
            .with_merchant_params(registry, mob, location, |params| {
                self.roll_set(set, random, registry, params, explorer)
            })
    }

    fn roll_set(
        &self,
        set: &TradeSet,
        random: &impl TradeRandom,
        registry: &RegistrySnapshot,
        params: &LootParams<'_>,
        explorer: Option<&Explorer>,
    ) -> io::Result<Vec<Offer>> {
        let sequence = set.sequence.as_deref();
        let providers = &params.registry.providers;
        let count = random
            .draw(sequence, |rng| {
                set.amount
                    .get(&mut Evaluation::new(rng, params, providers))
                    .map_err(io::Error::other)
            })?
            .max(0) as usize;
        let mut left = set.trades.iter().collect::<Vec<_>>();
        let mut selected = Vec::new();
        while selected.len() < count && !left.is_empty() {
            let (index, result) = random.draw(sequence, |rng| {
                let index = rng.next_bounded(left.len() as i32) as usize;
                let trade = left[index];
                let mut evaluation = Evaluation::new(rng, params, providers);
                if trade
                    .predicate
                    .as_ref()
                    .is_some_and(|condition| !condition.matches(&mut evaluation))
                {
                    return Ok((index, None));
                }
                if let Some(target) = trade.map_destination() {
                    return Ok((index, Some(RolledTrade::ExplorationMap(target))));
                }
                let offer = trade
                    .result(registry, params, rng)?
                    .map(|(sell, extra)| {
                        trade.offer(
                            registry,
                            sell,
                            extra,
                            &mut Evaluation::new(rng, params, providers),
                        )
                    })
                    .transpose()?
                    .flatten();
                Ok((index, offer.map(RolledTrade::Offer)))
            })?;
            let offer = match result {
                Some(RolledTrade::ExplorationMap(target)) => {
                    let trade = left[index];
                    let mut sell = trade.sell.clone();
                    if let Some(maps) = explorer
                        && maps.apply(target, &mut sell)?
                    {
                        random.draw(sequence, |rng| {
                            trade.offer(
                                registry,
                                sell,
                                0,
                                &mut Evaluation::new(rng, params, providers),
                            )
                        })?
                    } else {
                        None
                    }
                }
                Some(RolledTrade::Offer(offer)) => Some(offer),
                None => None,
            };
            if !set.allow_duplicates || offer.is_none() {
                left.remove(index);
            }
            selected.extend(offer);
        }
        Ok(selected)
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn saved_trade_accepts_non_water_potion_predicate_and_named_result() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let fields = crate::nbt::snbt::compound(
        r#"{Offers:{Recipes:[{buy:{id:"minecraft:potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:awkward"}}},sell:{id:"minecraft:emerald",count:1,components:{"minecraft:custom_name":"Saved offer"}}}]}}"#,
    ).map_err(io::Error::other)?;
    let trades = Trades::load(&fields)?;
    trades.validate(&registry)?;
    let mut saved = Compound::new();
    trades.save(&mut saved);
    assert_eq!(Trades::load(&saved)?.offers, trades.offers);
    Ok(())
}

//! Villager trade definitions, retained MerchantOffers and stock.
//! A menu holds an immutable list. The resident owner checks that exact
//! list and the current customer lease before accepting any transaction.
mod explorer;
mod modifier;
mod read;
mod saved;

use crate::menu;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Weak};

pub(crate) use explorer::Explorer;

pub(crate) struct Context<'a> {
    pub registry: &'a RegistrySnapshot,
    pub enchanting: Option<&'a crate::enchanting::Enchanting>,
    pub explorer: Option<&'a Explorer>,
}

pub const VANILLA_TRADES: &str = "target/registry/villager-trades.tsv";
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
    fn validate(&self, registry: &RegistrySnapshot) -> io::Result<()> {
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
    modifiers: modifier::Modifiers,
    professions: HashMap<String, [Vec<Definition>; 5]>,
}

#[derive(Debug)]
struct Definition {
    offer: Offer,
    variants: Vec<String>,
    base_count: u8,
    modifier: Option<serde_json::Value>,
}

impl Trading {
    pub(crate) fn has_wandering_trades(&self) -> bool {
        self.professions.contains_key(WANDERER)
    }

    /// AbstractVillager.addOffersFromItemListingsWithoutDuplicates removes
    /// the rolled index, keeping the remaining holder order. Merchant
    /// predicates run after selection. Unavailable result functions do not
    /// yield an unmodified fallback item.
    pub(crate) fn roll(
        &self,
        profession: &str,
        level: i32,
        biome: &str,
        random: &std::sync::Mutex<impl RandomSource>,
        context: Context<'_>,
    ) -> io::Result<Vec<Offer>> {
        let Context {
            registry,
            enchanting,
            explorer,
        } = context;
        let Some(definitions) = self
            .professions
            .get(profession)
            .and_then(|sets| sets.get(level.wrapping_sub(1) as usize))
        else {
            return Ok(Vec::new());
        };
        let count = match (profession, level) {
            ("minecraft:librarian", 5) => 3,
            (WANDERER, 3) => 5, // TradeSets.WANDERING_TRADER_COMMON
            _ => 2,
        };
        let mut left = definitions.iter().collect::<Vec<_>>();
        let mut selected = Vec::with_capacity(count);
        while selected.len() < count && !left.is_empty() {
            // As in RandomSequences.DirtyMarkingRandomSource, serialize a
            // draw, releasing the stream before invoking a locate callback.
            let index = random.lock().unwrap().next_bounded(left.len() as i32) as usize;
            let recipe = left.remove(index);
            if !recipe.variants.is_empty() && !recipe.variants.iter().any(|id| id == biome) {
                continue;
            }
            let mut offer = recipe.offer.clone();
            if let Some(data) = &recipe.modifier {
                let extra = if let Some(target) = recipe.map_destination() {
                    let Some(maps) = explorer else {
                        continue;
                    };
                    if !maps.apply(target, &mut offer.sell)? {
                        continue;
                    }
                    0
                } else {
                    let Some(extra) = self.modifiers.apply(
                        &mut *random.lock().unwrap(),
                        registry,
                        enchanting,
                        data,
                        &mut offer.sell,
                    )?
                    else {
                        continue;
                    };
                    extra
                };
                let max = menu::metadata(registry, &offer.buy)?.max_stack_size;
                let amount = i32::from(recipe.base_count)
                    .wrapping_add(extra)
                    .clamp(0, i32::from(max));
                if amount == 0 {
                    continue;
                }
                offer.buy.count = amount as u8;
                offer.validate(registry)?;
            }
            selected.push(offer);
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

use super::{
    ComponentChange, CraftItemStack, InventoryError, InventoryResult, InventoryStore, next_handle,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct CraftMerchantRecipe {
    result: CraftItemStack,
    ingredients: Vec<CraftItemStack>,
    pub uses: i32,
    pub max_uses: i32,
    pub experience_reward: bool,
    pub villager_experience: i32,
    pub price_multiplier: f32,
    pub demand: i32,
    pub special_price: i32,
    pub ignore_discounts: bool,
}

impl CraftMerchantRecipe {
    pub fn new(result: CraftItemStack, max_uses: i32) -> InventoryResult<Self> {
        if result.is_empty() {
            return Err(InventoryError::EmptyResult);
        }
        Ok(Self {
            result,
            ingredients: Vec::new(),
            uses: 0,
            max_uses,
            experience_reward: true,
            villager_experience: 0,
            price_multiplier: 0.0,
            demand: 0,
            special_price: 0,
            ignore_discounts: false,
        })
    }

    pub fn set_ingredients(&mut self, ingredients: Vec<CraftItemStack>) -> InventoryResult<()> {
        if ingredients.len() > 2 || ingredients.iter().any(CraftItemStack::is_empty) {
            return Err(InventoryError::InvalidTrade);
        }
        self.ingredients = ingredients;
        Ok(())
    }

    pub fn ingredients(&self) -> &[CraftItemStack] {
        &self.ingredients
    }
    pub fn result(&self) -> &CraftItemStack {
        &self.result
    }
    pub fn is_out_of_stock(&self) -> bool {
        self.uses >= self.max_uses
    }

    pub fn validate(&self) -> InventoryResult<()> {
        if self.ingredients.is_empty() {
            return Err(InventoryError::EmptyIngredient);
        }
        Ok(())
    }

    pub fn adjusted_ingredient(&self) -> Option<CraftItemStack> {
        let first = self.ingredients.first()?;
        let base = first.amount() as i32;
        let demand =
            ((base.wrapping_mul(self.demand)) as f32 * self.price_multiplier).floor() as i32;
        let amount = base
            .wrapping_add(demand.max(0))
            .wrapping_add(self.special_price)
            .clamp(1, first.max_stack_size() as i32);
        Some(first.with_amount(amount as u32))
    }

    pub fn update_demand(&mut self, prevent_negative: bool) {
        self.demand = self
            .demand
            .wrapping_add(self.uses)
            .wrapping_sub(self.max_uses.wrapping_sub(self.uses));
        if prevent_negative {
            self.demand = self.demand.max(0);
        }
    }

    pub fn matches_payment(&self, first: &CraftItemStack, second: &CraftItemStack) -> bool {
        let Some(cost) = self.adjusted_ingredient() else {
            return false;
        };
        let matches = |cost: &CraftItemStack, paid: &CraftItemStack| {
            !paid.is_empty()
                && cost.material() == paid.material()
                && cost.amount() <= paid.amount()
                && cost.patch().iter().all(|(key, change)| match change {
                    ComponentChange::Set(value) => paid.component(key) == Some(value),
                    ComponentChange::Remove => true,
                })
        };
        matches(&cost, first)
            && self
                .ingredients
                .get(1)
                .map_or_else(|| second.is_empty(), |cost| matches(cost, second))
    }

    pub fn trade(
        &mut self,
        first: &mut CraftItemStack,
        second: &mut CraftItemStack,
    ) -> InventoryResult<TradeResult> {
        if self.is_out_of_stock() || !self.matches_payment(first, second) {
            return Err(InventoryError::InvalidTrade);
        }
        let cost = self
            .adjusted_ingredient()
            .ok_or(InventoryError::InvalidTrade)?;
        first.set_amount((first.amount() - cost.amount()) as i32);
        if let Some(cost) = self.ingredients.get(1) {
            second.set_amount((second.amount() - cost.amount()) as i32);
        }
        self.uses = self.uses.wrapping_add(1);
        Ok(TradeResult {
            item: self.result.clone(),
            experience_reward: self.experience_reward,
            villager_experience: self.villager_experience,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TradeResult {
    pub item: CraftItemStack,
    pub experience_reward: bool,
    pub villager_experience: i32,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CraftMerchant(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftMerchantCustom(pub CraftMerchant);

struct MerchantData {
    title: String,
    trader: Option<u64>,
    offers: Vec<CraftMerchantRecipe>,
    custom: bool,
}

#[derive(Default)]
pub(super) struct MerchantStore(BTreeMap<CraftMerchant, MerchantData>);

impl InventoryStore {
    pub fn create_merchant(&mut self, title: Option<String>, custom: bool) -> CraftMerchant {
        let handle = CraftMerchant(next_handle());
        self.merchants.0.insert(
            handle,
            MerchantData {
                title: title.unwrap_or_else(|| "Villager".into()),
                trader: None,
                offers: Vec::new(),
                custom,
            },
        );
        handle
    }
}

impl CraftMerchantCustom {
    pub fn new(store: &mut InventoryStore, title: Option<String>) -> Self {
        Self(store.create_merchant(title, true))
    }
}

impl CraftMerchant {
    fn data(self, store: &InventoryStore) -> InventoryResult<&MerchantData> {
        store
            .merchants
            .0
            .get(&self)
            .ok_or(InventoryError::MissingMerchant)
    }

    fn data_mut(self, store: &mut InventoryStore) -> InventoryResult<&mut MerchantData> {
        store
            .merchants
            .0
            .get_mut(&self)
            .ok_or(InventoryError::MissingMerchant)
    }

    pub fn title(self, store: &InventoryStore) -> InventoryResult<&str> {
        Ok(&self.data(store)?.title)
    }
    pub fn trader(self, store: &InventoryStore) -> InventoryResult<Option<u64>> {
        Ok(self.data(store)?.trader)
    }
    pub fn is_trading(self, store: &InventoryStore) -> InventoryResult<bool> {
        Ok(self.trader(store)?.is_some())
    }
    pub fn shows_progress(self, store: &InventoryStore) -> InventoryResult<bool> {
        Ok(!self.data(store)?.custom)
    }

    pub fn begin_trade(self, store: &mut InventoryStore, player: u64) -> InventoryResult<()> {
        let data = self.data_mut(store)?;
        if data.trader.is_some_and(|trader| trader != player) {
            return Err(InventoryError::AlreadyTrading);
        }
        data.trader = Some(player);
        Ok(())
    }

    pub fn end_trade(self, store: &mut InventoryStore, player: u64) -> InventoryResult<bool> {
        let data = self.data_mut(store)?;
        if data.trader == Some(player) {
            data.trader = None;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn recipes(self, store: &InventoryStore) -> InventoryResult<&[CraftMerchantRecipe]> {
        Ok(&self.data(store)?.offers)
    }

    pub fn recipe(
        self,
        store: &InventoryStore,
        index: usize,
    ) -> InventoryResult<&CraftMerchantRecipe> {
        self.recipes(store)?
            .get(index)
            .ok_or(InventoryError::InvalidTrade)
    }

    pub fn set_recipes(
        self,
        store: &mut InventoryStore,
        offers: Vec<CraftMerchantRecipe>,
    ) -> InventoryResult<()> {
        for offer in &offers {
            offer.validate()?;
        }
        self.data_mut(store)?.offers = offers;
        Ok(())
    }

    pub fn set_recipe(
        self,
        store: &mut InventoryStore,
        index: usize,
        recipe: CraftMerchantRecipe,
    ) -> InventoryResult<()> {
        recipe.validate()?;
        *self
            .data_mut(store)?
            .offers
            .get_mut(index)
            .ok_or(InventoryError::InvalidTrade)? = recipe;
        Ok(())
    }

    pub fn trade(
        self,
        store: &mut InventoryStore,
        player: u64,
        index: usize,
        first: &mut CraftItemStack,
        second: &mut CraftItemStack,
    ) -> InventoryResult<TradeResult> {
        let data = self.data_mut(store)?;
        if data.trader != Some(player) {
            return Err(InventoryError::InvalidTrade);
        }
        data.offers
            .get_mut(index)
            .ok_or(InventoryError::InvalidTrade)?
            .trade(first, second)
    }
}

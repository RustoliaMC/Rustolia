//! Bukkit enchantment event payloads.

use super::{
    Block, Cancellable, EnchantmentOffer, Event, EventKind, EventPayload, Handle, InventoryView,
    ItemStack, Key, PayloadError,
};
use std::collections::BTreeMap;

event!(EnchantItemEvent: super::inventory::InventoryEvent, async = base, cancel = yes(flag), {
    enchanter: Handle,
    table: Block,
    item: ItemStack,
    level: i32,
    enchants: BTreeMap<Key, i32>,
    enchantment_hint: Key,
    level_hint: i32,
    button: i32,
    cancelled: bool,
});
impl EnchantItemEvent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        enchanter: Handle,
        view: InventoryView,
        table: Block,
        item: ItemStack,
        level: i32,
        enchants: BTreeMap<Key, i32>,
        enchantment_hint: Key,
        level_hint: i32,
        button: i32,
    ) -> Self {
        Self {
            base: super::inventory::InventoryEvent::new(view),
            enchanter,
            table,
            item,
            level,
            enchants,
            enchantment_hint,
            level_hint,
            button,
            cancelled: false,
        }
    }
    pub fn enchanter(&self) -> Handle {
        self.enchanter
    }
    pub fn enchant_block(&self) -> Block {
        self.table
    }
    pub fn item(&self) -> &ItemStack {
        &self.item
    }
    pub fn item_mut(&mut self) -> &mut ItemStack {
        &mut self.item
    }
    pub fn set_item(&mut self, value: ItemStack) {
        self.item = value;
    }
    pub fn exp_level_cost(&self) -> i32 {
        self.level
    }
    pub fn enchants_to_add(&self) -> &BTreeMap<Key, i32> {
        &self.enchants
    }
    pub fn enchants_to_add_mut(&mut self) -> &mut BTreeMap<Key, i32> {
        &mut self.enchants
    }
    pub fn enchantment_hint(&self) -> &str {
        &self.enchantment_hint
    }
    pub fn level_hint(&self) -> i32 {
        self.level_hint
    }
    pub fn which_button(&self) -> i32 {
        self.button
    }
    pub fn set_exp_level_cost(&mut self, level: i32) -> Result<(), PayloadError> {
        if level <= 0 {
            return Err(PayloadError::InvalidEnchantCost);
        }
        self.level = level;
        Ok(())
    }
}

event!(PrepareItemEnchantEvent: super::inventory::InventoryEvent, async = base, cancel = yes(flag), {
    enchanter: Handle,
    table: Block,
    item: ItemStack,
    offers: Option<Vec<Option<EnchantmentOffer>>>,
    bonus: i32,
    cancelled: bool,
});
impl PrepareItemEnchantEvent {
    pub fn new(
        enchanter: Handle,
        view: InventoryView,
        table: Block,
        item: ItemStack,
        offers: Option<Vec<Option<EnchantmentOffer>>>,
        bonus: i32,
    ) -> Self {
        Self {
            base: super::inventory::InventoryEvent::new(view),
            enchanter,
            table,
            item,
            offers,
            bonus,
            cancelled: false,
        }
    }
    pub fn enchanter(&self) -> Handle {
        self.enchanter
    }
    pub fn enchant_block(&self) -> Block {
        self.table
    }
    pub fn item(&self) -> &ItemStack {
        &self.item
    }
    pub fn item_mut(&mut self) -> &mut ItemStack {
        &mut self.item
    }
    pub fn offers(&self) -> Option<&[Option<EnchantmentOffer>]> {
        self.offers.as_deref()
    }
    pub fn offers_mut(&mut self) -> Option<&mut [Option<EnchantmentOffer>]> {
        self.offers.as_deref_mut()
    }
    pub fn enchantment_bonus(&self) -> i32 {
        self.bonus
    }
    pub fn exp_level_costs_offered(&self) -> Option<Vec<i32>> {
        self.offers.as_ref().map(|offers| {
            offers
                .iter()
                .map(|offer| offer.as_ref().map_or(0, |offer| offer.cost))
                .collect()
        })
    }
}

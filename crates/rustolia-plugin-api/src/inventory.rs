// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Result,
    pdc::{NamespacedKey, PersistentDataContainer},
    text::Component,
};
#[derive(Clone, Debug)]
pub struct ItemStack {
    pub material: NamespacedKey,
    pub count: u32,
    pub display_name: Option<Component>,
    pub lore: Vec<Component>,
    pub custom_model_data: Option<i32>,
    pub enchantments: Vec<(NamespacedKey, u32)>,
    pub data: PersistentDataContainer,
}
#[derive(Clone, Debug)]
pub struct Inventory(pub Vec<Option<ItemStack>>);
impl Inventory {
    pub fn get_slot(&self, index: usize) -> Result<Option<&ItemStack>> {
        self.0
            .get(index)
            .map(Option::as_ref)
            .ok_or_else(|| "invalid slot".into())
    }
    pub fn set_slot(&mut self, index: usize, item: Option<ItemStack>) -> Result {
        *self.0.get_mut(index).ok_or("invalid slot")? = item;
        Ok(())
    }
}

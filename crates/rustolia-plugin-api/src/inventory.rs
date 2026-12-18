// SPDX-License-Identifier: GPL-3.0-only
pub use crate::PotionEffect;
use crate::{
    Result, Uuid,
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
    pub damage: Option<i32>,
    pub unbreakable: bool,
    pub dye_color: Option<u32>,
    pub potion_type: Option<NamespacedKey>,
    pub potion_color: Option<u32>,
    pub potion_effects: Vec<PotionEffect>,
    pub hide_flags: Vec<String>,
    pub data: PersistentDataContainer,
}
impl ItemStack {
    pub fn new(material: NamespacedKey, count: u32) -> Self {
        Self {
            material,
            count,
            display_name: None,
            lore: Vec::new(),
            custom_model_data: None,
            enchantments: Vec::new(),
            damage: None,
            unbreakable: false,
            dye_color: None,
            potion_type: None,
            potion_color: None,
            potion_effects: Vec::new(),
            hide_flags: Vec::new(),
            data: PersistentDataContainer::default(),
        }
    }
}
/// An open or host-owned inventory. `id` is the handle used by slot calls.
#[derive(Clone, Debug)]
pub struct InventoryView {
    pub id: u64,
    pub title: Component,
    pub size: u32,
    pub viewers: Vec<Uuid>,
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

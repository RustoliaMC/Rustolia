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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum EquipmentSlot {
    MainHand,
    OffHand,
    Boots,
    Leggings,
    Chestplate,
    Helmet,
}
/// Equipment drop probabilities, in the same slot order as live mob equipment.
#[derive(Clone, Debug)]
pub struct EntityEquipment {
    chances: [f32; 6],
}
impl Default for EntityEquipment {
    fn default() -> Self {
        Self {
            chances: [0.085; 6],
        }
    }
}
macro_rules! slots {
    ($($slot:ident: $get:ident, $set:ident;)*) => {
        impl EntityEquipment {
            $(pub fn $get(&self)->f32 { self.drop_chance(EquipmentSlot::$slot) }
            pub fn $set(&mut self,chance:f32)->Result {self.set_drop_chance(EquipmentSlot::$slot,chance)})*
        }
    };
}
slots! {
    MainHand: main_hand_drop_chance, set_main_hand_drop_chance;
    OffHand: off_hand_drop_chance, set_off_hand_drop_chance;
    Helmet: helmet_drop_chance, set_helmet_drop_chance;
    Chestplate: chestplate_drop_chance, set_chestplate_drop_chance;
    Leggings: leggings_drop_chance, set_leggings_drop_chance;
    Boots: boots_drop_chance, set_boots_drop_chance;
}
impl EntityEquipment {
    pub fn drop_chance(&self, slot: EquipmentSlot) -> f32 {
        self.chances[slot as usize]
    }
    pub fn set_drop_chance(&mut self, slot: EquipmentSlot, chance: f32) -> Result {
        if !(0.0..=1.0).contains(&chance) {
            return Err("drop chance must be between zero and one".into());
        }
        self.chances[slot as usize] = chance;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ItemFactory;
impl ItemFactory {
    pub fn create_item_stack(material: NamespacedKey, count: u32) -> Result<ItemStack> {
        if count == 0 || count > 99 || material.key == "air" {
            return Err("invalid item or stack size".into());
        }
        NamespacedKey::new(&material.namespace, &material.key)?;
        Ok(ItemStack::new(material, count))
    }
    /// Metadata lives directly on ItemStack. Return an independent single item.
    pub fn get_item_meta(stack: &ItemStack) -> ItemStack {
        ItemStack {
            count: 1,
            ..stack.clone()
        }
    }
    pub const fn default_leather_color() -> u32 {
        0xa06540
    }
    pub fn spawn_egg(entity: &NamespacedKey) -> Result<ItemStack> {
        Self::create_item_stack(
            NamespacedKey::new(&entity.namespace, &format!("{}_spawn_egg", entity.key))?,
            1,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slot_updates_are_independent_and_checked() {
        use EquipmentSlot::*;
        let mut equipment = EntityEquipment::default();
        equipment.set_helmet_drop_chance(0.).unwrap();
        equipment.set_chestplate_drop_chance(0.1).unwrap();
        equipment.set_leggings_drop_chance(0.2).unwrap();
        equipment.set_boots_drop_chance(0.3).unwrap();
        equipment.set_main_hand_drop_chance(0.4).unwrap();
        equipment.set_off_hand_drop_chance(1.).unwrap();
        assert_eq!(
            [Helmet, Chestplate, Leggings, Boots, MainHand, OffHand]
                .map(|s| equipment.drop_chance(s)),
            [0., 0.1, 0.2, 0.3, 0.4, 1.]
        );
        for bad in [-0.1, 1.1, f32::NAN] {
            assert!(equipment.set_drop_chance(Helmet, bad).is_err());
        }
        assert_eq!(equipment.helmet_drop_chance(), 0.);
    }
    #[test]
    fn item_factory_preserves_metadata() {
        let key = NamespacedKey::new("minecraft", "sheep").unwrap();
        assert!(ItemFactory::create_item_stack(key.clone(), 0).is_err());
        let mut stack = ItemFactory::spawn_egg(&key).unwrap();
        stack.count = 3;
        stack.unbreakable = true;
        let meta = ItemFactory::get_item_meta(&stack);
        assert_eq!(meta.material.key, "sheep_spawn_egg");
        assert!(meta.unbreakable);
        assert_eq!((stack.count, meta.count), (3, 1));
        assert_eq!(ItemFactory::default_leather_color(), 0xa06540);
    }
}

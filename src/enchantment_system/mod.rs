//! Data-driven item enchantments and enchanting rolls.

mod codec;
mod components;
mod conditional;
mod definition;
pub mod effects;
mod helper;
mod item;
pub(crate) mod item_context;
mod level_value;
pub mod providers;
mod registry;

pub use codec::HolderLookup;
pub use components::{ChargingSounds, EffectComponent, EnchantmentEffectComponents};
pub use conditional::{
    ConditionalEffect, EffectRequirements, EnchantmentLootContext, EnchantmentLootRuntime,
    EnchantmentTarget, TargetedConditionalEffect,
};
pub use definition::{
    ActiveLocationEffects, Cost, Enchantment, EnchantmentDefinition, EquipmentSlot,
};
pub use helper::EnchantmentHelper;
pub use item::{
    Enchantable, EnchantedItemInUse, EnchantmentInstance, ItemEnchantments, Repairable,
};
pub use level_value::LevelBasedValue;
pub use registry::{EnchantmentRegistry, Enchantments};

#[cfg(test)]
mod tests;

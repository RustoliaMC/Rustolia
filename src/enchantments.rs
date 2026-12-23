//! 26.3 uses a flat identifier-to-level map for both active enchantments
//! and the separate, inactive enchantments on an enchanted book.
pub mod command;
mod mending;
pub(crate) use mending::{MendDecision, mend_with, repair_stack};
pub use mending::{Mending, mend};
mod passives;
use crate::enchantment_system::{
    EnchantmentEffectComponents as Effects, ItemEnchantments, item_context,
};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
pub use passives::Passives;
use std::borrow::Cow;
use std::io;

pub(crate) const ACTIVE: &str = "minecraft:enchantments";
pub(crate) const STORED: &str = "minecraft:stored_enchantments";
pub(crate) const REGISTRY: &str = "minecraft:enchantment";

fn qualified(name: &str) -> Cow<'_, str> {
    if name.contains(':') {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("minecraft:{name}"))
    }
}

pub(crate) fn valid_levels(levels: &Compound, registry: Option<&RegistrySnapshot>) -> bool {
    levels.iter().all(|(name, level)| {
        let name = name.to_string_lossy();
        matches!(level, Tag::Int(1..=255))
            && match registry {
                Some(registry) => registry.id(REGISTRY, &name).is_some(),
                None => crate::data_core::Identifier::parse(&name)
                    .is_ok_and(|id| id.to_string() == name),
            }
    })
}

impl Item {
    /// An absent enchantment has level zero. Stored enchantments never
    /// contribute to an equipped item's effects.
    pub fn enchantment(&self, name: &str) -> u8 {
        self.level(ACTIVE, name)
    }

    pub fn stored_enchantment(&self, name: &str) -> u8 {
        self.level(STORED, name)
    }

    fn level(&self, component: &str, name: &str) -> u8 {
        if !self.has_components() {
            return 0;
        }
        let Some(Tag::Compound(levels)) = self.components().get(component) else {
            return 0;
        };
        match levels.get(&qualified(name)) {
            Some(Tag::Int(n @ 1..=255)) => *n as u8,
            _ => 0,
        }
    }

    /// Zero removes a level. This is a component setter, so like the Java
    /// mutable map it does not enforce enchanting-table compatibility.
    pub fn set_enchantment(
        &mut self,
        name: &str,
        level: u8,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.set_level(ACTIVE, name, level, registry)
    }

    pub fn set_stored_enchantment(
        &mut self,
        name: &str,
        level: u8,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.id != "minecraft:enchanted_book" {
            return Err(invalid("expected enchanted book"));
        }
        self.set_level(STORED, name, level, registry)
    }

    fn set_level(
        &mut self,
        component: &str,
        name: &str,
        level: u8,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let name = qualified(name);
        if registry.id(REGISTRY, &name).is_none() {
            return Err(invalid("unknown enchantment"));
        }
        let mut levels = match self.components().get(component) {
            None => ItemEnchantments::default(),
            Some(tag @ Tag::Compound(old)) if valid_levels(old, Some(registry)) => {
                ItemEnchantments::from_nbt(tag)?
            }
            _ => return Err(invalid("unsupported enchantment map")),
        };
        levels.set(&name, level.into())?;
        self.set_levels(component, levels.to_nbt());
        Ok(())
    }
}

/// EnchantmentHelper.processDurabilityChange on tools and other items
/// outside the armor_enchantable tag. Call only for positive damage.
pub fn tool_wear(item: &Item, amount: u32, random: &mut impl RandomSource) -> u32 {
    wear(item, amount, false, random)
}

/// Process durability against the active enchantment definitions and item
/// tags, including requirements such as matching an armor item.
pub fn tool_wear_with_registry(
    item: &Item,
    amount: u32,
    registry: &RegistrySnapshot,
    random: &mut impl RandomSource,
) -> io::Result<u32> {
    if item.unbreakable() || amount == 0 {
        return Ok(0);
    }
    let levels = ItemEnchantments::active(item.components())?;
    if levels.is_empty() {
        return Ok(amount);
    }
    let definitions = registry.enchantment_definitions()?;
    if !crate::enchantment_system::EnchantmentHelper::has_effect(
        &levels,
        None,
        &definitions,
        Effects::ITEM_DAMAGE,
    ) {
        return Ok(amount);
    }
    Ok(item_context::modify(
        item,
        &levels,
        registry,
        &definitions,
        Effects::ITEM_DAMAGE,
        random,
        amount.min(i32::MAX as u32) as f32,
    )
    .max(0.) as u32)
}

pub(crate) fn wear(item: &Item, amount: u32, armor: bool, random: &mut impl RandomSource) -> u32 {
    if item.unbreakable() {
        return 0;
    }
    let level = item.enchantment("minecraft:unbreaking");
    if level == 0 || amount == 0 {
        return amount;
    }
    let level = f32::from(level);
    let p = if armor {
        2. * level / (10. + (level - 1.) * 5.)
    } else {
        level / (level + 1.)
    };
    // RemoveBinomial directly samples small changes. Large balanced changes
    // use a Gaussian approximation, consuming one cached Java Gaussian.
    let n = amount.min(i32::MAX as u32) as f32;
    let drop = if n <= 128. || n * p < 20. || n * (1. - p) < 20. {
        (0..n as u32).filter(|_| random.next_float() < p).count() as i32
    } else {
        let mean = f64::from((n * p).floor());
        let sigma = f64::from(n * p * (1. - p)).sqrt();
        let roll = (mean + random.next_gaussian() * sigma + 0.5).floor();
        (roll as i32).clamp(0, n as i32)
    };
    (n - drop as f32) as i32 as u32
}

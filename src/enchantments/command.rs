//! Canvas EnchantCommand. The level check precedes per-target handling,
//! even when the selected entity has no main-hand stack.
#[cfg(test)]
mod comparison;

use super::{Item, REGISTRY, RegistrySnapshot, qualified};
use crate::anvil::Anvils;
use crate::config::EnchantCommand;
use crate::menu;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Level(i32),
    Itemless,
    Incompatible(String),
    /// An invalid identifier, negative level or unrepresentable stack.
    Invalid,
}

/// Enchantment.getFullname uses the vanilla maximum even with uncapping.
pub fn vanilla_max_level(tables: &Anvils, id: &str) -> Option<i32> {
    tables.enchantment_max(&qualified(id)).map(i32::from)
}

pub fn max_level(tables: &Anvils, settings: &EnchantCommand, id: &str) -> Option<i32> {
    let max = vanilla_max_level(tables, id)?;
    Some(if settings.uncap_max_level { 255 } else { max })
}

/// VanillaEnchantmentTagsProvider's curse tag.
pub fn is_curse(id: &str) -> bool {
    matches!(
        qualified(id).as_ref(),
        "minecraft:binding_curse" | "minecraft:vanishing_curse"
    )
}

/// Apply one command target atomically. Success includes accepted upgrades
/// that leave the stack unchanged, as in ItemEnchantments.Mutable.upgrade.
pub fn apply(
    tables: &Anvils,
    registry: &RegistrySnapshot,
    settings: &EnchantCommand,
    item: Option<&mut Item>,
    id: &str,
    level: i32,
) -> Result<(), Error> {
    let id = qualified(id);
    let max = max_level(tables, settings, &id).ok_or(Error::Invalid)?;
    if level < 0 || registry.id(REGISTRY, &id).is_none() {
        return Err(Error::Invalid);
    }
    if level > max {
        return Err(Error::Level(max));
    }
    let item = item
        .filter(|i| i.count != 0 && i.id != "minecraft:air")
        .ok_or(Error::Itemless)?;
    menu::metadata(registry, item).map_err(|_| Error::Invalid)?;
    let target = tables.enchantment_target(item, &id).ok_or(Error::Invalid)?;
    if (!settings.allow_enchants_on_unsupported_items && !target.accepts)
        || (!settings.allow_enchanting_with_incompatible_enchants && !target.compatible)
    {
        return Err(Error::Incompatible(
            tables.hover_name(item).ok_or(Error::Invalid)?,
        ));
    }
    // EnchantmentHelper.updateEnchantments skips missing components.
    // Zero does not remove an enchantment, and lower levels never replace it.
    let level = level as u8;
    if !target.stores || level <= target.current {
        return Ok(());
    }
    if item.id == "minecraft:enchanted_book" {
        item.set_stored_enchantment(&id, level, registry)
    } else {
        item.set_enchantment(&id, level, registry)
    }
    .map_err(|_| Error::Invalid)
}

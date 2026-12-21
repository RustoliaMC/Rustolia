//! Canvas EnchantCommand. The level check precedes per-target handling,
//! even when the selected entity has no main-hand stack.
#[cfg(test)]
mod comparison;

use super::{ACTIVE, Item, REGISTRY, RegistrySnapshot, STORED, qualified};
use crate::anvil::Anvils;
use crate::components::predicates::RegistryContext;
use crate::config::EnchantCommand;
use crate::enchantment_system::{Enchantment, EnchantmentRegistry, ItemEnchantments};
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
    let definitions = registry
        .enchantment_definitions()
        .map_err(|_| Error::Invalid)?;
    apply_with_definitions(tables, registry, &definitions, settings, item, id, level)
}

pub(crate) fn apply_with_definitions(
    tables: &Anvils,
    registry: &RegistrySnapshot,
    definitions: &EnchantmentRegistry,
    settings: &EnchantCommand,
    item: Option<&mut Item>,
    id: &str,
    level: i32,
) -> Result<(), Error> {
    let id = qualified(id);
    let definition = definitions.get(&id);
    let max = definition
        .map_or_else(
            || max_level(tables, settings, &id),
            |definition| {
                Some(if settings.uncap_max_level {
                    Enchantment::MAX_LEVEL
                } else {
                    definition.max_level()
                })
            },
        )
        .ok_or(Error::Invalid)?;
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
    let stored = item.id == "minecraft:enchanted_book";
    let component = if stored { STORED } else { ACTIVE };
    let (stores, accepts, compatible, current) = if let Some(definition) = definition {
        let tags = RegistryContext {
            registry,
            brewing: None,
            prototypes: &|_| None,
        };
        let levels = item
            .components()
            .get(component)
            .map(ItemEnchantments::from_nbt)
            .transpose()
            .map_err(|_| Error::Invalid)?
            .unwrap_or_default();
        let current = levels.level(&id);
        let stores = tables
            .enchantment_target(item, crate::enchantment_system::Enchantments::PROTECTION)
            .is_some_and(|target| target.stores)
            || item.components().get(component).is_some();
        let compatible = current == 0
            && levels.iter().all(|(other, _)| {
                definitions.get(other).is_none_or(|other_definition| {
                    Enchantment::are_compatible((&id, definition), (other, other_definition), &tags)
                })
            });
        (
            stores,
            definition.is_supported_item(&item.id, &tags),
            compatible,
            current,
        )
    } else {
        let target = tables.enchantment_target(item, &id).ok_or(Error::Invalid)?;
        (
            target.stores,
            target.accepts,
            target.compatible,
            target.current,
        )
    };
    if (!settings.allow_enchants_on_unsupported_items && !accepts)
        || (!settings.allow_enchanting_with_incompatible_enchants && !compatible)
    {
        return Err(Error::Incompatible(
            tables.hover_name(item).ok_or(Error::Invalid)?,
        ));
    }
    // EnchantmentHelper.updateEnchantments skips missing components.
    // Zero does not remove an enchantment, and lower levels never replace it.
    let level = level as u8;
    if !stores || level <= current {
        return Ok(());
    }
    if stored {
        item.set_stored_enchantment(&id, level, registry)
    } else {
        item.set_enchantment(&id, level, registry)
    }
    .map_err(|_| Error::Invalid)
}

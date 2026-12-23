//! ExperienceOrb.repairPlayerItems, run separately for each touching orb.
use super::passives::equipment;
use crate::enchantment_system::{
    EnchantmentEffectComponents as Effects, EnchantmentHelper, ItemEnchantments, item_context,
};
use crate::menu::{self, Inventory};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mending {
    pub remaining: i32,
    /// Inventory slot indices in the order that repair events would fire.
    pub changed: Vec<usize>,
}

/// Validate all candidates before advancing the random stream or editing
/// gear. Only equipped, damaged, actively enchanted stacks are candidates.
pub fn mend(
    inventory: &mut Inventory,
    selected: usize,
    xp: i32,
    registry: &RegistrySnapshot,
    random: &mut impl RandomSource,
) -> io::Result<Mending> {
    mend_with(
        inventory,
        selected,
        xp,
        registry,
        random,
        |_, _, repair, _| Ok(MendDecision { repair: Some(repair), item: None }),
    )
}

pub(crate) struct MendDecision {
    pub repair: Option<i32>,
    pub item: Option<Option<Item>>,
}

/// Notify before each candidate repair. A veto grants
/// the remaining points to the player. The supplied cost is advisory, as
/// Canvas recomputes it using the listener's final repair amount.
pub(crate) fn mend_with(
    inventory: &mut Inventory,
    selected: usize,
    xp: i32,
    registry: &RegistrySnapshot,
    random: &mut impl RandomSource,
    mut notify: impl FnMut(&Inventory, usize, i32, i32) -> io::Result<MendDecision>,
) -> io::Result<Mending> {
    if selected >= 9 || xp < 0 {
        return Err(invalid("invalid Mending slot or award"));
    }
    let mut result = Mending {
        remaining: xp,
        changed: Vec::new(),
    };
    if xp == 0 {
        return Ok(result);
    }
    let (mut eligible, definitions) = candidates(inventory, selected, registry)?;
    let Some(definitions) = definitions else {
        return Ok(result);
    };
    let mut edits = 0;
    while result.remaining > 0 && !eligible.is_empty() {
        let index = random.next_bounded(eligible.len() as i32) as usize;
        let (slot, ref levels) = eligible[index];
        let item = inventory[slot].as_ref().unwrap();
        let damage = item.damage() as i32;
        let possible = item_context::modify(
            item,
            levels,
            registry,
            &definitions,
            Effects::REPAIR_WITH_XP,
            random,
            result.remaining as f32,
        ) as i32;
        if possible <= 0 {
            eligible.remove(index);
            continue;
        }
        // A fractional XP cost is truncated and can leave points for
        // another equipped item.
        let proposed = possible.min(damage);
        // Widen before multiplication to avoid awarding extra XP for a
        // plugin-sized orb whose amount would overflow Java's int product.
        let cost = |n| {
            (i64::from(n) * i64::from(result.remaining) / i64::from(possible))
                .min(i64::from(result.remaining)) as i32
        };
        let decision = notify(inventory, slot, proposed, cost(proposed))?;
        let before = inventory[slot].clone();
        let edited = decision.item.is_some();
        if let Some(item) = decision.item {
            inventory[slot] = item;
        }
        if let Some(repair) = decision.repair
            && let Some(item) = &mut inventory[slot]
        {
            repair_stack(item, repair, registry)?;
        }
        if inventory[slot] != before && !result.changed.contains(&slot) {
            result.changed.push(slot);
        }
        let Some(repaired) = decision.repair else {
            break;
        };
        if repaired <= 0 {
            result.remaining = 0;
            break;
        }
        let spent = cost(repaired);
        result.remaining -= spent;
        if edited {
            edits += 1;
            // A listener can keep restoring damage after a zero-cost repair.
            if edits >= 128 || (spent == 0 && inventory[slot] == before) {
                break;
            }
            eligible = candidates(inventory, selected, registry)?.0;
        } else if inventory[slot].as_ref().is_none_or(|item| item.damage() == 0) {
            eligible.remove(index);
        }
    }
    Ok(result)
}

pub(crate) fn repair_stack(item: &mut Item, repair: i32, registry: &RegistrySnapshot) -> io::Result<()> {
    let max_damage = menu::metadata(registry, item)?.max_damage as i32;
    if max_damage != 0 {
        let damage = item.damage() as i32;
        let next = damage.wrapping_sub(repair).clamp(0, max_damage);
        if next != damage {
            item.set_damage(next as u32)?;
        }
    }
    Ok(())
}

fn candidates(
    inventory: &Inventory,
    selected: usize,
    registry: &RegistrySnapshot,
) -> io::Result<(Vec<(usize, ItemEnchantments)>, Option<crate::enchantment_system::EnchantmentRegistry>)> {
    let mut candidates = Vec::new();
    let mut definitions = None;
    // EnchantmentHelper.getRandomItemWith uses EquipmentSlot.VALUES order.
    for (equipment_slot, slot) in equipment(selected) {
        let Some(item) = &inventory[slot] else {
            continue;
        };
        if item.unbreakable() || item.damage() == 0 {
            continue;
        }
        let levels = ItemEnchantments::active(item.components())?;
        if levels.is_empty() {
            continue;
        }
        if definitions.is_none() {
            definitions = Some(registry.enchantment_definitions()?);
        }
        if !EnchantmentHelper::has_effect(
            &levels,
            Some(equipment_slot),
            definitions.as_ref().unwrap(),
            Effects::REPAIR_WITH_XP,
        ) {
            continue;
        }
        let meta = item
            .metadata(registry)
            .ok_or_else(|| invalid("missing Mending item metadata"))?;
        if !meta.enabled
            || item.count != 1
            || item.damage() > meta.max_damage
            || !menu::supported_with_registry(item, registry)
        {
            return Err(invalid("invalid Mending candidate"));
        }
        candidates.push((slot, levels));
    }
    Ok((candidates, definitions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;

    #[test]
    #[ignore = "requires vanilla registry snapshot"]
    fn a_listener_can_shorten_or_veto_repeated_repairs_on_the_same_slot() {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let mut rng = LegacyRandomSource::new(10);
        let mut tool = Item::new("iron_pickaxe", 1).unwrap();
        tool.set_damage(5).unwrap();
        tool.set_enchantment("mending", 1, &registry).unwrap();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        inventory[40] = Some(tool);
        let mut observed = vec![];
        let outcome = mend_with(
            &mut inventory,
            0,
            7,
            &registry,
            &mut rng,
            |items, slot, repair, cost| {
                let damage = items[slot].as_ref().unwrap().damage();
                observed.push((slot, damage, repair, cost));
                Ok(MendDecision {
                    repair: match damage {
                        5 => Some(2),
                        3 => Some(1),
                        _ => None,
                    },
                    item: None,
                })
            },
        )
        .unwrap();
        assert_eq!(observed, [(40, 5, 5, 2), (40, 3, 3, 1), (40, 2, 2, 1)]);
        assert_eq!(outcome.remaining, 6);
        assert_eq!(outcome.changed, [40]);
        let no_repair = mend_with(&mut inventory, 0, 7, &registry, &mut rng, |_, _, _, _| {
            Ok(MendDecision { repair: Some(0), item: None })
        })
        .unwrap();
        assert_eq!(no_repair.remaining, 0);
        assert!(no_repair.changed.is_empty());
        assert_eq!(inventory[40].as_ref().unwrap().damage(), 2);
    }
}

#[cfg(test)]
#[test]
fn mending_repairs_the_edited_stack_and_keeps_edits_on_veto() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut tool = Item::new("iron_pickaxe", 1)?;
    tool.set_damage(20)?;
    tool.set_enchantment("mending", 1, &registry)?;
    let mut replacement = tool.clone();
    replacement.set_damage(6)?;
    let mut inventory = std::array::from_fn(|_| None);
    let mut rng = LegacyRandomSource::new(10);
    inventory[0] = Some(tool.clone());
    let result = mend_with(&mut inventory, 0, 4, &registry, &mut rng, |_, slot, _, _| {
        assert_eq!(slot, 0);
        Ok(MendDecision { repair: Some(8), item: Some(Some(replacement.clone())) })
    })?;
    assert_eq!(result.changed, [0]);
    assert_eq!(result.remaining, 0);
    assert_eq!(inventory[0].as_ref().unwrap().damage(), 0);

    inventory[0] = Some(tool);
    let result = mend_with(&mut inventory, 0, 4, &registry, &mut rng, |_, _, _, _| {
        Ok(MendDecision { repair: None, item: Some(Some(replacement.clone())) })
    })?;
    assert_eq!(result.changed, [0]);
    assert_eq!(result.remaining, 4);
    assert_eq!(inventory[0], Some(replacement));
    Ok(())
}

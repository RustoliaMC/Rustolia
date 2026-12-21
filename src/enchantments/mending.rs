//! ExperienceOrb.repairPlayerItems, run separately for each touching orb.
use super::passives::equipment;
use crate::enchantment_system::{
    EnchantmentEffectComponents as Effects, EnchantmentHelper, ItemEnchantments, item_context,
};
use crate::menu::{self, Inventory};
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
        |_, _, repair, _| Ok(Some(repair)),
    )
}

/// Notify before each candidate repair. None vetoes this repair and grants
/// the remaining points to the player. The supplied cost is advisory, as
/// Canvas recomputes it using the listener's final repair amount.
pub(crate) fn mend_with(
    inventory: &mut Inventory,
    selected: usize,
    xp: i32,
    registry: &RegistrySnapshot,
    random: &mut impl RandomSource,
    mut notify: impl FnMut(&Inventory, usize, i32, i32) -> io::Result<Option<i32>>,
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
        candidates.push((slot, meta.max_damage, levels));
    }
    let Some(definitions) = definitions else {
        return Ok(result);
    };
    while result.remaining > 0 && !candidates.is_empty() {
        let index = random.next_bounded(candidates.len() as i32) as usize;
        let (slot, max_damage, ref levels) = candidates[index];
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
            candidates.remove(index);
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
        let Some(repaired) = notify(inventory, slot, proposed, cost(proposed))? else {
            break;
        };
        let next = damage.wrapping_sub(repaired).clamp(0, max_damage as i32);
        if next != damage {
            inventory[slot].as_mut().unwrap().set_damage(next as u32)?;
            if !result.changed.contains(&slot) {
                result.changed.push(slot);
            }
        }
        if repaired <= 0 {
            // A completed zero repair consumes the award. A cancelled one
            // above does not. This also terminates negative adjustments.
            result.remaining = 0;
            break;
        }
        result.remaining -= cost(repaired);
        // A reduced repair may leave the same item eligible for another
        // event, including when a one-point repair was free.
        if next == 0 {
            candidates.remove(index);
        }
    }
    Ok(result)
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
                Ok(match damage {
                    5 => Some(2),
                    3 => Some(1),
                    _ => None,
                })
            },
        )
        .unwrap();
        assert_eq!(observed, [(40, 5, 5, 2), (40, 3, 3, 1), (40, 2, 2, 1)]);
        assert_eq!(outcome.remaining, 6);
        assert_eq!(outcome.changed, [40]);
        let no_repair = mend_with(&mut inventory, 0, 7, &registry, &mut rng, |_, _, _, _| {
            Ok(Some(0))
        })
        .unwrap();
        assert_eq!(no_repair.remaining, 0);
        assert!(no_repair.changed.is_empty());
        assert_eq!(inventory[40].as_ref().unwrap().damage(), 2);
    }
}

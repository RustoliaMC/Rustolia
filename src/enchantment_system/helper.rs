use super::{
    Enchantable, Enchantment, EnchantmentInstance, EnchantmentLootContext, EnchantmentRegistry,
    EquipmentSlot, HolderLookup, ItemEnchantments,
    codec::{self, java_round},
    components::EffectComponent,
    definition::slot_group_name,
    effects::AttributeModifier,
};
use crate::{
    components::{DataComponentGetter, predicates::EquipmentSlotGroup},
    player_data::Item,
    random::RandomSource,
};
use std::io;

pub struct EnchantmentHelper;

impl EnchantmentHelper {
    pub fn get_enchantment_cost(
        random: &mut impl RandomSource,
        slot: i32,
        bookcases: i32,
        enchantable: Option<Enchantable>,
    ) -> i32 {
        if enchantable.is_none() {
            return 0;
        }
        let bookcases = bookcases.min(15);
        let selected =
            random.next_bounded(8) + 1 + (bookcases >> 1) + random.next_bounded(bookcases + 1);
        match slot {
            0 => (selected / 3).max(1),
            1 => selected * 2 / 3 + 1,
            _ => selected.max(bookcases * 2),
        }
    }

    pub fn available_results<'a>(
        cost: i32,
        item: &Item,
        source: impl IntoIterator<Item = (&'a str, &'a Enchantment)>,
        tags: &impl HolderLookup,
    ) -> Vec<EnchantmentInstance> {
        let book = item.id == "minecraft:book";
        source
            .into_iter()
            .filter_map(|(id, enchantment)| {
                if !book && !enchantment.is_primary_item(&item.id, tags) {
                    return None;
                }
                (enchantment.min_level()..=enchantment.max_level())
                    .rev()
                    .find(|&level| {
                        enchantment.min_cost(level) <= cost && cost <= enchantment.max_cost(level)
                    })
                    .map(|level| EnchantmentInstance {
                        enchantment: id.to_owned(),
                        level,
                    })
            })
            .collect()
    }

    pub fn select_enchantment<'a>(
        random: &mut impl RandomSource,
        item: &Item,
        enchantable: Option<Enchantable>,
        cost: i32,
        source: impl IntoIterator<Item = (&'a str, &'a Enchantment)>,
        tags: &impl HolderLookup,
    ) -> Vec<EnchantmentInstance> {
        let Some(enchantable) = enchantable else {
            return Vec::new();
        };
        let bound = enchantable.value() / 4 + 1;
        let cost = cost.wrapping_add(1 + random.next_bounded(bound) + random.next_bounded(bound));
        let span = (random.next_float() + random.next_float() - 1.0) * 0.15;
        let mut cost = java_round(cost as f32 + cost as f32 * span).max(1);
        let source: Vec<_> = source.into_iter().collect();
        let mut candidates = Self::available_results(cost, item, source.iter().copied(), tags);
        let definition = |id: &str| source.iter().find(|(key, _)| *key == id).unwrap().1;
        let mut results = Vec::new();
        if let Some(first) = weighted(random, &candidates, |id| definition(id).weight()) {
            results.push(first.clone());
            while random.next_bounded(50) <= cost {
                let last = results.last().unwrap();
                candidates.retain(|candidate| {
                    Enchantment::are_compatible(
                        (&last.enchantment, definition(&last.enchantment)),
                        (&candidate.enchantment, definition(&candidate.enchantment)),
                        tags,
                    )
                });
                let Some(next) = weighted(random, &candidates, |id| definition(id).weight()) else {
                    break;
                };
                results.push(next.clone());
                cost /= 2;
            }
        }
        results
    }

    pub fn filter_compatible(
        choices: &mut Vec<EnchantmentInstance>,
        target: &EnchantmentInstance,
        registry: &EnchantmentRegistry,
        tags: &impl HolderLookup,
    ) {
        choices.retain(|candidate| {
            Self::is_compatible(
                [candidate.enchantment.as_str()],
                &target.enchantment,
                registry,
                tags,
            )
        });
    }

    pub fn is_compatible<'a>(
        existing: impl IntoIterator<Item = &'a str>,
        target: &str,
        registry: &EnchantmentRegistry,
        tags: &impl HolderLookup,
    ) -> bool {
        let Ok(target) = codec::identifier(target) else {
            return false;
        };
        let Some(definition) = registry.get(&target) else {
            return false;
        };
        existing.into_iter().all(|id| {
            codec::identifier(id).ok().is_some_and(|id| {
                registry.get(&id).is_some_and(|other| {
                    Enchantment::are_compatible((&id, other), (&target, definition), tags)
                })
            })
        })
    }

    pub fn enchant_item<'a>(
        random: &mut impl RandomSource,
        mut item: Item,
        enchantable: Option<Enchantable>,
        cost: i32,
        source: impl IntoIterator<Item = (&'a str, &'a Enchantment)>,
        tags: &impl HolderLookup,
    ) -> io::Result<Item> {
        let selected = Self::select_enchantment(random, &item, enchantable, cost, source, tags);
        if item.id == "minecraft:book" {
            item = Item::new("minecraft:enchanted_book", 1)?;
        }
        if !selected.is_empty() {
            let mut levels = ItemEnchantments::for_crafting(&item, item.components())?;
            for choice in selected {
                levels.upgrade(&choice.enchantment, choice.level)?;
            }
            levels.set_on(&mut item);
        }
        Ok(item)
    }

    pub fn create_book(choice: &EnchantmentInstance) -> io::Result<Item> {
        let mut item = Item::new("minecraft:enchanted_book", 1)?;
        let mut levels = ItemEnchantments::default();
        levels.upgrade(&choice.enchantment, choice.level)?;
        levels.set_on(&mut item);
        Ok(item)
    }

    pub fn can_store_enchantments(item: &Item, components: &dyn DataComponentGetter) -> bool {
        components
            .get(ItemEnchantments::component_key(item))
            .is_some()
    }

    /// `current` should come from the effective component map, including
    /// the prototype when present.
    pub fn update_enchantments(
        item: &mut Item,
        current: Option<ItemEnchantments>,
        create_if_missing: bool,
        update: impl FnOnce(&Item, &mut ItemEnchantments) -> io::Result<()>,
    ) -> io::Result<ItemEnchantments> {
        if current.is_none() && !create_if_missing {
            return Ok(ItemEnchantments::default());
        }
        let mut levels = current.unwrap_or_default();
        update(item, &mut levels)?;
        levels.set_on(item);
        Ok(levels)
    }

    pub fn for_each(
        levels: &ItemEnchantments,
        slot: Option<EquipmentSlot>,
        registry: &EnchantmentRegistry,
        mut visitor: impl FnMut(&str, &Enchantment, i32),
    ) {
        for (id, level) in levels.iter() {
            if level > 0
                && let Some(enchantment) = registry
                    .get(id)
                    .filter(|enchantment| slot.is_none_or(|slot| enchantment.matching_slot(slot)))
            {
                visitor(id, enchantment, i32::from(level));
            }
        }
    }

    /// Unit effects query the active component on the stack. Pass an
    /// equipment slot for slot-filtered queries, or None for a stack check.
    pub fn has_item_effect(
        item: &Item,
        slot: Option<EquipmentSlot>,
        registry: &EnchantmentRegistry,
        component: &str,
    ) -> io::Result<bool> {
        let levels = ItemEnchantments::active(item.components())?;
        Ok(Self::has_effect(&levels, slot, registry, component))
    }

    pub(crate) fn has_effect(
        levels: &ItemEnchantments,
        slot: Option<EquipmentSlot>,
        registry: &EnchantmentRegistry,
        component: &str,
    ) -> bool {
        let mut found = false;
        Self::for_each(levels, slot, registry, |_, enchantment, _| {
            found |= enchantment.effects.get(component).is_some();
        });
        found
    }

    /// Resolve a value effect against the active enchantments on a stack.
    /// The caller supplies the context for the event and its randomness.
    pub fn modify_item_value(
        item: &Item,
        slot: Option<EquipmentSlot>,
        registry: &EnchantmentRegistry,
        component: &str,
        context: EnchantmentLootContext<'_>,
        random: &mut impl RandomSource,
        value: f32,
    ) -> io::Result<f32> {
        let levels = ItemEnchantments::active(item.components())?;
        Ok(Self::modify_value(
            &levels, slot, registry, component, context, random, value,
        ))
    }

    pub fn modify_value(
        levels: &ItemEnchantments,
        slot: Option<EquipmentSlot>,
        registry: &EnchantmentRegistry,
        component: &str,
        mut context: EnchantmentLootContext<'_>,
        random: &mut impl RandomSource,
        mut value: f32,
    ) -> f32 {
        Self::for_each(levels, slot, registry, |_, enchantment, level| {
            context.level = level;
            value = enchantment.modify_value(component, &context, random, value);
        });
        value
    }

    pub fn highest_level<'a>(
        levels: &ItemEnchantments,
        registry: &'a EnchantmentRegistry,
        effect_type: &str,
    ) -> Option<(&'a EffectComponent, u8)> {
        let mut best = None;
        for (id, level) in levels.iter() {
            if best.is_none_or(|(_, old)| old < level)
                && let Some(effect) = registry
                    .get(id)
                    .and_then(|enchantment| enchantment.effects.get(effect_type))
            {
                best = Some((effect, level));
            }
        }
        best
    }

    pub fn for_each_modifier(
        levels: &ItemEnchantments,
        registry: &EnchantmentRegistry,
        slot: Result<EquipmentSlot, EquipmentSlotGroup>,
        mut visitor: impl FnMut(AttributeModifier<'_>),
    ) {
        Self::for_each(levels, slot.ok(), registry, |_, enchantment, level| {
            let name = match slot {
                Ok(slot) => slot.name(),
                Err(group) if enchantment.definition.slots.contains(&group) => {
                    slot_group_name(group)
                }
                Err(_) => return,
            };
            use super::EnchantmentEffectComponents as Effects;
            if let Some(EffectComponent::Attributes(effects)) =
                enchantment.effects.get(Effects::ATTRIBUTES)
            {
                for effect in effects {
                    visitor(effect.modifier(level, name));
                }
            }
        });
    }

    pub fn random_item_with<'a>(
        equipment: impl IntoIterator<Item = (EquipmentSlot, &'a Item, &'a ItemEnchantments)>,
        registry: &EnchantmentRegistry,
        effect_type: &str,
        random: &mut impl RandomSource,
        mut predicate: impl FnMut(&Item) -> bool,
    ) -> Option<(EquipmentSlot, &'a Item)> {
        let mut choices = Vec::new();
        for (slot, item, levels) in equipment {
            if predicate(item) {
                Self::for_each(levels, Some(slot), registry, |_, enchantment, _| {
                    if enchantment.effects.get(effect_type).is_some() {
                        choices.push((slot, item));
                    }
                });
            }
        }
        if choices.is_empty() {
            None
        } else {
            Some(choices[random.next_bounded(choices.len() as i32) as usize])
        }
    }
}

fn weighted<'a>(
    random: &mut impl RandomSource,
    candidates: &'a [EnchantmentInstance],
    mut weight: impl FnMut(&str) -> i32,
) -> Option<&'a EnchantmentInstance> {
    let total: i64 = candidates
        .iter()
        .map(|candidate| i64::from(weight(&candidate.enchantment)))
        .sum();
    let total = i32::try_from(total).expect("enchantment weight total exceeds i32");
    if total == 0 {
        return None;
    }
    let mut choice = random.next_bounded(total);
    candidates.iter().find(|candidate| {
        choice -= weight(&candidate.enchantment);
        choice < 0
    })
}

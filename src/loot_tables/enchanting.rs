//! Enchantment registry data used by loot selection.

use super::{
    LootParams, LootRegistry, LootStack,
    codec::{Fields, RegistrySet, decode, holder, invalid, list, string},
    table::tag_int,
};
use crate::{
    components::ComponentValueCodec,
    nbt::{Compound, Tag},
    predicates::entity::EquipmentSlot,
    random::RandomSource,
};
use serde_json::Value;
use std::io;

pub(super) const REGISTRY: &str = "minecraft:enchantment";
const ITEM: &str = "minecraft:item";

#[derive(Clone, Debug)]
pub struct LootEnchantment {
    weight: i32,
    max_level: i32,
    min_cost: Cost,
    max_cost: Cost,
    supported: RegistrySet<String>,
    primary: Option<RegistrySet<String>>,
    exclusive: Option<RegistrySet<String>>,
    slots: Vec<String>,
}

#[derive(Clone, Debug)]
struct Cost {
    base: i32,
    per_level: i32,
}

impl Cost {
    fn from_json(value: &Value) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        Ok(Self {
            base: decode(fields.required("base")?)?,
            per_level: decode(fields.required("per_level_above_first")?)?,
        })
    }

    fn at(&self, level: i32) -> i32 {
        self.base
            .wrapping_add((level - 1).wrapping_mul(self.per_level))
    }
}

impl LootEnchantment {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        let weight = decode(fields.required("weight")?)?;
        let max_level = decode(fields.required("max_level")?)?;
        if !(1..=1024).contains(&weight) || !(1..=255).contains(&max_level) {
            return Err(invalid(
                "enchantment weight or maximum level is out of range",
            ));
        }
        let set = |v: &Value, registry: &str| {
            RegistrySet::from_json(v, registry, codecs, |v| holder(v, registry, codecs))
        };
        Ok(Self {
            weight,
            max_level,
            min_cost: Cost::from_json(fields.required("min_cost")?)?,
            max_cost: Cost::from_json(fields.required("max_cost")?)?,
            supported: set(fields.required("supported_items")?, ITEM)?,
            primary: fields.optional("primary_items", |v| set(v, ITEM))?,
            exclusive: fields.optional("exclusive_set", |v| set(v, REGISTRY))?,
            slots: list(fields.required("slots")?, |v| string(v).map(str::to_owned))?,
        })
    }

    pub(super) fn allows_slot(&self, slot: EquipmentSlot) -> bool {
        use EquipmentSlot::*;
        self.slots.iter().any(|group| match group.as_str() {
            "any" => true,
            "hand" => matches!(slot, Mainhand | Offhand),
            "armor" => matches!(slot, Feet | Legs | Chest | Head | Body),
            "mainhand" => matches!(slot, Mainhand),
            "offhand" => matches!(slot, Offhand),
            "feet" => matches!(slot, Feet),
            "legs" => matches!(slot, Legs),
            "chest" => matches!(slot, Chest),
            "head" => matches!(slot, Head),
            "body" => matches!(slot, Body),
            _ => false,
        })
    }
}

fn members<'a>(
    set: &'a RegistrySet<String>,
    registry: &'a LootRegistry,
    kind: &str,
) -> &'a [String] {
    match set {
        RegistrySet::Direct(ids) => ids,
        RegistrySet::Tag(tag) => registry.tag(kind, tag).unwrap_or_default(),
    }
}

fn candidates<'a>(
    options: Option<&'a RegistrySet<String>>,
    registry: &'a LootRegistry,
) -> Vec<(&'a str, &'a LootEnchantment)> {
    let order = options
        .map(|set| members(set, registry, REGISTRY))
        .or_else(|| {
            (!registry.enchantment_order.is_empty())
                .then_some(registry.enchantment_order.as_slice())
        });
    match order {
        Some(ids) => ids
            .iter()
            .filter_map(|id| {
                registry
                    .enchantments
                    .get(id)
                    .map(|value| (id.as_str(), value))
            })
            .collect(),
        None => registry
            .enchantments
            .iter()
            .map(|(id, value)| (id.as_str(), value))
            .collect(),
    }
}

fn applies(includes: &RegistrySet<String>, id: &str, registry: &LootRegistry, kind: &str) -> bool {
    members(includes, registry, kind)
        .iter()
        .any(|value| value == id)
}

pub(super) fn enchant_with_levels(
    stack: &mut LootStack,
    cost: i32,
    options: Option<&RegistrySet<String>>,
    params: &LootParams<'_>,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let registry = params.registry;
    let prototype = params.world.item_components(&stack.id);
    let book = stack.id == "minecraft:book";
    let mut selected = Vec::new();
    if let Some(enchantable) =
        tag_int(stack.component(&prototype, "minecraft:enchantable")).filter(|value| *value > 0)
    {
        let bound = enchantable / 4 + 1;
        let cost = cost.wrapping_add(1 + random.next_bounded(bound) + random.next_bounded(bound));
        let span = (random.next_float() + random.next_float() - 1.0) * 0.15;
        let mut power = ((f64::from(cost as f32 + cost as f32 * span) + 0.5).floor() as i32).max(1);
        let mut choices: Vec<_> = candidates(options, registry)
            .into_iter()
            .filter_map(|(id, rule)| {
                let primary = applies(&rule.supported, &stack.id, registry, ITEM)
                    && rule
                        .primary
                        .as_ref()
                        .is_none_or(|primary| applies(primary, &stack.id, registry, ITEM));
                if !book && !primary {
                    return None;
                }
                let level = (1..=rule.max_level).rev().find(|level| {
                    (rule.min_cost.at(*level)..=rule.max_cost.at(*level)).contains(&power)
                })?;
                Some((id, rule, level))
            })
            .collect();

        if !choices.is_empty() {
            let mut current = weighted(&choices, random)?;
            selected.push((current.0, current.2));
            while random.next_bounded(50) <= power {
                choices.retain(|(id, rule, _)| {
                    *id != current.0
                        && !rule
                            .exclusive
                            .as_ref()
                            .is_some_and(|set| applies(set, current.0, registry, REGISTRY))
                        && !current
                            .1
                            .exclusive
                            .as_ref()
                            .is_some_and(|set| applies(set, id, registry, REGISTRY))
                });
                if choices.is_empty() {
                    break;
                }
                current = weighted(&choices, random)?;
                selected.push((current.0, current.2));
                power /= 2;
            }
        }
    }
    if book {
        *stack = LootStack::new("minecraft:enchanted_book", 1);
    }
    for (id, level) in selected {
        enchant(stack, id, level, params);
    }
    Ok(())
}

fn weighted<'a>(
    choices: &[(&'a str, &'a LootEnchantment, i32)],
    random: &mut impl RandomSource,
) -> io::Result<(&'a str, &'a LootEnchantment, i32)> {
    let sum: i64 = choices
        .iter()
        .map(|(_, rule, _)| i64::from(rule.weight))
        .sum();
    let mut draw = random.next_bounded(i32::try_from(sum).map_err(invalid)?);
    choices
        .iter()
        .copied()
        .find(|(_, rule, _)| {
            draw -= rule.weight;
            draw < 0
        })
        .ok_or_else(|| invalid("no weighted enchantment"))
}

pub(super) fn enchant_randomly(
    stack: &mut LootStack,
    options: Option<&RegistrySet<String>>,
    compatible: bool,
    additional_cost: bool,
    params: &LootParams<'_>,
    random: &mut impl RandomSource,
) {
    let book = stack.id == "minecraft:book";
    let choices: Vec<_> = candidates(options, params.registry)
        .into_iter()
        .filter(|(_, rule)| {
            book || !compatible || applies(&rule.supported, &stack.id, params.registry, ITEM)
        })
        .collect();
    let Some(&(id, rule)) = super::functions::choose(&choices, random) else {
        return;
    };
    let level = if rule.max_level == 1 {
        1
    } else {
        random.next_bounded(rule.max_level) + 1
    };
    if book {
        *stack = LootStack::new("minecraft:enchanted_book", 1);
    }
    enchant(stack, id, level, params);
    if additional_cost {
        stack.components.set(
            "minecraft:additional_trade_cost",
            Tag::Int(2 + random.next_bounded(5 + level * 10) + 3 * level),
        );
    }
}

fn enchant(stack: &mut LootStack, id: &str, level: i32, params: &LootParams<'_>) {
    let prototype = params.world.item_components(&stack.id);
    let key = if stack.id == "minecraft:enchanted_book" {
        "minecraft:stored_enchantments"
    } else {
        "minecraft:enchantments"
    };
    let mut values = match stack.component(&prototype, key) {
        Some(Tag::Compound(levels)) => levels.clone(),
        _ => Compound::new(),
    };
    let previous = tag_int(values.get(id)).unwrap_or_default();
    values.insert(id, Tag::Int(level.max(previous)));
    stack.components.set(key, Tag::Compound(values));
}

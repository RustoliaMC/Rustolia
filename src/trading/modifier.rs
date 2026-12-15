//! Vanilla VillagerTrade given-item functions. Retain holder order, and
//! return the additional price separately so it never reaches an item slot.
use super::*;
use crate::brewing::POTIONS;
use crate::crafting::{dye, stew::StewEffect};
use crate::enchanting::Enchanting;
use crate::enchantments::{ACTIVE, REGISTRY, STORED};
use crate::player_data::DYE_COLORS;
use serde_json::{Value, json};

const TRADEABLE: &str = "minecraft:tradeable";
const EQUIPMENT: &str = "minecraft:on_traded_equipment";
const DOUBLE: &str = "minecraft:double_trade_price";

#[derive(Debug)]
pub(super) struct Modifiers {
    potions: Vec<u32>,
    books: Vec<u32>,
    equipment: Vec<u32>,
    double: Vec<u32>,
}

impl Modifiers {
    pub(super) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut tags = registry.selected_tag_ids(|table, name| {
            (table == REGISTRY && matches!(name, TRADEABLE | EQUIPMENT | DOUBLE))
                || (table == POTIONS && name == TRADEABLE)
        })?;
        let mut take = |table, name| {
            tags.remove(&(table, name))
                .filter(|list| !list.is_empty())
                .ok_or_else(|| invalid("missing merchant modifier tag"))
        };
        Ok(Self {
            potions: take(POTIONS, TRADEABLE)?,
            books: take(REGISTRY, TRADEABLE)?,
            equipment: take(REGISTRY, EQUIPMENT)?,
            double: take(REGISTRY, DOUBLE)?,
        })
    }

    pub(super) fn apply(
        &self,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
        enchanting: Option<&Enchanting>,
        data: &Value,
        result: &mut Item,
    ) -> io::Result<Option<i32>> {
        if result.has_components() {
            return Ok(None);
        }
        let modifier = &data["given_item_modifier"];
        // Equipment, books and leather are followed by a filtered discard.
        // Other modifiers such as exploration maps require world access.
        let (function, filter) = match modifier.as_array().map(Vec::as_slice) {
            Some([action, guard]) => (action, Some(guard)),
            Some(_) => return Ok(None),
            None => (modifier, None),
        };
        let matches_filter = |component: &str| {
            let predicate = if component == dye::COMPONENT {
                json!({})
            } else {
                json!([{}])
            };
            filter.is_some_and(|guard| {
                *guard
                    == json!({
                        "type":"minecraft:filtered",
                        "on_fail":{"type":"minecraft:discard"},
                        "item_filter":{"items":result.id,"predicates":{(component):predicate}}
                    })
            })
        };
        let double = data.get("double_trade_price_enchantments");
        if double.is_some() && result.id != "minecraft:enchanted_book" {
            return Ok(None);
        }
        let price = match function["type"].as_str() {
            Some("minecraft:enchant_with_levels")
                if matches_filter(ACTIVE)
                    && *function
                        == json!({
                            "type":"minecraft:enchant_with_levels","options":"#minecraft:on_traded_equipment",
                            "include_additional_cost_component":true,
                            "levels":{"min":5,"max":19,"type":"minecraft:uniform"}
                        }) =>
            {
                let Some(table) = enchanting else {
                    return Ok(None);
                };
                let cost = random.next_int_inclusive(5, 19);
                let Some(equipment) =
                    table.traded_equipment(result, random, cost, &self.equipment, registry)?
                else {
                    return Ok(None);
                };
                *result = equipment;
                cost
            }
            Some("minecraft:enchant_randomly")
                if result.id == "minecraft:enchanted_book"
                    && matches_filter(STORED)
                    && double.and_then(Value::as_str) == Some("#minecraft:double_trade_price")
                    && *function
                        == json!({
                            "type":"minecraft:enchant_randomly","options":"#minecraft:tradeable",
                            "only_compatible":false,"include_additional_cost_component":true
                        }) =>
            {
                let Some(table) = enchanting else {
                    return Ok(None);
                };
                let id = self.books[random.next_bounded(self.books.len() as i32) as usize];
                let name = registry
                    .name(REGISTRY, id)
                    .ok_or_else(|| invalid("missing traded enchantment"))?;
                let Some(max) = table.trade_book_limit(registry, id) else {
                    return Ok(None);
                };
                // Mth.nextInt skips the draw on a single-level enchantment.
                let level = if max == 1 {
                    1
                } else {
                    random.next_int_inclusive(1, max)
                };
                result.set_stored_enchantment(name, level as u8, registry)?;
                let base = 2 + random.next_bounded(5 + level * 10) + 3 * level;
                if self.double.contains(&id) {
                    base * 2
                } else {
                    base
                }
            }
            Some("minecraft:set_random_dyes")
                if matches_filter(dye::COMPONENT)
                    && *function
                        == json!({
                            "type":"minecraft:set_random_dyes",
                            "number_of_dyes":{"inputs":[1,{"n":2,"p":0.75,"type":"minecraft:binomial"}],"type":"minecraft:add"}
                        }) =>
            {
                // Evaluate both binomial rolls before drawing any colors.
                let n = 1 + (0..2).filter(|_| random.next_float() < 0.75).count();
                let colors = (0..n)
                    .map(|_| DYE_COLORS[random.next_bounded(DYE_COLORS.len() as i32) as usize]);
                result.set_dyed_color(
                    dye::mixed_dyes(colors).ok_or_else(|| invalid("invalid traded dye"))?,
                );
                0
            }
            Some("minecraft:set_potion")
                if filter.is_none()
                    && result.id == "minecraft:potion"
                    && *function
                        == json!({"type":"minecraft:set_potion","id":"minecraft:long_invisibility"}) =>
            {
                result.set_potion("minecraft:long_invisibility", registry)?;
                0
            }
            Some("minecraft:set_random_potion")
                if filter.is_none()
                    && result.id == "minecraft:tipped_arrow"
                    && *function
                        == json!({"type":"minecraft:set_random_potion","options":"#minecraft:tradeable"}) =>
            {
                let id = self.potions[random.next_bounded(self.potions.len() as i32) as usize];
                result.set_potion(
                    registry
                        .name(POTIONS, id)
                        .ok_or_else(|| invalid("missing traded potion"))?,
                    registry,
                )?;
                0
            }
            Some("minecraft:set_stew_effect")
                if filter.is_none()
                    && result.id == "minecraft:suspicious_stew"
                    && function.as_object().is_some_and(|map| map.len() == 2) =>
            {
                let Some(effects) = function["effects"].as_array().filter(|v| !v.is_empty()) else {
                    return Ok(None);
                };
                let selected = &effects[random.next_bounded(effects.len() as i32) as usize];
                let Some(name) = selected["type"].as_str() else {
                    return Ok(None);
                };
                let scale = if name == "minecraft:saturation" {
                    1
                } else {
                    20
                };
                let Some(effect) = selected["duration"]
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .and_then(|n| n.checked_mul(scale))
                    .and_then(|ticks| StewEffect::new(name, ticks))
                else {
                    return Ok(None);
                };
                result.set_stew_effect(effect)?;
                0
            }
            _ => return Ok(None),
        };
        Ok(Some(price))
    }
}

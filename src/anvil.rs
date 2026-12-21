//! Canvas AnvilMenu pricing and combination. The result remains a preview
//! until the menu commits the inputs and the player can pay the full cost.
mod read;
use crate::chunk::BlockState;
use crate::components::predicates::RegistryContext;
use crate::enchantment_system::{Enchantment, ItemEnchantments};
use crate::menu;
use crate::nbt::NbtString;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::collections::HashMap;
use std::io;

pub const VANILLA_ANVIL: &str = "target/registry/anvil.json";
pub const MAX_REPAIR_COST: i32 = 40;
pub const DENIED: i32 = -1;
pub(crate) const CUSTOM_NAME: &str = "minecraft:custom_name";

#[derive(Debug)]
struct Input {
    title: String,
    stores: bool,
    materials: Vec<String>,
    accepts: u64,
}
#[derive(Debug)]
struct Rule {
    name: String,
    max: u8,
    fee: i32,
    conflicts: u64,
}
#[derive(Debug)]
pub struct Anvils {
    items: HashMap<String, Input>,
    rules: Vec<Rule>,
}

/// The anvil export covers every enchantment and canEnchant target,
/// including treasure enchantments and non-primary items.
pub(crate) struct EnchantmentTarget {
    pub stores: bool,
    pub accepts: bool,
    pub compatible: bool,
    pub current: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    pub result: Option<Item>,
    pub cost: i32,
    /// Number of items consumed from the second slot on a successful take.
    pub consumed: u8,
}

/// Contents visible from CraftAnvilView after the inputs were consumed.
pub(crate) struct AnvilUse {
    pub slots: [Option<Item>; 3],
    pub name: Option<String>,
    pub repair_items: i32,
}

impl Repair {
    fn empty(cost: i32) -> Self {
        Self {
            result: None,
            cost,
            consumed: 0,
        }
    }
}

pub fn filter_name(raw: &str) -> Option<String> {
    let filtered: String = raw
        .chars()
        .filter(|&c| c >= ' ' && c != '§' && c != '\u{7f}')
        .collect();
    (filtered.encode_utf16().count() <= 50).then_some(filtered)
}

pub(crate) fn valid_name(name: &NbtString) -> bool {
    name.as_utf16().len() <= 50
        && String::from_utf16(name.as_utf16())
            .is_ok_and(|name| filter_name(&name).as_ref() == Some(&name))
}

fn blank(value: &str) -> bool {
    // Java Character.isSpaceChar or Character.isWhitespace excludes NEL.
    value.chars().all(|c| c.is_whitespace() && c != '\u{85}')
}

fn level(item: &Item, name: &str) -> u8 {
    if item.id == "minecraft:enchanted_book" {
        item.stored_enchantment(name)
    } else {
        item.enchantment(name)
    }
}

pub fn is_anvil(name: &str) -> bool {
    matches!(
        name,
        "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil"
    )
}

/// Advance one wear stage while preserving horizontal facing. A damaged
/// anvil breaks into air on its next successful wear roll.
pub fn damaged(state: &BlockState) -> Option<BlockState> {
    let name = match state.name().to_string_lossy().as_str() {
        "minecraft:anvil" => "minecraft:chipped_anvil",
        "minecraft:chipped_anvil" => "minecraft:damaged_anvil",
        "minecraft:damaged_anvil" => return Some(BlockState::new("minecraft:air")),
        _ => return None,
    };
    let facing = state.property("facing")?.to_string_lossy();
    if !matches!(facing.as_str(), "north" | "south" | "west" | "east") {
        return None;
    }
    Some(BlockState::new(name).with_property("facing", facing.as_str()))
}

impl Anvils {
    pub fn item_count(&self) -> usize {
        self.items.len()
    }
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    fn enchantment_index(&self, id: &str) -> Option<usize> {
        self.rules
            .binary_search_by(|r| r.name.as_str().cmp(id))
            .ok()
    }

    pub(crate) fn enchantment_max(&self, id: &str) -> Option<u8> {
        Some(self.rules[self.enchantment_index(id)?].max)
    }

    pub(crate) fn enchantment_target(&self, item: &Item, id: &str) -> Option<EnchantmentTarget> {
        let input = self.items.get(&item.id)?;
        let index = self.enchantment_index(id)?;
        let conflicts = self.rules[index].conflicts;
        let current = level(item, id);
        // The anvil merges equal enchantments and omits self-conflicts
        // in the snapshot. Enchantment.areCompatible rejects them.
        let compatible = current == 0
            && !self
                .rules
                .iter()
                .enumerate()
                .any(|(i, rule)| conflicts & (1 << i) != 0 && level(item, &rule.name) != 0);
        Some(EnchantmentTarget {
            stores: input.stores,
            accepts: input.accepts & (1 << index) != 0,
            compatible,
            current,
        })
    }

    pub(crate) fn hover_name(&self, item: &Item) -> Option<String> {
        item.custom_name()
            .or_else(|| {
                item.written_book()
                    .map(|book| book.title.raw)
                    .filter(|name| !blank(name))
            })
            .or_else(|| self.items.get(&item.id).map(|input| input.title.clone()))
    }

    pub fn resolve(
        &self,
        input: &Item,
        addition: Option<&Item>,
        name: Option<&str>,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<Repair> {
        let input_meta = menu::metadata(registry, input)?;
        let other_meta = addition
            .map(|other| menu::metadata(registry, other))
            .transpose()?;
        let definition = self
            .items
            .get(&input.id)
            .ok_or_else(|| invalid("unknown anvil input"))?;
        if !definition.stores {
            return Ok(Repair::empty(DENIED));
        }
        if name.is_some_and(|name| filter_name(name).as_deref() != Some(name)) {
            return Err(invalid("invalid anvil name"));
        }
        let mut result = input.clone();
        let mut merged = None;
        let other_cost = addition.map_or(0, Item::repair_cost);
        let mut price = 0i32;
        let mut consumed = 0;
        let durability = if input.unbreakable() {
            0
        } else {
            input_meta.max_damage
        };
        if let Some(other) = addition {
            let book = other.id == "minecraft:enchanted_book";
            if durability > 0 && definition.materials.contains(&other.id) {
                let unit = durability / 4;
                if unit == 0 || input.damage() == 0 {
                    return Ok(Repair::empty(DENIED));
                }
                consumed = input.damage().div_ceil(unit).min(u32::from(other.count)) as u8;
                price += i32::from(consumed);
                result.set_damage(input.damage().saturating_sub(unit * u32::from(consumed)))?;
            } else {
                if !book {
                    if input.id != other.id || durability == 0 {
                        return Ok(Repair::empty(DENIED));
                    }
                    let capacity = other_meta.expect("validated anvil addition").max_damage;
                    let amount = (capacity.saturating_sub(other.damage()) as i32)
                        .wrapping_add((durability as i32).wrapping_mul(12) / 100);
                    let damage = (input.damage() as i32).wrapping_sub(amount).max(0) as u32;
                    if damage < input.damage() {
                        result.set_damage(damage)?;
                        price += 2;
                    }
                }
                let mut accepted = false;
                let mut rejected = false;
                let incoming = ItemEnchantments::for_crafting(other, other.components())?;
                let mut present = ItemEnchantments::for_crafting(input, input.components())?;
                let enchantments = (!incoming.is_empty())
                    .then(|| registry.enchantment_definitions())
                    .transpose()?
                    .unwrap_or_default();
                let tags = RegistryContext {
                    registry,
                    brewing: None,
                    prototypes: &|_| None,
                };
                // Canvas iterates a sorted ItemEnchantments map. Earlier
                // compatible additions can exclude a later enchantment.
                for (id, incoming) in incoming.iter() {
                    let active = enchantments.get(id);
                    let index = self.enchantment_index(id);
                    let (max, fee, accepts) = if let Some(active) = active {
                        (
                            active.max_level() as u8,
                            active.anvil_cost(),
                            active.is_supported_item(&input.id, &tags),
                        )
                    } else if let Some(i) = index {
                        let rule = &self.rules[i];
                        (rule.max, rule.fee, definition.accepts & (1 << i) != 0)
                    } else {
                        continue;
                    };
                    let conflicts = present
                        .iter()
                        .filter(|&(existing, _)| {
                            if existing == id {
                                return false;
                            }
                            if let (Some(active), Some(other)) =
                                (active, enchantments.get(existing))
                            {
                                return !Enchantment::are_compatible(
                                    (id, active),
                                    (existing, other),
                                    &tags,
                                );
                            }
                            index
                                .zip(self.enchantment_index(existing))
                                .is_some_and(|(i, j)| self.rules[i].conflicts & (1 << j) != 0)
                        })
                        .count() as i32;
                    price = price.saturating_add(conflicts);
                    if conflicts != 0
                        || (!creative && input.id != "minecraft:enchanted_book" && !accepts)
                    {
                        rejected = true;
                        continue;
                    }
                    accepted = true;
                    let current = present.level(id);
                    let new = if current == incoming {
                        current.saturating_add(1)
                    } else {
                        current.max(incoming)
                    }
                    .min(max);
                    present.set(id, i32::from(new))?;
                    let fee = if book { (fee / 2).max(1) } else { fee };
                    price = price.saturating_add(fee.saturating_mul(i32::from(new)));
                    if input.count > 1 {
                        price = 40;
                    }
                }
                if rejected && !accepted {
                    return Ok(Repair::empty(DENIED));
                }
                if accepted {
                    merged = Some(present);
                }
                if accepted || price > 0 {
                    consumed = other.count;
                }
            }
        }
        let previous = input.custom_name();
        let rename = match name.filter(|name| !blank(name)) {
            // ItemStack.getHoverName also uses a nonblank written-book title.
            Some(name) if self.hover_name(input).as_deref() != Some(name) => {
                result.set_custom_name(Some(name))?;
                true
            }
            None if previous.is_some() => {
                result.set_custom_name(None)?;
                true
            }
            _ => false,
        };
        let only_rename = rename && price == 0 && consumed == 0;
        price = price.saturating_add(i32::from(rename));
        if price == 0 {
            return Ok(Repair::empty(0));
        }
        let mut cost = price
            .saturating_add(input.repair_cost())
            .saturating_add(other_cost);
        if only_rename {
            cost = cost.min(MAX_REPAIR_COST - 1);
        }
        if cost >= MAX_REPAIR_COST && !creative {
            return Ok(Repair::empty(cost));
        }
        let base = input.repair_cost().max(other_cost);
        result.set_repair_cost(if only_rename {
            base
        } else {
            base.saturating_mul(2).saturating_add(1)
        })?;
        // AnvilMenu writes the enchantment component last. Keep the same
        // patch order for newly-added name, repair cost and enchantments.
        if let Some(merged) = merged {
            merged.set_on(&mut result);
        }
        Ok(Repair {
            result: Some(result),
            cost,
            consumed,
        })
    }
}

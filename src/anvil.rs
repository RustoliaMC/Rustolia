//! Canvas AnvilMenu pricing and combination. The result remains a preview
//! until the menu commits the inputs and the player can pay the full cost.
mod read;
use crate::chunk::BlockState;
use crate::components::predicates::RegistryContext;
use crate::enchantment_system::{Enchantment, ItemEnchantments, Repairable};
use crate::menu;
use crate::nbt::{NbtString, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::collections::HashMap;
use std::io;

pub const VANILLA_ANVIL: &str = "target/registry/anvil.json";
pub const MAX_REPAIR_COST: i32 = 40;
pub const DENIED: i32 = -1;
pub(crate) const CUSTOM_NAME: &str = "minecraft:custom_name";

pub(crate) const REPAIRABLE: &str = "minecraft:repairable";

pub(crate) fn repairable(value: &Tag, registry: Option<&RegistrySnapshot>) -> io::Result<Repairable> {
    let json = crate::paper_components_moonrise::adventure::tag_as_json(value);
    match registry {
        Some(registry) => Repairable::from_json(&json, registry),
        None => Repairable::from_json(&json, &crate::components::NbtValues),
    }
}

fn has_stored(item: &Item) -> bool {
    item.components().get(crate::enchantments::STORED).is_some()
        || item.id == "minecraft:enchanted_book"
            && item.components().get("!minecraft:stored_enchantments").is_none()
}

#[derive(Debug)]
struct Input {
    title: String,
    stores: bool,
    materials: Vec<String>,
    accepts: u64,
}

impl Input {
    fn stores_enchantments(&self, item: &Item) -> bool {
        let key = ItemEnchantments::component_key(item);
        item.components().get(key).is_some()
            || self.stores && item.components().get(&format!("!{key}")).is_none()
    }

    fn repairs(&self, item: &Item, other: &Item, registry: &RegistrySnapshot) -> io::Result<bool> {
        if let Some(value) = item.components().get(REPAIRABLE) {
            let tags = RegistryContext {
                registry,
                brewing: None,
                prototypes: &|_| None,
            };
            return Ok(repairable(value, Some(registry))?.is_valid_repair_item(other, &tags));
        }
        Ok(item.components().get("!minecraft:repairable").is_none()
            && self.materials.contains(&other.id))
    }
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
    pub cost: i32,
    pub maximum_cost: i32,
    pub bypass_levels: bool,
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
            stores: input.stores_enchantments(item),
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
        self.resolve_with_limits(input, addition, name, creative, registry, (MAX_REPAIR_COST, false))
    }

    pub(crate) fn resolve_with_limits(
        &self,
        input: &Item,
        addition: Option<&Item>,
        name: Option<&str>,
        creative: bool,
        registry: &RegistrySnapshot,
        (maximum_cost, bypass_levels): (i32, bool),
    ) -> io::Result<Repair> {
        let input_meta = menu::metadata(registry, input)?;
        let other_meta = addition
            .map(|other| menu::metadata(registry, other))
            .transpose()?;
        let definition = self
            .items
            .get(&input.id)
            .ok_or_else(|| invalid("unknown anvil input"))?;
        if !definition.stores_enchantments(input) {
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
            // AnvilMenu uses component presence for combining and pricing.
            // The crafting map itself is still selected by item type.
            let book = has_stored(other);
            if durability > 0 && definition.repairs(input, other, registry)? {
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
                    .min(if bypass_levels { u8::MAX } else { max });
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
            cost = cost.min(maximum_cost.saturating_sub(1));
        }
        if cost >= maximum_cost && !creative {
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

#[test]
fn stack_materials_override_and_remove_anvil_defaults() -> io::Result<()> {
    use crate::commands::{Command, CommandSet};

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let anvils = Anvils::load(VANILLA_ANVIL, &registry)?;
    let give = |argument: &str| {
        let input = format!("give @s {argument}");
        let Command::Give { item: Some(item), .. } = CommandSet::all()
            .parse(&input, [0.; 3], &registry)
            .unwrap()
        else {
            panic!("expected an item");
        };
        item
    };
    let repair = |item: &Item, material: &Item| {
        anvils.resolve(item, Some(material), None, false, &registry)
    };
    let diamond = Item::new("diamond", 1)?;
    let stone = Item::new("stone", 2)?;
    let sword = give("diamond_sword[damage=800,repairable={items:stone}]");
    assert!(repair(&sword, &diamond)?.result.is_none());
    let repaired = repair(&sword, &stone)?;
    assert_eq!((repaired.cost, repaired.consumed), (2, 2));
    assert_eq!(repaired.result.unwrap().damage(), 20);
    let removed = give("diamond_sword[damage=800,!repairable]");
    assert!(repair(&removed, &diamond)?.result.is_none());

    // Empty stored enchantments enable book pricing even on a non-book.
    let addition = give("stone[stored_enchantments={},enchantments={fire_aspect:1}]");
    let sword = Item::new("diamond_sword", 1)?;
    let merged = repair(&sword, &addition)?;
    assert_eq!(merged.cost, 2);
    assert_eq!(merged.result.unwrap().enchantment("minecraft:fire_aspect"), 1);
    let book = give("enchanted_book[!stored_enchantments]");
    assert!(!has_stored(&book));
    assert!(repair(&sword, &book)?.result.is_none());
    Ok(())
}

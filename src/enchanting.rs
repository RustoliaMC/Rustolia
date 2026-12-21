//! Selection and prices for a vanilla enchanting table. Snapshot order is
//! significant. Java iterates the in_enchanting_table tag before sampling
//! the weighted list, independently of enchantment registry ID order.
mod loot;
mod read;
use crate::components::predicates::RegistryContext;
use crate::enchantment_system::{Enchantable, EnchantmentHelper};
use crate::enchantments::{ACTIVE, REGISTRY};
use crate::menu;
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::RegistrySnapshot;
pub(crate) use loot::LootEnchanting;
use std::io;

pub const VANILLA_ENCHANTING: &str = "target/registry/enchanting.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enchantment {
    pub id: u32,
    pub level: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offer {
    /// Level required to choose this offer. The levels spent are the
    /// one-based button number, independent of this threshold.
    pub cost: i32,
    pub clue: Option<Enchantment>,
    pub enchantments: Vec<Enchantment>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Input {
    value: i32,
    primary: u64,
}

#[derive(Clone, Debug)]
struct Rule {
    id: u32,
    weight: i32,
    costs: Vec<[i32; 2]>,
    conflicts: u64,
}

#[derive(Debug)]
pub struct Enchanting {
    menu_id: u32,
    inputs: Vec<Input>,
    rules: Vec<Rule>,
    shelves: Vec<u8>,
    loaded_enchantments: Option<Vec<u8>>,
}

impl Enchanting {
    pub fn menu_id(&self) -> u32 {
        self.menu_id
    }
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }
    pub fn item_count(&self) -> usize {
        self.inputs.iter().filter(|i| i.value != 0).count()
    }

    /// Read the two rings around a table using absolute block coordinates.
    /// Missing blocks cannot provide or transmit power. Keep the full
    /// count here because only the cost calculation caps it at fifteen.
    pub fn bookshelves(
        &self,
        pos: [i32; 3],
        full_chiseled: bool,
        mut block: impl FnMut([i32; 3]) -> Option<u32>,
    ) -> u8 {
        let mut flags = |x: i32, y: i32, z: i32| {
            let at = [
                pos[0].wrapping_add(x),
                pos[1].wrapping_add(y),
                pos[2].wrapping_add(z),
            ];
            block(at)
                .and_then(|id| self.shelves.get(id as usize))
                .copied()
                .unwrap_or_default()
        };
        let mut count = 0;
        for z in -2i32..=2 {
            for y in 0..=1 {
                for x in -2i32..=2 {
                    if x.abs() != 2 && z.abs() != 2 {
                        continue;
                    }
                    let target = flags(x, y, z);
                    if (target & 1 != 0 || (full_chiseled && target & 4 != 0))
                        && flags(x / 2, y, z / 2) & 2 != 0
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    pub fn offers(
        &self,
        item: &Item,
        seed: i32,
        bookshelves: u8,
        registry: &RegistrySnapshot,
    ) -> io::Result<[Offer; 3]> {
        let mut offers: [Offer; 3] = std::array::from_fn(|_| Offer::default());
        let id = registry
            .id("minecraft:item", &item.id)
            .ok_or_else(|| invalid("unknown enchantment input"))?;
        if item.count != 1
            || !menu::supported_with_registry(item, registry)
            || !registry.item_metadata(id).is_some_and(|m| m.enabled)
        {
            return Err(invalid("invalid enchantment input"));
        }
        let input = *self
            .inputs
            .get(id as usize)
            .ok_or_else(|| invalid("incompatible enchantment registry"))?;
        if input.value == 0
            || matches!(item.components().get(ACTIVE),Some(Tag::Compound(levels)) if !levels.is_empty())
        {
            return Ok(offers);
        }
        let table_tag = registry.tag_ids(REGISTRY, "minecraft:in_enchanting_table")?;
        let changed = registry.enchantment_packet() != self.loaded_enchantments.as_deref()
            || table_tag.as_ref().is_some_and(|tag| {
                tag.iter()
                    .copied()
                    .ne(self.rules.iter().map(|rule| rule.id))
            });
        let definitions = changed
            .then(|| registry.enchantment_definitions())
            .transpose()?;
        let tags = RegistryContext {
            registry,
            brewing: None,
            prototypes: &|_| None,
        };
        let source = definitions.as_ref().map(|definitions| {
            table_tag
                .iter()
                .flatten()
                .filter_map(|id| {
                    let name = registry.name(REGISTRY, *id)?;
                    Some((name, definitions.get(name)?))
                })
                .collect::<Vec<_>>()
        });
        let shelves = i32::from(bookshelves.min(15));
        let mut random = LegacyRandomSource::new(i64::from(seed));
        for (slot, offer) in offers.iter_mut().enumerate() {
            let selected =
                random.next_bounded(8) + 1 + (shelves >> 1) + random.next_bounded(shelves + 1);
            let cost = match slot {
                0 => (selected / 3).max(1),
                1 => selected * 2 / 3 + 1,
                _ => selected.max(shelves * 2),
            };
            if cost > slot as i32 {
                offer.cost = cost;
            }
        }
        for (slot, offer) in offers.iter_mut().enumerate() {
            if offer.cost == 0 {
                continue;
            }
            // Java adds in i32 before sign extension to long.
            random.set_seed(i64::from(seed.wrapping_add(slot as i32)));
            let mut choices = if let Some(source) = &source {
                EnchantmentHelper::select_enchantment(
                    &mut random,
                    item,
                    Some(Enchantable::new(input.value)?),
                    offer.cost,
                    source.iter().copied(),
                    &tags,
                )
                .into_iter()
                .filter_map(|choice| {
                    Some(Enchantment {
                        id: registry.id(REGISTRY, &choice.enchantment)?,
                        level: choice.level as u8,
                    })
                })
                .collect()
            } else {
                Self::select(&self.rules, &mut random, input, offer.cost)
            };
            if item.id == "minecraft:book" && choices.len() > 1 {
                choices.remove(random.next_bounded(choices.len() as i32) as usize);
            }
            if !choices.is_empty() {
                offer.clue = Some(choices[random.next_bounded(choices.len() as i32) as usize]);
                offer.enchantments = choices;
            }
        }
        Ok(offers)
    }

    fn select(
        rules: &[Rule],
        random: &mut impl RandomSource,
        input: Input,
        cost: i32,
    ) -> Vec<Enchantment> {
        let bound = input.value / 4 + 1;
        let cost = cost + 1 + random.next_bounded(bound) + random.next_bounded(bound);
        let span = (random.next_float() + random.next_float() - 1.) * 0.15;
        let mut power = ((cost as f32 + cost as f32 * span).round() as i32).max(1);
        let mut candidates = Vec::new();
        for (i, rule) in rules.iter().enumerate() {
            if input.primary & (1 << i) == 0 {
                continue;
            }
            if let Some(level) = rule
                .costs
                .iter()
                .rposition(|&[min, max]| (min..=max).contains(&power))
            {
                candidates.push((i, level as u8 + 1));
            }
        }
        let mut result = Vec::new();
        // The first continuation roll uses full power. Each extra result
        // halves power for the next continuation roll.
        while !candidates.is_empty() {
            let total = candidates.iter().map(|&(i, _)| rules[i].weight).sum();
            let mut draw = random.next_bounded(total);
            let &(index, level) = candidates
                .iter()
                .find(|&&(i, _)| {
                    draw -= rules[i].weight;
                    draw < 0
                })
                .expect("positive weights");
            let rule = &rules[index];
            result.push(Enchantment { id: rule.id, level });
            if result.len() > 1 {
                power /= 2;
            }
            if random.next_bounded(50) > power {
                break;
            }
            candidates.retain(|&(i, _)| rule.conflicts & (1 << i) == 0);
        }
        result
    }
}

impl Offer {
    pub(crate) fn apply(&self, item: &Item, registry: &RegistrySnapshot) -> io::Result<Item> {
        let mut result = item.clone();
        let book = result.id == "minecraft:book";
        if book {
            result.id = "minecraft:enchanted_book".to_owned();
        }
        for enchant in &self.enchantments {
            let key = registry
                .name(REGISTRY, enchant.id)
                .ok_or_else(|| invalid("missing enchantment"))?;
            if book {
                result.set_stored_enchantment(key, enchant.level, registry)?;
            } else {
                result.set_enchantment(key, enchant.level, registry)?;
            }
        }
        Ok(result)
    }
}

//! Template chests use weighted loot pools. All rolls,
//! modifiers and the final slot shuffle consume the same random stream.
mod camp;
mod data;
pub(crate) use camp::{MapReward, camp_names};

use super::{CHEST_SLOTS, Item, RandomSource, invalid, io, shuffle};
use crate::anvil::Anvils;
use crate::crafting::stew::StewEffect;
use crate::enchanting::LootEnchanting;
use crate::enchantments::REGISTRY;
use crate::registry::RegistrySnapshot;
use data::TABLES;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Template(usize);

struct Pool(i32, i32, &'static [(i32, Reward)]);

#[derive(Clone, Copy)]
enum Reward {
    Empty,
    One(&'static str),
    Stack(&'static str, i32, i32),
    Enchanted(&'static str),
    Worn(&'static str, f32, f32),
    Damaged(&'static str, f32, f32),
    Potion(&'static str, &'static str, i32, i32),
    SoulSpeed(&'static str),
    SwiftSneak,
    Levels(&'static str, i32, i32, Option<(f32, f32)>),
    Stew,
    IceBoxStew,
    Map(MapReward),
}

pub(crate) struct MapLoot<'a> {
    pub biome: Option<&'a str>,
    pub locate: &'a mut dyn FnMut(MapReward) -> io::Result<Option<Item>>,
}

fn uniform(random: &mut impl RandomSource, min: i32, max: i32) -> i32 {
    if min >= max {
        min
    } else {
        random.next_int_inclusive(min, max)
    }
}

impl Template {
    pub(super) fn all() -> impl Iterator<Item = Self> {
        (0..TABLES.len()).map(Self)
    }

    pub(super) fn key(self) -> &'static str {
        TABLES[self.0].0
    }

    // The camp barrel and the two barrel pools in the vanilla chamber
    // templates honor the configured barrel row count.
    pub(crate) fn in_barrel(self) -> bool {
        matches!(
            self.key(),
            "minecraft:chests/trial_chambers/intersection_barrel"
                | "minecraft:chests/trial_chambers/corridor"
                | "minecraft:barrels/abandoned_camp_barrel"
        )
    }

    pub(crate) fn has_map(self) -> bool {
        TABLES[self.0].1.iter().any(|pool| {
            pool.2
                .iter()
                .any(|(_, reward)| matches!(reward, Reward::Map(_)))
        })
    }

    pub(crate) fn roll(
        self,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
        choices: Option<&TemplateEnchantments>,
        enchanting: Option<&LootEnchanting>,
        barrel_rows: u8,
        maps: MapLoot<'_>,
    ) -> io::Result<Vec<Option<Item>>> {
        let items = self.items(random, registry, choices, enchanting, maps)?;
        let slots = if self.in_barrel() {
            usize::from(barrel_rows) * 9
        } else if self.key().starts_with("minecraft:dispensers/") {
            9
        } else if self.key().starts_with("minecraft:pots/") {
            1
        } else {
            CHEST_SLOTS
        };
        shuffle::fill(random, items, slots)
    }

    pub(crate) fn items(
        self,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
        choices: Option<&TemplateEnchantments>,
        enchanting: Option<&LootEnchanting>,
        maps: MapLoot<'_>,
    ) -> io::Result<Vec<Item>> {
        if self.key() == crate::loot::trial::vault::NORMAL {
            let choices = enchanting.ok_or_else(|| invalid("missing trial reward enchantments"))?;
            let items = crate::loot::trial::vault::rewards(random, registry, choices, false)?;
            return Ok(items);
        }
        let mut items = Vec::new();
        for &Pool(min, max, entries) in TABLES[self.0].1 {
            let eligible = entries.iter().filter(|(_, reward)| {
                !matches!(reward, Reward::Map(MapReward {exclude: Some(skip), ..}) if Some(*skip) == maps.biome)
            });
            let (count, weight) = eligible
                .clone()
                .fold((0, 0), |(n, w), (weight, _)| (n + 1, w + weight));
            for _ in 0..uniform(random, min, max) {
                if count == 0 {
                    continue;
                }
                // LootPool skips the selection draw if only one entry expanded.
                let mut draw = if count == 1 {
                    0
                } else {
                    random.next_bounded(weight)
                };
                for &(weight, reward) in eligible.clone() {
                    draw -= weight;
                    if draw < 0 {
                        reward.append(
                            &mut items,
                            random,
                            registry,
                            choices,
                            enchanting,
                            maps.locate,
                        )?;
                        break;
                    }
                }
            }
        }
        Ok(items)
    }
}

impl Reward {
    fn append(
        self,
        items: &mut Vec<Item>,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
        choices: Option<&TemplateEnchantments>,
        enchanting: Option<&LootEnchanting>,
        treasure_map: &mut dyn FnMut(MapReward) -> io::Result<Option<Item>>,
    ) -> io::Result<()> {
        let (name, mut count) = match self {
            Self::Empty => return Ok(()),
            Self::Map(route) => {
                // The filtered modifier discards a map with no located start.
                if let Some(map) = treasure_map(route)? {
                    crate::menu::metadata(registry, &map)?;
                    items.push(map);
                }
                return Ok(());
            }
            Self::SwiftSneak => ("book", 1),
            Self::Stew | Self::IceBoxStew => ("suspicious_stew", 1),
            Self::Stack(name, min, max) | Self::Potion(name, _, min, max) => {
                (name, uniform(random, min, max) as u8)
            }
            Self::One(name)
            | Self::Levels(name, ..)
            | Self::Enchanted(name)
            | Self::Worn(name, ..)
            | Self::Damaged(name, ..)
            | Self::SoulSpeed(name) => (name, 1),
        };
        let mut item = Item::new(name, 1)?;
        if matches!(self, Self::Stew | Self::IceBoxStew) {
            // The ice box chooses one effect and its duration before rolling
            // a count. Stack splitting below preserves that same effect.
            let ice_box = matches!(self, Self::IceBoxStew);
            item.set_stew_effect(stew_effect(random, ice_box)?)?;
            if ice_box {
                count = uniform(random, 2, 6) as u8;
            }
        }
        if let Self::Potion(_, potion, ..) = self {
            item.set_potion(potion, registry)?;
        }
        let meta = crate::menu::metadata(registry, &item)?;
        if let Self::Worn(_, min, max)
        | Self::Damaged(_, min, max)
        | Self::Levels(_, _, _, Some((min, max))) = self
            && meta.max_damage > 0
        {
            // SetItemDamageFunction takes the fraction of durability remaining.
            let left = random.next_float() * (max - min) + min;
            item.set_damage(((1.0 - left) * meta.max_damage as f32).floor() as u32)?;
        }
        if let Self::Levels(_, min, max, _) = self {
            let table = enchanting.ok_or_else(|| invalid("missing chest loot enchantments"))?;
            let level = uniform(random, min, max);
            item = table.enchant(&item, random, level, registry)?;
            crate::menu::metadata(registry, &item)?;
        } else if matches!(
            self,
            Self::Enchanted(_) | Self::Worn(..) | Self::SoulSpeed(_) | Self::SwiftSneak
        ) {
            let choices = choices.ok_or_else(|| invalid("missing template chest enchantments"))?;
            let options = match self {
                Self::SoulSpeed(_) => std::slice::from_ref(&choices.soul_speed),
                Self::SwiftSneak => std::slice::from_ref(&choices.swift_sneak),
                _ => choices.random[name].as_slice(),
            };
            if !options.is_empty() {
                // Util.getRandomSafe draws nextInt(1) even for a fixed holder.
                let (id, max) = options[random.next_bounded(options.len() as i32) as usize];
                let enchantment = registry
                    .name(REGISTRY, id)
                    .ok_or_else(|| invalid("unknown loot enchantment"))?;
                let level = uniform(random, 1, i32::from(max)) as u8;
                if name == "book" {
                    item = Item::new("enchanted_book", 1)?;
                    item.set_stored_enchantment(enchantment, level, registry)?;
                } else {
                    item.set_enchantment(enchantment, level, registry)?;
                }
            }
            crate::menu::metadata(registry, &item)?;
        }
        // LootTable.createStackSplitter runs before shuffleAndSplitItems.
        // A village fisher can roll up to three unstackable water buckets.
        while count > meta.max_stack_size {
            item.count = meta.max_stack_size;
            items.push(item.clone());
            count -= meta.max_stack_size;
        }
        item.count = count;
        items.push(item);
        Ok(())
    }
}

// SetStewEffectFunction samples a single candidate, then its duration.
// Only the instantaneous Saturation effect is expressed directly in ticks.
pub(in crate::loot) fn stew_effect(
    random: &mut impl RandomSource,
    ice_box: bool,
) -> io::Result<StewEffect> {
    const NIGHT_VISION: (&str, i32, i32, i32) = ("minecraft:night_vision", 7, 10, 20);
    const BLINDNESS: (&str, i32, i32, i32) = ("minecraft:blindness", 5, 7, 20);
    let choices: &[_] = if ice_box {
        &[NIGHT_VISION, BLINDNESS]
    } else {
        &[
            NIGHT_VISION,
            ("minecraft:jump_boost", 7, 10, 20),
            ("minecraft:weakness", 6, 8, 20),
            BLINDNESS,
            ("minecraft:poison", 10, 20, 20),
            ("minecraft:saturation", 7, 10, 1),
        ]
    };
    let (effect, min, max, scale) = choices[random.next_bounded(choices.len() as i32) as usize];
    StewEffect::new(effect, uniform(random, min, max) * scale)
        .ok_or_else(|| invalid("unsupported chest stew"))
}

/// EnchantRandomlyFunction filters the holder set by Enchantment.canEnchant,
/// including secondary items, then chooses uniformly in the original tag order.
pub(crate) struct TemplateEnchantments {
    random: BTreeMap<&'static str, Vec<(u32, u8)>>,
    soul_speed: (u32, u8),
    swift_sneak: (u32, u8),
}

impl TemplateEnchantments {
    pub(crate) fn new(anvils: &Anvils, registry: &RegistrySnapshot) -> io::Result<Self> {
        let tag = registry
            .tag_ids(REGISTRY, "minecraft:on_random_loot")?
            .ok_or_else(|| invalid("missing on_random_loot tag"))?;
        let mut random = BTreeMap::new();
        for &(_, pools) in TABLES {
            for &Pool(_, _, entries) in pools {
                for &(_, reward) in entries {
                    let (Reward::Enchanted(name) | Reward::Worn(name, ..)) = reward else {
                        continue;
                    };
                    if random.contains_key(name) {
                        continue;
                    }
                    let item = Item::new(name, 1)?;
                    let mut options = Vec::new();
                    for &id in &tag {
                        let key = registry
                            .name(REGISTRY, id)
                            .ok_or_else(|| invalid("invalid random loot holder"))?;
                        if name == "book"
                            || anvils
                                .enchantment_target(&item, key)
                                .ok_or_else(|| invalid("missing random loot compatibility"))?
                                .accepts
                        {
                            let max = anvils
                                .enchantment_max(key)
                                .ok_or_else(|| invalid("missing loot level"))?;
                            options.push((id, max));
                        }
                    }
                    random.insert(name, options);
                }
            }
        }
        let fixed = |key: &str| -> io::Result<_> {
            let id = registry
                .id(REGISTRY, key)
                .ok_or_else(|| invalid("missing fixed loot enchantment"))?;
            let max = anvils
                .enchantment_max(key)
                .ok_or_else(|| invalid("missing fixed loot level"))?;
            Ok((id, max))
        };
        Ok(Self {
            random,
            soul_speed: fixed("minecraft:soul_speed")?,
            swift_sneak: fixed("minecraft:swift_sneak")?,
        })
    }
}

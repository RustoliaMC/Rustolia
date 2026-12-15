//! VanillaChestLoot. The original weighted draws, count providers and
//! enchantment rolls all precede LootTable.fill's slot shuffle.
use super::*;
use crate::enchanting::LootEnchanting;
use crate::registry::RegistrySnapshot;

#[derive(Clone, Copy)]
enum Reward {
    Stack(&'static str, i32, i32),
    EnchantedBook,
}
use Reward::{EnchantedBook, Stack};

fn corridor(draw: i32) -> Reward {
    match draw {
        0..10 => Stack("ender_pearl", 1, 1),
        10..13 => Stack("diamond", 1, 3),
        13..23 => Stack("iron_ingot", 1, 5),
        23..28 => Stack("gold_ingot", 1, 3),
        28..33 => Stack("redstone", 4, 9),
        33..48 => Stack("bread", 1, 3),
        48..63 => Stack("apple", 1, 3),
        63..68 => Stack("iron_pickaxe", 1, 1),
        68..73 => Stack("iron_sword", 1, 1),
        73..78 => Stack("iron_chestplate", 1, 1),
        78..83 => Stack("iron_helmet", 1, 1),
        83..88 => Stack("iron_leggings", 1, 1),
        88..93 => Stack("iron_boots", 1, 1),
        93 => Stack("golden_apple", 1, 1),
        94 => Stack("leather", 1, 5),
        95 => Stack("copper_horse_armor", 1, 1),
        96 => Stack("iron_horse_armor", 1, 1),
        97 => Stack("golden_horse_armor", 1, 1),
        98 => Stack("diamond_horse_armor", 1, 1),
        99 => Stack("music_disc_otherside", 1, 1),
        _ => EnchantedBook,
    }
}

fn crossing(draw: i32) -> Reward {
    match draw {
        0..10 => Stack("iron_ingot", 1, 5),
        10..15 => Stack("gold_ingot", 1, 3),
        15..20 => Stack("redstone", 4, 9),
        20..30 => Stack("coal", 3, 8),
        30..45 => Stack("bread", 1, 3),
        45..60 => Stack("apple", 1, 3),
        60 => Stack("iron_pickaxe", 1, 1),
        _ => EnchantedBook,
    }
}

fn library(draw: i32) -> Reward {
    match draw {
        0..20 => Stack("book", 1, 3),
        20..40 => Stack("paper", 2, 7),
        40 => Stack("map", 1, 1),
        41 => Stack("compass", 1, 1),
        _ => EnchantedBook,
    }
}

pub(crate) fn stronghold_with_random(
    table: ChestTable,
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    enchantments: Option<&LootEnchanting>,
) -> io::Result<Vec<Option<Item>>> {
    let items = stronghold_items(table, random, registry, enchantments)?;
    shuffle::fill(random, items, CHEST_SLOTS)
}

pub(crate) fn stronghold_items(
    table: ChestTable,
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    enchantments: Option<&LootEnchanting>,
) -> io::Result<Vec<Item>> {
    let (min, max, weight, reward): (i32, i32, i32, fn(i32) -> Reward) = match table {
        ChestTable::StrongholdCorridor => (2, 3, 101, corridor),
        ChestTable::StrongholdCrossing => (1, 4, 62, crossing),
        ChestTable::StrongholdLibrary => (2, 10, 52, library),
        _ => return Err(invalid("not a stronghold chest")),
    };
    let rolls = random.next_int_inclusive(min, max);
    let mut items = Vec::with_capacity(rolls as usize + 1);
    for _ in 0..rolls {
        items.push(match reward(random.next_bounded(weight)) {
            Stack(name, min, max) => {
                let count = if min == max {
                    min
                } else {
                    random.next_int_inclusive(min, max)
                };
                Item::new(name, count as u8)?
            }
            EnchantedBook => enchantments
                .ok_or_else(|| invalid("missing stronghold enchantments"))?
                .enchant(&Item::new("book", 1)?, random, 30, registry)?,
        });
    }
    // A singleton pool (library) does not draw a selection. Crossing
    // lacks this pool entirely. Corridor has nine empty entries by weight.
    if table == ChestTable::StrongholdLibrary
        || (table == ChestTable::StrongholdCorridor && random.next_bounded(10) == 9)
    {
        items.push(Item::new("eye_armor_trim_smithing_template", 1)?);
    }
    for item in &items {
        crate::menu::metadata(registry, item)?;
    }
    Ok(items)
}

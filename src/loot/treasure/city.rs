//! VanillaChestLoot.endCityTreasureLootTable. The order and the total
//! weight both matter to the stream consumed by subsequent enchantments.
use super::*;
use crate::enchanting::LootEnchanting;
use crate::registry::RegistrySnapshot;

const EQUIPMENT: [&str; 15] = [
    "diamond_sword",
    "diamond_spear",
    "diamond_boots",
    "diamond_chestplate",
    "diamond_leggings",
    "diamond_helmet",
    "diamond_pickaxe",
    "diamond_shovel",
    "iron_sword",
    "iron_boots",
    "iron_chestplate",
    "iron_leggings",
    "iron_helmet",
    "iron_pickaxe",
    "iron_shovel",
];

pub(crate) fn city_with_random(
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    enchants: Option<&LootEnchanting>,
) -> io::Result<Vec<Option<Item>>> {
    let items = city_items(random, registry, enchants)?;
    shuffle::fill(random, items, CHEST_SLOTS)
}

pub(crate) fn city_items(
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    enchants: Option<&LootEnchanting>,
) -> io::Result<Vec<Item>> {
    let mut items = Vec::with_capacity(7);
    for _ in 0..random.next_int_inclusive(2, 6) {
        let item = match random.next_bounded(89) {
            0..5 => Item::new("diamond", random.next_int_inclusive(2, 7) as u8)?,
            5..15 => Item::new("iron_ingot", random.next_int_inclusive(4, 8) as u8)?,
            15..30 => Item::new("gold_ingot", random.next_int_inclusive(2, 7) as u8)?,
            30..32 => Item::new("emerald", random.next_int_inclusive(2, 6) as u8)?,
            32..37 => Item::new("beetroot_seeds", random.next_int_inclusive(1, 10) as u8)?,
            37..40 => Item::new("saddle", 1)?,
            40 => Item::new("copper_horse_armor", 1)?,
            41 => Item::new("iron_horse_armor", 1)?,
            42 => Item::new("golden_horse_armor", 1)?,
            43 => Item::new("diamond_horse_armor", 1)?,
            draw => {
                let item = Item::new(EQUIPMENT[(draw as usize - 44) / 3], 1)?;
                let cost = random.next_int_inclusive(20, 39);
                enchants
                    .ok_or_else(|| invalid("missing End city enchantments"))?
                    .enchant(&item, random, cost, registry)?
            }
        };
        items.push(item);
    }
    if random.next_bounded(15) == 14 {
        items.push(Item::new("spire_armor_trim_smithing_template", 1)?);
    }
    for item in &items {
        crate::menu::metadata(registry, item)?;
    }
    Ok(items)
}

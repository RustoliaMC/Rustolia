//! The three pools in data/minecraft/loot_table/chests/simple_dungeon.json.
use super::shuffle;
use crate::chunk::CHEST_SLOTS;
use crate::enchantments::REGISTRY;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::RegistrySnapshot;
use std::io;

pub(crate) fn dungeon(seed: i64, registry: &RegistrySnapshot) -> io::Result<Vec<Option<Item>>> {
    if seed == 0 {
        return Err(invalid(
            "unseeded dungeon loot requires the world's random sequence",
        ));
    }
    dungeon_with_random(&mut LegacyRandomSource::new(seed), registry)
}

pub(crate) fn dungeon_with_random(
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Option<Item>>> {
    // Commit the named sequence only after every stack can be represented.
    let mut rng = random.clone();
    let items = dungeon_items(&mut rng, registry)?;
    let slots = shuffle::fill(&mut rng, items, CHEST_SLOTS)?;
    *random = rng;
    Ok(slots)
}

pub(crate) fn dungeon_items(
    rng: &mut impl RandomSource,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Item>> {
    let mut items = Vec::with_capacity(10);
    for _ in 0..rng.next_int_inclusive(1, 3) {
        items.push(match rng.next_bounded(144) {
            0..20 => Item::new("leather", rng.next_int_inclusive(1, 5) as u8)?,
            20..35 => Item::new("golden_apple", 1)?,
            35..37 => Item::new("enchanted_golden_apple", 1)?,
            37..39 => Item::new("music_disc_otherside", 1)?,
            39..54 => Item::new("music_disc_13", 1)?,
            54..69 => Item::new("music_disc_cat", 1)?,
            69..89 => Item::new("name_tag", 1)?,
            89..99 => Item::new("golden_horse_armor", 1)?,
            99..114 => Item::new("copper_horse_armor", 1)?,
            114..129 => Item::new("iron_horse_armor", 1)?,
            129..134 => Item::new("diamond_horse_armor", 1)?,
            _ => book(rng, registry)?,
        });
    }
    for _ in 0..rng.next_int_inclusive(1, 4) {
        let (id, min, max) = match rng.next_bounded(125) {
            0..10 => ("iron_ingot", 1, 4),
            10..15 => ("gold_ingot", 1, 4),
            15..35 => ("bread", 1, 1),
            35..55 => ("wheat", 1, 4),
            55..65 => ("bucket", 1, 1),
            65..80 => ("redstone", 1, 4),
            80..95 => ("coal", 1, 4),
            95..105 => ("melon_seeds", 2, 4),
            105..115 => ("pumpkin_seeds", 2, 4),
            _ => ("beetroot_seeds", 2, 4),
        };
        items.push(Item::new(id, uniform(rng, min, max))?);
    }
    for _ in 0..3 {
        let id = match rng.next_bounded(40) {
            0..10 => "bone",
            10..20 => "gunpowder",
            20..30 => "rotten_flesh",
            _ => "string",
        };
        items.push(Item::new(id, rng.next_int_inclusive(1, 8) as u8)?);
    }
    for item in &items {
        crate::menu::metadata(registry, item)?;
    }
    Ok(items)
}

// Mth.nextInt consumes nothing for a fixed count or a single-level enchantment.
fn uniform(random: &mut impl RandomSource, min: i32, max: i32) -> u8 {
    if min == max {
        min as u8
    } else {
        random.next_int_inclusive(min, max) as u8
    }
}

fn book(random: &mut impl RandomSource, registry: &RegistrySnapshot) -> io::Result<Item> {
    // EnchantRandomlyFunction samples the tag in holder order, uniformly
    // and without item compatibility filtering when the input is a book.
    let options = registry
        .tag_ids(REGISTRY, "minecraft:on_random_loot")?
        .filter(|ids| !ids.is_empty())
        .ok_or_else(|| invalid("missing dungeon enchantment choices"))?;
    let id = options[random.next_bounded(options.len() as i32) as usize];
    let name = registry
        .name(REGISTRY, id)
        .and_then(|key| key.strip_prefix("minecraft:"))
        .ok_or_else(|| invalid("unknown dungeon enchantment"))?;
    // Vanilla 26.3 enchantment definitions all have minimum level one.
    let max = match name {
        "aqua_affinity" | "silk_touch" | "flame" | "infinity" | "channeling" | "multishot"
        | "binding_curse" | "vanishing_curse" | "mending" => 1,
        "knockback" | "fire_aspect" | "punch" | "frost_walker" => 2,
        "respiration" | "thorns" | "depth_strider" | "looting" | "sweeping_edge" | "unbreaking"
        | "fortune" | "luck_of_the_sea" | "lure" | "loyalty" | "riptide" | "quick_charge"
        | "lunge" => 3,
        "protection"
        | "fire_protection"
        | "feather_falling"
        | "blast_protection"
        | "projectile_protection"
        | "piercing"
        | "breach" => 4,
        "sharpness" | "smite" | "bane_of_arthropods" | "efficiency" | "power" | "impaling"
        | "density" => 5,
        _ => return Err(invalid("unsupported dungeon enchantment")),
    };
    let mut book = Item::new("enchanted_book", 1)?;
    book.set_stored_enchantment(name, uniform(random, 1, max), registry)?;
    Ok(book)
}

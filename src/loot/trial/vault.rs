//! VanillaChestLoot trial chamber reward tables. Nested pools share the
//! caller's RNG. None of these entries has a nonzero quality or bonus roll.
use super::*;
use crate::enchanting::LootEnchanting;

pub(crate) const NORMAL: &str = "minecraft:chests/trial_chambers/reward";
pub(crate) const OMINOUS: &str = "minecraft:chests/trial_chambers/reward_ominous";

pub(crate) fn table(ominous: bool) -> &'static str {
    if ominous { OMINOUS } else { NORMAL }
}

fn common(
    rng: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    ominous: bool,
) -> io::Result<Item> {
    let draw = rng.next_bounded(if ominous { 15 } else { 25 });
    match (ominous, draw) {
        (false, 0..4) => stack("arrow", rng.next_int_inclusive(2, 8)),
        (false, 4..8) => potion(
            registry,
            "tipped_arrow",
            rng.next_int_inclusive(2, 8),
            "poison",
        ),
        (false, 8..12) => stack("emerald", rng.next_int_inclusive(2, 4)),
        (false, 12..15) => stack("wind_charge", rng.next_int_inclusive(1, 3)),
        (false, 15..18) => stack("iron_ingot", rng.next_int_inclusive(1, 4)),
        (false, 18..21) => stack("honey_bottle", rng.next_int_inclusive(1, 2)),
        (false, 23) => stack("wind_charge", rng.next_int_inclusive(4, 12)),
        (false, 24) => stack("diamond", rng.next_int_inclusive(1, 2)),
        (true, 0..5) => stack("emerald", rng.next_int_inclusive(4, 10)),
        (true, 5..9) => stack("wind_charge", rng.next_int_inclusive(8, 12)),
        (true, 9..12) => potion(
            registry,
            "tipped_arrow",
            rng.next_int_inclusive(4, 12),
            "strong_slowness",
        ),
        (true, 12..14) => stack("diamond", rng.next_int_inclusive(2, 3)),
        _ => {
            let mut bottle = stack("ominous_bottle", 1)?;
            let amplifier = if ominous {
                rng.next_int_inclusive(2, 4)
            } else {
                rng.next_int_inclusive(0, 1)
            };
            bottle.set_ominous_amplifier(amplifier as u32)?;
            Ok(bottle)
        }
    }
}

// HolderSet.direct order and maximum levels in Enchantments.bootstrap.
// EnchantRandomly draws the holder before Mth.nextInt, which skips fixed levels.
const TOOLS: &[(&str, i32)] = &[
    ("sharpness", 5),
    ("bane_of_arthropods", 5),
    ("efficiency", 5),
    ("fortune", 3),
    ("silk_touch", 1),
    ("feather_falling", 4),
];
const TRIDENT: &[(&str, i32)] = &[
    ("riptide", 3),
    ("loyalty", 3),
    ("channeling", 1),
    ("impaling", 5),
    ("mending", 1),
];
const WEAPONS: &[(&str, i32)] = &[
    ("knockback", 2),
    ("punch", 2),
    ("smite", 5),
    ("looting", 3),
    ("multishot", 1),
];
const MACE: &[(&str, i32)] = &[("breach", 4), ("density", 5)];

fn rare(
    rng: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    enchant: &LootEnchanting,
    ominous: bool,
) -> io::Result<Item> {
    let draw = rng.next_bounded(if ominous { 29 } else { 23 });
    let (name, min, max) = match (ominous, draw) {
        (false, 0..3) => return stack("emerald", rng.next_int_inclusive(2, 4)),
        (false, 3..6) => {
            let mut shield = stack("shield", 1)?;
            let max = crate::menu::metadata(registry, &shield)?.max_damage;
            let remaining = 0.5 + 0.5 * rng.next_float();
            shield.set_damage(((1. - remaining) * max as f32).floor() as u32)?;
            return Ok(shield);
        }
        (false, 6..9) => ("bow", 5, 15),
        (false, 9..11) | (true, 9..13) => ("crossbow", 5, 20),
        (false, 11..13) => ("iron_axe", 0, 10),
        (false, 13..15) => ("iron_chestplate", 0, 10),
        (false, 15..17) => return stack("golden_carrot", rng.next_int_inclusive(1, 2)),
        (false, 21) => ("diamond_chestplate", 5, 15),
        (false, 22) => ("diamond_axe", 5, 15),
        (true, 0..5) => return stack("emerald_block", 1),
        (true, 5..9) => return stack("iron_block", 1),
        (true, 13..16) => return stack("golden_apple", 1),
        (true, 16..19) => ("diamond_axe", 10, 20),
        (true, 19..22) => ("diamond_chestplate", 10, 20),
        (true, 28) => return stack("diamond_block", 1),
        _ => {
            let choices = match (ominous, draw) {
                (false, 17..19) => TOOLS,
                (false, 19..21) => TRIDENT,
                (true, 22..24) => WEAPONS,
                (true, 24..26) => MACE,
                // SetEnchantmentsFunction, without a random holder draw.
                _ => &[("wind_burst", 1)][..],
            };
            let index = if choices.len() == 1 {
                0
            } else {
                rng.next_bounded(choices.len() as i32) as usize
            };
            let (name, max) = choices[index];
            let level = if max == 1 {
                1
            } else {
                rng.next_int_inclusive(1, max)
            };
            let mut book = stack("enchanted_book", 1)?;
            book.set_stored_enchantment(name, level as u8, registry)?;
            return Ok(book);
        }
    };
    let cost = rng.next_int_inclusive(min, max);
    enchant.enchant(&stack(name, 1)?, rng, cost, registry)
}

fn unique(rng: &mut impl RandomSource, ominous: bool) -> io::Result<Item> {
    let item = if ominous {
        match rng.next_bounded(10) {
            0..3 => "enchanted_golden_apple",
            3..6 => "flow_armor_trim_smithing_template",
            6..8 => "flow_banner_pattern",
            8 => "music_disc_creator",
            _ => "heavy_core",
        }
    } else {
        match rng.next_bounded(12) {
            0..4 => "golden_apple",
            4..7 => "bolt_armor_trim_smithing_template",
            7..9 => "guster_banner_pattern",
            9..11 => "music_disc_precipice",
            _ => "trident",
        }
    };
    stack(item, 1)
}

pub(crate) fn rewards(
    rng: &mut impl RandomSource,
    registry: &RegistrySnapshot,
    enchant: &LootEnchanting,
    ominous: bool,
) -> io::Result<Vec<Item>> {
    let mut items = Vec::with_capacity(5);
    items.push(if rng.next_bounded(10) < 8 {
        rare(rng, registry, enchant, ominous)?
    } else {
        common(rng, registry, ominous)?
    });
    for _ in 0..rng.next_int_inclusive(1, 3) {
        items.push(common(rng, registry, ominous)?);
    }
    let chance = if ominous { 0.75 } else { 0.25 };
    if rng.next_float() < chance {
        items.push(unique(rng, ominous)?);
    }
    for item in &items {
        crate::menu::metadata(registry, item)?;
    }
    Ok(items)
}

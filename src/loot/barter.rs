//! VanillaPiglinBarterLoot has one pool and one roll. The entries stay in
//! declaration order since the pool draws once against their combined weight.
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

#[derive(Clone, Copy)]
enum Reward {
    Stack(&'static str, i32, i32),
    SoulSpeedBook,
    SoulSpeedBoots,
    Drink,
    Splash,
    Water,
}

use Reward::*;

const POOL: &[(i32, Reward)] = &[
    (5, SoulSpeedBook),
    (8, SoulSpeedBoots),
    (8, Drink),
    (8, Splash),
    (10, Water),
    (10, Stack("iron_nugget", 10, 36)),
    (10, Stack("ender_pearl", 2, 4)),
    (10, Stack("dried_ghast", 1, 1)),
    (20, Stack("string", 3, 9)),
    (20, Stack("quartz", 5, 12)),
    (40, Stack("obsidian", 1, 1)),
    (40, Stack("crying_obsidian", 1, 3)),
    (40, Stack("fire_charge", 1, 1)),
    (40, Stack("leather", 2, 4)),
    (40, Stack("soul_sand", 2, 8)),
    (40, Stack("nether_brick", 2, 8)),
    (40, Stack("spectral_arrow", 6, 12)),
    (40, Stack("gravel", 8, 16)),
    (40, Stack("blackstone", 8, 16)),
];

pub(crate) fn piglin_barter(
    random: &mut impl RandomSource,
    registry: &RegistrySnapshot,
) -> io::Result<Vec<Item>> {
    let mut draw = random.next_bounded(POOL.iter().map(|entry| entry.0).sum());
    for &(weight, reward) in POOL {
        draw -= weight;
        if draw >= 0 {
            continue;
        }
        let item = match reward {
            Stack(id, min, max) => {
                let count = if min == max {
                    min
                } else {
                    random.next_int_inclusive(min, max)
                };
                Item::new(id, count as u8)?
            }
            SoulSpeedBook | SoulSpeedBoots => {
                // EnchantRandomlyFunction calls Util.getRandomSafe even
                // when a single compatible enchantment is configured.
                random.next_bounded(1);
                let level = random.next_int_inclusive(1, 3) as u8;
                if matches!(reward, SoulSpeedBook) {
                    let mut book = Item::new("enchanted_book", 1)?;
                    book.set_stored_enchantment("soul_speed", level, registry)?;
                    book
                } else {
                    let mut boots = Item::new("iron_boots", 1)?;
                    boots.set_enchantment("soul_speed", level, registry)?;
                    boots
                }
            }
            Drink | Splash | Water => {
                let id = if matches!(reward, Splash) {
                    "splash_potion"
                } else {
                    "potion"
                };
                let mut bottle = Item::new(id, 1)?;
                let base = if matches!(reward, Water) {
                    "water"
                } else {
                    "fire_resistance"
                };
                bottle.set_potion(base, registry)?;
                bottle
            }
        };
        return Ok(vec![item]);
    }
    unreachable!("nonempty weighted barter pool")
}
